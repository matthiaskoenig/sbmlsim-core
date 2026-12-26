//! The stochastic simulation of Gillespie: the distribution of its results, the same bits in
//! the native engine and in `engine.wasm`, and the models and requests it refuses.

use std::sync::OnceLock;

use sbmlsim_abi::{
    EngineError, IntegratorSettings, Method, Output, SIMULATION_CONTRACT, SimulationRequest,
    SimulationResult,
};
use sbmlsim_compiler::{CompileOptions, CompiledModel, compile};
use sbmlsim_host::{NativeInstance, Runtime};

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
    let event = format!(
        r#"<listOfEvents><event useValuesFromTriggerTime="true"><trigger initialValue="true" persistent="true"><math {MATH}><apply><gt/><ci>X</ci><cn>5</cn></apply></math></trigger><listOfEventAssignments><eventAssignment variable="X"><math {MATH}><cn>0</cn></math></eventAssignment></listOfEventAssignments></event></listOfEvents>"#
    );
    let error = native(&compiled(&sbml(0.0, &reactions, &event)))
        .simulate(&request)
        .unwrap_err();
    unsupported(&error, "events");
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
