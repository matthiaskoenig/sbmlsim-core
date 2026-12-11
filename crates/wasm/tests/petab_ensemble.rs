//! The prediction bands of an ensemble of a PEtab problem through the interface of a page, its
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
/// A simulation of `k1` above `fail` fails.
fn simulate(requests: &[Value], fail: f64) -> (Value, Vec<u8>) {
    let mut shapes = Vec::new();
    let mut values = Vec::new();
    for planned in requests {
        let request: SimulationRequest =
            serde_json::from_value(planned["request"].clone()).unwrap();
        let (k1, k2) = (preinit(&request, "k1"), preinit(&request, "k2"));
        if k1 > fail {
            shapes.push(json!({ "error": "the integration failed", "kind": "integration" }));
            continue;
        }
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

/// Runs the prediction of an ensemble to its bands; the members of every ask.
fn run(handle: usize, input: &Value, fail: f64) -> (Value, Vec<Value>) {
    let opened: Value = serde_json::from_str(
        &sbmlsim_wasm::petab_ensemble::ensemble_open(handle, input.to_string().as_bytes()).unwrap(),
    )
    .unwrap();
    let id = opened["ensemble"].as_u64().unwrap() as usize;
    assert_eq!(
        opened["members"],
        input["members"].as_array().unwrap().len()
    );
    let mut asked = Vec::new();
    for _ in 0..10_000 {
        let ask: Value =
            serde_json::from_str(&sbmlsim_wasm::petab_ensemble::ensemble_ask(id).unwrap()).unwrap();
        if let Some(done) = ask.get("done") {
            sbmlsim_wasm::petab_ensemble::ensemble_close(id);
            assert!(sbmlsim_wasm::petab_ensemble::ensemble_ask(id).is_err());
            return (done.clone(), asked);
        }
        asked.push(ask["members"].clone());
        let (results, bytes) = simulate(ask["simulate"].as_array().unwrap(), fail);
        sbmlsim_wasm::petab_ensemble::ensemble_tell(id, results.to_string().as_bytes(), &bytes)
            .unwrap();
    }
    panic!("the prediction does not end")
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

/// The linear quantile of numpy of values.
fn quantile(values: &[f64], q: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let at = q * (sorted.len() - 1) as f64;
    let (below, above) = (at.floor() as usize, at.ceil() as usize);
    sorted[below] + (sorted[above] - sorted[below]) * (at - below as f64)
}

#[test]
fn a_page_predicts_the_bands_of_an_ensemble() {
    let handle = open();
    let members: Vec<Vec<f64>> = (0..11)
        .map(|k| vec![0.4 + 0.02 * k as f64, 0.3 + 0.01 * ((k * 7) % 11) as f64])
        .collect();
    let input = json!({
        "members": members,
        "settings": { "points": 9, "levels": [0.9], "quantiles": [0.25], "noise": true,
                      "batch": 4 },
    });
    // the members above 0.55 fail
    let (done, asked) = run(handle, &input, 0.55);
    // four simulations a batch, one per member
    assert_eq!(asked[0], json!([0, 4]));
    assert_eq!(asked.len(), 3);
    assert_eq!(done["members"], 11);
    assert_eq!(done["parameters"], json!(["k1", "k2"]));
    let failed: Vec<u64> = done["failures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f[0].as_u64().unwrap())
        .collect();
    assert_eq!(failed, [8, 9, 10]);
    assert!(
        done["failures"][0][1]
            .as_str()
            .unwrap()
            .contains("the integration failed")
    );
    assert_eq!(done["weighted"], false);
    let curves = done["curves"].as_array().unwrap();
    assert_eq!(curves.len(), 2);
    let curve = &curves[0];
    assert_eq!(curve["observable"], "obs_a");
    assert_eq!(curve["distribution"], "normal");
    let time = floats(&curve["time"]);
    // the grid of 9 times from 0 to 8 and the measured times
    assert_eq!(time.first(), Some(&0.0));
    assert_eq!(time.last(), Some(&8.0));
    let prediction = &curve["prediction"];
    let (median, mean) = (floats(&prediction["median"]), floats(&prediction["mean"]));
    let lower = floats(&prediction["bands"][0]["lower"]);
    let upper = floats(&prediction["bands"][0]["upper"]);
    let quartile = floats(&prediction["quantiles"][0]);
    for (t, &at) in time.iter().enumerate() {
        let values: Vec<f64> = members[..8].iter().map(|m| a_of(m[0], m[1], at)).collect();
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-12;
        assert!(close(median[t], quantile(&values, 0.5)));
        assert!(close(mean[t], values.iter().sum::<f64>() / 8.0));
        assert!(close(lower[t], quantile(&values, 0.05)));
        assert!(close(upper[t], quantile(&values, 0.95)));
        assert!(close(quartile[t], quantile(&values, 0.25)));
    }
    // the observation is wider than the prediction by the noise
    let observation = &curve["observation"];
    let wide = floats(&observation["bands"][0]["upper"]);
    for t in 0..time.len() {
        assert!(wide[t] > upper[t], "{t}");
    }
    assert!((floats(&observation["std"])[0] - SIGMA).abs() < 1e-12);
    sbmlsim_wasm::petab::close(handle);
}

#[test]
fn a_page_refuses_an_ensemble_out_of_its_range() {
    let handle = open();
    let open = |input: Value| {
        sbmlsim_wasm::petab_ensemble::ensemble_open(handle, input.to_string().as_bytes())
            .unwrap_err()
    };
    let refused = open(json!({ "members": [] }));
    assert!(refused.contains("no members"), "{refused}");
    let refused = open(json!({ "members": [[0.5]] }));
    assert!(refused.contains("member 0"), "{refused}");
    let refused = open(json!({ "members": [[0.5, 0.3]], "settings": { "level": 0.9 } }));
    assert!(refused.contains("unknown field"), "{refused}");
    let refused = open(json!({ "members": [[0.5, 0.3]], "settings": { "weights": [1, 2] } }));
    assert!(refused.contains("weights"), "{refused}");
    assert!(sbmlsim_wasm::petab_ensemble::ensemble_tell(99, b"{\"results\": []}", &[]).is_err());
    sbmlsim_wasm::petab::close(handle);
}
