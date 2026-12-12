//! The draws of distrib: the engine draws them from the seed of the request, the same bits in
//! the native engine and in `engine.wasm`, and refuses a model with draws without a seed.

use std::path::PathBuf;
use std::sync::OnceLock;

use sbmlsim_abi::{
    EngineError, IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest, Tolerance,
};
use sbmlsim_compiler::{CompileOptions, CompiledModel, compile};
use sbmlsim_host::{NativeInstance, Runtime};

const MATH: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::embedded().unwrap())
}

/// The csymbol of the distribution `name` of distrib applied to the numbers `args`.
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

/// A model of the decay `x' = -x` with the parameters `ids` of the initial assignments
/// `assignments` (`(target, math)`, in this document order).
fn sbml(assignments: &[(&str, String)]) -> String {
    let mut ids: Vec<&str> = assignments.iter().map(|(id, _)| *id).collect();
    ids.sort_unstable();
    let parameters: String = ids
        .iter()
        .map(|id| format!(r#"<parameter id="{id}" value="0" constant="true"/>"#))
        .collect();
    let assignments: String = assignments
        .iter()
        .map(|(id, math)| {
            format!(
                r#"<initialAssignment symbol="{id}"><math {MATH}>{math}</math></initialAssignment>"#
            )
        })
        .collect();
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">
<listOfParameters>{parameters}<parameter id="x" value="1" constant="false"/></listOfParameters>
<listOfInitialAssignments>{assignments}</listOfInitialAssignments>
<listOfRules><rateRule variable="x"><math {MATH}><apply><minus/><ci>x</ci></apply></math></rateRule></listOfRules>
</model></sbml>"#
    )
}

fn compiled(sbml: &str) -> CompiledModel {
    compile(sbml, &CompileOptions::default()).unwrap()
}

fn native(model: &CompiledModel) -> NativeInstance {
    runtime()
        .instantiate_native(&model.wasm, &model.description)
        .unwrap()
}

/// A simulation from 0 to 1 of the selections `selections` with the seed `seed`.
fn request(selections: &[&str], seed: Option<u64>) -> SimulationRequest {
    SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 1.0,
        output: Output::Uniform { steps: 1 },
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: selections.iter().map(|s| s.to_string()).collect(),
        settings: IntegratorSettings {
            relative_tolerance: 1e-8,
            absolute_tolerance: Tolerance::Scalar(1e-10),
            ..IntegratorSettings::default()
        },
        seed,
    }
}

/// The first row of the selections `selections` of a simulation of `model` natively.
fn first_row(model: &CompiledModel, selections: &[&str], seed: Option<u64>) -> Vec<f64> {
    let result = native(model).simulate(&request(selections, seed)).unwrap();
    result.values[1..=selections.len()].to_vec()
}

fn bits(values: &[f64]) -> Vec<u64> {
    values.iter().map(|x| x.to_bits()).collect()
}

fn uniform_model() -> CompiledModel {
    compiled(&sbml(&[("p", draw("uniform", &["2", "4"]))]))
}

#[test]
fn a_model_with_draws_needs_a_seed() {
    let model = uniform_model();
    let error = native(&model).simulate(&request(&["p"], None)).unwrap_err();
    let message = error.to_string();
    assert!(matches!(error, EngineError::Request(_)), "{error:?}");
    assert!(message.contains("p__0"), "{message}");
    assert!(message.contains("seed"), "{message}");
}

#[test]
fn a_seed_gives_the_same_draws() {
    let model = uniform_model();
    let a = first_row(&model, &["p"], Some(7));
    let b = first_row(&model, &["p"], Some(7));
    assert_eq!(bits(&a), bits(&b));
    let u = sbmlsim_abi::draws::draw_unit(7, "p__0");
    assert_eq!(a[0], 2.0 + 2.0 * u);
    let c = first_row(&model, &["p"], Some(8));
    assert_ne!(a[0], c[0]);
}

#[test]
fn seed_zero_is_a_seed() {
    let model = uniform_model();
    let zero = first_row(&model, &["p"], Some(0));
    assert_eq!(
        zero[0],
        2.0 + 2.0 * sbmlsim_abi::draws::draw_unit(0, "p__0")
    );
    assert_ne!(zero, first_row(&model, &["p"], Some(1)));
}

#[test]
fn the_same_instance_draws_the_same_twice() {
    let model = uniform_model();
    let mut instance = native(&model);
    let req = request(&["p", "x"], Some(7));
    let a = instance.simulate(&req).unwrap();
    let b = instance.simulate(&req).unwrap();
    assert_eq!(bits(&a.values), bits(&b.values));
    // and a prepared request as well
    let prepared = instance.prepare(&req, &[]).unwrap();
    let c = instance.simulate_prepared(&prepared, &[]).unwrap();
    let d = instance.simulate_prepared(&prepared, &[]).unwrap();
    assert_eq!(bits(&c.values), bits(&a.values));
    assert_eq!(bits(&d.values), bits(&a.values));
}

