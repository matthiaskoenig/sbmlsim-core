//! The seeded fits of the oracle fixtures (`hctz_pk`, `toy_decay`) in the engine: the starts of
//! the seed are the ones sbmlsim 0.57 drew, bit for bit, and the optima of the trust region and
//! of the differential evolution from them are scipy's within the tolerances of the optimizer.
//!
//! The criterion of every fit, the record of scipy against the fit of the engine:
//!
//! - `toy_decay` (`lsq_linear`), converged at its gradient and of one parameter the data
//!   determines: every run, its cost within `ftol` relative and its parameter within `xtol`
//!   relative.
//! - `hctz_pk` (`lsq_linear`, `lsq_soft_l1`, `lsq_cauchy`, `lsq_arctan`): the runs end on a
//!   ridge of the cost (`Ka_dis_hctz * GU__HCTZABS_k` is what the data constrains), where a run
//!   stops depends on its steps, so the cost alone is compared, within [`RIDGE`] relative, the
//!   spread of the costs of scipy's own runs on the ridge: the best run of the fit against the
//!   best run of scipy, and the run of the first start against scipy's run of that start. The
//!   run of the second start takes a step of `GU__HCTZABS_k` whose direction is the noise of
//!   the integration (the column of that parameter in the jacobian of its second iteration is a
//!   change of `2e-6` of a cost of 271.7, of which the residuals of two points `2e-11` apart
//!   differ by `7e-7`), so it is no comparison of the optimizers and is only reported.
//! - `hctz_pk` (`de_polish`): a differential evolution draws from the streams of sbmlsim-core
//!   and not from numpy, so its trajectory is not scipy's: its polished optimum is on the same
//!   ridge, its cost within [`RIDGE`] of the record.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use serde_json::{Map, Value};

use sbmlsim_fitproblem::document::Loss;
use sbmlsim_fitproblem::{FitAlgorithm, FitOptions, Options, Sampling, build_with};
use support::Case;
use support::engine::loaded;

/// The spread of the costs scipy's runs of one fit of `hctz_pk` reach on its ridge relative to
/// their cost: the two runs of `lsq_cauchy` end at 11.6043 and 11.5929, 9.8e-4 apart.
const RIDGE: f64 = 1e-3;

/// The loss of the settings of a recorded fit.
fn loss_of(settings: &Value) -> Loss {
    serde_json::from_value(settings["loss_function"].clone()).unwrap()
}

/// The arguments of scipy of a recorded run, without the seed of a run of scipy, whose
/// evolution draws from the seed of the fit.
fn arguments_of(run: &Value) -> Map<String, Value> {
    let mut arguments = run["arguments"].as_object().unwrap().clone();
    arguments.remove("rng");
    arguments
}

/// The answers of every recorded fit of a case, with the record.
fn fits_of(name: &str) -> Vec<(String, Value, Value)> {
    let case = Case::read(name);
    let mut answers = Vec::new();
    for fit in case.record["fits"].as_array().unwrap() {
        let mut document = case.document();
        document.settings.loss_function = loss_of(&fit["settings"]);
        let algorithm: FitAlgorithm = serde_json::from_value(fit["algorithm"].clone()).unwrap();
        let runs = fit["runs"].as_array().unwrap();
        let options = FitOptions {
            algorithm,
            size: runs.len(),
            seed: fit["seed"].as_u64().unwrap(),
            sampling: Sampling::LoguniformLhs,
            min_bound: sbmlsim_fitproblem::MIN_BOUND,
            max_seconds: None,
            arguments: arguments_of(&runs[0]),
        };
        let built = build_with(&document, &case.models(), &Options { fit: Some(options) }).unwrap();
        // the starts of the seed are the ones of sbmlsim, which every run records
        if algorithm == FitAlgorithm::LeastSquare {
            for (k, run) in runs.iter().enumerate() {
                let start: Vec<f64> = serde_json::from_value(run["start"].clone()).unwrap();
                assert_eq!(
                    built.cost.request.starts[k], start,
                    "{name} {}: the start {k}",
                    fit["name"]
                );
            }
        }
        let answer = sbmlsim_fit::fit_models(
            &built.cost.request,
            loaded(&built.cost),
            None,
            &sbmlsim_fit::Stop::new(),
        )
        .unwrap();
        answers.push((
            fit["name"].as_str().unwrap().to_string(),
            fit.clone(),
            serde_json::to_value(&answer).unwrap(),
        ));
    }
    answers
}

