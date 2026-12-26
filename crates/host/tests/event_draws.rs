//! The draws of distrib in event assignments: a new draw at every evaluation of the
//! assignments of an event, from the seed of the simulation and the id of the draw, the same
//! bits in every engine and with every model code.

use std::sync::OnceLock;

use sbmlsim_abi::draws::{child_seed, draw_stream, next_unit};
use sbmlsim_abi::{
    EngineError, IntegratorSettings, Method, Output, SIMULATION_CONTRACT, SimulationRequest,
    SimulationResult, Tolerance,
};
use sbmlsim_compiler::{CompileOptions, CompiledModel, compile};
use sbmlsim_host::{ModuleCache, NativeBackend, NativeInstance, NativeRuntime, Runtime};

const MATH: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::embedded().unwrap())
}

/// The csymbol of the distribution `name` of distrib applied to `args`.
fn draw(name: &str, args: &[&str]) -> String {
    let args: String = args
        .iter()
        .map(|a| match *a {
            "inf" => "<infinity/>".to_string(),
            _ if a.parse::<f64>().is_ok() => format!("<cn>{a}</cn>"),
            _ => format!("<ci>{a}</ci>"),
        })
        .collect();
    format!(
        r#"<apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/distrib/{name}">{name}</csymbol>{args}</apply>"#
    )
}

/// The model of the cases of the distributions of the SBML Test Suite: the clock `t` of the
/// rate one, and the event `E`, which executes when the clock reaches one half, at the times
/// 0.5, 1.5, ..., sets the clock back by one and assigns `assignments` (`(variable, math)`).
/// `from_trigger` is whether the event uses the values from the time of its trigger, `more`
/// its other elements (a delay).
fn clock_with(assignments: &[(&str, String)], from_trigger: bool, more: &str) -> String {
    let parameters: String = assignments
        .iter()
        .map(|(id, _)| format!(r#"<parameter id="{id}" value="0" constant="false"/>"#))
        .collect();
    let assignments: String = assignments
        .iter()
        .map(|(id, math)| {
            format!(
                r#"<eventAssignment variable="{id}"><math {MATH}>{math}</math></eventAssignment>"#
            )
        })
        .collect();
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="clock">
<listOfParameters>{parameters}<parameter id="t" value="0" constant="false"/><parameter id="scale" value="2" constant="true"/></listOfParameters>
<listOfRules><rateRule variable="t"><math {MATH}><cn>1</cn></math></rateRule></listOfRules>
<listOfEvents><event id="E" useValuesFromTriggerTime="{from_trigger}"><trigger initialValue="true" persistent="true"><math {MATH}><apply><geq/><ci>t</ci><cn>0.5</cn></apply></math></trigger>{more}
<listOfEventAssignments>{assignments}<eventAssignment variable="t"><math {MATH}><cn>-0.5</cn></math></eventAssignment></listOfEventAssignments></event></listOfEvents>
</model></sbml>"#
    )
}

fn clock(assignments: &[(&str, String)]) -> String {
    clock_with(assignments, true, "")
}

fn compiled(sbml: &str) -> CompiledModel {
    compile(sbml, &CompileOptions::default()).unwrap()
}

fn native(model: &CompiledModel) -> NativeInstance {
    runtime()
        .instantiate_native(&model.wasm, &model.description)
        .unwrap()
}

/// A simulation from 0 to `end` with one output row per time unit of the time and
/// `selections`, with the seed `seed`.
fn request(selections: &[&str], end: u32, seed: Option<u64>) -> SimulationRequest {
    let mut all = vec!["time".to_string()];
    all.extend(selections.iter().map(|s| s.to_string()));
    SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: f64::from(end),
        output: Output::Uniform { steps: end },
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: all,
        settings: IntegratorSettings {
            relative_tolerance: 1e-8,
            absolute_tolerance: Tolerance::Scalar(1e-10),
            ..IntegratorSettings::default()
        },
        seed,
    }
}

fn bits(result: &SimulationResult) -> Vec<u64> {
    result.values.iter().map(|x| x.to_bits()).collect()
}

/// The column `column` of a result of `columns` columns.
fn column(result: &SimulationResult, columns: usize, column: usize) -> Vec<f64> {
    result
        .values
        .chunks(columns)
        .map(|row| row[column])
        .collect()
}

