//! The references of the targets of a design, computed by the engine core: the request of
//! `references_request` simulated by the engine (`sbmlsim-host`) and read by `references_of`,
//! against the references sbmlsim 0.56 read with roadrunner (`testdata/sampling/references.json`).
//!
//! The references agree within 1e-8 relative, the agreement of the two engines (the state after
//! the pre-initialization is the initial assignments evaluated by each engine, which a sum or a
//! power of another order moves in the last places); a reference of 0 is 0.

use std::path::{Path, PathBuf};

use sbmlsim_scan::{
    REFERENCES_CONTRACT, ReferencesRequest, ScanError, references_of, references_request,
};
use serde_json::{Value, json};

/// The tolerance of the agreement of the engine core with roadrunner.
const RTOL: f64 = 1e-8;

fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/sampling")
}

/// The settings of the integrator of the requests, which a reference does not integrate with.
fn settings() -> Value {
    json!({
        "relative_tolerance": 1e-10,
        "maximum_num_steps": 20000,
        "maximum_time_step": 0.0,
        "initial_time_step": 0.0,
        "stiff": true,
        "linear_solver": "auto",
        "jacobian": "auto",
        "absolute_tolerance": {"scalar": 1e-12},
    })
}

fn from_hex(text: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(&text[2..], 16).expect("hex digits"))
}

/// The references of a case: the request built, simulated by the engine and read.
fn run(case: &Value) -> Result<Vec<(String, f64, Option<String>)>, ScanError> {
    let input = &case["input"];
    let sbml = std::fs::read_to_string(
        testdata()
            .join("models")
            .join(input["model"].as_str().unwrap()),
    )
    .unwrap();
    let compiled = sbmlsim_compiler::compile(&sbml, &Default::default()).unwrap();
    let request: ReferencesRequest = serde_json::from_value(json!({
        "contract": REFERENCES_CONTRACT,
        "targets": input["targets"],
        "simulation": input["simulation"],
        "settings": settings(),
    }))
    .unwrap();
    let simulation = references_request(&request, &compiled.description)?;
    let runtime = sbmlsim_host::Runtime::embedded().unwrap();
    let mut instance = runtime
        .load(&compiled.wasm, &compiled.description)
        .unwrap()
        .instantiate()
        .unwrap();
    let result = instance.simulate(&simulation).unwrap();
    Ok(references_of(&request, &compiled.description, &result)?
        .into_iter()
        .map(|r| (r.target, r.value, r.unit))
        .collect())
}

#[test]
fn the_references_of_the_engine_core_agree_with_the_ones_of_roadrunner() {
    let text = std::fs::read_to_string(testdata().join("references.json")).unwrap();
    let fixture: Value = serde_json::from_str(&text).unwrap();
    let registry = sbmlsim_units::Registry::new();
    let mut checked = 0;
    let mut largest = 0.0_f64;
    for case in fixture["cases"].as_array().unwrap() {
        let name = case["case"].as_str().unwrap();
        if name.starts_with("parameters_of") {
            continue;
        }
        checked += 1;
        let outcome = run(case);
        if !case["error"].is_null() {
            let error = outcome.expect_err(name);
            assert_eq!(error.message, case["error"]["message"], "{name}");
            continue;
        }
        let found = outcome.unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let references = case["output"]["references"].as_object().unwrap();
        let units = case["output"]["units"].as_object().unwrap();
        assert_eq!(found.len(), references.len(), "{name}");
        for (target, value, unit) in &found {
            let expected = from_hex(references[target].as_str().unwrap());
            let distance = (value - expected).abs();
            assert!(
                distance <= RTOL * expected.abs(),
                "{name}: '{target}' {value:e} instead of {expected:e}"
            );
            if expected != 0.0 {
                largest = largest.max(distance / expected.abs());
            }
            // the unit of the model, the one pint writes of it in the fixture
            match (unit, units[target].as_str()) {
                (None, None) => {}
                (Some(found), Some(wanted)) => {
                    let factor = registry.factor(found, wanted).unwrap();
                    assert!(
                        (factor - 1.0).abs() < 1e-12,
                        "{name}: '{target}' {found} {wanted}"
                    );
                }
                (found, wanted) => {
                    panic!("{name}: '{target}' the unit {found:?} instead of {wanted:?}")
                }
            }
        }
    }
    println!("references: {checked} cases, the largest relative difference {largest:e}");
    assert_eq!(checked, 12);
}

#[test]
fn the_request_of_the_references_outputs_the_state_after_the_preinitialization_at_the_time_0() {
    let sbml = std::fs::read_to_string(testdata().join("models/pk.xml")).unwrap();
    let compiled = sbmlsim_compiler::compile(&sbml, &Default::default()).unwrap();
    let request: ReferencesRequest = serde_json::from_value(json!({
        "contract": REFERENCES_CONTRACT,
        "targets": ["ke", "V", "ke"],
        "changes": {"V": 12.0},
    }))
    .unwrap();
    let simulation = references_request(&request, &compiled.description).unwrap();
    assert_eq!(simulation.start, 0.0);
    assert_eq!(simulation.output, sbmlsim_abi::Output::Times(vec![0.0]));
    assert_eq!(simulation.selections, ["time", "ke", "V"]);
    assert_eq!(simulation.preinit, [("V".to_owned(), 12.0)]);
    assert!(simulation.changes.is_empty() && simulation.steady_state.is_none());
    // another contract
    let mut other = request.clone();
    other.contract = "references/0".into();
    assert_eq!(
        references_request(&other, &compiled.description)
            .unwrap_err()
            .message,
        "The contract of the request is 'references/0', not 'references/1'."
    );
}