/// The relative difference of two numbers.
fn relative(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

#[test]
fn the_optimum_of_the_decay_is_the_one_of_scipy() {
    for (name, fit, answer) in fits_of("toy_decay") {
        for (k, (run, got)) in fit["runs"]
            .as_array()
            .unwrap()
            .iter()
            .zip(answer["runs"].as_array().unwrap())
            .enumerate()
        {
            let ftol = run["arguments"]["ftol"].as_f64().unwrap();
            let xtol = run["arguments"]["xtol"].as_f64().unwrap();
            let cost = run["cost"].as_f64().unwrap();
            let x = run["x"][0].as_f64().unwrap();
            let got_cost = got["cost"].as_f64().unwrap();
            let got_x = got["values"][0].as_f64().unwrap();
            println!(
                "toy_decay {name} run {k}: cost {got_cost} (scipy {cost}, {:.1e}), x {got_x} \
                 (scipy {x}, {:.1e}), {} evaluations (scipy {}), {}",
                relative(got_cost, cost),
                relative(got_x, x),
                got["evaluations"],
                run["nfev"],
                got["status"]
            );
            assert!(relative(got_cost, cost) <= ftol, "{name} run {k}: the cost");
            assert!(relative(got_x, x) <= xtol, "{name} run {k}: the parameter");
        }
    }
}

#[test]
fn the_optima_of_the_ridge_of_hctz_are_the_ones_of_scipy() {
    for (name, fit, answer) in fits_of("hctz_pk") {
        let runs = fit["runs"].as_array().unwrap();
        let got = answer["runs"].as_array().unwrap();
        for (k, (run, got)) in runs.iter().zip(got).enumerate() {
            let cost = run["cost"].as_f64().unwrap();
            let got_cost = got["cost"].as_f64().unwrap();
            println!(
                "hctz_pk {name} run {k}: cost {got_cost} (scipy {cost}, {:.1e}), x {} (scipy {}), \
                 {} evaluations (scipy {}), {} (scipy {})",
                relative(got_cost, cost),
                got["values"],
                run["x"],
                got["evaluations"],
                run["nfev"],
                got["status"],
                run["status"]
            );
        }
        let best = runs
            .iter()
            .map(|run| run["cost"].as_f64().unwrap())
            .fold(f64::INFINITY, f64::min);
        let cost = answer["cost"].as_f64().unwrap();
        assert!(
            relative(cost, best) <= RIDGE,
            "{name}: the best cost {cost} and scipy's {best}"
        );
        let first = runs[0]["cost"].as_f64().unwrap();
        let got_first = got[0]["cost"].as_f64().unwrap();
        assert!(
            relative(got_first, first) <= RIDGE,
            "{name}: the run of the first start at {got_first} and scipy's at {first}"
        );
    }
}

/// An answer of a fit without the times it took, which no two fits share.
fn timeless(mut answer: Value) -> Value {
    fn strip(value: &mut Value) {
        match value {
            Value::Object(map) => {
                map.remove("seconds");
                map.values_mut().for_each(strip);
            }
            Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    strip(&mut answer);
    answer
}

/// The fits of `toy_decay` of the document: three runs of least squares of a loss, and two
/// runs of a differential evolution of one seed with its polish.
fn decay_fits() -> Vec<sbmlsim_fitproblem::Built> {
    let case = Case::read("toy_decay");
    let mut fits = Vec::new();
    for (algorithm, arguments, loss) in [
        (
            FitAlgorithm::LeastSquare,
            serde_json::json!({"x_scale": "jac"}),
            Loss::SoftL1,
        ),
        (
            FitAlgorithm::DifferentialEvolution,
            serde_json::json!({"maxiter": 5}),
            Loss::Linear,
        ),
    ] {
        let mut document = case.document();
        document.settings.loss_function = loss;
        let options = FitOptions {
            algorithm,
            size: if algorithm == FitAlgorithm::LeastSquare {
                3
            } else {
                2
            },
            seed: 5,
            sampling: Sampling::LoguniformLhs,
            min_bound: sbmlsim_fitproblem::MIN_BOUND,
            max_seconds: None,
            arguments: arguments.as_object().unwrap().clone(),
        };
        let built = build_with(&document, &case.models(), &Options { fit: Some(options) }).unwrap();
        fits.push(built);
    }
    fits
}

#[test]
fn a_fit_of_a_document_is_the_same_for_every_number_of_threads() {
    for built in decay_fits() {
        let answers: Vec<Value> = [1, 2, 8]
            .iter()
            .map(|&threads| {
                let answer = sbmlsim_fit::fit_models(
                    &built.cost.request,
                    loaded(&built.cost),
                    Some(threads),
                    &sbmlsim_fit::Stop::new(),
                )
                .unwrap();
                timeless(serde_json::to_value(answer).unwrap())
            })
            .collect();
        assert_eq!(
            answers[0]["runs"].as_array().unwrap().len(),
            built.cost.request.starts.len()
        );
        assert_eq!(answers[0], answers[1]);
        assert_eq!(answers[0], answers[2]);
    }
}

#[test]
fn the_fit_of_a_page_is_the_one_of_the_engine() {
    use sbmlsim_fit::{Ask, Asking};
    for built in decay_fits() {
        let request = &built.cost.request;
        let models = loaded(&built.cost);
        let native =
            sbmlsim_fit::fit_models(request, models.clone(), Some(2), &sbmlsim_fit::Stop::new())
                .unwrap();
        let ids: Vec<String> = models.iter().map(|(id, _)| id.clone()).collect();
        let opening =
            sbmlsim_fit::Opening::new(sbmlsim_fit::definition(request).unwrap(), &ids).unwrap();
        let mut asking = Asking::open(opening, request.optimizer.clone(), request.starts.clone());
        let best = loop {
            match asking.ask().unwrap() {
                Ask::Simulate(simulations) => {
                    let results = simulations
                        .iter()
                        .map(|simulation| {
                            models[simulation.model]
                                .1
                                .instantiate_native()
                                .unwrap()
                                .simulate(&simulation.request)
                        })
                        .collect();
                    asking.tell(results).unwrap();
                }
                Ask::Observe(_) => panic!("the decay has no observable of the host"),
                Ask::Done(fit) => break fit,
            }
        };
        assert_eq!(asking.runs().len(), native.runs.len());
        for (asked, run) in asking.runs().iter().zip(&native.runs) {
            assert_eq!(asked.values, run.values);
            assert_eq!(asked.cost.to_bits(), run.cost.to_bits());
            assert_eq!(asked.status, run.status);
            assert_eq!(asked.iterations, run.iterations);
            assert_eq!(asked.evaluations, run.evaluations);
            assert_eq!(asked.jacobians, run.jacobians);
        }
        assert_eq!(best.cost.to_bits(), native.cost.to_bits());
        assert_eq!(best.residuals, native.residuals);
    }
}