#[test]
fn an_event_draws_the_next_number_of_the_stream_of_its_draw_at_every_execution() {
    let model = compiled(&clock(&[("X", draw("uniform", &["0", "1"]))]));
    assert_eq!(model.description.events[0].draws, ["E__X__0"]);
    assert!(model.description.draws.is_empty());
    let result = native(&model)
        .simulate(&request(&["X"], 6, Some(7)))
        .unwrap();
    // the executions at 0.5, 1.5, ...: the row of the time k carries the draw k, and the
    // draw of uniform(0, 1) is its uniform number
    let mut stream = draw_stream(7, "E__X__0");
    let expected: Vec<f64> = std::iter::once(0.0)
        .chain((0..6).map(|_| next_unit(&mut stream)))
        .collect();
    assert_eq!(column(&result, 2, 1), expected);
    // another seed gives other draws, the same seed the same
    let other = native(&model)
        .simulate(&request(&["X"], 6, Some(8)))
        .unwrap();
    assert_ne!(column(&other, 2, 1)[1..], expected[1..]);
    let again = native(&model)
        .simulate(&request(&["X"], 6, Some(7)))
        .unwrap();
    assert_eq!(bits(&again), bits(&result));
}

/// One draw of every distribution, and of every truncated form.
fn every_distribution() -> Vec<(&'static str, String)> {
    vec![
        ("a", draw("uniform", &["2", "4"])),
        ("b", draw("normal", &["1", "scale"])),
        ("c", draw("normal", &["1", "scale", "0", "inf"])),
        ("d", draw("lognormal", &["0", "0.5", "0.5", "3"])),
        ("e", draw("exponential", &["scale", "1", "inf"])),
        ("f", draw("cauchy", &["scale"])),
        ("g", draw("cauchy", &["1", "scale", "1.1", "10"])),
        ("h", draw("laplace", &["1", "scale"])),
        ("i", draw("laplace", &["1", "scale", "-1", "4"])),
        ("j", draw("rayleigh", &["scale"])),
        ("k", draw("rayleigh", &["scale", "3", "5"])),
        ("l", draw("bernoulli", &["0.23"])),
    ]
}

/// The draws of the distributions whose quantile is a function of mathlib without a closed
/// form.
fn special_distributions() -> Vec<(&'static str, String)> {
    vec![
        ("m", draw("gamma", &["1.5", "scale"])),
        ("n", draw("gamma", &["1.5", "scale", "3", "6"])),
        ("o", draw("chisquare", &["3.2"])),
        ("p", draw("chisquare", &["2", "2", "8"])),
        ("q", draw("binomial", &["100", "0.2"])),
        ("r", draw("binomial", &["100", "0.2", "15", "32"])),
        ("s", draw("poisson", &["1.5"])),
        ("u", draw("poisson", &["1.5", "2", "18"])),
    ]
}

#[test]
fn the_draws_of_an_event_are_the_same_bits_in_every_engine_and_model_code() {
    let closed = every_distribution();
    let mut all = closed.clone();
    all.extend(special_distributions());
    for (assignments, backends) in [
        (&closed, &[NativeBackend::Jit, NativeBackend::C][..]),
        (&all, &[NativeBackend::Jit][..]),
    ] {
        let sbml = clock(assignments);
        let model = compiled(&sbml);
        let selections: Vec<&str> = assignments.iter().map(|(id, _)| *id).collect();
        let request = request(&selections, 8, Some(11));
        let result = native(&model).simulate(&request).unwrap();
        let columns = selections.len() + 1;
        for (k, id) in selections.iter().enumerate() {
            let values = column(&result, columns, k + 1);
            assert!(values.iter().all(|x| x.is_finite()), "{id}: {values:?}");
            // new at every execution (a draw of counts repeats now and then)
            let distinct = values.windows(2).filter(|pair| pair[0] != pair[1]).count();
            assert!(distinct >= 2, "{id}: {values:?}");
        }
        let loaded = runtime().load(&model.wasm, &model.description).unwrap();
        let wasm = loaded.instantiate().unwrap().simulate(&request).unwrap();
        assert_eq!(bits(&result), bits(&wasm), "engine.wasm");
        for backend in backends {
            let model = NativeRuntime::new(None, ModuleCache::Disabled)
                .unwrap()
                .with_backend(*backend)
                .load_sbml(&sbml, &[])
                .unwrap();
            let other = model
                .instantiate_native()
                .unwrap()
                .simulate(&request)
                .unwrap();
            assert_eq!(bits(&result), bits(&other), "{backend:?}");
        }
    }
}

