//! The analyses of a PEtab problem through the interface of a page: the profiles and the Fisher
//! information ask/tell, the design and the indices of a global sensitivity and a prediction,
//! their simulations run by a host which knows the solution of the model.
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
const SIGMA: f64 = 0.02;

/// `A(t)` of the conversion from `A(0) = 1`.
fn a_of(k1: f64, k2: f64, t: f64) -> f64 {
    k2 / (k1 + k2) + k1 / (k1 + k2) * (-(k1 + k2) * t).exp()
}

/// The problem of the data of `k1 = 0.5`, `k2 = 0.3` without noise, opened.
fn open() -> usize {
    let mut measurements = String::from("observableId\ttime\tmeasurement\n");
    for t in TIMES {
        let a = a_of(0.5, 0.3, t);
        measurements.push_str(&format!("obs_a\t{t}\t{a:?}\nobs_b\t{t}\t{:?}\n", 1.0 - a));
    }
    let files = json!({
        "problem.yaml": "format_version: 2.0.0\nparameter_files: [parameters.tsv]\nmodel_files:\n  m: {location: model.xml, language: sbml}\nobservable_files: [observables.tsv]\nmeasurement_files: [measurements.tsv]\n",
        "model.xml": MODEL,
        "observables.tsv": format!("observableId\tobservableFormula\tnoiseFormula\nobs_a\tA\t{SIGMA}\nobs_b\tB\t{SIGMA}\n"),
        "measurements.tsv": measurements,
        "parameters.tsv": "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\nk1\t0.01\t10\t0.8\ttrue\nk2\t0.01\t10\t0.6\ttrue\n",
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
        for &t in times {
            let a = a_of(k1, k2, t);
            for column in &request.selections {
                values.push(match column.as_str() {
                    "time" => t,
                    // the observables in the order of the table, A and B
                    "__petab_observable_0" | "A" | "[A]" => a,
                    "__petab_observable_1" | "B" | "[B]" => 1.0 - a,
                    other => panic!("no column {other}"),
                });
            }
        }
        shapes.push(json!({ "columns": request.selections, "n_rows": times.len() }));
    }
    let bytes = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    (json!({ "results": shapes }), bytes)
}

/// Runs an analysis to its answer, with the points of the profiles it walked.
fn run(handle: usize, input: &Value) -> (Value, Vec<Value>) {
    let opened: Value = serde_json::from_str(
        &sbmlsim_wasm::petab_analyses::analysis_open(handle, input.to_string().as_bytes()).unwrap(),
    )
    .unwrap();
    let id = opened["analysis"].as_u64().unwrap() as usize;
    let mut walked = Vec::new();
    for _ in 0..100_000 {
        let ask: Value =
            serde_json::from_str(&sbmlsim_wasm::petab_analyses::analysis_ask(id).unwrap()).unwrap();
        walked.extend(ask["points"].as_array().unwrap().iter().cloned());
        if let Some(done) = ask.get("done") {
            sbmlsim_wasm::petab_analyses::analysis_close(id);
            assert!(sbmlsim_wasm::petab_analyses::analysis_ask(id).is_err());
            return (done.clone(), walked);
        }
        let (results, bytes) = simulate(ask["simulate"].as_array().unwrap());
        sbmlsim_wasm::petab_analyses::analysis_tell(id, results.to_string().as_bytes(), &bytes)
            .unwrap();
    }
    panic!("the analysis does not end")
}

fn floats(value: &Value) -> Vec<f64> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| match v {
            Value::String(s) => s.parse().unwrap(),
            v => v.as_f64().unwrap(),
        })
        .collect()
}

#[test]
fn a_page_computes_the_fisher_information_of_the_differences() {
    let handle = open();
    let (done, walked) = run(
        handle,
        &json!({ "x": [0.5, 0.3], "analysis": { "fisher": {} } }),
    );
    assert!(walked.is_empty());
    let fisher = &done["fisher"];
    assert_eq!(fisher["jacobian"], "central_differences");
    assert_eq!(fisher["rank"], 2);
    // J'J of the residuals in log10 of the parameters, the derivatives of the solution
    let jacobian: Vec<[f64; 2]> = TIMES
        .iter()
        .flat_map(|&t| {
            let h = 1e-6;
            let d1 = (a_of(0.5 * (1.0 + h), 0.3, t) - a_of(0.5 * (1.0 - h), 0.3, t)) / (2.0 * h);
            let d2 = (a_of(0.5, 0.3 * (1.0 + h), t) - a_of(0.5, 0.3 * (1.0 - h), t)) / (2.0 * h);
            let row = [
                d1 * std::f64::consts::LN_10 / SIGMA,
                d2 * std::f64::consts::LN_10 / SIGMA,
            ];
            [row, [-row[0], -row[1]]]
        })
        .collect();
    for i in 0..2 {
        let information = floats(&fisher["information"][i]);
        for j in 0..2 {
            let expected: f64 = jacobian.iter().map(|row| row[i] * row[j]).sum();
            assert!(
                (information[j] - expected).abs() < 1e-4 * expected.abs().max(1.0),
                "{i} {j}: {} {expected}",
                information[j]
            );
        }
    }
    correlation_is_unit(fisher);
    sbmlsim_wasm::petab::close(handle);
}

/// The correlation of an answer is a symmetric matrix of a unit diagonal.
fn correlation_is_unit(fisher: &Value) {
    let c0 = floats(&fisher["correlation"][0]);
    let c1 = floats(&fisher["correlation"][1]);
    assert!((c0[0] - 1.0).abs() < 1e-12 && (c1[1] - 1.0).abs() < 1e-12);
    assert!((c0[1] - c1[0]).abs() < 1e-12);
}

