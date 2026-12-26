//! The stochastic simulation of Gillespie: the distribution of its results, its events, the
//! reverse firing of a negative net rate, the same bits in the native engine and in
//! `engine.wasm`, and the models and requests it refuses.

use std::sync::OnceLock;

use sbmlsim_abi::{
    EngineError, IntegratorSettings, Method, NegativePropensity, Output, SIMULATION_CONTRACT,
    SimulationRequest, SimulationResult,
};
use sbmlsim_compiler::{CompileOptions, CompiledModel, compile};
use sbmlsim_host::{ModuleCache, NativeBackend, NativeInstance, NativeRuntime, Runtime};

const MATH: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::embedded().unwrap())
}

fn compiled(sbml: &str) -> CompiledModel {
    compile(sbml, &CompileOptions::default()).unwrap()
}

fn native(model: &CompiledModel) -> NativeInstance {
    runtime()
        .instantiate_native(&model.wasm, &model.description)
        .unwrap()
}

/// A model of the species `X` (an amount, `x0` particles) with the parameters `k1` and `k2`,
/// the reactions `reactions` and the other elements `extra` of the model.
fn sbml(x0: f64, reactions: &str, extra: &str) -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">
<listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
<listOfSpecies><species id="X" compartment="c" initialAmount="{x0}" hasOnlySubstanceUnits="true" boundaryCondition="false" constant="false"/></listOfSpecies>
<listOfParameters><parameter id="k1" value="10" constant="true"/><parameter id="k2" value="0.1" constant="true"/></listOfParameters>
{extra}
<listOfReactions>{reactions}</listOfReactions>
</model></sbml>"#
    )
}

/// The time of the model in MathML.
const TIME: &str =
    r#"<csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol>"#;

/// The list of one event with the trigger `trigger` (its MathML), the attributes and the
/// elements `more` (a delay, a priority), and the assignment of `value` to `variable`.
fn event(trigger: &str, more: &str, variable: &str, value: &str) -> String {
    format!(
        "<listOfEvents>{}</listOfEvents>",
        one_event(trigger, more, variable, value)
    )
}

