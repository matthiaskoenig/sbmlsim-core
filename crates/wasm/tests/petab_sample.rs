//! The sampling of the posterior of a PEtab problem through the interface of a page, its
//! simulations run by a host which knows the solution of the model.
#![cfg(feature = "petab")]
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

/// Runs a sampling to its answer, stopped after `stop` asks; the progress of every tell.
fn run(handle: usize, input: &Value, stop: Option<usize>) -> (Value, Vec<Value>) {
    let opened: Value = serde_json::from_str(
        &sbmlsim_wasm::petab_sample::sample_open(handle, input.to_string().as_bytes()).unwrap(),
    )
    .unwrap();
    let id = opened["sample"].as_u64().unwrap() as usize;
    let mut progress = Vec::new();
    for asks in 1..100_000 {
        if Some(asks) == stop {
            sbmlsim_wasm::petab_sample::sample_stop(id);
        }
        let ask: Value =
            serde_json::from_str(&sbmlsim_wasm::petab_sample::sample_ask(id).unwrap()).unwrap();
        if let Some(done) = ask.get("done") {
            sbmlsim_wasm::petab_sample::sample_close(id);
            assert!(sbmlsim_wasm::petab_sample::sample_ask(id).is_err());
            assert_eq!(done["settings"], opened["settings"]);
            return (done.clone(), progress);
        }
        let (results, bytes) = simulate(ask["simulate"].as_array().unwrap());
        let told: Value = serde_json::from_str(
            &sbmlsim_wasm::petab_sample::sample_tell(id, results.to_string().as_bytes(), &bytes)
                .unwrap(),
        )
        .unwrap();
        progress.push(told["progress"].clone());
    }
    panic!("the sampling does not end")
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
fn a_page_samples_the_posterior_around_the_parameters_of_the_data() {
    let handle = open();
    let request = json!({
        "x": [0.5, 0.3],
        "request": {
            "contract": "sample/1",
            "settings": { "method": "parallel_tempering", "samples": 400, "seed": 3,
                          "proposal": { "cov0": 0.001 } },
        },
    });
    let (done, progress) = run(handle, &request, None);
    assert_eq!(done["contract"], "sample/1");
    assert_eq!(done["method"], "parallel_tempering");
    assert_eq!(done["parameters"], json!(["k1", "k2"]));
    assert_eq!(done["scales"], json!(["log10", "log10"]));
    assert_eq!(done["iterations"], 400);
    assert_eq!(done["stopped"], false);
    assert_eq!(done["settings"]["tempering"]["chains"], 4);
    let chains = done["chains"].as_array().unwrap();
    assert_eq!(chains.len(), 4);
    assert_eq!(floats(&done["swap_rates"]).len(), 3);
    // the starts, then one batch per iteration
    assert_eq!(progress.len(), 401);
    assert_eq!(progress[0]["iterations"], 0);
    assert_eq!(progress[0]["evaluations"], 1);
    assert_eq!(progress[400]["iterations"], 400);
    assert_eq!(progress[400]["x"].as_array().unwrap().len(), 4);
    let first = &chains[0];
    assert_eq!(first["beta"], 1.0);
    let x = first["x"].as_array().unwrap();
    assert_eq!(x.len(), 401);
    let values = done["values"][0].as_array().unwrap();
    for (row, value) in x.iter().zip(values) {
        let (row, value) = (floats(row), floats(value));
        for j in 0..2 {
            assert!((-2.0..=1.0).contains(&row[j]));
            assert_eq!(value[j], libm::pow(10.0, row[j]));
        }
    }
    // the data are those of k1 = 0.5, k2 = 0.3 without noise, which the posterior is around
    let burn_in = done["diagnostics"]["burn_in"].as_u64().unwrap() as usize;
    for j in 0..2 {
        let samples: Vec<f64> = values[burn_in..].iter().map(|v| floats(v)[j]).collect();
        let mean = samples.iter().sum::<f64>() / samples.len() as f64;
        let truth = [0.5, 0.3][j];
        assert!((mean - truth).abs() < 0.02 * truth, "{j}: {mean}");
    }
    assert_eq!(floats(&done["diagnostics"]["ess"]).len(), 2);

    // a sampling which is stopped answers the iterations it completed, of the same bits
    let (stopped, _) = run(handle, &request, Some(51));
    assert_eq!(stopped["stopped"], true);
    assert_eq!(stopped["iterations"], 49);
    let prefix: Vec<Value> = x[..50].to_vec();
    assert_eq!(stopped["chains"][0]["x"], Value::Array(prefix));
    sbmlsim_wasm::petab::close(handle);
}

#[test]
fn a_page_refuses_a_request_of_another_contract_and_unknown_settings() {
    let handle = open();
    let open = |input: Value| {
        sbmlsim_wasm::petab_sample::sample_open(handle, input.to_string().as_bytes()).unwrap_err()
    };
    let refused = open(json!({ "request": { "contract": "sample/2" } }));
    assert!(refused.contains("sample/1"), "{refused}");
    let refused = open(json!({ "request": { "settings": { "walkers": 4 } } }));
    assert!(refused.contains("unknown field"), "{refused}");
    let refused = open(json!({ "x": [20.0, 0.3] }));
    assert!(refused.contains("k1"), "{refused}");
    assert!(sbmlsim_wasm::petab_sample::sample_tell(99, b"{\"results\": []}", &[]).is_err());
    sbmlsim_wasm::petab::close(handle);
}
