//! The problem of a document (`DocumentProblem`) answers what sbmlsim 0.57 recorded of the oracle
//! fixtures: the whole residual vector of the problem (the scale rows of a likelihood and the rows
//! of the priors in their places) and its cost at both recorded points of every case the planner
//! builds, within the rule of the residuals (4 units in the last place where the C library is
//! glibc, the relative `1e-7` with another one), and the complete evaluation of every mapping at
//! the first point (its predictions, its weighted residuals and its cost); the jacobian of the
//! data of the cases python recorded as central differences is the one of the central
//! differences of the engine at the recorded step, within `1e-6` of its field.
//!
//! The derived values of the host (`gap_derived`, `k = theta ** 2 * k` of the toy model, a
//! function of the host of an external parameter): the residuals and the jacobian of the
//! analyses, the central differences of the record's step, are the ones python recorded; the
//! question names the group, the condition and the parameter by its id; a problem without a
//! function of the host and the sensitivities of such a problem are refused naming why; a point
//! the host fails on fails its evaluation. The curves of a report run over the whole output of a
//! simulation and agree with the predictions at the data, and every answer is the same for every
//! number of threads.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::sync::{Arc, Mutex};

use sbmlsim_abi::{HostDeriveError, HostDerived};
use sbmlsim_fitproblem::analyses::JacobianOf;
use sbmlsim_fitproblem::derive::DeriveQuestion;
use sbmlsim_fitproblem::{DocumentProblem, build};
use support::engine::{TOY_RATE, close, loaded, observe};
use support::{Case, Fate, cases, fate};

/// The derived values of `gap_derived` in the words of the document: `theta ** 2 * k`.
fn derive(question: &DeriveQuestion) -> Result<HostDerived, String> {
    let values = question
        .points
        .iter()
        .map(|point| {
            point
                .targets
                .iter()
                .map(|target| match target.as_str() {
                    "k" => Ok(point.values["theta"].powi(2) * TOY_RATE),
                    other => Err(format!("the tests derive no '{other}'")),
                })
                .collect::<Result<Vec<f64>, String>>()
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(HostDerived {
        values,
        errors: Vec::new(),
    })
}

/// The problem of a case with the functions of the host of the tests.
fn problem_of(case: &Case, threads: usize) -> Result<DocumentProblem, String> {
    let document = case.document();
    let inputs = case.models();
    let built = build(&document, &inputs).map_err(|e| e.message)?;
    let evaluation = built.evaluation.as_ref().ok().map(loaded);
    DocumentProblem::new(
        &document,
        &inputs,
        loaded(&built.cost),
        evaluation,
        Some(threads),
        Some(Arc::new(observe)),
        Some(Arc::new(derive)),
    )
    .map_err(|e| e.message)
}

fn numbers(value: &serde_json::Value) -> Vec<f64> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| match v {
            serde_json::Value::Null => f64::NAN,
            serde_json::Value::String(s) if s == "inf" => f64::INFINITY,
            serde_json::Value::String(s) if s == "-inf" => f64::NEG_INFINITY,
            other => other.as_f64().unwrap(),
        })
        .collect()
}