#[test]
fn the_request_of_the_references_converts_with_the_units_of_the_host() {
    let sbml = std::fs::read_to_string(testdata().join("models/pk.xml")).unwrap();
    let compiled = sbmlsim_compiler::compile(&sbml, &Default::default()).unwrap();
    let request: ReferencesRequest = serde_json::from_value(json!({
        "contract": REFERENCES_CONTRACT,
        "targets": ["V"],
        "changes": {"V": {"value": 3.0, "unit": "pot"}},
        "units": {"pot": "2 * litre"},
    }))
    .unwrap();
    let simulation = references_request(&request, &compiled.description).unwrap();
    assert_eq!(simulation.preinit, [("V".to_owned(), 6.0)]);
    // without the definition the unit is unknown to the planner
    let mut undefined = request.clone();
    undefined.units = Default::default();
    let err = references_request(&undefined, &compiled.description).unwrap_err();
    assert!(err.message.contains("pot"), "{}", err.message);
    // a definition the registry refuses
    let mut refused = request.clone();
    refused.units = serde_json::from_value(json!({"pot": "2 * flagon"})).unwrap();
    let err = references_request(&refused, &compiled.description).unwrap_err();
    assert!(
        err.message
            .contains("The unit 'pot' = '2 * flagon' of the host"),
        "{}",
        err.message
    );
}

/// A model with two events whose trigger `dose > 0` a pre-initialization of `dose` makes true:
/// `fires` is false before the time 0 (`initialValue="false"`), `waits` is taken as true then.
const EVENT_AT_ZERO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="event_at_zero">
    <listOfParameters>
      <parameter id="dose" value="0" constant="false"/>
      <parameter id="A" value="1" constant="false"/>
      <parameter id="B" value="1" constant="false"/>
    </listOfParameters>
    <listOfEvents>
      <event id="fires" useValuesFromTriggerTime="true">
        <trigger initialValue="false" persistent="true">
          <math xmlns="http://www.w3.org/1998/Math/MathML"><apply><gt/><ci>dose</ci><cn>0</cn></apply></math>
        </trigger>
        <listOfEventAssignments>
          <eventAssignment variable="A">
            <math xmlns="http://www.w3.org/1998/Math/MathML"><apply><plus/><ci>A</ci><ci>dose</ci></apply></math>
          </eventAssignment>
        </listOfEventAssignments>
      </event>
      <event id="waits" useValuesFromTriggerTime="true">
        <trigger initialValue="true" persistent="true">
          <math xmlns="http://www.w3.org/1998/Math/MathML"><apply><gt/><ci>dose</ci><cn>0</cn></apply></math>
        </trigger>
        <listOfEventAssignments>
          <eventAssignment variable="B">
            <math xmlns="http://www.w3.org/1998/Math/MathML"><apply><plus/><ci>B</ci><ci>dose</ci></apply></math>
          </eventAssignment>
        </listOfEventAssignments>
      </event>
    </listOfEvents>
  </model>
</sbml>
"#;

/// The references of the targets of the model of [`EVENT_AT_ZERO`] after a pre-initialization.
fn references_at_zero(changes: &Value) -> Vec<(String, f64)> {
    let compiled = sbmlsim_compiler::compile(EVENT_AT_ZERO, &Default::default()).unwrap();
    let request: ReferencesRequest = serde_json::from_value(json!({
        "contract": REFERENCES_CONTRACT,
        "targets": ["A", "B", "dose"],
        "changes": changes,
        "settings": settings(),
    }))
    .unwrap();
    let simulation = references_request(&request, &compiled.description).unwrap();
    let runtime = sbmlsim_host::Runtime::embedded().unwrap();
    let mut instance = runtime
        .load(&compiled.wasm, &compiled.description)
        .unwrap()
        .instantiate()
        .unwrap();
    let result = instance.simulate(&simulation).unwrap();
    references_of(&request, &compiled.description, &result)
        .unwrap()
        .into_iter()
        .map(|r| (r.target, r.value))
        .collect()
}

#[test]
fn an_event_the_preinitialization_makes_true_at_the_time_0_fires_as_in_roadrunner() {
    // roadrunner's initialize fires an event whose trigger is false before the time 0 and true
    // after the pre-initialization, with the values of the pre-initialization; one whose
    // trigger is taken as true before the time 0 does not fire
    assert_eq!(
        references_at_zero(&json!({"dose": 5.0})),
        [
            ("A".to_owned(), 6.0),
            ("B".to_owned(), 1.0),
            ("dose".to_owned(), 5.0)
        ]
    );
    // without the pre-initialization the trigger stays false and nothing fires
    assert_eq!(
        references_at_zero(&json!({})),
        [
            ("A".to_owned(), 1.0),
            ("B".to_owned(), 1.0),
            ("dose".to_owned(), 0.0)
        ]
    );
}
