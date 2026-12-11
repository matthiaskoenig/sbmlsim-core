//! A condition whose forward sensitivities fail to integrate where its simulation does not:
//! its rows of the jacobian are the central differences of its residuals, and the point is
//! one the fit may take.
//!
//! The model is `y' = -k y sqrt(1 - q)`, whose rate has no derivative in `q` at `q = 1`: the
//! simulation there holds `y` at its start, but the right hand side of the sensitivity of `q`
//! is not finite, and so is the sensitivity. The second condition holds `q` at `0.5`, where
//! its sensitivities are finite. A condition whose sensitivities stop at the maximum number
//! of steps falls back the same way, which `crates/petab/tests/sensitivities.rs` checks on a
//! problem of the PEtab benchmark collection.

use std::sync::Arc;

use sbmlsim_abi::SimulationRequest;
use sbmlsim_compiler::{CompileOptions, compile};
use sbmlsim_fit::{
    Condition, Curve, Definition, JacobianChoice, Parameter, Pinned, Problem, Scale,
};
use sbmlsim_host::LoadedModel;

#[path = "support/fixture.rs"]
mod fixture;

use fixture::runtime;

const SBML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="pole">
    <listOfParameters>
      <parameter id="y" value="1" constant="false"/>
      <parameter id="k" value="0.3" constant="true"/>
      <parameter id="q" value="0.5" constant="true"/>
    </listOfParameters>
    <listOfRules>
      <rateRule variable="y">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <apply><times/>
            <apply><minus/><ci>k</ci></apply>
            <ci>y</ci>
            <apply><root/><apply><minus/><cn>1</cn><ci>q</ci></apply></apply>
          </apply>
        </math>
      </rateRule>
    </listOfRules>
  </model>
</sbml>
"#;

fn model() -> Arc<LoadedModel> {
    let compiled = compile(SBML, &CompileOptions::default()).unwrap();
    Arc::new(
        runtime()
            .load(&compiled.wasm, &compiled.description)
            .unwrap(),
    )
}

fn request() -> SimulationRequest {
    serde_json::from_str(include_str!("../../host/tests/decay-model/request.json")).unwrap()
}

/// The curve of `y` of a condition at the times of the request, of made up data.
fn curve(condition: usize) -> Curve {
    let times: Vec<f64> = (0..=10).map(f64::from).collect();
    Curve {
        condition,
        column: "y".to_string(),
        values: times.iter().map(|t| (-0.2 * t).exp()).collect(),
        noise: Some(vec![0.05; times.len()]),
        times,
        weight: 1.0,
        negated: false,
        after_change: None,
        likelihood: None,
        reduction: None,
        baseline: false,
        skip: Vec::new(),
        dimension: None,
    }
}

/// The fit of `k` and `q`, `q` at the bound `1` where its sensitivity fails, the second
/// condition with `q` held at `0.5`.
fn definition(jacobian: JacobianChoice, q: f64) -> Definition {
    let condition = |pinned: Vec<Pinned>| Condition {
        request: request(),
        model: None,
        derived: Vec::new(),
        pinned,
        host: Vec::new(),
    };
    Definition {
        loss: None,
        jacobian,
        priors: Vec::new(),
        prior_correlation: None,
        parameters: vec![
            Parameter {
                id: "k".to_string(),
                start: 0.3,
                lower: 0.01,
                upper: 10.0,
                scale: Scale::Log10,
            },
            Parameter {
                id: "q".to_string(),
                start: q,
                lower: 0.0,
                upper: 1.0,
                scale: Scale::Lin,
            },
        ],
        conditions: vec![
            condition(Vec::new()),
            condition(vec![Pinned {
                parameter: 1,
                value: 0.5,
            }]),
        ],
        curves: vec![curve(0), curve(1)],
    }
}

#[test]
fn a_condition_whose_sensitivities_fail_takes_the_central_differences() {
    let model = model();
    let problem = Problem::new(
        definition(JacobianChoice::Sensitivities, 1.0),
        model.clone(),
        2,
    )
    .unwrap();
    let central = Problem::new(
        definition(JacobianChoice::CentralDifferences, 1.0),
        model.clone(),
        2,
    )
    .unwrap();
    let x = problem.start();
    let k = x.len();
    let rows = problem.n_residuals();
    let half = rows / 2;

    // the simulation of the point succeeds, its sensitivities do not
    let (plain, failed) = problem
        .residuals_failed(std::slice::from_ref(&x))
        .unwrap()
        .remove(0);
    assert!(!failed);
    assert_eq!(problem.sensitivity_fallbacks(), 0);

    let linearized = problem.linearize(&x).unwrap();
    assert!(!linearized.failed);
    assert_eq!(linearized.fallbacks, 1);
    assert_eq!(problem.sensitivity_fallbacks(), 1);
    // the residuals of the condition which fell back are the ones of its simulation, the
    // others the ones of the sensitivities, to the tolerances of the integrator
    assert_eq!(linearized.residuals[..half], plain[..half]);
    for (a, b) in linearized.residuals[half..].iter().zip(&plain[half..]) {
        assert!((a - b).abs() < 1e-8 * b.abs().max(1.0), "{a} != {b}");
    }

    // its rows are the ones of the central differences, out of the same simulations, and
    // the rows of the other condition are its sensitivities
    let differences = central.jacobian(&x).unwrap();
    assert_eq!(
        linearized.jacobian[..half * k],
        differences[..half * k],
        "the rows of the condition which fell back"
    );
    assert!(
        linearized.jacobian[..half * k]
            .iter()
            .any(|value| *value != 0.0),
        "the rows of the condition which fell back say something"
    );
    for (a, b) in linearized.jacobian[half * k..]
        .iter()
        .zip(&differences[half * k..])
    {
        assert!((a - b).abs() < 1e-5 * b.abs().max(1e-3), "{a} != {b}");
    }

    // the jacobian of an optimizer falls back as well, and counts once more
    assert_eq!(problem.jacobian(&x).unwrap(), linearized.jacobian);
    assert_eq!(problem.sensitivity_fallbacks(), 2);

    // inside the bounds the sensitivities integrate and nothing falls back
    let inside = Problem::new(definition(JacobianChoice::Sensitivities, 0.9), model, 2).unwrap();
    let linearized = inside.linearize(&inside.start()).unwrap();
    assert!(!linearized.failed);
    assert_eq!(linearized.fallbacks, 0);
    assert_eq!(inside.sensitivity_fallbacks(), 0);
}