fn golden(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/golden");
    std::fs::read_to_string(path.join(name)).unwrap()
}

#[test]
fn a_model_without_draws_needs_no_seed() {
    // the golden model has events; without a seed they are ordered with the seed 1
    let model = compiled(&golden("model.xml"));
    assert!(model.description.draws.is_empty());
    let mut req: SimulationRequest = serde_json::from_str(&golden("request.json")).unwrap();
    req.seed = None;
    let without = native(&model).simulate(&req).unwrap();
    req.seed = Some(1);
    let with = native(&model).simulate(&req).unwrap();
    assert_eq!(bits(&without.values), bits(&with.values));
    // a request without a seed writes none
    req.seed = None;
    assert!(!serde_json::to_string(&req).unwrap().contains("seed"));
}

#[test]
fn a_preinit_pins_a_draw() {
    let model = uniform_model();
    let mut req = request(&["p"], Some(7));
    req.preinit = vec![("distrib__u__p__0".to_string(), 0.25)];
    let result = native(&model).simulate(&req).unwrap();
    assert_eq!(result.values[1], 2.5);
}

#[test]
fn a_draw_of_no_mass_is_refused() {
    let model = compiled(&sbml(&[("p", draw("normal", &["0", "1", "2", "1"]))]));
    let error = native(&model)
        .simulate(&request(&["p"], Some(7)))
        .unwrap_err();
    let message = error.to_string();
    assert!(message.contains("p__0"), "{message}");
}

#[test]
fn the_draws_are_the_same_in_wasm() {
    let model = compiled(&sbml(&[
        ("a", draw("uniform", &["2", "4"])),
        ("b", draw("normal", &["1", "2"])),
        ("c", draw("lognormal", &["0", "0.5", "0.5", "3"])),
        ("d", draw("exponential", &["2", "1", "inf"])),
    ]));
    let selections = ["a", "b", "c", "d"];
    let req = request(&selections, Some(7));
    let wasm = runtime()
        .instantiate(&model.wasm, &model.description)
        .unwrap()
        .simulate(&req)
        .unwrap();
    let native = native(&model).simulate(&req).unwrap();
    // the parameters are constant: every row of both carries the same bits
    assert_eq!(bits(&wasm.values[..5]), bits(&native.values[..5]));
    assert_eq!(bits(&wasm.values[5..]), bits(&native.values[5..]));
}

#[test]
fn the_draws_do_not_depend_on_the_order_of_the_model() {
    let k = ("k", "<cn>3</cn>".to_string());
    let p = ("p", draw("uniform", &["0", "k"]));
    let q = ("q", draw("normal", &["0", "1"]));
    let reference = first_row(&compiled(&sbml(&[k.clone(), p.clone()])), &["p"], Some(7));
    // the initial assignments in another order, and without the optimizer
    let reordered = compiled(&sbml(&[p.clone(), k.clone()]));
    assert_eq!(
        bits(&first_row(&reordered, &["p"], Some(7))),
        bits(&reference)
    );
    let options = CompileOptions {
        optimize: false,
        ..CompileOptions::default()
    };
    let plain = compile(&sbml(&[k.clone(), p.clone()]), &options).unwrap();
    assert_eq!(bits(&first_row(&plain, &["p"], Some(7))), bits(&reference));
    // another draw elsewhere leaves the draw of p as it was
    let more = compiled(&sbml(&[q, k, p]));
    assert_eq!(bits(&first_row(&more, &["p"], Some(7))), bits(&reference));
}

