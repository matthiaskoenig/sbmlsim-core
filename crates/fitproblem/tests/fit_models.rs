//! The models of the fits of the oracle fixtures: what the model of the fit of every case
//! adds to the SBML of its model is what sbmlsim 0.57 adds (`observable_sbml.Entities`), the
//! ids in their order and the math of every rule, which the record writes as MathML.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::build;
use sbmlsim_sbml::Rule;
use sbmlsim_sbml::math::Node;
use sbmlsim_scan::Ordered;
use serde::Deserialize;
use support::{Case, cases};

/// The math of a MathML of the record, read by the reader of SBML.
fn math(mathml: &str) -> Node {
    let sbml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="m">
    <listOfParameters><parameter id="x" value="0" constant="false"/></listOfParameters>
    <listOfRules><assignmentRule variable="x">{mathml}</assignmentRule></listOfRules>
  </model>
</sbml>"#
    );
    let document = sbmlsim_sbml::read(&sbml).unwrap();
    match &document.model.rules[0] {
        Rule::Assignment { math, .. } => math.clone().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// What the record writes of the model of a fit, in the order of its keys.
#[derive(Deserialize)]
struct Recorded {
    constants: Ordered<f64>,
    rules: Ordered<String>,
    observables: Ordered<String>,
}

#[derive(Deserialize)]
struct Problem {
    fit_models: Option<Ordered<Recorded>>,
}

#[derive(Deserialize)]
struct Record {
    problem: Problem,
}

fn check(name: &str) -> Result<(), String> {
    let case = Case::read(name);
    let text = std::fs::read_to_string(support::fixtures().join(format!("{name}.json"))).unwrap();
    let record: Record = serde_json::from_str(&text).unwrap();
    let Some(recorded) = record.problem.fit_models else {
        return Ok(());
    };
    let built = build(&case.document(), &case.models()).map_err(|e| e.message)?;
    let mut found = Vec::new();
    for model in &built.cost.models {
        let want = recorded.get(&model.id).ok_or("no model of the record")?;
        let constants: Vec<(String, f64)> = want.constants.0.clone();
        if model.entities.constants != constants {
            found.push(format!(
                "{}: constants {:?} != {constants:?}",
                model.id, model.entities.constants
            ));
        }
        for (field, got, recorded) in [
            ("rules", &model.entities.rules, &want.rules),
            (
                "observables",
                &model.entities.observables,
                &want.observables,
            ),
        ] {
            let want: Vec<(String, Node)> = recorded
                .iter()
                .map(|(k, v)| (k.to_string(), math(v)))
                .collect();
            if *got != want {
                found.push(format!("{}: {field} {got:?} != {want:?}", model.id));
            }
        }
        // the model of the fit compiles
        model.compile().map_err(|e| e.message)?;
    }
    if found.is_empty() {
        Ok(())
    } else {
        Err(found.join("\n  "))
    }
}

#[test]
fn every_model_of_a_fit_is_the_one_of_sbmlsim() {
    let mut failed = Vec::new();
    for name in cases() {
        if let Err(err) = check(&name) {
            failed.push(format!("{name}: {err}"));
        }
    }
    assert!(
        failed.is_empty(),
        "{} cases differ:\n{}",
        failed.len(),
        failed.join("\n")
    );
}
