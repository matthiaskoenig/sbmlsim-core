//! The selection of a model of a PEtab problem through the interface of a page, its
//! simulations run by a host which knows the solution of the model.
#![cfg(feature = "fit")]
// the tests compare with tolerances, which the functions of the standard library meet
#![allow(clippy::disallowed_methods)]

use sbmlsim_abi::{Output, SimulationRequest};
use serde_json::{Value, json};

const MODEL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="conversion">
    <listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
    <listOfSpecies>
      <species id="A" compartment="c" initialConcentration="1" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
      <species id="B" compartment="c" initialConcentration="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
    </listOfSpecies>
    <listOfParameters>
      <parameter id="k1" value="0.8" constant="true"/>
      <parameter id="k2" value="0.6" constant="true"/>
    </listOfParameters>
    <listOfReactions>
      <reaction id="forward" reversible="false">
        <listOfReactants><speciesReference species="A" stoichiometry="1" constant="true"/></listOfReactants>
        <listOfProducts><speciesReference species="B" stoichiometry="1" constant="true"/></listOfProducts>
        <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k1</ci><ci>A</ci></apply></math></kineticLaw>
      </reaction>
      <reaction id="backward" reversible="false">
        <listOfReactants><speciesReference species="B" stoichiometry="1" constant="true"/></listOfReactants>
        <listOfProducts><speciesReference species="A" stoichiometry="1" constant="true"/></listOfProducts>
        <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k2</ci><ci>B</ci></apply></math></kineticLaw>
      </reaction>
    </listOfReactions>
  </model>
</sbml>"#;

const TIMES: [f64; 6] = [0.5, 1.0, 2.0, 3.0, 5.0, 8.0];

/// `A(t)` of the conversion from `A(0) = 1`.
fn a_of(k1: f64, k2: f64, t: f64) -> f64 {
    if k1 + k2 == 0.0 {
        return 1.0;
    }
    k2 / (k1 + k2) + k1 / (k1 + k2) * (-(k1 + k2) * t).exp()
}

/// The problem of the data of `k1 = 0.5` without the backward reaction (`k2 = 0`) and a noise
/// of a small sine, opened; `k2` is a parameter of the space.
fn open() -> usize {
    open_with(
        "observableId\tobservableFormula\tnoiseFormula\nobs_a\tA\t0.02\nobs_b\tB\t0.02\n",
        "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\nk1\t0.01\t10\t0.8\ttrue\nk2\t0\t10\t0.6\ttrue\n",
    )
}

/// The problem of [`open`] of other observables and parameters, opened.
fn open_with(observables: &str, parameters: &str) -> usize {
    let mut measurements = String::from("observableId\ttime\tmeasurement\n");
    for (k, t) in TIMES.into_iter().enumerate() {
        let a = a_of(0.5, 0.0, t);
        let noise = 0.01 * (k as f64 * 1.7).sin();
        measurements.push_str(&format!(
            "obs_a\t{t}\t{:?}\nobs_b\t{t}\t{:?}\n",
            a + noise,
            1.0 - a - noise
        ));
    }
    let files = json!({
        "problem.yaml": "format_version: 2.0.0\nparameter_files: [parameters.tsv]\nmodel_files:\n  m: {location: model.xml, language: sbml}\nobservable_files: [observables.tsv]\nmeasurement_files: [measurements.tsv]\n",
        "model.xml": MODEL,
        "observables.tsv": observables,
        "measurements.tsv": measurements,
        "parameters.tsv": parameters,
    });
    let request = json!({ "yaml": "problem.yaml", "files": files });
    let summary: Value =
        serde_json::from_str(&sbmlsim_wasm::petab::open(request.to_string().as_bytes()).unwrap())
            .unwrap();
    summary["handle"].as_u64().unwrap() as usize
}

/// The value of a preinit of a request.
fn preinit(request: &SimulationRequest, id: &str) -> f64 {
    request
        .preinit
        .iter()
        .find(|(name, _)| name == id)
        .map(|(_, value)| *value)
        .unwrap_or_else(|| panic!("no preinit {id}"))
}