/// The residuals, the cost and the evaluation of a case against its record.
fn check(name: &str) -> Vec<String> {
    let case = Case::read(name);
    let problem = match problem_of(&case, 2) {
        Ok(problem) => problem,
        Err(error) => return vec![format!("{name}: {error}")],
    };
    let mut found = Vec::new();
    let points = case.problem()["points"].as_array().unwrap();
    for (p, point) in points.iter().enumerate() {
        let x = numbers(&point["x"]);
        let rows = problem
            .residuals(std::slice::from_ref(&x))
            .unwrap()
            .remove(0);
        let failed = point["failed"].as_bool().unwrap();
        if rows.failed != failed {
            found.push(format!(
                "{name} point {p}: failed {} != {failed}",
                rows.failed
            ));
            continue;
        }
        if failed {
            // the residuals of a failure are the engine's, the cost is infinite
            let cost = problem.cost(std::slice::from_ref(&x)).unwrap()[0];
            if cost != f64::INFINITY {
                found.push(format!("{name} point {p}: the cost of a failure {cost}"));
            }
            continue;
        }
        let want = numbers(&point["residuals"]);
        if rows.values.len() != want.len() {
            found.push(format!(
                "{name} point {p}: {} residuals of {}",
                rows.values.len(),
                want.len()
            ));
            continue;
        }
        for (r, (got, want)) in rows.values.iter().zip(&want).enumerate() {
            // the underflow of the density of scipy, see `tests/residuals.rs`
            if name == "gap_objective_prior_unit" && r == rows.values.len() - 1 {
                continue;
            }
            if !close(*got, *want) {
                found.push(format!("{name} point {p} row {r}: {got} != {want}"));
            }
        }
        let cost = problem.cost(std::slice::from_ref(&x)).unwrap()[0];
        let want_cost = numbers(&serde_json::json!([point["cost"]]))[0];
        if name != "gap_objective_prior_unit" && !close(cost, want_cost) {
            found.push(format!("{name} point {p}: the cost {cost} != {want_cost}"));
        }
    }
    let evaluation = &case.problem()["evaluation"];
    if evaluation.get("error").is_none() {
        let x = numbers(&points[0]["x"]);
        match problem.evaluate(&x) {
            Err(error) => found.push(format!("{name}: the evaluation: {}", error.message)),
            Ok(mappings) => {
                let recorded = evaluation["mappings"].as_array().unwrap();
                if mappings.len() != recorded.len() {
                    found.push(format!(
                        "{name}: {} evaluated mappings of {}",
                        mappings.len(),
                        recorded.len()
                    ));
                }
                for (m, (got, want)) in mappings.iter().zip(recorded).enumerate() {
                    for (what, got, want) in [
                        ("prediction", &got.predictions, numbers(&want["prediction"])),
                        (
                            "residuals_weighted",
                            &got.weighted,
                            numbers(&want["residuals_weighted"]),
                        ),
                    ] {
                        for (i, (a, b)) in got.iter().zip(&want).enumerate() {
                            if !close(*a, *b) {
                                found.push(format!("{name} mapping {m} {what}[{i}]: {a} != {b}"));
                            }
                        }
                    }
                    let squares = |v: &[f64]| v.iter().map(|x| x * x).sum::<f64>();
                    let cost = 0.5
                        * (squares(&got.weighted) + got.scale.as_deref().map_or(0.0, squares))
                        - got.offset;
                    let want_cost = want["cost"].as_f64().unwrap();
                    if (cost - want_cost).abs() > 1e-12 * want_cost.abs().max(1.0) {
                        found.push(format!(
                            "{name} mapping {m}: the cost {cost} != {want_cost}"
                        ));
                    }
                }
            }
        }
    }
    found
}