#[test]
fn a_page_walks_the_profiles_and_reports_every_point_once() {
    let handle = open();
    let (done, walked) = run(
        handle,
        &json!({
            "x": [0.5, 0.3],
            "analysis": { "profile": { "parameters": ["k1"], "settings": { "max_points": 12 } } },
        }),
    );
    let profiles = &done["profiles"];
    assert_eq!(profiles["parameters"], json!(["k1", "k2"]), "the ids of x");
    assert_eq!(profiles["profiles"].as_array().unwrap().len(), 1);
    let k1 = &profiles["profiles"][0];
    assert_eq!(k1["identifiability"], "identifiable");
    let interval = floats(&k1["interval"]);
    assert!(interval[0] < 0.5 && 0.5 < interval[1], "{interval:?}");
    // every point of the profile was walked once, the optimum aside
    let values = floats(&k1["values"]);
    assert_eq!(walked.len(), values.len() - 1);
    for point in &walked {
        assert_eq!(point["parameter"], "k1");
        let value = point["value"].as_f64().unwrap();
        assert!(values.iter().any(|v| (v - value).abs() < 1e-12), "{value}");
        assert_eq!(point["scans"], 2);
    }
    assert_eq!(walked.last().unwrap()["scans_done"], 2);

    // an unknown parameter and a jacobian of sensitivities are refused at the start
    for analysis in [
        json!({ "profile": { "parameters": ["k9"] } }),
        json!({ "fisher": { "jacobian": "sensitivities" } }),
    ] {
        let input = json!({ "analysis": analysis });
        assert!(
            sbmlsim_wasm::petab_analyses::analysis_open(handle, input.to_string().as_bytes())
                .is_err(),
            "{analysis}"
        );
    }
    sbmlsim_wasm::petab::close(handle);
}

#[test]
fn a_page_evaluates_the_design_of_a_global_sensitivity() {
    let handle = open();
    let request = json!({ "samples": 32, "observables": ["obs_a"], "seed": 3 });
    let design: Value = serde_json::from_str(
        &sbmlsim_wasm::petab_analyses::sensitivity_design(handle, request.to_string().as_bytes())
            .unwrap(),
    )
    .unwrap();
    let points = design["points"].as_array().unwrap();
    assert_eq!(points.len(), 32 * 4);
    let measurements: Vec<usize> = serde_json::from_value(design["measurements"].clone()).unwrap();
    assert_eq!(measurements.len(), TIMES.len());
    let mut objectives = Vec::new();
    let mut simulated = Vec::new();
    for point in points {
        let x = floats(point);
        assert!((0.01..=10.0).contains(&x[0]) && (0.01..=10.0).contains(&x[1]));
        let requests: Vec<Value> = serde_json::from_str(
            &sbmlsim_wasm::petab::requests(handle, point.to_string().as_bytes()).unwrap(),
        )
        .unwrap();
        let (mut results, bytes) = simulate(&requests);
        results["x"] = point.clone();
        let evaluation: Value = serde_json::from_str(
            &sbmlsim_wasm::petab::evaluate(handle, results.to_string().as_bytes(), &bytes).unwrap(),
        )
        .unwrap();
        objectives.push(-evaluation["unnorm_log_posterior"].as_f64().unwrap());
        let all = floats(&evaluation["simulated"]);
        simulated.extend(measurements.iter().map(|&m| all[m]));
    }
    let values: Vec<u8> = objectives
        .iter()
        .chain(&simulated)
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let answer: Value = serde_json::from_str(
        &sbmlsim_wasm::petab_analyses::sensitivity_indices(
            handle,
            request.to_string().as_bytes(),
            &values,
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(answer["evaluations"], 128);
    assert_eq!(answer["failed"], 0);
    let names: Vec<&str> = answer["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["objective", "obs_a"]);
    assert_eq!(floats(&answer["outputs"][1]["S1"]).len(), 2);
    assert_eq!(
        answer["observables"][0]["measurements"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    // values which are not one objective and the measurements of every point are refused
    let error = sbmlsim_wasm::petab_analyses::sensitivity_indices(
        handle,
        request.to_string().as_bytes(),
        &values[8..],
    )
    .unwrap_err();
    assert!(error.contains("values"), "{error}");
    sbmlsim_wasm::petab::close(handle);
}

#[test]
fn a_page_predicts_the_observables_on_a_grid_of_times() {
    let handle = open();
    let input = json!({ "x": [0.5, 0.3], "points": 40 });
    let requests: Vec<Value> = serde_json::from_str(
        &sbmlsim_wasm::petab_analyses::predict_requests(handle, input.to_string().as_bytes())
            .unwrap(),
    )
    .unwrap();
    assert_eq!(requests.len(), 1);
    let (results, bytes) = simulate(&requests);
    let curves: Value = serde_json::from_str(
        &sbmlsim_wasm::petab_analyses::predict(handle, results.to_string().as_bytes(), &bytes)
            .unwrap(),
    )
    .unwrap();
    let curves = curves.as_array().unwrap();
    assert_eq!(curves.len(), 2);
    assert_eq!(curves[0]["observable"], "obs_a");
    let time = floats(&curves[0]["time"]);
    assert!(time.len() >= 40);
    for (t, value) in time.iter().zip(floats(&curves[0]["values"])) {
        assert!((value - a_of(0.5, 0.3, *t)).abs() < 1e-12);
    }
    // a failed simulation is refused
    let failed = json!({ "results": [{ "error": "the integration failed" }] });
    assert!(
        sbmlsim_wasm::petab_analyses::predict(handle, failed.to_string().as_bytes(), &[]).is_err()
    );
    sbmlsim_wasm::petab::close(handle);
}