#[test]
fn the_c_target_refuses_a_draw_without_a_closed_form_by_name() {
    let sbml = clock(&[("X", draw("gamma", &["2", "3"]))]);
    let Err(error) = NativeRuntime::new(None, ModuleCache::Disabled)
        .unwrap()
        .with_backend(NativeBackend::C)
        .load_sbml(&sbml, &[])
    else {
        panic!("the C target has no quantile of the gamma distribution");
    };
    let message = format!("{error:#}");
    assert!(
        message.contains("math_gamma_p_inv") && message.contains("C target"),
        "{message}"
    );
}

#[test]
fn the_points_of_a_prepared_request_draw_from_the_child_seeds_of_its_seed() {
    let model = compiled(&clock(&[("X", draw("uniform", &["0", "1"]))]));
    let request = request(&["X"], 3, Some(5));
    let mut instance = native(&model);
    let prepared = instance.prepare(&request, &[]).unwrap();
    let wasm = runtime().load(&model.wasm, &model.description).unwrap();
    let mut wasm = wasm.instantiate().unwrap();
    let prepared_wasm = wasm.prepare(&request, &[]).unwrap();
    // in any order: a point depends on the seed and its index alone
    for point in [3u64, 0, 2, 1, 3] {
        let result = instance
            .simulate_prepared_at(&prepared, &[], point)
            .unwrap();
        let mut stream = draw_stream(child_seed(5, point), "E__X__0");
        let expected: Vec<f64> = std::iter::once(0.0)
            .chain((0..3).map(|_| next_unit(&mut stream)))
            .collect();
        assert_eq!(column(&result, 2, 1), expected, "the point {point}");
        let other = wasm
            .simulate_prepared_at(&prepared_wasm, &[], point)
            .unwrap();
        assert_eq!(bits(&result), bits(&other), "the point {point}");
    }
}

#[test]
fn a_model_which_draws_at_its_events_needs_a_seed() {
    let model = compiled(&clock(&[("X", draw("uniform", &["0", "1"]))]));
    let error = native(&model)
        .simulate(&request(&["X"], 2, None))
        .unwrap_err();
    assert!(matches!(error, EngineError::Request(_)), "{error:?}");
    let message = error.to_string();
    assert!(
        message.contains("E__X__0")
            && message.contains("event assignments")
            && message.contains("seed"),
        "{message}"
    );
    let loaded = std::sync::Arc::new(runtime().load(&model.wasm, &model.description).unwrap());
    let Err(error) = loaded.stepper(Default::default(), &[], None) else {
        panic!("a stepper without a seed is refused");
    };
    assert!(error.to_string().contains("E__X__0"), "{error}");
}

#[test]
fn a_stepper_continues_the_streams_of_its_draws() {
    let model = compiled(&clock(&[("X", draw("normal", &["0", "1"]))]));
    let simulated = native(&model)
        .simulate(&request(&["X"], 5, Some(7)))
        .unwrap();
    let expected = column(&simulated, 2, 1);
    let loaded = std::sync::Arc::new(runtime().load(&model.wasm, &model.description).unwrap());
    let x = model
        .description
        .parameters
        .iter()
        .position(|e| e.id == "X")
        .unwrap();
    let mut stepper = loaded.stepper(Default::default(), &[], Some(7)).unwrap();
    for k in 0..5 {
        let y = stepper.state().to_vec();
        stepper.advance(&y, f64::from(k), f64::from(k + 1)).unwrap();
        assert_eq!(
            stepper.parameters()[x].to_bits(),
            expected[k as usize + 1].to_bits(),
            "after the advance {k}"
        );
    }
}

#[test]
fn an_event_without_the_values_of_its_trigger_time_draws_at_its_execution() {
    // with a delay of 0.3 the event executes at 0.8, 2.1, 3.4, ... (the clock is set back at
    // the execution): one draw per execution, drawn when the values are computed, at the
    // time of the trigger or at the time of the execution
    let delay = format!("<delay><math {MATH}><cn>0.3</cn></math></delay>");
    for from_trigger in [true, false] {
        let assignments = [("X", draw("uniform", &["0", "1"]))];
        let model = compiled(&clock_with(&assignments, from_trigger, &delay));
        let result = native(&model)
            .simulate(&request(&["X"], 4, Some(7)))
            .unwrap();
        let mut stream = draw_stream(7, "E__X__0");
        let draws: Vec<f64> = (0..3).map(|_| next_unit(&mut stream)).collect();
        assert_eq!(
            column(&result, 2, 1),
            [0.0, draws[0], draws[0], draws[1], draws[2]],
            "{from_trigger}"
        );
    }
}