fn one_event(trigger: &str, more: &str, variable: &str, value: &str) -> String {
    let (attributes, elements) = more.split_once('|').unwrap_or(("", more));
    let values = if attributes.contains("useValuesFromTriggerTime") {
        ""
    } else {
        r#" useValuesFromTriggerTime="true""#
    };
    let trigger_attributes = if attributes.contains("persistent") {
        ""
    } else {
        r#" persistent="true""#
    };
    let attributes = attributes.replace(r#"persistent="false""#, "");
    let persistent = if more.contains(r#"persistent="false""#) {
        r#" persistent="false""#
    } else {
        trigger_attributes
    };
    format!(
        r#"<event{values} {attributes}><trigger initialValue="true"{persistent}><math {MATH}>{trigger}</math></trigger>{elements}<listOfEventAssignments><eventAssignment variable="{variable}"><math {MATH}>{value}</math></eventAssignment></listOfEventAssignments></event>"#
    )
}

/// [`sbml`] with the parameter `m` of the value 0, which an event may assign.
fn sbml_with_m(x0: f64, reactions: &str, extra: &str) -> String {
    sbml(x0, reactions, extra).replace(
        "</listOfParameters>",
        r#"<parameter id="m" value="0" constant="false"/></listOfParameters>"#,
    )
}

fn rows(result: &SimulationResult) -> Vec<&[f64]> {
    result.values.chunks(result.columns.len()).collect()
}

const IMMIGRATION: &str = r#"<reaction id="immigration" reversible="false"><listOfProducts><speciesReference species="X" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>k1</ci></math></kineticLaw></reaction>"#;

const DEATH: &str = r#"<reaction id="death" reversible="false"><listOfReactants><speciesReference species="X" stoichiometry="1" constant="true"/></listOfReactants><kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k2</ci><ci>X</ci></apply></math></kineticLaw></reaction>"#;

/// The immigration and death of `X`: from 0 particles its number at the time `t` follows the
/// Poisson distribution of the mean `k1 / k2 * (1 - exp(-k2 t))`.
fn immigration_death() -> CompiledModel {
    compiled(&sbml(0.0, &format!("{IMMIGRATION}{DEATH}"), ""))
}

fn request(output: Output, seed: Option<u64>) -> SimulationRequest {
    SimulationRequest {
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 10.0,
        output,
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: vec!["time".into(), "X".into()],
        settings: IntegratorSettings {
            method: Method::Gillespie,
            ..IntegratorSettings::default()
        },
        seed,
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
    }
}

fn bits(result: &SimulationResult) -> Vec<u64> {
    result.values.iter().map(|x| x.to_bits()).collect()
}

fn unsupported(error: &EngineError, what: &str) {
    assert!(matches!(error, EngineError::Unsupported(_)), "{error:?}");
    assert!(error.to_string().contains(what), "{error}");
}

#[test]
fn the_replicates_follow_the_poisson_distribution() {
    let model = immigration_death();
    let mut instance = native(&model);
    let request = request(Output::Uniform { steps: 2 }, Some(11));
    let prepared = instance.prepare(&request, &[]).unwrap();
    let n = 4000;
    let (mut sum, mut squares) = ([0.0; 2], [0.0; 2]);
    for point in 0..n {
        let result = instance
            .simulate_prepared_at(&prepared, &[], point)
            .unwrap();
        assert_eq!(result.n_rows, 3);
        assert_eq!(result.values[..2], [0.0, 0.0]);
        for (at, row) in [1, 2].into_iter().enumerate() {
            let x = result.values[2 * row + 1];
            assert_eq!(x, x.round());
            sum[at] += x;
            squares[at] += x * x;
        }
    }
    for (at, t) in [5.0f64, 10.0].into_iter().enumerate() {
        let expected = 100.0 * (1.0 - (-0.1 * t).exp());
        let n = n as f64;
        let mean = sum[at] / n;
        let variance = (squares[at] - n * mean * mean) / (n - 1.0);
        // five standard errors of the mean and of the variance of a Poisson distribution
        assert!(
            (mean - expected).abs() < 5.0 * (expected / n).sqrt(),
            "mean {mean} of {expected} at {t}"
        );
        assert!(
            (variance - expected).abs() < 5.0 * expected * (2.0 / n).sqrt(),
            "variance {variance} of {expected} at {t}"
        );
    }
}

#[test]
fn a_seed_gives_the_same_bits_natively_and_in_the_wasm_engine() {
    let model = immigration_death();
    let request = request(Output::IntegratorSteps, Some(3));
    let a = native(&model).simulate(&request).unwrap();
    let b = native(&model).simulate(&request).unwrap();
    assert_eq!(bits(&a), bits(&b));
    let loaded = runtime().load(&model.wasm, &model.description).unwrap();
    let wasm = loaded.instantiate().unwrap().simulate(&request).unwrap();
    assert_eq!(bits(&a), bits(&wasm));
    // one row per firing between the rows of the start and the end, each a step of one particle
    assert!(a.n_rows > 100, "{}", a.n_rows);
    let rows: Vec<&[f64]> = a.values.chunks(2).collect();
    assert_eq!(rows[0], [0.0, 0.0]);
    assert_eq!(rows[rows.len() - 1][0], 10.0);
    for pair in rows[..rows.len() - 1].windows(2) {
        assert!(pair[1][0] > pair[0][0]);
        assert_eq!((pair[1][1] - pair[0][1]).abs(), 1.0);
    }
    let other = SimulationRequest {
        seed: Some(4),
        ..request
    };
    assert_ne!(bits(&a), bits(&native(&model).simulate(&other).unwrap()));
}

#[test]
fn the_points_of_a_prepared_request_are_the_replicates_of_both_engines() {
    let model = immigration_death();
    let request = request(Output::Uniform { steps: 4 }, Some(5));
    let mut native = native(&model);
    let prepared = native.prepare(&request, &[]).unwrap();
    let loaded = runtime().load(&model.wasm, &model.description).unwrap();
    let mut wasm = loaded.instantiate().unwrap();
    let wasm_prepared = wasm.prepare(&request, &[]).unwrap();
    let mut seen = Vec::new();
    for point in [0, 1, 2, 1000] {
        let a = native.simulate_prepared_at(&prepared, &[], point).unwrap();
        let b = wasm
            .simulate_prepared_at(&wasm_prepared, &[], point)
            .unwrap();
        assert_eq!(bits(&a), bits(&b), "point {point}");
        assert!(!seen.contains(&bits(&a)), "point {point}");
        seen.push(bits(&a));
    }
    // the point 0 is the request itself
    assert_eq!(seen[0], bits(&native.simulate(&request).unwrap()));
}

#[test]
fn a_change_of_the_request_ends_a_segment() {
    let model = immigration_death();
    let mut request = request(Output::Uniform { steps: 10 }, Some(1));
    request.changes = vec![sbmlsim_abi::Change {
        time: 5.0,
        values: vec![("k1".into(), 0.0), ("X".into(), 3.0)],
        increments: vec![],
        forms: vec![],
    }];
    let result = native(&model).simulate(&request).unwrap();
    // the time 5 has the row before the change and the one after it
    assert_eq!(result.n_rows, 12);
    let rows: Vec<&[f64]> = result.values.chunks(2).collect();
    assert_eq!(rows[5][0], 5.0);
    assert_eq!(rows[6], [5.0, 3.0]);
    // without immigration the particles only die
    for pair in rows[6..].windows(2) {
        assert!(pair[1][1] <= pair[0][1]);
    }
}

#[test]
fn a_kinetic_law_which_does_not_vanish_fails() {
    // a death of a constant rate takes the amount below zero
    let death = DEATH.replace(
        "<apply><times/><ci>k2</ci><ci>X</ci></apply>",
        "<ci>k1</ci>",
    );
    let model = compiled(&sbml(2.0, &death, ""));
    let error = native(&model)
        .simulate(&request(Output::Uniform { steps: 1 }, Some(1)))
        .unwrap_err();
    assert!(
        matches!(error, EngineError::Integration { flag, .. } if flag == sbmlsim_engine::STOCHASTIC_FLAG),
        "{error:?}"
    );
    assert!(error.to_string().contains("death"), "{error}");
    // a negative propensity
    let negative = DEATH.replace("<ci>k2</ci>", "<cn>-1</cn>");
    let model = compiled(&sbml(2.0, &negative, ""));
    let error = native(&model)
        .simulate(&request(Output::Uniform { steps: 1 }, Some(1)))
        .unwrap_err();
    assert!(error.to_string().contains("propensity"), "{error}");
}

#[test]
fn the_limit_of_the_firings_fails_the_simulation() {
    let model = immigration_death();
    let mut request = request(Output::Uniform { steps: 1 }, Some(1));
    request.settings.maximum_num_firings = Some(10);
    let error = native(&model).simulate(&request).unwrap_err();
    assert!(error.to_string().contains("maximum_num_firings"), "{error}");
}

#[test]
fn models_and_requests_the_method_does_not_simulate_are_refused() {
    let request = request(Output::Uniform { steps: 1 }, Some(1));
    let reactions = format!("{IMMIGRATION}{DEATH}");
    let rate_rule = format!(
        r#"<listOfRules><rateRule variable="k2"><math {MATH}><cn>1</cn></math></rateRule></listOfRules>"#
    );
    let parameters = r#"<parameter id="k2" value="0.1" constant="true"/>"#;
    let with_rule = sbml(0.0, &reactions, &rate_rule).replace(
        parameters,
        r#"<parameter id="k2" value="0.1" constant="false"/>"#,
    );
    let error = native(&compiled(&with_rule))
        .simulate(&request)
        .unwrap_err();
    unsupported(&error, "rate rule of k2");
    // a trigger which reads the time other than by comparing it with a value
    for (trigger, refused) in [
        (
            format!("<apply><gt/><apply><times/>{TIME}<cn>2</cn></apply><cn>3</cn></apply>"),
            true,
        ),
        (
            format!("<apply><gt/><apply><sin/>{TIME}</apply><cn>0.5</cn></apply>"),
            true,
        ),
        (format!("<apply><gt/>{TIME}{TIME}</apply>"), true),
        (
            format!(
                "<apply><and/><apply><geq/>{TIME}<cn>3</cn></apply><apply><lt/><ci>X</ci><cn>5</cn></apply></apply>"
            ),
            false,
        ),
    ] {
        let model = compiled(&sbml(
            0.0,
            &reactions,
            &event(&trigger, "", "X", "<cn>0</cn>"),
        ));
        let outcome = native(&model).simulate(&request);
        if refused {
            unsupported(&outcome.unwrap_err(), "the trigger of the event");
        } else {
            outcome.unwrap();
        }
    }
    let timed = DEATH.replace(
        "<ci>k2</ci>",
        r#"<csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol>"#,
    );
    let error = native(&compiled(&sbml(0.0, &timed, "")))
        .simulate(&request)
        .unwrap_err();
    unsupported(&error, "depends on the time");
    let model = immigration_death();
    let sensitivities = SimulationRequest {
        sensitivities: vec!["k1".into()],
        ..request.clone()
    };
    let error = native(&model).simulate(&sensitivities).unwrap_err();
    unsupported(&error, "sensitivities");
    // a model without reactions
    let error = native(&compiled(&sbml(0.0, "", "")))
        .simulate(&request)
        .unwrap_err();
    unsupported(&error, "reactions");
}

#[test]
fn the_description_holds_what_a_firing_changes() {
    let model = immigration_death();
    let stochastic = model.description.stochastic.clone().unwrap();
    assert!(stochastic.refused.is_empty());
    let changes: Vec<(&str, &str, f64)> = stochastic
        .reactions
        .iter()
        .flat_map(|r| {
            r.changes
                .iter()
                .map(|c| (r.id.as_str(), c.state.as_str(), c.terms[0].factor))
        })
        .collect();
    assert_eq!(changes, [("immigration", "X", 1.0), ("death", "X", -1.0)]);
}

#[test]
fn a_trigger_of_the_time_executes_at_its_time() {
    let reactions = format!("{IMMIGRATION}{DEATH}");
    for (relation, strict) in [("geq", false), ("gt", true)] {
        let trigger = format!("<apply><{relation}/>{TIME}<cn>5</cn></apply>");
        let model = compiled(&sbml(
            0.0,
            &reactions,
            &event(&trigger, "", "X", "<cn>1000</cn>"),
        ));
        assert_eq!(
            model.description.stochastic.as_ref().unwrap().timed_events,
            [0]
        );
        // the rows of the firings: the simulation stops at 5 to the bit, with the state
        // before the event and the one after it
        let steps = native(&model)
            .simulate(&request(Output::IntegratorSteps, Some(2)))
            .unwrap();
        let rows_of = rows(&steps);
        let at: Vec<&&[f64]> = rows_of.iter().filter(|row| row[0] == 5.0).collect();
        assert_eq!(at.len(), 2, "{relation}");
        assert!(at[0][1] < 200.0, "{relation}");
        assert_eq!(at[1][1], 1000.0, "{relation}");
        // nothing of the event is seen before 5, and no row lies within the window of a probe
        assert!(
            rows_of
                .iter()
                .all(|row| row[0] > 5.0 || row[1] < 200.0 || **row == **at[1])
        );
        assert!(rows_of.iter().all(|row| row[0] <= 5.0 || row[1] > 500.0));
        // the rows of the output times: the row at 5 holds the state after an event at 5 and
        // the one before an event right after 5, as in a deterministic simulation
        let times = native(&model)
            .simulate(&request(Output::Uniform { steps: 10 }, Some(2)))
            .unwrap();
        let rows_of = rows(&times);
        assert_eq!(rows_of.len(), 11);
        assert_eq!(rows_of[5][0], 5.0);
        assert_eq!(rows_of[5][1] == 1000.0, !strict, "{relation}");
        assert!(rows_of[4][1] < 200.0 && rows_of[6][1] > 500.0, "{relation}");
    }
}

#[test]
fn a_threshold_which_follows_the_state_moves_with_the_firings() {
    // the event executes when the time reaches the number of particles, which the firings
    // move: `time >= X` with X decaying from 8 is true between 2 and 6
    let trigger = format!("<apply><geq/>{TIME}<ci>X</ci></apply>");
    let model = compiled(&sbml_with_m(8.0, DEATH, &event(&trigger, "", "m", TIME)));
    let stochastic = model.description.stochastic.clone().unwrap();
    assert_eq!(stochastic.time_roots.len(), 1);
    assert!(stochastic.time_roots[0].state);
    let mut request = request(Output::IntegratorSteps, Some(9));
    request.selections.push("m".into());
    let result = native(&model).simulate(&request).unwrap();
    let rows_of = rows(&result);
    let m = rows_of.last().unwrap()[2];
    assert!(m > 0.0);
    // at the time of the event the time is the number of particles to the bit, or a firing
    // took the number below the time
    let before: Vec<&&[f64]> = rows_of.iter().filter(|row| row[0] < m).collect();
    assert!(before.iter().all(|row| row[0] < row[1] && row[2] == 0.0));
    let at = rows_of.iter().find(|row| row[0] == m).unwrap();
    assert!(m >= at[1], "{m} {at:?}");
}

#[test]
fn a_trigger_of_the_state_executes_with_the_firing_which_makes_it_true() {
    let trigger = "<apply><gt/><ci>X</ci><cn>5</cn></apply>";
    let model = compiled(&sbml(
        0.0,
        IMMIGRATION,
        &event(trigger, "", "X", "<cn>0</cn>"),
    ));
    let result = native(&model)
        .simulate(&request(Output::IntegratorSteps, Some(1)))
        .unwrap();
    let rows_of = rows(&result);
    let mut resets = 0;
    for pair in rows_of.windows(2) {
        if pair[0][1] == 6.0 {
            // the row of the firing, then the row of the event at the same time
            assert_eq!((pair[1][0], pair[1][1]), (pair[0][0], 0.0));
            resets += 1;
        }
        assert!(pair[1][1] <= 6.0);
    }
    assert!(resets > 5, "{resets}");
    // an output of times never sees more than 5 particles
    let times = native(&model)
        .simulate(&request(Output::Uniform { steps: 200 }, Some(1)))
        .unwrap();
    assert!(rows(&times).iter().all(|row| row[1] <= 5.0));
}

#[test]
fn a_delay_executes_the_event_later_with_the_values_of_its_trigger_time() {
    let trigger = "<apply><geq/><ci>X</ci><cn>3</cn></apply>";
    let delay = format!("<delay><math {MATH}><cn>2</cn></math></delay>");
    for from_trigger in [true, false] {
        let more = format!(r#"useValuesFromTriggerTime="{from_trigger}"|{delay}"#);
        let model = compiled(&sbml_with_m(
            0.0,
            IMMIGRATION,
            &event(trigger, &more, "m", "<ci>X</ci>"),
        ));
        let mut request = request(Output::IntegratorSteps, Some(4));
        request.selections.push("m".into());
        let result = native(&model).simulate(&request).unwrap();
        let rows_of = rows(&result);
        let triggered = rows_of.iter().find(|row| row[1] == 3.0).unwrap()[0];
        let executed = rows_of.iter().find(|row| row[2] != 0.0).unwrap();
        // two units of time after the firing which made the trigger true, to the bit
        assert_eq!(executed[0], triggered + 2.0);
        if from_trigger {
            assert_eq!(executed[2], 3.0);
        } else {
            assert_eq!(executed[2], executed[1]);
            assert!(executed[2] > 3.0);
        }
    }
    // a trigger which is not persistent cancels its pending execution when it falls
    let more = format!(r#"persistent="false"|{delay}"#);
    let trigger = "<apply><geq/><ci>X</ci><cn>1</cn></apply>";
    let slow = IMMIGRATION.replace("<ci>k1</ci>", "<cn>0.3</cn>");
    let fast = DEATH.replace("<ci>k2</ci>", "<cn>50</cn>");
    let model = compiled(&sbml_with_m(
        0.0,
        &format!("{slow}{fast}"),
        &event(trigger, &more, "m", "<cn>1</cn>"),
    ));
    let mut request = request(Output::Uniform { steps: 1 }, Some(4));
    request.selections.push("m".into());
    let result = native(&model).simulate(&request).unwrap();
    // every particle dies long before the two units of the delay pass
    assert_eq!(rows(&result)[1][2], 0.0);
}

#[test]
fn simultaneous_events_execute_by_priority_and_in_the_random_order_of_the_seed() {
    let trigger = format!("<apply><geq/>{TIME}<cn>1</cn></apply>");
    let priority =
        |value: f64| format!("<priority><math {MATH}><cn>{value}</cn></math></priority>");
    let two = |first: &str, second: &str| {
        format!(
            "<listOfEvents>{}{}</listOfEvents>",
            one_event(&trigger, first, "m", "<cn>1</cn>"),
            one_event(&trigger, second, "m", "<cn>2</cn>")
        )
    };
    let run = |model: &CompiledModel, seed: u64, method: Method| {
        let mut request = request(Output::Uniform { steps: 1 }, Some(seed));
        request.selections = vec!["time".into(), "m".into()];
        request.settings.method = method;
        let result = native(model).simulate(&request).unwrap();
        rows(&result)[1][1]
    };
    // the event of the lower priority executes last
    let model = compiled(&sbml_with_m(
        0.0,
        IMMIGRATION,
        &two(&priority(1.0), &priority(2.0)),
    ));
    assert!((0..8).all(|seed| run(&model, seed, Method::Gillespie) == 1.0));
    let model = compiled(&sbml_with_m(
        0.0,
        IMMIGRATION,
        &two(&priority(2.0), &priority(1.0)),
    ));
    assert!((0..8).all(|seed| run(&model, seed, Method::Gillespie) == 2.0));
    // a tie is drawn from the seed, as the deterministic simulation of the seed draws it
    let model = compiled(&sbml_with_m(0.0, IMMIGRATION, &two("", "")));
    let last: Vec<f64> = (0..40)
        .map(|seed| run(&model, seed, Method::Gillespie))
        .collect();
    assert!(last.contains(&1.0) && last.contains(&2.0), "{last:?}");
    let deterministic: Vec<f64> = (0..40)
        .map(|seed| run(&model, seed, Method::Deterministic))
        .collect();
    assert_eq!(last, deterministic);
}

#[test]
fn a_model_with_events_gives_the_same_bits_natively_and_in_the_wasm_engine() {
    let reset = one_event(
        "<apply><gt/><ci>X</ci><cn>40</cn></apply>",
        &format!("<delay><math {MATH}><cn>0.25</cn></math></delay>"),
        "X",
        "<cn>5</cn>",
    );
    let dose = one_event(
        &format!("<apply><gt/>{TIME}<cn>2.5</cn></apply>"),
        "",
        "k1",
        "<cn>40</cn>",
    );
    let model = compiled(
        &sbml(
            0.0,
            &format!("{IMMIGRATION}{DEATH}"),
            &format!("<listOfEvents>{reset}{dose}</listOfEvents>"),
        )
        .replace(
            r#"<parameter id="k1" value="10" constant="true"/>"#,
            r#"<parameter id="k1" value="10" constant="false"/>"#,
        ),
    );
    for output in [Output::IntegratorSteps, Output::Uniform { steps: 40 }] {
        let request = request(output, Some(6));
        let a = native(&model).simulate(&request).unwrap();
        let loaded = runtime().load(&model.wasm, &model.description).unwrap();
        let wasm = loaded.instantiate().unwrap().simulate(&request).unwrap();
        assert_eq!(bits(&a), bits(&wasm));
        // the reset executed: a quarter of a unit of time after the 41st particle
        if request.output == Output::IntegratorSteps {
            let rows_of = rows(&a);
            let reset = rows_of
                .windows(2)
                .position(|pair| pair[0][1] > 40.0 && pair[1][1] == 5.0)
                .unwrap();
            let risen = rows_of.iter().find(|row| row[1] == 41.0).unwrap();
            assert_eq!(rows_of[reset + 1][0], risen[0] + 0.25);
        }
    }
}

/// The reversible reaction `X <-> Y` of the net rate `k1 X - k2 Y` with `k1 = 10` and
/// `k2 = 0.1`, from `x0` particles of X and none of Y.
fn reversible(x0: f64, marked: bool) -> CompiledModel {
    let reaction = format!(
        r#"<reaction id="exchange" reversible="{marked}"><listOfReactants><speciesReference species="X" stoichiometry="1" constant="true"/></listOfReactants><listOfProducts><speciesReference species="Y" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math {MATH}><apply><minus/><apply><times/><ci>k2</ci><ci>X</ci></apply><apply><times/><ci>k1</ci><ci>Y</ci></apply></apply></math></kineticLaw></reaction>"#
    );
    compiled(&sbml(x0, &reaction, "").replace(
        "</listOfSpecies>",
        r#"<species id="Y" compartment="c" initialAmount="0" hasOnlySubstanceUnits="true" boundaryCondition="false" constant="false"/></listOfSpecies>"#,
    ))
}

#[test]
fn a_negative_net_rate_fails_unless_the_request_fires_it_in_reverse() {
    // the net rate 0.1 X - 10 Y is negative from the first particle of Y on
    let model = reversible(50.0, true);
    let mut request = request(Output::IntegratorSteps, Some(1));
    request.selections.push("Y".into());
    let error = native(&model).simulate(&request).unwrap_err();
    assert!(
        matches!(error, EngineError::Integration { flag, .. } if flag == sbmlsim_engine::STOCHASTIC_FLAG),
        "{error:?}"
    );
    assert!(error.to_string().contains("negative_propensity"), "{error}");
    request.settings.negative_propensity = NegativePropensity::Reverse;
    let result = native(&model).simulate(&request).unwrap();
    let rows_of = rows(&result);
    assert!(rows_of.len() > 20, "{}", rows_of.len());
    // a firing moves one particle, forward or in reverse, and the particles stay 50
    assert!(rows_of.iter().all(|row| row[1] + row[2] == 50.0));
    assert!(rows_of.iter().all(|row| row[2] == 0.0 || row[2] == 1.0));
    assert!(rows_of.windows(2).any(|pair| pair[1][2] < pair[0][2]));
    // the same bits in the wasm engine
    let loaded = runtime().load(&model.wasm, &model.description).unwrap();
    let wasm = loaded.instantiate().unwrap().simulate(&request).unwrap();
    assert_eq!(bits(&result), bits(&wasm));
    // a reaction which the model does not mark as reversible fires in reverse as well: the
    // mark does not enter the simulation
    let unmarked = native(&reversible(50.0, false)).simulate(&request).unwrap();
    assert_eq!(bits(&result), bits(&unmarked));
    // a firing in reverse which takes an amount below zero fails as a forward one does
    let down = DEATH.replace(
        "<apply><times/><ci>k2</ci><ci>X</ci></apply>",
        "<cn>-1</cn>",
    );
    request.selections.pop();
    let error = native(&compiled(&sbml(
        0.5,
        &down.replace("listOfReactants", "listOfProducts"),
        "",
    )))
    .simulate(&request)
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("in reverse takes the amount of X"),
        "{error}"
    );
}

#[test]
fn the_description_holds_what_a_kinetic_law_reads() {
    // the law of the death reads X through an assignment rule, the immigration no state
    let rule = format!(
        r#"<listOfRules><assignmentRule variable="m"><math {MATH}><apply><times/><cn>2</cn><ci>X</ci></apply></math></assignmentRule></listOfRules>"#
    );
    let death = DEATH.replace("<ci>X</ci>", "<ci>m</ci>");
    let model = compiled(&sbml_with_m(0.0, &format!("{IMMIGRATION}{death}"), &rule));
    let stochastic = model.description.stochastic.clone().unwrap();
    let reads: Vec<(&str, &[String])> = stochastic
        .reactions
        .iter()
        .map(|r| (r.id.as_str(), r.reads.as_slice()))
        .collect();
    assert_eq!(
        reads,
        [("immigration", &[][..]), ("death", &["X".to_string()][..])]
    );
    assert!(stochastic.time_roots.is_empty() && stochastic.timed_events.is_empty());
    // the model has the function of the kinetic law of one reaction
    assert!(stochastic.propensity);
    // the propensity of the death follows the rule: the mean of the Poisson distribution
    let mut instance = native(&model);
    let prepared = instance
        .prepare(&request(Output::Uniform { steps: 1 }, Some(3)), &[])
        .unwrap();
    let n = 2000;
    let sum: f64 = (0..n)
        .map(|point| {
            let result = instance
                .simulate_prepared_at(&prepared, &[], point)
                .unwrap();
            result.values[3]
        })
        .sum();
    let expected = 50.0 * (1.0 - (-2.0f64).exp());
    let mean = sum / n as f64;
    assert!(
        (mean - expected).abs() < 5.0 * (expected / n as f64).sqrt(),
        "mean {mean} of {expected}"
    );
}

/// A network of the species `A`, `B` and `C` with a kinetic law which reads `A` and `B`
/// through an assignment rule, a law of the second order and an event of the state.
fn network() -> String {
    let species = |id: &str, amount: u32| {
        format!(
            r#"<species id="{id}" compartment="c" initialAmount="{amount}" hasOnlySubstanceUnits="true" boundaryCondition="false" constant="false"/>"#
        )
    };
    let reference = |id: &str| {
        format!(r#"<speciesReference species="{id}" stoichiometry="1" constant="true"/>"#)
    };
    let reaction = |id: &str, from: &str, to: &str, law: &str| {
        let list = |tag: &str, species: &str| {
            if species.is_empty() {
                String::new()
            } else {
                format!("<{tag}>{}</{tag}>", reference(species))
            }
        };
        format!(
            r#"<reaction id="{id}" reversible="false">{}{}<kineticLaw><math {MATH}>{law}</math></kineticLaw></reaction>"#,
            list("listOfReactants", from),
            list("listOfProducts", to)
        )
    };
    let times = |a: &str, b: &str| format!("<apply><times/><ci>{a}</ci><ci>{b}</ci></apply>");
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="network">
<listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
<listOfSpecies>{}{}{}</listOfSpecies>
<listOfParameters><parameter id="k1" value="10" constant="true"/><parameter id="k2" value="0.1" constant="true"/><parameter id="k3" value="0.01" constant="true"/><parameter id="m" value="0" constant="false"/></listOfParameters>
<listOfRules><assignmentRule variable="m"><math {MATH}><apply><plus/><ci>A</ci><ci>B</ci></apply></math></assignmentRule></listOfRules>
<listOfReactions>{}{}{}{}{}</listOfReactions>
{}
</model></sbml>"#,
        species("A", 20),
        species("B", 0),
        species("C", 5),
        reaction("in", "", "A", "<ci>k1</ci>"),
        reaction("ab", "A", "B", &times("k2", "A")),
        reaction("bc", "B", "C", &times("k3", "m")).replace(
            &times("k3", "m"),
            &format!("<apply><times/><ci>k3</ci><ci>m</ci><ci>B</ci></apply>")
        ),
        reaction("ca", "C", "A", &times("k2", "C")),
        reaction(
            "out",
            "C",
            "",
            &format!("<apply><times/><ci>k3</ci><ci>C</ci><ci>C</ci></apply>")
        ),
        event(
            "<apply><geq/><ci>C</ci><cn>12</cn></apply>",
            "",
            "C",
            "<apply><minus/><ci>C</ci><cn>6</cn></apply>"
        ),
    )
}

#[test]
fn the_kinetic_laws_of_a_firing_are_the_ones_of_a_full_evaluation() {
    let model = compiled(&network());
    let stochastic = model.description.stochastic.clone().unwrap();
    assert!(stochastic.propensity);
    let reads: Vec<(&str, Vec<&str>)> = stochastic
        .reactions
        .iter()
        .map(|r| (r.id.as_str(), r.reads.iter().map(String::as_str).collect()))
        .collect();
    assert_eq!(
        reads,
        [
            ("in", vec![]),
            ("ab", vec!["A"]),
            ("bc", vec!["A", "B"]),
            ("ca", vec!["C"]),
            ("out", vec!["C"]),
        ]
    );
    let mut request = request(Output::IntegratorSteps, Some(11));
    request.selections = ["time", "A", "B", "C"].map(String::from).to_vec();
    request.end = 20.0;
    let result = native(&model).simulate(&request).unwrap();
    assert!(result.values.len() / 4 > 500, "{}", result.values.len() / 4);
    // the event executed
    assert!(
        rows(&result)
            .windows(2)
            .any(|pair| pair[1][3] == pair[0][3] - 6.0)
    );
    // the same bits in the wasm engine
    let loaded = runtime().load(&model.wasm, &model.description).unwrap();
    let wasm = loaded.instantiate().unwrap().simulate(&request).unwrap();
    assert_eq!(bits(&result), bits(&wasm));
    // and without the function of one kinetic law, when every law is evaluated after every
    // firing as a selection: a description which does not name the function
    let mut plain = model.description.clone();
    plain.stochastic.as_mut().unwrap().propensity = false;
    let full = runtime()
        .instantiate_native(&model.wasm, &plain)
        .unwrap()
        .simulate(&request)
        .unwrap();
    assert_eq!(bits(&result), bits(&full));
    let loaded = runtime().load(&model.wasm, &plain).unwrap();
    let wasm = loaded.instantiate().unwrap().simulate(&request).unwrap();
    assert_eq!(bits(&result), bits(&wasm));
    // and with the model code of the JIT and of the C target
    for backend in [NativeBackend::Jit, NativeBackend::C] {
        let model = NativeRuntime::new(None, ModuleCache::Disabled)
            .unwrap()
            .with_backend(backend)
            .load_sbml(&network(), &[])
            .unwrap();
        let native = model
            .instantiate_native()
            .unwrap()
            .simulate(&request)
            .unwrap();
        assert_eq!(bits(&result), bits(&native), "{backend:?}");
    }
    // the replicates of an output of times as well
    request.output = Output::Uniform { steps: 4 };
    let mut compiled_instance = native(&model);
    let mut full_instance = runtime().instantiate_native(&model.wasm, &plain).unwrap();
    let prepared = compiled_instance.prepare(&request, &[]).unwrap();
    let prepared_full = full_instance.prepare(&request, &[]).unwrap();
    for point in 0..50 {
        let one = compiled_instance
            .simulate_prepared_at(&prepared, &[], point)
            .unwrap();
        let other = full_instance
            .simulate_prepared_at(&prepared_full, &[], point)
            .unwrap();
        assert_eq!(bits(&one), bits(&other), "the point {point}");
    }
}