/// The host: the result of every request from the solution of the model, as a page gives
/// results, `{"results": [...]}` and the bytes of their values.
fn simulate(requests: &[Value]) -> (Value, Vec<u8>) {
    let mut shapes = Vec::new();
    let mut values = Vec::new();
    for planned in requests {
        let request: SimulationRequest =
            serde_json::from_value(planned["request"].clone()).unwrap();
        let (k1, k2) = (preinit(&request, "k1"), preinit(&request, "k2"));
        let Output::Times(times) = &request.output else {
            panic!("the output is the times")
        };
        // the columns of the observables in their order, of A and of B
        let observables: Vec<&String> = request
            .selections
            .iter()
            .filter(|column| column.starts_with("__petab_observable_"))
            .collect();
        for &t in times {
            let a = a_of(k1, k2, t);
            for column in &request.selections {
                let observable = observables.iter().position(|known| *known == column);
                values.push(match (observable, column.as_str()) {
                    (_, "time") => t,
                    (Some(0), _) | (_, "A" | "[A]") => a,
                    (Some(1), _) | (_, "B" | "[B]") => 1.0 - a,
                    // the noise of an estimated sigma
                    (_, noise) if noise.starts_with("__petab_noise_") => request
                        .preinit
                        .iter()
                        .find(|(name, _)| name == "sigma")
                        .map_or(0.02, |(_, value)| *value),
                    (_, other) => panic!("no column {other} of {:?}", request.selections),
                });
            }
        }
        shapes.push(json!({ "columns": request.selections, "n_rows": times.len() }));
    }
    let bytes = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    (json!({ "results": shapes }), bytes)
}

/// Runs a selection to its answer; the progress of every ask.
fn run(handle: usize, request: &Value) -> (Value, Vec<Value>) {
    run_with(handle, request, &json!([])).0
}

/// [`run`] of a selection of other problems; the problems of the simulations of every ask.
fn run_with(handle: usize, request: &Value, problems: &Value) -> ((Value, Vec<Value>), Vec<u64>) {
    let input = json!({ "request": request, "problems": problems });
    let opened: Value = serde_json::from_str(
        &sbmlsim_wasm::petab_select::select_open(handle, input.to_string().as_bytes()).unwrap(),
    )
    .unwrap();
    let id = opened["select"].as_u64().unwrap() as usize;
    let mut progress = Vec::new();
    let mut problems = Vec::new();
    for _ in 0..100_000 {
        let ask: Value =
            serde_json::from_str(&sbmlsim_wasm::petab_select::select_ask(id).unwrap()).unwrap();
        if let Some(done) = ask.get("done") {
            sbmlsim_wasm::petab_select::select_close(id);
            assert!(sbmlsim_wasm::petab_select::select_ask(id).is_err());
            assert_eq!(done["fit"], opened["fit"]);
            return ((done.clone(), progress), problems);
        }
        progress.push(ask["progress"].clone());
        problems.extend(
            ask["simulate"]
                .as_array()
                .unwrap()
                .iter()
                .map(|simulation| simulation["problem"].as_u64().unwrap()),
        );
        let (results, bytes) = simulate(ask["simulate"].as_array().unwrap());
        sbmlsim_wasm::petab_select::select_tell(id, results.to_string().as_bytes(), &bytes)
            .unwrap();
    }
    panic!("the selection does not end")
}

