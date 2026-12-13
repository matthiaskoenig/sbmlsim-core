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
//!   stops depends on its steps, so the cost alone is compared. Every run converged (a
//!   tolerance of scipy) to a cost no higher than the one of its start; the best run of every
//!   fit and the run of its first start are scipy's within the tolerance of the ridge
//!   ([`ridge_tolerance`], twice the largest spread of scipy's own two runs of a fit on the
//!   ridge, 1.97e-3). The run of the second start of `lsq_linear` and `lsq_soft_l1` takes a step
//!   of `GU__HCTZABS_k` whose direction is the noise of the integration (the column of that
//!   parameter in the jacobian of its second iteration is a change of `2e-6` of a cost of 271.7,
//!   of which the residuals of two points `2e-11` apart differ by `7e-7`) and ends in another
//!   minimum, as scipy's runs of that start moved by 1e-12 to 1e-9 of itself do: its cost is
//!   held within the costs of those runs of scipy (`data/hctz_pk_second_start.json`, 15
//!   offsets of both signs) widened by the tolerance of the ridge, and that the runs of the
//!   engine from that start and from it moved by `1e-12` end in one of scipy's two minima is a
//!   test of its own. The run of the
//!   second start of `lsq_arctan`, which ends in its other minimum near 26.4, is held within
//!   scipy's moved runs of that start alike.
//! - `hctz_pk` (`de_polish`): a differential evolution draws from the streams of sbmlsim-core
//!   and not from numpy, so its trajectory is not scipy's: its polished optimum is on the same
//!   ridge, its cost within the tolerance of the ridge of the record.
//! - `own_linear_scale` (`lsq_linear`): a parameter on the linear scale of its own under a
//!   linear default, whose starts are the uniform ones of sbmlsim and not log-uniform: the
//!   starts bitwise, and the cost of every run within `ftol` of scipy's.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use serde_json::{Map, Value};

use sbmlsim_fitproblem::document::Loss;
use sbmlsim_fitproblem::{FitAlgorithm, FitOptions, Options, Sampling, build_with};
use support::Case;
use support::engine::loaded;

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

/// A recorded fit of a case and the fit of the engine of the same document, its options and
/// its starts: the answer and the problem of its request, which evaluates its points.
struct Fitted {
    name: String,
    record: Value,
    answer: Value,
    problem: sbmlsim_fit::Problem,
}

/// The fits of every recorded fit of a case.
fn fits_of(name: &str) -> Vec<Fitted> {
    let case = Case::read(name);
    let mut fitted = Vec::new();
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
            indices: None,
        };
        let built = build_with(
            &document,
            &case.models(),
            &Options {
                fit: Some(options),
                ..Options::default()
            },
        )
        .unwrap();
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
        let problem =
            sbmlsim_fit::problem_of_models(&built.cost.request, loaded(&built.cost), None).unwrap();
        fitted.push(Fitted {
            name: fit["name"].as_str().unwrap().to_string(),
            record: fit.clone(),
            answer: serde_json::to_value(&answer).unwrap(),
            problem,
        });
    }
    fitted
}

/// The point of the search space of values of the parameters.
fn point_of(problem: &sbmlsim_fit::Problem, values: &Value) -> Vec<f64> {
    problem
        .parameters()
        .iter()
        .zip(values.as_array().unwrap())
        .map(|(parameter, value)| parameter.scale.to_search(value.as_f64().unwrap()))
        .collect()
}

