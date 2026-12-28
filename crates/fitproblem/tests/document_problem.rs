//! The problem of a document (`DocumentProblem`) answers what sbmlsim 0.57 recorded of the oracle
//! fixtures: the whole residual vector of the problem (the scale rows of a likelihood and the rows
//! of the priors in their places) and its cost at both recorded points of every case the planner
//! builds, within the rule of the residuals (4 units in the last place where the C library is
//! glibc, the relative `1e-7` with another C library, and `SAFETY` times the error of the engine's
//! integration of the field, its difference from the values at tolerances `1e4` times tighter,
//! since the engine starts its integrations with other steps than the record, `Case::rule`),
//! and the complete evaluation of every mapping at the first point (its predictions, its
//! weighted residuals and its cost); the jacobian of the data of the cases python recorded as
//! central differences is the one of the central differences of the engine at the recorded
//! step, within `1e-6` of its field and the rule of the residuals at both ends of the step over
//! the step.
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
use support::engine::{Rounding, TOY_RATE, close, loaded, observe};
use support::{Case, Fate, SAFETY, cases, fate};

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
    problem_of_document(case, case.document(), threads)
}

/// The problem of a case at tolerances of the integration `TIGHTER` times tighter, the values
/// the integrations converge to (`Case::converged_document`).
fn converged_problem_of(case: &Case, threads: usize) -> Result<DocumentProblem, String> {
    problem_of_document(case, case.converged_document(), threads)
}