#[test]
fn the_residual_vector_and_the_evaluation_are_the_ones_of_sbmlsim() {
    let mut found = Vec::new();
    for name in cases() {
        if matches!(fate(&name), Fate::Refused(_)) {
            continue;
        }
        found.extend(check(&name));
    }
    found.truncate(30);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// Whether two jacobians agree within `1e-6` of the largest magnitude of the recorded one, the
/// rule of the central differences of the record.
fn within_differences(got: &[f64], want: &[f64]) -> bool {
    let scale = want.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    got.len() == want.len()
        && got
            .iter()
            .zip(want)
            .all(|(a, b)| (a - b).abs() <= 1e-6 * scale)
}

#[test]
fn the_central_differences_at_the_recorded_step_are_the_ones_of_sbmlsim() {
    let mut found = Vec::new();
    for name in cases() {
        if matches!(fate(&name), Fate::Refused(_)) {
            continue;
        }
        let case = Case::read(&name);
        for (p, point) in case.problem()["points"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            if point["jacobian_of"] != "central_differences" || point["failed"] == true {
                continue;
            }
            let problem = problem_of(&case, 2).unwrap();
            let x = numbers(&point["x"]);
            let step = point["step"].as_f64().unwrap();
            let jacobian = problem
                .jacobian(&x, Some(step), JacobianOf::CentralDifferences)
                .unwrap();
            let want: Vec<f64> = point["jacobian"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(numbers)
                .collect();
            if jacobian.jacobian_of != "central_differences" || jacobian.step != step {
                found.push(format!(
                    "{name} point {p}: {} {}",
                    jacobian.jacobian_of, jacobian.step
                ));
            }
            if !within_differences(&jacobian.values, &want) {
                found.push(format!("{name} point {p}: the jacobian differs"));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn a_derived_value_of_the_host_is_the_one_of_sbmlsim() {
    let case = Case::read("gap_derived");
    let problem = problem_of(&case, 2).unwrap();
    let refused = problem
        .refused_jacobian()
        .expect("no sensitivities of a derived value");
    assert!(refused.contains("the host derives"), "{refused}");
    for point in case.problem()["points"].as_array().unwrap() {
        let x = numbers(&point["x"]);
        // the jacobian of the analyses without a step: the central differences of the
        // default step, the cube root of the relative tolerance, which python recorded
        let jacobian = problem.jacobian(&x, None, JacobianOf::Auto).unwrap();
        assert_eq!(jacobian.jacobian_of, "central_differences");
        assert_eq!(jacobian.step, point["step"].as_f64().unwrap());
        let want: Vec<f64> = point["jacobian"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(numbers)
            .collect();
        assert!(
            within_differences(&jacobian.values, &want),
            "{:?}",
            jacobian.values
        );
        let refused = problem
            .jacobian(&x, None, JacobianOf::Sensitivities)
            .unwrap_err();
        assert!(
            refused.message.contains("the host derives"),
            "{}",
            refused.message
        );
    }
}

#[test]
fn the_question_of_the_host_names_the_group_the_condition_and_the_parameter() {
    let case = Case::read("gap_derived");
    let document = case.document();
    let inputs = case.models();
    let built = build(&document, &inputs).unwrap();
    let asked: Arc<Mutex<Vec<DeriveQuestion>>> = Arc::default();
    let seen = Arc::clone(&asked);
    let problem = DocumentProblem::new(
        &document,
        &inputs,
        loaded(&built.cost),
        built.evaluation.as_ref().ok().map(loaded),
        Some(1),
        None,
        Some(Arc::new(move |question: &DeriveQuestion| {
            seen.lock().unwrap().push(question.clone());
            derive(question)
        })),
    )
    .unwrap();
    let x = numbers(&case.problem()["points"][1]["x"]);
    problem.residuals(std::slice::from_ref(&x)).unwrap();
    let questions = asked.lock().unwrap();
    let question = questions.last().unwrap();
    assert_eq!(question.points.len(), 1);
    let point = &question.points[0];
    assert_eq!(point.group, 0);
    assert_eq!(point.condition, built.cost.request.conditions[0].id);
    assert_eq!(point.targets, ["k"]);
    // the value of the external parameter by its id, at the point of its logarithmic scale
    let theta = libm::pow(10.0, x[0]);
    assert!((point.values["theta"] - theta).abs() <= 4.0 * f64::EPSILON * theta);
    assert!(
        !point
            .values
            .keys()
            .any(|id| id.starts_with("sbmlsim_observable"))
    );
}

#[test]
fn a_problem_which_derives_without_a_function_of_the_host_is_refused() {
    let case = Case::read("gap_derived");
    let document = case.document();
    let inputs = case.models();
    let built = build(&document, &inputs).unwrap();
    let error = DocumentProblem::new(
        &document,
        &inputs,
        loaded(&built.cost),
        None,
        Some(1),
        None,
        None,
    )
    .unwrap_err();
    assert!(error.message.contains("derive="), "{}", error.message);
}

#[test]
fn a_point_the_host_fails_to_derive_fails_its_evaluation() {
    let case = Case::read("gap_derived");
    let document = case.document();
    let inputs = case.models();
    let built = build(&document, &inputs).unwrap();
    let points = case.problem()["points"].as_array().unwrap();
    // the second point is theta 1.51, the first 1.2: the host fails above 1.4
    let failing = numbers(&points[1]["x"]);
    let problem = DocumentProblem::new(
        &document,
        &inputs,
        loaded(&built.cost),
        None,
        Some(1),
        None,
        Some(Arc::new(move |question: &DeriveQuestion| {
            let mut answer = derive(question)?;
            for point in &question.points {
                if point.values["theta"] > 1.4 {
                    answer.errors.push(HostDeriveError {
                        index: point.index,
                        message: "ValueError: the network failed".to_string(),
                    });
                }
            }
            Ok(answer)
        })),
    )
    .unwrap();
    let ok = numbers(&points[0]["x"]);
    let rows = problem.residuals(&[ok.clone(), failing.clone()]).unwrap();
    assert!(!rows[0].failed);
    assert!(rows[1].failed);
    let costs = problem.cost(&[ok, failing]).unwrap();
    assert!(costs[0].is_finite());
    assert_eq!(costs[1], f64::INFINITY);
}

#[test]
fn the_curves_of_a_report_run_over_the_output_of_the_simulation() {
    // a timecourse at the times of its data: the whole output of the simulation (51 steps of
    // the toy decay), through the predictions at the data within the integration, since the
    // integrator steps otherwise towards other output times
    for name in ["toy_decay", "gap_derived"] {
        let case = Case::read(name);
        let problem = problem_of(&case, 2).unwrap();
        let x = numbers(&case.problem()["points"][0]["x"]);
        let evaluation = problem.evaluate(&x).unwrap();
        let curves = problem.curves(&x).unwrap();
        let curve = &curves[0];
        assert!(curve.refused.is_none(), "{name}: {:?}", curve.refused);
        assert_eq!(curve.x.len(), 51, "{name}");
        let data = case.document().mappings[0].data.x.clone().unwrap();
        for (t, prediction) in data.iter().zip(&evaluation[0].simulated) {
            let at = curve.x.iter().position(|x| (x - t).abs() < 1e-12).unwrap();
            assert!(
                (curve.y[at] - prediction).abs() <= 1e-5 * prediction.abs(),
                "{name}: {} != {prediction}",
                curve.y[at]
            );
        }
    }
    // a curve over the points of a dimension: the prediction at every point
    let case = Case::read("scan_between");
    let problem = problem_of(&case, 2).unwrap();
    let x = numbers(&case.problem()["points"][0]["x"]);
    let curves = problem.curves(&x).unwrap();
    let curve = &curves[0];
    assert!(curve.refused.is_none(), "{:?}", curve.refused);
    let dimension = &problem.prepared().evaluation().unwrap().request.curves[0];
    let values = dimension.dimension.as_ref().unwrap().values.clone();
    assert_eq!(curve.x, values);
    assert_eq!(curve.y.len(), values.len());
    assert!(curve.y.iter().all(|y| y.is_finite()));
    // a value per simulation: its prediction at the x `NaN`
    let case = Case::read("kept_reductions");
    let problem = problem_of(&case, 2).unwrap();
    let x = numbers(&case.problem()["points"][0]["x"]);
    let evaluation = problem.evaluate(&x).unwrap();
    for (curve, evaluated) in problem.curves(&x).unwrap().iter().zip(&evaluation) {
        let mapping = &case.document().mappings[curve.mapping];
        if mapping.observation == sbmlsim_fitproblem::document::Observation::Scalar {
            assert!(curve.x[0].is_nan());
            assert_eq!(curve.y, evaluated.simulated[..1]);
        } else {
            assert!(curve.refused.is_some() || !curve.x.is_empty());
        }
    }
}

#[test]
fn a_subject_of_factors_of_one_is_the_simulation() {
    let case = Case::read("toy_decay");
    let problem = problem_of(&case, 1).unwrap();
    let x = numbers(&case.problem()["points"][1]["x"]);
    let values: Vec<f64> = x.iter().map(|v| libm::pow(10.0, *v)).collect();
    let evaluation = problem.evaluate(&x).unwrap();
    let (predictions, failed) = problem
        .subject_predictions(&values, &[("Vc".to_string(), 1.0)], None)
        .unwrap();
    assert!(!failed);
    for (a, b) in predictions[0].iter().zip(&evaluation[0].simulated) {
        assert!((a - b).abs() <= 1e-12 * b.abs(), "{a} != {b}");
    }
    let (scaled, _) = problem
        .subject_predictions(&values, &[("Vc".to_string(), 2.0)], None)
        .unwrap();
    assert!(
        scaled[0]
            .iter()
            .zip(&predictions[0])
            .skip(1)
            .all(|(a, b)| a != b)
    );
}

#[test]
fn every_answer_is_the_same_for_every_number_of_threads() {
    for name in ["gap_derived", "hctz_iv", "scan_between"] {
        let case = Case::read(name);
        let points: Vec<Vec<f64>> = case.problem()["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| numbers(&p["x"]))
            .collect();
        let answers: Vec<_> = [1, 2, 4]
            .into_iter()
            .map(|threads| {
                let problem = problem_of(&case, threads).unwrap();
                let residuals: Vec<Vec<u64>> = problem
                    .residuals(&points)
                    .unwrap()
                    .iter()
                    .map(|r| r.values.iter().map(|v| v.to_bits()).collect())
                    .collect();
                let jacobian: Vec<u64> = problem
                    .optimizer_jacobian(&points[0])
                    .unwrap()
                    .iter()
                    .map(|v| v.to_bits())
                    .collect();
                let curves: Vec<Vec<u64>> = problem
                    .curves(&points[0])
                    .unwrap()
                    .iter()
                    .map(|c| c.y.iter().map(|v| v.to_bits()).collect())
                    .collect();
                (residuals, jacobian, curves)
            })
            .collect();
        assert!(answers.windows(2).all(|w| w[0] == w[1]), "{name}");
    }
}

#[test]
fn a_derived_value_which_cannot_be_set_is_a_gap() {
    let case = Case::read("gap_derived");
    let inputs = case.models();
    let gaps = |document: &sbmlsim_fitproblem::FitProblem| -> Vec<(String, String)> {
        match build(document, &inputs) {
            Ok(_) => Vec::new(),
            Err(error) => error
                .gaps
                .iter()
                .map(|g| (g.code.clone(), g.message.clone()))
                .collect(),
        }
    };
    // a target which is no entity of the model
    let mut document = case.document();
    document.groups[0].derived = Some(vec!["nowhere".to_string()]);
    let found = gaps(&document);
    assert!(
        found
            .iter()
            .any(|(code, message)| code == "derived" && message.contains("'nowhere'")),
        "{found:?}"
    );
    // an external parameter without a derived value which reads it
    let mut document = case.document();
    document.groups[0].derived = None;
    let found = gaps(&document);
    assert!(
        found
            .iter()
            .any(|(code, message)| code == "parameter" && message.contains("'theta'")),
        "{found:?}"
    );
}

#[test]
fn a_fit_ask_tell_of_a_derived_value_is_refused() {
    let case = Case::read("gap_derived");
    let document = case.document();
    let built = build(&document, &case.models()).unwrap();
    let ids: Vec<String> = built.cost.models.iter().map(|m| m.id.clone()).collect();
    let opening =
        sbmlsim_fit::Opening::new(sbmlsim_fit::definition(&built.cost.request).unwrap(), &ids)
            .unwrap();
    let mut asking =
        sbmlsim_fit::Asking::open(opening, sbmlsim_fit::Settings::default(), Vec::new());
    let error = asking.ask().unwrap_err().to_string();
    assert!(error.contains("ask/tell"), "{error}");
}