#[test]
fn the_draws_have_their_distribution() {
    // (math, mean, variance) of each distribution
    let phi = |x: f64| (-x * x / 2.0).exp() / (2.0 * std::f64::consts::PI).sqrt();
    let z = 0.682_689_492_137_085_9; // the mass of the standard normal between -1 and 1
    let truncated_variance = 1.0 - 2.0 * phi(1.0) / z;
    let lognormal_variance = (0.25f64.exp() - 1.0) * 0.25f64.exp();
    let cases = [
        ("a", draw("uniform", &["2", "4"]), 3.0, 1.0 / 3.0),
        ("b", draw("normal", &["1", "2"]), 1.0, 4.0),
        (
            "c",
            draw("lognormal", &["0", "0.5"]),
            0.125f64.exp(),
            lognormal_variance,
        ),
        ("d", draw("exponential", &["2"]), 0.5, 0.25),
        (
            "e",
            draw("normal", &["0", "1", "-1", "1"]),
            0.0,
            truncated_variance,
        ),
    ];
    let model = compiled(&sbml(
        &cases
            .iter()
            .map(|(id, math, _, _)| (*id, math.clone()))
            .collect::<Vec<_>>(),
    ));
    let selections: Vec<&str> = cases.iter().map(|(id, ..)| *id).collect();
    let mut instance = native(&model);
    let n = 2000;
    let mut samples = vec![Vec::with_capacity(n); cases.len()];
    for seed in 0..n as u64 {
        let result = instance
            .simulate(&request(&selections, Some(seed)))
            .unwrap();
        for (k, sample) in samples.iter_mut().enumerate() {
            sample.push(result.values[1 + k]);
        }
    }
    for ((id, _, mean, variance), sample) in cases.iter().zip(&samples) {
        let count = n as f64;
        let m = sample.iter().sum::<f64>() / count;
        let v = sample.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (count - 1.0);
        let fourth = sample.iter().map(|x| (x - mean).powi(4)).sum::<f64>() / count;
        let mean_error = (variance / count).sqrt();
        let variance_error = ((fourth - variance * variance) / count).sqrt();
        assert!(
            (m - mean).abs() <= 5.0 * mean_error,
            "{id}: mean {m}, expected {mean} +- {mean_error}"
        );
        assert!(
            (v - variance).abs() <= 5.0 * variance_error,
            "{id}: variance {v}, expected {variance} +- {variance_error}"
        );
    }
}

#[test]
fn the_initial_selections_of_a_model_with_draws_need_a_seed() {
    // the model as loaded has no seed to draw from: refused, not NaN
    let model = uniform_model();
    let loaded = runtime().load(&model.wasm, &model.description).unwrap();
    let message = loaded.initial_selections().unwrap_err().to_string();
    assert!(
        message.contains("p__0") && message.contains("seed"),
        "{message}"
    );
    let message = native(&model).initial_selections().unwrap_err().to_string();
    assert!(
        message.contains("p__0") && message.contains("seed"),
        "{message}"
    );
}

#[test]
fn a_stepper_draws_as_a_simulation_of_its_seed() {
    // a stepper is a simulation of its own: its seed is the one of the request it would be,
    // and a host which runs many (the cells of a tissue) gives each one its own
    let model = uniform_model();
    let loaded = std::sync::Arc::new(runtime().load(&model.wasm, &model.description).unwrap());
    let p = model
        .description
        .parameters
        .iter()
        .position(|e| e.id == "p")
        .unwrap();
    let simulated = first_row(&model, &["p"], Some(7))[0];
    let seven = loaded.stepper(Default::default(), &[], Some(7)).unwrap();
    assert_eq!(seven.parameters()[p].to_bits(), simulated.to_bits());
    let again = loaded.stepper(Default::default(), &[], Some(7)).unwrap();
    assert_eq!(again.parameters()[p].to_bits(), simulated.to_bits());
    let eight = loaded.stepper(Default::default(), &[], Some(8)).unwrap();
    assert_ne!(eight.parameters()[p], simulated);
    // a copy keeps the draws of its stepper
    assert_eq!(
        seven.copy().unwrap().parameters()[p].to_bits(),
        simulated.to_bits()
    );
    let Err(error) = loaded.stepper(Default::default(), &[], None) else {
        panic!("a stepper without a seed is refused");
    };
    let message = error.to_string();
    assert!(
        message.contains("p__0") && message.contains("seed"),
        "{message}"
    );
}

#[test]
fn a_draw_is_no_sensitivity_parameter() {
    let model = uniform_model();
    for id in ["distrib__u__p__0", "distrib__x__p__0"] {
        let mut req = request(&["x"], Some(7));
        req.sensitivities = vec![id.to_string()];
        let error = native(&model).simulate(&req).unwrap_err();
        let message = error.to_string();
        assert!(matches!(error, EngineError::Request(_)), "{error:?}");
        assert!(
            message.contains(id) && message.contains("draw"),
            "{message}"
        );
    }
}

#[test]
fn a_draw_in_a_branch_not_taken_is_no_refusal() {
    // `piecewise(exponential(r), r > 0, 0)` at `r = 0`: the draw has no mass, but the branch
    // which reads it is not taken, so the initialization goes on with `p = 0`
    let guarded = format!(
        "<piecewise><piece>{}<apply><gt/><ci>r</ci><cn>0</cn></apply></piece><otherwise><cn>0</cn></otherwise></piecewise>",
        draw("exponential", &["r"])
    );
    let model = compiled(&sbml(&[("r", "<cn>0</cn>".to_string()), ("p", guarded)]));
    let result = native(&model).simulate(&request(&["p"], Some(7))).unwrap();
    assert_eq!(result.values[0], 0.0);
}
