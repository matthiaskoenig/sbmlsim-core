//! The log observables of a likelihood of log-normal noise read the column of the curve of their
//! mapping (#410): a mapping of a `Formula` observable of its experiment reads the observable
//! of its group, which is no symbol of the model, so its logarithm is the logarithm of that
//! observable. The residuals of the log-normal noise of the `Formula` observables of the fixture
//! `observables_pointwise` are the ones of their simulated values.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::{DocumentProblem, FitProblem, ModelInput, build};
use serde_json::json;
use support::Case;
use support::engine::loaded;

/// The fixed SD of the noise of every mapping.
const SIGMA: f64 = 0.1;
/// The point of the residuals, `ke` away from the value the data was simulated at.
const POINT: [f64; 1] = [0.35];

/// The likelihood of the three mappings of `Formula` observables of `observables_pointwise`
/// (`urine_twice`, `urine_four` which reads it, and `urine_grams` of a declared unit), their
/// noise of the SD [`SIGMA`] of a distribution.
fn document(distribution: &str) -> (FitProblem, Vec<ModelInput>) {
    let case = Case::read("observables_pointwise");
    let mut document = case.problem()["problem"].clone();
    document["settings"]["objective"] = json!("likelihood");
    for mapping in document["mappings"].as_array_mut().unwrap() {
        mapping["noise"]["formula"] = json!(SIGMA.to_string());
        mapping["noise"]["distribution"] = json!(distribution);
    }
    let document = FitProblem::from_json(&document.to_string())
        .unwrap_or_else(|err| panic!("the document of {distribution}: {}", err.message));
    (document, case.models())
}

/// The problem of a document.
fn problem_of(document: &FitProblem, models: &[ModelInput]) -> DocumentProblem {
    let built = build(document, models).unwrap_or_else(|err| panic!("{}", err.message));
    let evaluation = built.evaluation.as_ref().ok().map(loaded);
    DocumentProblem::new(
        document,
        models,
        loaded(&built.cost),
        evaluation,
        Some(1),
        None,
        None,
        None,
    )
    .unwrap_or_else(|err| panic!("{}", err.message))
}

#[test]
fn the_log_noise_of_a_formula_observable_reads_its_simulated_values() {
    let (normal, models) = document("normal");
    let simulated = problem_of(&normal, &models).evaluate(&POINT).unwrap();
    let (log, models) = document("log-normal");
    let evaluated = problem_of(&log, &models).evaluate(&POINT).unwrap();
    assert_eq!(evaluated.len(), 3);
    for (of_log, of_normal) in evaluated.iter().zip(&simulated) {
        let mapping = &log.mappings[of_log.mapping];
        // the same simulation in another compiled model of the fit, the same up to the
        // rounding of the solver
        for (f, g) in of_log.simulated.iter().zip(&of_normal.simulated) {
            assert!(
                (f - g).abs() <= 1e-9 * g.abs(),
                "{}: {f} != {g}",
                mapping.mapping
            );
        }
        for (i, (y, f)) in mapping.data.y.iter().zip(&of_log.simulated).enumerate() {
            let want = (f.ln() - y.ln()) / SIGMA;
            let got = of_log.weighted[i];
            assert!(
                want.abs() > 1e-3 && (got - want).abs() <= 1e-9 * want.abs(),
                "{}[{i}]: {got} != {want}",
                mapping.mapping
            );
        }
    }
}