fn problem_of_document(
    case: &Case,
    document: sbmlsim_fitproblem::FitProblem,
    threads: usize,
) -> Result<DocumentProblem, String> {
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
        None,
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
    let converged = converged_problem_of(&case, 2).unwrap();
    let rule = case.rule();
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
        let converged_rows = converged
            .residuals(std::slice::from_ref(&x))
            .unwrap()
            .remove(0);
        let rule_of_rows = rule.with_error(&rows.values, &converged_rows.values);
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
            if !close(*got, *want, rule_of_rows) {
                found.push(format!("{name} point {p} row {r}: {got} != {want}"));
            }
        }
        let cost = problem.cost(std::slice::from_ref(&x)).unwrap()[0];
        let converged_cost = converged.cost(std::slice::from_ref(&x)).unwrap()[0];
        let want_cost = numbers(&serde_json::json!([point["cost"]]))[0];
        let rule_of_cost = rule.with_error(&[cost], &[converged_cost]);
        if name != "gap_objective_prior_unit" && !close(cost, want_cost, rule_of_cost) {
            found.push(format!("{name} point {p}: the cost {cost} != {want_cost}"));
        }
    }
    let evaluation = &case.problem()["evaluation"];
    if evaluation.get("error").is_none() {
        let x = numbers(&points[0]["x"]);
        match problem.evaluate(&x) {
            Err(error) => found.push(format!("{name}: the evaluation: {}", error.message)),
            Ok(mappings) => {
                let converged = converged.evaluate(&x).unwrap();
                let recorded = evaluation["mappings"].as_array().unwrap();
                if mappings.len() != recorded.len() {
                    found.push(format!(
                        "{name}: {} evaluated mappings of {}",
                        mappings.len(),
                        recorded.len()
                    ));
                }
                for (m, ((got, want), tight)) in
                    mappings.iter().zip(recorded).zip(&converged).enumerate()
                {
                    for (what, got, tight, want) in [
                        (
                            "prediction",
                            &got.predictions,
                            &tight.predictions,
                            numbers(&want["prediction"]),
                        ),
                        (
                            "residuals_weighted",
                            &got.weighted,
                            &tight.weighted,
                            numbers(&want["residuals_weighted"]),
                        ),
                    ] {
                        let rule = rule.with_error(got, tight);
                        for (i, (a, b)) in got.iter().zip(&want).enumerate() {
                            if !close(*a, *b, rule) {
                                found.push(format!("{name} mapping {m} {what}[{i}]: {a} != {b}"));
                            }
                        }
                    }
                    let squares = |v: &[f64]| v.iter().map(|x| x * x).sum::<f64>();
                    let cost_of = |m: &sbmlsim_fitproblem::MappingEvaluation| {
                        0.5 * (squares(&m.weighted) + m.scale.as_deref().map_or(0.0, squares))
                            - m.offset
                    };
                    let cost = cost_of(got);
                    let want_cost = want["cost"].as_f64().unwrap();
                    // the sums of the squares in another order than python's
                    let share = match rule.rounding {
                        Rounding::Bits => 1e-12,
                        Rounding::Relative(share) => share,
                    };
                    let allowed = share * want_cost.abs().max(1.0)
                        + rule.with_error(&[cost], &[cost_of(tight)]).error;
                    if (cost - want_cost).abs() > allowed {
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

#[test]
fn prediction_batches_match_the_order_and_values_of_the_evaluation() {
    for name in cases() {
        if matches!(fate(&name), Fate::Refused(_)) {
            continue;
        }
        let case = Case::read(&name);
        let problem = problem_of(&case, 2).unwrap();
        let x = numbers(&case.problem()["points"][0]["x"]);
        let draw = problem.prepared().from_scale(&x);
        let scaled = problem.prepared().to_scale(&draw);
        let Ok(mappings) = problem.evaluate(&scaled) else {
            continue;
        };
        let expected: Vec<_> = mappings
            .iter()
            .flat_map(|m| &m.predictions)
            .map(|x| x.to_bits())
            .collect();
        let predictions = problem.draw_predictions(&[draw.clone(), draw]).unwrap();
        assert_eq!(predictions.len(), 2);
        for rows in predictions {
            assert!(!rows.failed, "{name}");
            assert_eq!(
                rows.values.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
                expected,
                "{name}"
            );
        }
    }
}

/// Whether two jacobians agree within `1e-6` of the largest magnitude of the recorded one, the
/// rule of the central differences of the record, and `rounding` more, the rule of the
/// residuals at both ends of the step over the step where the record does not hold to its bits.
fn within_differences(got: &[f64], want: &[f64], rounding: f64) -> bool {
    let scale = want.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    got.len() == want.len()
        && got
            .iter()
            .zip(want)
            .all(|(a, b)| (a - b).abs() <= 1e-6 * scale + rounding)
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
            // the rule of the residuals (`Case::rule`) at both ends of a step of at least `step`
            // (`step * max(|x|, 1)`), over twice the step: the rounding of another C library of
            // the largest residual, and the error of the integration of the residuals of the
            // point, whose steps differ from the record's
            let residuals_at = |problem: &DocumentProblem| {
                problem
                    .residuals(std::slice::from_ref(&x))
                    .unwrap()
                    .remove(0)
                    .values
            };
            let converged = converged_problem_of(&case, 2).unwrap();
            let rule = case
                .rule()
                .with_error(&residuals_at(&problem), &residuals_at(&converged));
            let largest = numbers(&point["residuals"]).iter().fold(0.0_f64, |m, v| {
                if v.is_finite() { m.max(v.abs()) } else { m }
            });
            let rounding = match rule.rounding {
                Rounding::Bits => 0.0,
                Rounding::Relative(share) => 2.0 * share * largest / step,
            } + 2.0 * rule.error / step;
            if !within_differences(&jacobian.values, &want, rounding) {
                let scale = want.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
                let largest = jacobian
                    .values
                    .iter()
                    .zip(&want)
                    .fold(0.0_f64, |m, (a, b)| m.max((a - b).abs()));
                found.push(format!(
                    "{name} point {p}: the jacobian differs by {largest:e}, allowed {:e}",
                    1e-6 * scale + rounding
                ));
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
            within_differences(&jacobian.values, &want, 0.0),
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
        None,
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
        None,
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

/// The curves of a report sbmlsim 0.57 drew (`testdata/fit/analyses/curves.json`, the `x_obs`
/// and `y_obs` of `residuals(x, complete_data=True)` at the first point of a record).
fn recorded_curves() -> serde_json::Value {
    let path = support::fixtures().join("analyses").join("curves.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The largest difference of two curves relative to the largest magnitude of the recorded one.
fn curve_difference(got: &[f64], want: &[f64]) -> f64 {
    let scale = want
        .iter()
        .filter(|v| v.is_finite())
        .fold(0.0_f64, |m, v| m.max(v.abs()))
        .max(f64::MIN_POSITIVE);
    got.iter()
        .zip(want)
        .map(|(a, b)| {
            if a.is_nan() && b.is_nan() {
                0.0
            } else {
                (a - b).abs() / scale
            }
        })
        .fold(0.0, f64::max)
}

#[test]
fn the_curves_of_a_report_are_the_ones_of_sbmlsim() {
    // the own output of the groups of python and of the engine is the same request, so the
    // rows are the same; the values agree within the integration, the engine of 0.57 against
    // the one of today: within `1e-6` of the field and `SAFETY` times the error of the engine's
    // integration of the curve, whose steps differ from the record's (`Rule`)
    const RTOL: f64 = 1e-6;
    let mut found = Vec::new();
    for case in recorded_curves()["cases"].as_array().unwrap() {
        let name = case["case"].as_str().unwrap();
        let problem = problem_of(&Case::read(name), 2).unwrap();
        let converged = converged_problem_of(&Case::read(name), 2).unwrap();
        let x = numbers(&case["x"]);
        let curves = problem.curves(&x).unwrap();
        let converged = converged.curves(&x).unwrap();
        let recorded = case["mappings"].as_array().unwrap();
        assert_eq!(curves.len(), recorded.len(), "{name}");
        for ((curve, want), tight) in curves.iter().zip(recorded).zip(&converged) {
            let key = want["key"].as_str().unwrap();
            if let Some(reason) = &curve.refused {
                found.push(format!("{name} {key}: refused, {reason}"));
                continue;
            }
            let (wx, wy) = (numbers(&want["x"]), numbers(&want["y"]));
            if curve.x.len() != wx.len() {
                found.push(format!(
                    "{name} {key}: {} points of {}",
                    curve.x.len(),
                    wx.len()
                ));
                continue;
            }
            let dx = curve_difference(&curve.x, &wx);
            let dy = curve_difference(&curve.y, &wy);
            // the error of the integration relative to the field of the converged curve, the
            // field of the record's within the error; a curve of the integrator's own steps
            // has the steps of the tighter integration, no grid in common, and needs none: its
            // steps start toward the end of the segment, where the first step of stock CVODES
            // was bounded as well, and are the record's
            let bits = |x: &[f64]| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
            let error = if bits(&tight.x) == bits(&curve.x) {
                curve_difference(&curve.y, &tight.y)
            } else {
                0.0
            };
            println!("{name} {key}: x {dx:e}, y {dy:e}");
            if dx > RTOL || dy > RTOL + SAFETY * error {
                found.push(format!("{name} {key}: x {dx:e}, y {dy:e} of the field"));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn a_curve_of_a_likelihood_over_a_dimension_is_drawn() {
    // two curves of a likelihood over a dimension, whose rows of the evaluation are twice
    // their measurements
    let case = Case::read("scan_between");
    let mut document = case.document();
    document.settings.objective = sbmlsim_fitproblem::document::Objective::Likelihood;
    let noise = &mut document.mappings[0].noise;
    noise.declared = true;
    noise.formula = "0.05".to_string();
    noise.distribution = sbmlsim_fit::NoiseKind::Laplace;
    let mut second = document.mappings[0].clone();
    second.id = format!("{}_2", second.id);
    document.mappings.push(second);
    document.groups[0].mappings.push(1);
    let inputs = case.models();
    let built = build(&document, &inputs).unwrap();
    let problem = DocumentProblem::new(
        &document,
        &inputs,
        loaded(&built.cost),
        built.evaluation.as_ref().ok().map(loaded),
        Some(1),
        None,
        None,
        None,
    )
    .unwrap();
    let x = numbers(&case.problem()["points"][0]["x"]);
    let curves = problem.curves(&x).unwrap();
    assert_eq!(curves.len(), 2);
    assert!(
        curves.iter().all(|c| c.refused.is_none() && c.x.len() == 3),
        "{curves:?}"
    );
    assert_eq!(curves[0].y, curves[1].y);
}

#[test]
fn a_curve_whose_own_output_the_model_of_the_fit_does_not_carry_is_refused() {
    // the data of the urine before the change of `Aurine * Aurine` at 24: its condition ends at
    // 12 and the model of the fit carries no expression of the change, which the own output of
    // the simulation reaches
    let case = Case::read("gap_change_value");
    let mut document = case.document();
    let mapping = &mut document.mappings[0];
    mapping.data.x = Some(vec![12.0]);
    mapping.data.y.truncate(1);
    mapping.weights.points.truncate(1);
    let inputs = case.models();
    let built = build(&document, &inputs).unwrap();
    let problem = DocumentProblem::new(
        &document,
        &inputs,
        loaded(&built.cost),
        built.evaluation.as_ref().ok().map(loaded),
        Some(1),
        None,
        None,
        None,
    )
    .unwrap();
    let x = numbers(&case.problem()["points"][0]["x"]);
    let curve = &problem.curves(&x).unwrap()[0];
    let reason = curve.refused.as_deref().expect("a refused curve");
    assert!(reason.contains("no expression"), "{reason}");
    assert!(curve.x.is_empty());
}

/// The predictions of subjects of `toy_decay` at a point, one per factor of `Vc`.
fn subjects(problem: &DocumentProblem, x: &[f64], factors: &[f64]) -> Vec<(Vec<Vec<f64>>, bool)> {
    let values: Vec<f64> = x.iter().map(|v| libm::pow(10.0, *v)).collect();
    let subjects: Vec<(Vec<f64>, Vec<f64>)> =
        factors.iter().map(|f| (values.clone(), vec![*f])).collect();
    problem
        .subject_predictions(&subjects, &["Vc".to_string()], None)
        .unwrap()
}

#[test]
fn subjects_are_one_batch_on_problems_prepared_once() {
    let case = Case::read("toy_decay");
    let problem = problem_of(&case, 1).unwrap();
    let x = numbers(&case.problem()["points"][1]["x"]);
    let evaluation = problem.evaluate(&x).unwrap();
    let answers = subjects(&problem, &x, &[1.0, 2.0, 0.5]);
    assert_eq!(answers.len(), 3);
    assert!(answers.iter().all(|(_, failed)| !failed));
    for (a, b) in answers[0].0[0].iter().zip(&evaluation[0].simulated) {
        assert!((a - b).abs() <= 1e-12 * b.abs(), "{a} != {b}");
    }
    assert!(
        answers[1].0[0]
            .iter()
            .zip(&answers[0].0[0])
            .skip(1)
            .all(|(a, b)| a != b)
    );
    assert_eq!(problem.subject_problems(), 1);
    // a second call of the same targets is the same batch on the same problems
    let again = subjects(&problem, &x, &[2.0]);
    assert_eq!(again[0].0, answers[1].0);
    assert_eq!(problem.subject_problems(), 1);
    // another set of mappings prepares problems of its own
    let values: Vec<f64> = x.iter().map(|v| libm::pow(10.0, *v)).collect();
    problem
        .subject_predictions(&[(values, vec![1.0])], &["Vc".to_string()], Some(&[0]))
        .unwrap();
    assert_eq!(problem.subject_problems(), 2);
}

#[test]
fn a_subject_of_no_targets_is_the_simulation_of_the_parameters() {
    // the typical subject, sbmlsim's predictions without factors: no factor to draw or to
    // correlate, the simulation of the values of the parameters
    let case = Case::read("toy_decay");
    let problem = problem_of(&case, 1).unwrap();
    let x = numbers(&case.problem()["points"][1]["x"]);
    let evaluation = problem.evaluate(&x).unwrap();
    let values: Vec<f64> = x.iter().map(|v| libm::pow(10.0, *v)).collect();
    let answers = problem
        .subject_predictions(&[(values, Vec::new())], &[], None)
        .unwrap();
    assert_eq!(answers.len(), 1);
    assert!(!answers[0].1);
    for (a, b) in answers[0].0[0].iter().zip(&evaluation[0].simulated) {
        assert!((a - b).abs() <= 1e-12 * b.abs(), "{a} != {b}");
    }
}

#[test]
fn a_factor_of_a_target_one_model_sets_reaches_the_conditions_of_every_model() {
    // `two_models` with the simulation of the group of `m2` setting `ka` before its
    // initialization and the one of `m` not: the factor of a subject is set in every condition,
    // so every model of the evaluation holds it, the factor times the value of the simulation
    // in the one and times the value of the model in the other, and a factor of one is the
    // typical subject
    let case = Case::read("two_models");
    let from = "\"ke\": {\n          \"value\": 0.4,\n          \"unit\": \"1 / hour\"\n         }";
    let to = "\"ke\": {\n          \"value\": 0.4,\n          \"unit\": \"1 / hour\"\n         }, \
              \"ka\": {\"value\": 2.0, \"unit\": \"1 / hour\"}";
    let document = case.document_replaced(from, to);
    assert!(
        serde_json::to_string(&document.groups[1])
            .unwrap()
            .contains("\"ka\""),
        "the replacement reached the group of m2"
    );
    let inputs = case.models();
    let built = build(&document, &inputs).unwrap();
    let evaluation = built.evaluation.as_ref().ok().map(loaded);
    let problem = DocumentProblem::new(
        &document,
        &inputs,
        loaded(&built.cost),
        evaluation,
        Some(1),
        None,
        None,
        None,
    )
    .unwrap();
    let x = numbers(&case.problem()["points"][0]["x"]);
    let targets = ["ka".to_string()];
    let answers = problem
        .subject_predictions(
            &[(x.clone(), vec![1.0]), (x.clone(), vec![1.5])],
            &targets,
            None,
        )
        .unwrap();
    assert!(!answers[0].1 && !answers[1].1);
    let evaluated = problem.evaluate(&x).unwrap();
    let mut moved = 0;
    for e in &evaluated {
        let (typical, scaled) = (&answers[0].0[e.mapping], &answers[1].0[e.mapping]);
        for (a, b) in typical.iter().zip(&e.simulated) {
            assert!(
                (a - b).abs() <= 1e-12 * b.abs(),
                "mapping {}: {a} != {b}",
                e.mapping
            );
        }
        if typical != scaled {
            moved += 1;
        }
    }
    assert_eq!(
        moved,
        evaluated.len(),
        "the factor of ka moves every mapping"
    );
}

#[test]
fn a_factor_of_an_amount_scales_the_concentration_a_simulation_sets() {
    // `two_models` with the simulation of the group of `m2` setting the concentration `[C]`
    // before its initialization: a factor of the species `C` scales that value, and the subject
    // of a factor of one is the typical subject, where a parameter of the request of `C` would
    // set its amount of the model over it
    let case = Case::read("two_models");
    let from = "\"ke\": {\n          \"value\": 0.4,\n          \"unit\": \"1 / hour\"\n         }";
    let to = "\"ke\": {\n          \"value\": 0.4,\n          \"unit\": \"1 / hour\"\n         }, \
              \"[C]\": {\"value\": 0.5, \"unit\": \"milligram / litre\"}";
    let document = case.document_replaced(from, to);
    let inputs = case.models();
    let built = build(&document, &inputs).unwrap();
    let evaluation = built.evaluation.as_ref().ok().map(loaded);
    let problem = DocumentProblem::new(
        &document,
        &inputs,
        loaded(&built.cost),
        evaluation,
        Some(1),
        None,
        None,
        None,
    )
    .unwrap();
    let x = numbers(&case.problem()["points"][0]["x"]);
    let answers = problem
        .subject_predictions(&[(x.clone(), vec![1.0])], &["C".to_string()], None)
        .unwrap();
    assert!(!answers[0].1);
    for e in problem.evaluate(&x).unwrap() {
        for (a, b) in answers[0].0[e.mapping].iter().zip(&e.simulated) {
            assert!(
                (a - b).abs() <= 1e-12 * b.abs(),
                "mapping {}: {a} != {b}",
                e.mapping
            );
        }
    }
}

#[test]
fn the_predictions_of_some_mappings_are_the_ones_of_the_evaluation() {
    // the predictions of a subset of the mappings simulate only the conditions their curves
    // read, at the values the evaluation sets: the simulated values of the evaluation bitwise
    for name in ["hctz_pk", "toy_decay", "scan_between"] {
        let case = Case::read(name);
        let problem = problem_of(&case, 2).unwrap();
        let x = numbers(&case.problem()["points"][0]["x"]);
        let evaluation = problem.evaluate(&x).unwrap();
        let chosen = evaluation[0].mapping;
        let (predictions, failed) = problem.predictions(&x, &[chosen]).unwrap();
        assert!(!failed, "{name}");
        assert_eq!(
            predictions[chosen]
                .iter()
                .map(|v| v.to_bits())
                .collect::<Vec<_>>(),
            evaluation[0]
                .simulated
                .iter()
                .map(|v| v.to_bits())
                .collect::<Vec<_>>(),
            "{name}"
        );
        // a mapping which is not chosen is not predicted
        for (k, values) in predictions.iter().enumerate() {
            if k != chosen {
                assert!(values.iter().all(|v| v.is_nan()), "{name}: mapping {k}");
            }
        }
    }
}

#[test]
fn every_answer_is_the_same_for_every_number_of_threads() {
    for name in ["gap_derived", "hctz_iv", "scan_between", "toy_decay"] {
        let case = Case::read(name);
        let points: Vec<Vec<f64>> = case.problem()["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| numbers(&p["x"]))
            .collect();
        let bits = |values: &[f64]| -> Vec<u64> { values.iter().map(|v| v.to_bits()).collect() };
        let answers: Vec<_> = [1, 2, 4]
            .into_iter()
            .map(|threads| {
                let problem = problem_of(&case, threads).unwrap();
                let residuals: Vec<Vec<u64>> = problem
                    .residuals(&points)
                    .unwrap()
                    .iter()
                    .map(|r| bits(&r.values))
                    .collect();
                let optimizer = bits(&problem.optimizer_jacobian(&points[0]).unwrap());
                let jacobian = bits(
                    &problem
                        .jacobian(&points[0], None, JacobianOf::Auto)
                        .unwrap()
                        .values,
                );
                let evaluation: Vec<Vec<u64>> = problem
                    .evaluate(&points[0])
                    .unwrap()
                    .iter()
                    .flat_map(|m| [bits(&m.predictions), bits(&m.simulated), bits(&m.weighted)])
                    .collect();
                let curves: Vec<Vec<u64>> = problem
                    .curves(&points[0])
                    .unwrap()
                    .iter()
                    .map(|c| bits(&c.y))
                    .collect();
                let subjects: Vec<Vec<u64>> = if name == "toy_decay" {
                    subjects(&problem, &points[1], &[1.0, 2.0])
                        .iter()
                        .map(|(p, _)| bits(&p[0]))
                        .collect()
                } else {
                    Vec::new()
                };
                (residuals, optimizer, jacobian, evaluation, curves, subjects)
            })
            .collect();
        assert!(answers.windows(2).all(|w| w[0] == w[1]), "{name}");
    }
}

#[test]
fn a_problem_derives_and_observes_at_once() {
    // the Custom `peak` of `gap_observable_custom` with the rate `ke` a function of the host of
    // its volume `V`, the parameter of the fit
    let case = Case::read("gap_observable_custom");
    let mut document = case.document();
    document.groups[0].derived = Some(vec!["ke".to_string()]);
    let inputs = case.models();
    let built = build(&document, &inputs).unwrap();
    let derived: Arc<Mutex<usize>> = Arc::default();
    let counted = Arc::clone(&derived);
    let problem = DocumentProblem::new(
        &document,
        &inputs,
        loaded(&built.cost),
        built.evaluation.as_ref().ok().map(loaded),
        Some(2),
        Some(Arc::new(observe)),
        Some(Arc::new(move |question: &DeriveQuestion| {
            *counted.lock().unwrap() += question.points.len();
            Ok(HostDerived {
                values: question
                    .points
                    .iter()
                    .map(|p| vec![0.02 * p.values["V"]])
                    .collect(),
                errors: Vec::new(),
            })
        })),
        None,
    )
    .unwrap();
    let plain = problem_of(&case, 2).unwrap();
    // the second point, the first is the optimum of the data
    let x = numbers(&case.problem()["points"][1]["x"]);
    let derived_rows = problem
        .residuals(std::slice::from_ref(&x))
        .unwrap()
        .remove(0);
    let plain_rows = plain.residuals(std::slice::from_ref(&x)).unwrap().remove(0);
    assert!(!derived_rows.failed);
    assert!(derived_rows.values.iter().all(|v| v.is_finite()));
    assert_ne!(derived_rows.values, plain_rows.values);
    assert!(*derived.lock().unwrap() > 0);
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
    // a target which a parameter of the fit writes in the group, and one which a change of
    // the simulation sets after the start
    let change = Case::read("change_form");
    let change_inputs = change.models();
    let gaps_of = |document: &sbmlsim_fitproblem::FitProblem,
                   inputs: &[sbmlsim_fitproblem::ModelInput]|
     -> Vec<(String, String)> {
        build(document, inputs)
            .err()
            .map(|error| {
                error
                    .gaps
                    .iter()
                    .map(|g| (g.code.clone(), g.message.clone()))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut document = change.document();
    document.groups[0].derived = Some(vec!["ke".to_string()]);
    let found = gaps_of(&document, &change_inputs);
    assert!(
        found.iter().any(|(code, message)| code == "derived"
            && message.contains("which the parameter 'ke' writes")),
        "{found:?}"
    );
    let mut document = change.document();
    document.groups[0].derived = Some(vec!["Aurine".to_string()]);
    let found = gaps_of(&document, &change_inputs);
    assert!(
        found.iter().any(|(code, message)| code == "derived"
            && message.contains("which a change of its simulation sets at the time 24")),
        "{found:?}"
    );
    // a target which the simulation sets before the initialization
    let noise = Case::read("likelihood_noise_parameter");
    let mut document = noise.document();
    document.groups[0].derived = Some(vec!["alpha".to_string()]);
    let found = gaps_of(&document, &noise.models());
    assert!(
        found.iter().any(|(code, message)| code == "derived"
            && message.contains("the derived change would replace that change")),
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

#[test]
fn the_curves_of_an_evaluation_which_is_no_request_are_the_ones_of_the_training_data() {
    // the validation mapping `fm_at` of `kept_reductions` at a time of a value per simulation, which
    // no curve of a request carries: every training mapping keeps its curve, from the request
    // of the cost, and the validation mapping is refused with the reason of the evaluation
    let case = Case::read("kept_reductions");
    let mut document = case.document();
    let at = document
        .mappings
        .iter()
        .position(|m| m.mapping == "fm_at")
        .unwrap();
    document.mappings[at].kind = sbmlsim_fitproblem::document::Kind::Validation;
    let mut text = serde_json::to_value(&document).unwrap();
    text["groups"][0]["scan"]["observables"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .filter(|o| o["id"] == "urine_at")
        .for_each(|o| o["formula"] = serde_json::json!("at(Aurine, pk.tmax)"));
    let document: sbmlsim_fitproblem::FitProblem = serde_json::from_value(text).unwrap();
    let inputs = case.models();
    let built = build(&document, &inputs).unwrap();
    assert!(built.evaluation.is_err(), "the evaluation is a request");
    let problem = DocumentProblem::new(
        &document,
        &inputs,
        loaded(&built.cost),
        None,
        Some(1),
        None,
        None,
        None,
    )
    .unwrap();
    let x = numbers(&case.problem()["points"][0]["x"]);
    let curves = problem.curves(&x).unwrap();
    assert_eq!(curves.len(), document.mappings.len());
    // the curves of the training data are the ones of the record, which has every mapping
    let recorded = recorded_curves()["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["case"] == "kept_reductions")
        .unwrap()["mappings"]
        .clone();
    for (k, curve) in curves.iter().enumerate() {
        if k == at {
            let reason = curve
                .refused
                .as_deref()
                .expect("a refused validation curve");
            assert!(reason.contains("the evaluation is no request"), "{reason}");
            continue;
        }
        assert!(curve.refused.is_none(), "{k}: {:?}", curve.refused);
        assert_eq!(curve.y, numbers(&recorded[k]["y"]), "{k}");
    }
}

/// The runs of `indices` of a fit of a document are the runs of the whole fit: every one keeps
/// its start and, of an evolution, its stream, and `on_run` names it by its index; a request,
/// which numbers its runs by its starts, refuses them, and so does the check of the options.
#[test]
fn the_runs_of_some_indices_are_the_runs_of_the_whole_fit() {
    use sbmlsim_fitproblem::{FitOptions, Options, build_with, check_fit_options};
    let case = Case::read("toy_decay");
    let problem = problem_of(&case, 2).unwrap();
    let options =
        |value: serde_json::Value| -> FitOptions { serde_json::from_value(value).unwrap() };
    let runs_of = |fit: &sbmlsim_fitproblem::native::DocumentFit| -> Vec<serde_json::Value> {
        fit.fit
            .runs
            .iter()
            .map(|run| {
                let mut run = serde_json::to_value(run).unwrap();
                run.as_object_mut().unwrap().remove("seconds");
                run
            })
            .collect()
    };
    for algorithm in [
        serde_json::json!({"seed": 3, "size": 3}),
        serde_json::json!({
            "seed": 3, "size": 3, "algorithm": "DIFFERENTIAL_EVOLUTION",
            "arguments": {"maxiter": 3}
        }),
    ] {
        let stop = sbmlsim_fit::Stop::new();
        let whole = problem
            .fit(&options(algorithm.clone()), &stop, None, None)
            .unwrap();
        let mut some = algorithm.clone();
        some["indices"] = serde_json::json!([0, 2]);
        let reported = Mutex::new(Vec::new());
        let report =
            |index: usize, _: &sbmlsim_fit::RunAnswer| reported.lock().unwrap().push(index);
        let part = problem
            .fit(&options(some.clone()), &stop, Some(&report), None)
            .unwrap();
        let whole = runs_of(&whole);
        // the runs differ, so a run numbered by its position would be another run
        assert_ne!(whole[1], whole[2], "{algorithm}");
        assert_eq!(
            runs_of(&part),
            vec![whole[0].clone(), whole[2].clone()],
            "{algorithm}"
        );
        let mut reported = reported.into_inner().unwrap();
        reported.sort_unstable();
        assert_eq!(reported, vec![0, 2]);
        let refused = build_with(
            &case.document(),
            &case.models(),
            &Options {
                fit: Some(options(some)),
                ..Options::default()
            },
        )
        .unwrap_err();
        assert!(refused.message.contains("'indices'"), "{}", refused.message);
    }
    for (indices, words) in [
        (serde_json::json!([3]), "the run 3"),
        (serde_json::json!([1, 1]), "increasing"),
        (serde_json::json!([]), "selects no run"),
    ] {
        let given = options(serde_json::json!({"seed": 3, "size": 3, "indices": indices}));
        let message = check_fit_options(&given).unwrap_err().message;
        assert!(message.contains(words), "{message}");
        let stop = sbmlsim_fit::Stop::new();
        assert!(problem.fit(&given, &stop, None, None).is_err());
    }
    let lm = options(serde_json::json!({"seed": 1, "arguments": {"method": "lm"}}));
    assert!(
        check_fit_options(&lm)
            .unwrap_err()
            .message
            .contains("'method'")
    );
    let polish = options(serde_json::json!({
        "seed": 1, "algorithm": "DIFFERENTIAL_EVOLUTION", "arguments": {"polish": true}
    }));
    assert!(
        check_fit_options(&polish)
            .unwrap_err()
            .message
            .contains("'polish'")
    );
    check_fit_options(&options(
        serde_json::json!({"seed": 1, "arguments": {"x_scale": "jac"}}),
    ))
    .unwrap();
}

/// An error of one run fails that run alone: a function of the host which fails at the first
/// evaluation of the first run (one thread, the runs in their order) fails it with its message,
/// reported with its index and its start, and the other runs go on to the optimum, which is
/// the best of them; a fit whose every run fails answers with them and refuses the analyses
/// of an optimum it has not.
#[test]
fn a_run_whose_host_fails_fails_alone_and_the_others_go_on() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use sbmlsim_fitproblem::FitOptions;
    let case = Case::read("gap_derived");
    let document = case.document();
    let inputs = case.models();
    let built = build(&document, &inputs).unwrap();
    let armed = Arc::new(AtomicBool::new(false));
    let failures = Arc::new(AtomicUsize::new(0));
    let always = Arc::new(AtomicBool::new(false));
    let (armed_host, failures_host, always_host) = (
        Arc::clone(&armed),
        Arc::clone(&failures),
        Arc::clone(&always),
    );
    let problem = DocumentProblem::new(
        &document,
        &inputs,
        loaded(&built.cost),
        built.evaluation.as_ref().ok().map(loaded),
        Some(1),
        None,
        Some(Arc::new(move |question: &DeriveQuestion| {
            if always_host.load(Ordering::SeqCst) || armed_host.swap(false, Ordering::SeqCst) {
                failures_host.fetch_add(1, Ordering::SeqCst);
                return Err("the hook of the test raised".to_string());
            }
            derive(question)
        })),
        None,
    )
    .unwrap();
    let options: FitOptions =
        serde_json::from_value(serde_json::json!({"seed": 3, "size": 3})).unwrap();
    let reported = Mutex::new(Vec::new());
    let report = |index: usize, run: &sbmlsim_fit::RunAnswer| {
        reported.lock().unwrap().push((index, run.status.clone()));
    };
    armed.store(true, Ordering::SeqCst);
    let stop = sbmlsim_fit::Stop::new();
    let fit = problem.fit(&options, &stop, Some(&report), None).unwrap();
    assert_eq!(failures.load(Ordering::SeqCst), 1);
    let failed = &fit.fit.runs[0];
    assert_eq!(failed.status, sbmlsim_fit::FAILED_RUN);
    assert!(failed.cost.is_infinite());
    assert_eq!(failed.values, failed.start);
    let message = failed.message.as_deref().unwrap();
    assert!(message.contains("the hook of the test raised"), "{message}");
    assert!(
        fit.fit.runs[1..]
            .iter()
            .all(|run| run.status != sbmlsim_fit::FAILED_RUN)
    );
    assert!(fit.fit.runs[1..].iter().all(|run| run.message.is_none()));
    assert!(fit.fit.cost.is_finite());
    let mut reported = reported.into_inner().unwrap();
    reported.sort();
    assert_eq!(reported[0], (0, sbmlsim_fit::FAILED_RUN.to_string()));
    assert_eq!(reported.len(), 3);
    // every run fails: the fit answers with its runs, and an optimum it has not is no analysis
    always.store(true, Ordering::SeqCst);
    let fit = problem.fit(&options, &stop, None, None).unwrap();
    assert_eq!(fit.fit.status, sbmlsim_fit::FAILED_RUN);
    assert!(fit.fit.cost.is_infinite());
    assert!(
        fit.fit
            .runs
            .iter()
            .all(|run| run.status == sbmlsim_fit::FAILED_RUN)
    );
    let analyses: sbmlsim_fitproblem::analyses::AnalysisRequest =
        serde_json::from_value(serde_json::json!({"metrics": true})).unwrap();
    assert!(problem.fit(&options, &stop, None, Some(&analyses)).is_err());
}

#[test]
fn a_parameter_scale_which_is_no_scale_of_sbmlsim_is_refused() {
    // a misspelt scale would otherwise draw the starts of a logarithmic default silently
    let case = Case::read("toy_decay");
    let mut text = serde_json::to_value(case.document()).unwrap();
    for scale in ["LINEAR", "LOG", "LOG10"] {
        text["settings"]["parameter_scale"] = serde_json::json!(scale);
        let document: sbmlsim_fitproblem::FitProblem =
            serde_json::from_value(text.clone()).unwrap();
        assert_eq!(document.settings.parameter_scale.name(), scale);
    }
    for scale in ["LOGG", "log10", "Linear"] {
        text["settings"]["parameter_scale"] = serde_json::json!(scale);
        let refusal = serde_json::from_value::<sbmlsim_fitproblem::FitProblem>(text.clone())
            .unwrap_err()
            .to_string();
        assert!(
            refusal.contains(&format!("unknown variant `{scale}`"))
                && refusal.contains("`LINEAR`, `LOG`, `LOG10`"),
            "{refusal}"
        );
    }
}

#[test]
fn a_document_with_variable_step_size_is_refused() {
    // removed in 0.59.0: nothing read it, the output of a simulation is the one of its plan
    let case = Case::read("toy_decay");
    let mut text = serde_json::to_value(case.document()).unwrap();
    assert!(text["settings"].get("variable_step_size").is_none());
    for value in [true, false] {
        text["settings"]["variable_step_size"] = serde_json::json!(value);
        let refusal = serde_json::from_value::<sbmlsim_fitproblem::FitProblem>(text.clone())
            .unwrap_err()
            .to_string();
        assert!(
            refusal.contains("unknown field `variable_step_size`"),
            "{refusal}"
        );
    }
}

/// The models of `toy_decay` with the initial concentration of `A` drawn from
/// `uniform(0.9, 1.1)` of distrib.
fn drawing_toy(case: &Case) -> Vec<sbmlsim_fitproblem::ModelInput> {
    let draw = r#"<listOfInitialAssignments><initialAssignment symbol="A"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/distrib/uniform">uniform</csymbol><cn>0.9</cn><cn>1.1</cn></apply></math></initialAssignment></listOfInitialAssignments>
    <listOfReactions>"#;
    let sbml = case
        .sbml()
        .into_iter()
        .map(|(id, text)| (id, text.replacen("<listOfReactions>", draw, 1)))
        .collect();
    support::compiled(sbml)
}

#[test]
fn a_document_problem_of_draws_draws_from_its_draw_seed() {
    let case = Case::read("toy_decay");
    let document = case.document();
    let inputs = drawing_toy(&case);
    let built = build(&document, &inputs).unwrap();
    let problem = |draw_seed: Option<u64>| {
        DocumentProblem::new(
            &document,
            &inputs,
            loaded(&built.cost),
            built.evaluation.as_ref().ok().map(loaded),
            Some(1),
            None,
            None,
            draw_seed,
        )
    };
    // without a seed of the draws it is refused, naming the draw and the seed
    let error = problem(None).unwrap_err();
    assert!(
        error.message.contains("A__0") && error.message.contains("draw_seed"),
        "{}",
        error.message
    );
    // a seed of the draws gives one cost, and another seed another one
    let x = vec![vec![TOY_RATE]];
    let seven = problem(Some(7)).unwrap().cost(&x).unwrap();
    assert_eq!(seven, problem(Some(7)).unwrap().cost(&x).unwrap());
    assert_ne!(seven, problem(Some(8)).unwrap().cost(&x).unwrap());
}

/// `likelihood_gsd` with an estimated scale `s` in its noise, `sqrt(sd^2 + s^2)`, which makes
/// the scale of the noise a column per row of `sd`, and a twin of its experiment
/// `TwinStudy` under the key `twin_key`, whose `sd` are twice the ones of the experiment.
fn twin_noise_columns(case: &Case, twin_key: &str) -> sbmlsim_fitproblem::FitProblem {
    let mut text = serde_json::to_value(case.document()).unwrap();
    let noise = &mut text["mappings"][0]["noise"];
    noise["declared"] = serde_json::json!(true);
    noise["formula"] = serde_json::json!("sqrt(sd^2 + s^2)");
    noise["parameters"] = serde_json::json!([{
        "id": "s", "value": 0.1, "estimate": true, "lower": 0.001, "upper": 10.0,
        "scale": "log10"
    }]);
    let mut group = text["groups"][0].clone();
    group["id"] = serde_json::json!(format!("TwinStudy|{twin_key}"));
    group["experiment"] = serde_json::json!("TwinStudy");
    group["mappings"] = serde_json::json!([1]);
    let mut twin = text["mappings"][0].clone();
    twin["id"] = serde_json::json!(format!("TwinStudy.{twin_key}"));
    twin["experiment"] = serde_json::json!("TwinStudy");
    twin["mapping"] = serde_json::json!(twin_key);
    twin["group"] = serde_json::json!(1);
    for row in twin["noise"]["placeholder_values"].as_array_mut().unwrap() {
        row[0] = serde_json::json!(2.0 * row[0].as_f64().unwrap());
    }
    text["groups"].as_array_mut().unwrap().push(group);
    text["mappings"].as_array_mut().unwrap().push(twin);
    serde_json::from_value(text).unwrap()
}

#[test]
fn mappings_of_one_key_in_two_experiments_have_noise_columns_of_their_own() {
    // the columns of the model of the fit are named by the key of a mapping, which two
    // experiments may share: each of two mappings `fm_gmean` reads the scale of its own noise,
    // as it does under keys of their own, and not the one of the other mapping of its key
    let case = Case::read("likelihood_gsd");
    let inputs = case.models();
    let x = [1.0, -1.0];
    let evaluated = |twin_key: &str| -> Vec<Vec<f64>> {
        let document = twin_noise_columns(&case, twin_key);
        let built = build(&document, &inputs).unwrap();
        let problem = DocumentProblem::new(
            &document,
            &inputs,
            loaded(&built.cost),
            built.evaluation.as_ref().ok().map(loaded),
            Some(1),
            None,
            None,
            None,
        )
        .unwrap();
        problem
            .evaluate(&x)
            .unwrap()
            .into_iter()
            .map(|mapping| mapping.weighted)
            .collect()
    };
    let own = evaluated("fm_twin");
    let shared = evaluated("fm_gmean");
    // the twin has twice the `sd`, so other residuals than the experiment
    assert_ne!(own[0], own[1]);
    for (a, b) in own.iter().flatten().zip(shared.iter().flatten()) {
        assert!(close(*a, *b, case.rule()), "{own:?} != {shared:?}");
    }
}