#[test]
fn a_draw_of_no_value_at_an_event_fails_the_simulation_by_name() {
    let model = compiled(&clock(&[("X", draw("normal", &["0", "1", "2", "1"]))]));
    let error = native(&model)
        .simulate(&request(&["X"], 2, Some(7)))
        .unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("the event E") && message.contains("E__X__0") && message.contains("0.5"),
        "{message}"
    );
}

#[test]
fn the_forward_sensitivities_of_a_model_which_draws_at_its_events_are_refused() {
    let model = compiled(&clock(&[("X", draw("normal", &["0", "scale"]))]));
    let mut request = request(&["X"], 2, Some(7));
    request.sensitivities = vec!["scale".to_string()];
    let error = native(&model).simulate(&request).unwrap_err();
    assert!(matches!(error, EngineError::Unsupported(_)), "{error:?}");
    assert!(
        error.to_string().contains("draws of distrib of the event"),
        "{error}"
    );
}

#[test]
fn the_draws_of_an_event_have_their_distribution() {
    // 4000 executions of one simulation: the means and the variances of the draws
    let assignments = [
        ("n", draw("normal", &["1", "scale"])),
        ("g", draw("gamma", &["1.5", "scale"])),
        ("p", draw("poisson", &["1.5"])),
        ("b", draw("binomial", &["100", "0.2", "15", "32"])),
        ("l", draw("laplace", &["1", "scale"])),
        ("r", draw("rayleigh", &["scale"])),
    ];
    let model = compiled(&clock(&assignments));
    let executions = 4000;
    let result = native(&model)
        .simulate(&request(
            &["n", "g", "p", "b", "l", "r"],
            executions,
            Some(3),
        ))
        .unwrap();
    // the mean and the standard deviation of each: of the truncated binomial distribution
    // the ones of the case 58 of the suite
    let expected = [
        (1.0, 2.0),
        (3.0, 6f64.sqrt()),
        (1.5, 1.5f64.sqrt()),
        (20.6049, 3.4739),
        (1.0, 8f64.sqrt()),
        (
            2.0 * (std::f64::consts::PI / 2.0).sqrt(),
            2.0 * (2.0 - std::f64::consts::PI / 2.0).sqrt(),
        ),
    ];
    let n = f64::from(executions);
    for (k, (mean, sd)) in expected.into_iter().enumerate() {
        let values = &column(&result, 7, k + 1)[1..];
        let sample = values.iter().sum::<f64>() / n;
        let variance = values.iter().map(|x| (x - sample).powi(2)).sum::<f64>() / (n - 1.0);
        let z = n.sqrt() * (sample - mean) / sd;
        assert!(
            z.abs() < 4.0,
            "{}: mean {sample}, not {mean}",
            assignments[k].0
        );
        // the variance within 15 % (the fourth moments of these distributions allow it)
        assert!(
            (variance / (sd * sd) - 1.0).abs() < 0.15,
            "{}: variance {variance}, not {}",
            assignments[k].0,
            sd * sd
        );
    }
}

#[test]
fn the_stochastic_simulation_draws_at_its_events_as_the_deterministic_one() {
    // `testdata/models/event_draws.xml`: an immigration and death of `X` with a burst of a
    // Poisson number of particles at the time 5 and a delayed event
    let sbml = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/models/event_draws.xml"),
    )
    .unwrap();
    let model = compiled(&sbml);
    assert!(
        model
            .description
            .stochastic
            .as_ref()
            .unwrap()
            .refused
            .is_empty()
    );
    let mut request = request(&["X", "noise", "wait"], 8, Some(3));
    let deterministic = native(&model).simulate(&request).unwrap();
    request.settings.method = Method::Gillespie;
    let stochastic = native(&model).simulate(&request).unwrap();
    // the streams of the draws are not the stream of the firings: both simulations draw the
    // same numbers at their events
    for k in [2, 3] {
        assert_eq!(
            column(&deterministic, 4, k),
            column(&stochastic, 4, k),
            "the column {k}"
        );
    }
    let wait = column(&stochastic, 4, 3);
    assert_eq!(wait[2], 0.0);
    assert!((2.0..=6.0).contains(&wait[3]), "{wait:?}");
    // the burst: a Poisson number of the mean 20 on top of the particles at the time 5
    let x = column(&stochastic, 4, 1);
    assert!(x.iter().all(|x| x.fract() == 0.0), "{x:?}");
    assert!(x[5] - x[4] > 5.0, "{x:?}");
    // the same bits in the wasm engine
    let loaded = runtime().load(&model.wasm, &model.description).unwrap();
    let wasm = loaded.instantiate().unwrap().simulate(&request).unwrap();
    assert_eq!(bits(&stochastic), bits(&wasm));
}