#[test]
fn a_page_selects_the_model_without_the_reaction_the_data_lack() {
    let handle = open();
    let request = json!({
        "contract": "select/1",
        "space": "model_subspace_id\tk1\tk2\nM\testimate\t0;estimate\n",
        "method": "backward",
        "criterion": "BIC",
        "fit": { "starts": 3, "seed": 2 },
    });
    let (done, progress) = run(handle, &request);
    assert_eq!(done["contract"], "select/1");
    assert_eq!(done["method"], "backward");
    assert_eq!(done["criterion"], "BIC");
    assert_eq!(done["selected"], "M-00");
    assert_eq!(done["stop"], "no_candidates");
    let candidates = done["candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0]["id"], "M-01");
    assert_eq!(candidates[0]["estimated"], json!(["k1", "k2"]));
    assert_eq!(candidates[1]["estimated"], json!(["k1"]));
    assert_eq!(
        candidates[1]["parameters"],
        json!({"k1": "estimate", "k2": 0.0})
    );
    assert_eq!(candidates[1]["runs"].as_array().unwrap().len(), 3);
    let k1 = candidates[1]["x"][0].as_f64().unwrap();
    assert!((k1 - 0.5).abs() < 0.01, "{k1}");
    assert_eq!(done["ranking"][0]["id"], "M-00");
    assert_eq!(done["steps"].as_array().unwrap().len(), 2);
    assert_eq!(done["fit"]["starts"], 3);
    // the first ask of every step names it
    assert_eq!(progress[0]["step"], 1);
    assert_eq!(progress[0]["candidates"], json!(["M-01"]));
    assert_eq!(progress.last().unwrap()["step"], 2);
    assert_eq!(progress.last().unwrap()["fitted"], 1);
    sbmlsim_wasm::petab::close(handle);
}

#[test]
fn a_page_refuses_a_request_of_another_contract_and_unknown_settings() {
    let handle = open();
    let open = |input: Value| {
        sbmlsim_wasm::petab_select::select_open(handle, input.to_string().as_bytes()).unwrap_err()
    };
    let space = "model_subspace_id\tk2\nM\t0;estimate\n";
    let refused = open(json!({ "request": { "contract": "select/2", "space": space } }));
    assert!(refused.contains("select/1"), "{refused}");
    let refused = open(json!({ "request": { "space": space, "walkers": 4 } }));
    assert!(refused.contains("unknown field"), "{refused}");
    let refused = open(json!({ "request": { "space": "model_subspace_id\tk7\nM\t0\n" } }));
    assert!(refused.contains("k7"), "{refused}");
    assert!(sbmlsim_wasm::petab_select::select_tell(99, b"{\"results\": []}", &[]).is_err());
    sbmlsim_wasm::petab::close(handle);
}

/// FAMoS from a start model of petab-select, over two problems of the same data: the noise
/// 0.02 and the noise 0.2 of a subspace of the other problem, whose fits explain the data
/// worse.
#[test]
fn a_page_runs_famos_over_two_problems() {
    let handle = open();
    let other = open_with(
        "observableId\tobservableFormula\tnoiseFormula\nobs_a\tA\t0.2\nobs_b\tB\t0.2\n",
        "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\nk1\t0.01\t10\t0.8\ttrue\nk2\t0\t10\t0.6\ttrue\n",
    );
    let request = json!({
        "space": "model_subspace_id\tmodel_subspace_petab_yaml\tk1\tk2\nM\tproblem.yaml\testimate\t0;estimate\nN\tother.yaml\t0.5;estimate\t0;estimate\n",
        "method": "famos",
        "start": {"model_id": "M-01", "model_subspace_id": "M", "parameters": {"k1": "estimate", "k2": "estimate"}},
        "famos": {"swap_parameter_sets": [["k1", "k2"]], "consecutive_laterals": true},
        "fit": { "starts": 2, "seed": 1 },
    });
    let problems = json!([{ "name": "other.yaml", "handle": other }]);
    let ((done, progress), asked) = run_with(handle, &request, &problems);
    assert_eq!(done["method"], "famos");
    assert_eq!(done["selected"], "M-00");
    let candidates = done["candidates"].as_array().unwrap();
    assert_eq!(candidates[0]["id"], "M-01");
    assert!(candidates[0]["problem"].is_null());
    // the step from the start backward fits the models of one parameter less of both problems
    assert_eq!(done["steps"][1]["method"], "backward");
    let of_other: Vec<&Value> = candidates
        .iter()
        .filter(|candidate| candidate["problem"] == "other.yaml")
        .collect();
    assert!(!of_other.is_empty());
    assert!(asked.contains(&0) && asked.contains(&1));
    assert_eq!(progress[0]["method"], "forward");
    sbmlsim_wasm::petab::close(other);
    sbmlsim_wasm::petab::close(handle);
}

/// The noise a sigma of a hierarchical fit (`parameterType`), solved in closed form.
#[test]
fn a_page_fits_the_candidates_hierarchically() {
    let handle = open_with(
        "observableId\tobservableFormula\tnoiseFormula\nobs_a\tA\tsigma\nobs_b\tB\tsigma\n",
        "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tparameterType\nk1\t0.01\t10\t0.8\ttrue\t\nk2\t0\t10\t0.6\ttrue\t\nsigma\t0.001\t1\t0.1\ttrue\tsigma\n",
    );
    let request = json!({
        "space": "model_subspace_id\tk1\tk2\nM\testimate\t0;estimate\n",
        "method": "brute_force",
        "hierarchical": true,
        "fit": { "starts": 2 },
    });
    let (done, _) = run(handle, &request);
    assert_eq!(done["hierarchical"], true);
    let best = done["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|candidate| candidate["id"] == done["selected"])
        .unwrap();
    assert_eq!(best["inner_parameters"], json!(["sigma"]));
    assert_eq!(
        best["n_estimated"],
        best["estimated"].as_array().unwrap().len()
    );
    // the closed form of the noise of a small sine of amplitude 0.01
    let sigma = best["x"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .as_f64()
        .unwrap();
    assert!(sigma > 0.001 && sigma < 0.02, "{sigma}");
    sbmlsim_wasm::petab::close(handle);
}
