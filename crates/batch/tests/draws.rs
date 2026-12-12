//! The draws of distrib in a prepared batch: point `i` simulates with the child seed `i` of the
//! seed of the template request, point 0 with the seed itself.

use std::sync::{Arc, OnceLock};

use sbmlsim_abi::draws::child_seed;
use sbmlsim_abi::{
    IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest, SimulationResult, Tolerance,
};
use sbmlsim_batch::Workers;
use sbmlsim_compiler::{CompileOptions, compile};
use sbmlsim_host::{LoadedModel, Runtime};

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::embedded().unwrap())
}

/// `p = uniform(2, 4)` of distrib and a plain parameter `k` of the decay `x' = -k x`.
fn model() -> Arc<LoadedModel> {
    let math = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;
    let sbml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">
<listOfParameters><parameter id="p" value="0" constant="true"/><parameter id="k" value="1" constant="true"/><parameter id="x" value="1" constant="false"/></listOfParameters>
<listOfInitialAssignments><initialAssignment symbol="p"><math {math}><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/distrib/uniform">uniform</csymbol><cn>2</cn><cn>4</cn></apply></math></initialAssignment></listOfInitialAssignments>
<listOfRules><rateRule variable="x"><math {math}><apply><times/><apply><minus/><ci>k</ci></apply><ci>x</ci></apply></math></rateRule></listOfRules>
</model></sbml>"#
    );
    let compiled = compile(&sbml, &CompileOptions::default()).unwrap();
    Arc::new(
        runtime()
            .load(&compiled.wasm, &compiled.description)
            .unwrap(),
    )
}

fn request(seed: Option<u64>, k: Option<f64>) -> SimulationRequest {
    SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 1.0,
        output: Output::Uniform { steps: 1 },
        preinit: k.map(|k| ("k".to_string(), k)).into_iter().collect(),
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: vec!["p".to_string(), "x".to_string()],
        settings: IntegratorSettings {
            relative_tolerance: 1e-8,
            absolute_tolerance: Tolerance::Scalar(1e-10),
            ..IntegratorSettings::default()
        },
        seed,
    }
}

fn bits(table: &SimulationResult) -> Vec<u64> {
    table.values.iter().map(|x| x.to_bits()).collect()
}

/// The value of `p` of a table.
fn p(table: &SimulationResult) -> f64 {
    let at = table.columns.iter().position(|c| c == "p").unwrap();
    table.values[at]
}

const SEED: u64 = 7;

#[test]
fn every_point_of_a_prepared_batch_draws_its_own() {
    let model = model();
    let prepared = model
        .prepare(&request(Some(SEED), None), &["k".to_string()])
        .unwrap();
    let workers = Workers::new(model.clone(), 2).unwrap();
    let points: Vec<Vec<f64>> = (0..6).map(|i| vec![0.5 + f64::from(i)]).collect();
    let first = workers.simulate_prepared(&prepared, &points);
    let draws: Vec<f64> = first
        .iter()
        .map(|table| p(table.as_ref().unwrap()))
        .collect();
    assert!(draws.iter().all(|p| (2.0..4.0).contains(p)), "{draws:?}");
    for (i, p) in draws.iter().enumerate() {
        assert!(draws[..i].iter().all(|other| other != p), "{draws:?}");
    }
    // the same batch again draws the same, and point i is a simulation of the child seed i
    let again = workers.simulate_prepared(&prepared, &points);
    let mut instance = model.instantiate_native().unwrap();
    for (i, (a, b)) in first.iter().zip(&again).enumerate() {
        let (a, b) = (a.as_ref().unwrap(), b.as_ref().unwrap());
        assert_eq!(bits(a), bits(b), "point {i}");
        let seed = child_seed(SEED, i as u64);
        let plain = instance
            .simulate(&request(Some(seed), Some(points[i][0])))
            .unwrap();
        assert_eq!(bits(a), bits(&plain), "point {i}");
    }
    // point 0 is a simulation of the seed itself
    let plain = instance
        .simulate(&request(Some(SEED), Some(points[0][0])))
        .unwrap();
    assert_eq!(bits(first[0].as_ref().unwrap()), bits(&plain));
}

#[test]
fn a_prepared_batch_without_a_seed_is_refused_for_draws() {
    let model = model();
    let error = model
        .prepare(&request(None, None), &["k".to_string()])
        .unwrap_err();
    assert!(error.to_string().contains("seed"), "{error}");
}