/// The relative difference of two numbers.
fn relative(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

#[test]
fn the_optimum_of_the_decay_is_the_one_of_scipy() {
    for Fitted {
        name,
        record: fit,
        answer,
        ..
    } in fits_of("toy_decay")
    {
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

/// The tolerance of a cost on the ridge of `hctz_pk`, derived from the record: twice the
/// largest relative spread of the costs of the two runs of one fit of scipy which both end on
/// the ridge (a spread below one percent: `lsq_linear` 6.1e-5, `lsq_soft_l1` 2.5e-5,
/// `lsq_cauchy` 9.85e-4; the runs of `lsq_arctan` end in two minima, 10.65 and 26.43), so 1.97e-3,
/// which a stop of scipy's own on the ridge reaches half of.
fn ridge_tolerance(fits: &[Fitted]) -> f64 {
    let spreads: Vec<f64> = fits
        .iter()
        .filter(|fitted| fitted.record["runs"].as_array().unwrap().len() == 2)
        .map(|fitted| {
            let costs: Vec<f64> = fitted.record["runs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|run| run["cost"].as_f64().unwrap())
                .collect();
            (costs[0] - costs[1]).abs() / costs[0].min(costs[1])
        })
        .filter(|spread| *spread < 1e-2)
        .collect();
    assert_eq!(spreads.len(), 3, "{spreads:?}");
    2.0 * spreads.iter().copied().fold(0.0, f64::max)
}

#[test]
fn the_optima_of_the_ridge_of_hctz_are_the_ones_of_scipy() {
    let fits = fits_of("hctz_pk");
    let tolerance = ridge_tolerance(&fits);
    println!("hctz_pk: the tolerance of the ridge {tolerance:.2e}");
    for fitted in &fits {
        let name = &fitted.name;
        let runs = fitted.record["runs"].as_array().unwrap();
        let got = fitted.answer["runs"].as_array().unwrap();
        assert_eq!(got.len(), runs.len());
        for (k, (run, got)) in runs.iter().zip(got).enumerate() {
            let cost = run["cost"].as_f64().unwrap();
            let got_cost = got["cost"].as_f64().unwrap();
            let status = got["status"].as_str().unwrap();
            println!(
                "hctz_pk {name} run {k}: cost {got_cost} (scipy {cost}, {:.1e}), x {} (scipy {}), \
                 {} evaluations (scipy {}), {status} (scipy {})",
                relative(got_cost, cost),
                got["values"],
                run["x"],
                got["evaluations"],
                run["nfev"],
                run["status"]
            );
            // every run converged: the trust region at a tolerance of scipy, an evolution in
            // its polish, whose status is a field of its own (the one of the evolution of
            // `maxiter` 10 is `MaxIter`, as scipy's), which converged at a tolerance as well
            let converged = match got.get("polish_status").and_then(Value::as_str) {
                Some(polish) => {
                    assert!(
                        ["MaxIter", "PopulationConverged"].contains(&status),
                        "{name} run {k}: {status}"
                    );
                    polish
                }
                None => status,
            };
            assert!(
                sbmlsim_fit::CONVERGED.contains(&converged),
                "{name} run {k}: {status} {converged}"
            );
            // and ended no higher than it started
            let start = point_of(&fitted.problem, &got["start"]);
            let start_cost = fitted.problem.cost(&start).unwrap();
            assert!(
                got_cost <= start_cost,
                "{name} run {k}: {got_cost} > {start_cost}"
            );
        }
        // the best run of the fit and the run of the first start on the ridge, as scipy's
        let best = runs
            .iter()
            .map(|run| run["cost"].as_f64().unwrap())
            .fold(f64::INFINITY, f64::min);
        let cost = fitted.answer["cost"].as_f64().unwrap();
        assert!(
            relative(cost, best) <= tolerance,
            "{name}: the best cost {cost} and scipy's {best}"
        );
        let first = runs[0]["cost"].as_f64().unwrap();
        let got_first = got[0]["cost"].as_f64().unwrap();
        assert!(
            relative(got_first, first) <= tolerance,
            "{name}: the run of the first start at {got_first} and scipy's at {first}"
        );
    }
}

#[test]
fn the_starts_of_a_linear_scale_of_its_own_are_the_ones_of_sbmlsim() {
    // the starts of the seed are asserted bitwise by `fits_of`; a document without
    // `own_scale`, as the records before the field, draws the rate log-uniformly instead
    let fits = fits_of("own_linear_scale");
    for fitted in &fits {
        for (run, got) in fitted.record["runs"]
            .as_array()
            .unwrap()
            .iter()
            .zip(fitted.answer["runs"].as_array().unwrap())
        {
            let ftol = run["arguments"]["ftol"].as_f64().unwrap();
            let cost = run["cost"].as_f64().unwrap();
            let got_cost = got["cost"].as_f64().unwrap();
            assert!(relative(got_cost, cost) <= ftol, "{got_cost} {cost}");
        }
    }
    let case = Case::read("own_linear_scale");
    let mut document = case.document();
    assert_eq!(document.parameters[0].own_scale, Some(true));
    assert_eq!(document.parameters[1].own_scale, None);
    let recorded: Vec<f64> =
        serde_json::from_value(case.record["fits"][0]["runs"][0]["start"].clone()).unwrap();
    let with = sbmlsim_fitproblem::create_samples(
        &sbmlsim_fitproblem::start_parameters(&document),
        2,
        Sampling::LoguniformLhs,
        1234,
        sbmlsim_fitproblem::MIN_BOUND,
    )
    .unwrap();
    assert_eq!(with[0], recorded);
    document.parameters[0].own_scale = None;
    let without = sbmlsim_fitproblem::create_samples(
        &sbmlsim_fitproblem::start_parameters(&document),
        2,
        Sampling::LoguniformLhs,
        1234,
        sbmlsim_fitproblem::MIN_BOUND,
    )
    .unwrap();
    assert_ne!(without[0][0], recorded[0]);
}

#[test]
fn the_runs_of_the_second_start_of_hctz_end_where_scipy_ends_from_it_moved() {
    // `data/hctz_pk_second_start.json` (`scripts/optimizer_oracles.py` of sbmlsim): scipy's
    // runs of `lsq_linear`, `lsq_soft_l1` and `lsq_arctan` from the second start moved by 15
    // relative offsets of both signs from 1e-12 to 1e-9. They end on the ridge or in the other
    // minimum the noise of their steps takes them to; the run of the engine from the start
    // itself ends within the costs they reach, widened by the tolerance of the ridge
    let nudged: Value =
        serde_json::from_str(include_str!("data/hctz_pk_second_start.json")).unwrap();
    let fits = fits_of("hctz_pk");
    let tolerance = ridge_tolerance(&fits);
    for record in nudged["fits"].as_array().unwrap() {
        let name = record["name"].as_str().unwrap();
        let runs = record["runs"].as_array().unwrap();
        assert!(runs.len() >= 10);
        let costs: Vec<f64> = runs
            .iter()
            .map(|run| run["cost"].as_f64().unwrap())
            .collect();
        let (low, high) = costs
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), c| {
                (l.min(*c), h.max(*c))
            });
        let fitted = fits.iter().find(|fitted| fitted.name == name).unwrap();
        // the same start as the record of the fit
        assert_eq!(record["start"], fitted.record["runs"][1]["start"]);
        let cost = fitted.answer["runs"][1]["cost"].as_f64().unwrap();
        println!("hctz_pk {name} second start: {cost} within scipy's moved [{low}, {high}]");
        assert!(
            cost >= low * (1.0 - tolerance) && cost <= high * (1.0 + tolerance),
            "{name}: {cost} outside [{low}, {high}]"
        );
    }
}

#[test]
fn the_run_of_the_second_start_of_hctz_and_of_it_moved_end_in_one_of_scipys_minima() {
    // the run of the second start of `lsq_linear` and a start of it moved by `1e-12` of
    // itself end in one of the two minima scipy's runs of that start moved by 1e-12 to 1e-9 of
    // itself end in (28.40 and 39.6 to 40.4, `data/hctz_pk_second_start.json`): the column of
    // `GU__HCTZABS_k` of the jacobian is below the noise of the integration on the way there,
    // so which of the two a run reaches is the noise of its steps (scipy's own run of the start
    // ends at 28.40, of the start moved by `-1e-12` at 40.11; the engine's run of the start
    // ended at 28.40 with KLU and ends at 40.2 with its own sparse solver)
    let nudged: Value =
        serde_json::from_str(include_str!("data/hctz_pk_second_start.json")).unwrap();
    let scipy_runs: Vec<f64> = nudged["fits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|fit| fit["name"] == "lsq_linear")
        .unwrap()["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["cost"].as_f64().unwrap())
        .collect();
    let case = Case::read("hctz_pk");
    let fit = &case.record["fits"][0];
    assert_eq!(fit["name"], "lsq_linear");
    let options = FitOptions {
        algorithm: FitAlgorithm::LeastSquare,
        size: 2,
        seed: fit["seed"].as_u64().unwrap(),
        sampling: Sampling::LoguniformLhs,
        min_bound: sbmlsim_fitproblem::MIN_BOUND,
        max_seconds: None,
        arguments: arguments_of(&fit["runs"][1]),
        indices: None,
    };
    let built = build_with(
        &case.document(),
        &case.models(),
        &Options {
            fit: Some(options),
            ..Options::default()
        },
    )
    .unwrap();
    let mut request = built.cost.request.clone();
    let second = request.starts[1].clone();
    request.starts = [0.0, 1e-12]
        .iter()
        .map(|e| second.iter().map(|value| value * (1.0 + e)).collect())
        .collect();
    let answer = sbmlsim_fit::fit_models(
        &request,
        loaded(&built.cost),
        None,
        &sbmlsim_fit::Stop::new(),
    )
    .unwrap();
    let scipy = fit["runs"][1]["cost"].as_f64().unwrap();
    assert!(relative(scipy, 28.40) < 1e-3, "{scipy}");
    // the minimum near 28.40 within `1e-4` of scipy's, the other within the costs scipy's runs
    // reach there widened by 2 %: its valley is flat, and where a run stops in it is the noise of
    // its steps as well (39.2 with the native models of `exp`, `log` and `pow` of mathlib)
    let other: Vec<f64> = scipy_runs.iter().copied().filter(|c| *c > 30.0).collect();
    let (low, high) = other
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), c| {
            (l.min(*c), h.max(*c))
        });
    assert!(other.len() >= 5 && low > 39.0, "{scipy_runs:?}");
    for cost in [answer.runs[0].cost, answer.runs[1].cost] {
        let first = relative(cost, scipy) <= 1e-4;
        let second = cost >= low * (1.0 - 2e-2) && cost <= high * (1.0 + 2e-2);
        assert!(
            first || second,
            "{cost} in neither minimum ({scipy}, [{low}, {high}])"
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
            indices: None,
        };
        let built = build_with(
            &document,
            &case.models(),
            &Options {
                fit: Some(options),
                ..Options::default()
            },
        )
        .unwrap();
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
                _ => unreachable!("an ask of a later release"),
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
