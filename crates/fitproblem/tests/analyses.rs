//! The analyses of the oracle fixtures through the engine are the ones of sbmlsim 0.57 at the
//! recorded parameter set of every case which has them (`analyses` of a record: `hctz_pk`,
//! `toy_decay`, `posterior_correlated`): the Fisher information, the Laplace posterior and the
//! tables of the metrics within `1e-9` of their field, and the profile of one parameter within
//! `1e-3` of its field, the rule of the record where the C library is glibc, and `1e-5` of the
//! analyses with another C library (`Case::glibc`). The tables of the metrics and the predictive
//! checks are held as well within `SAFETY` times the error of the engine's integration of their
//! field, its difference from the same analysis at tolerances `1e4` times tighter: the engine
//! starts its integrations with other steps than the record (`support::engine::Rule`).
//!
//! The Fisher information and the posterior out of the forward sensitivities are held to
//! `1e-3` of their field instead: the record integrated the sensitivities in the steps of the
//! states alone, which left their error uncontrolled. Its Fisher information of `hctz_pk` is
//! `7e-5` of itself away from the converged one (623.829 against 623.785 at the relative
//! tolerances `1e-10` and `1e-12`, `7.1e-5` of the field over the whole matrix), and its
//! inverse `1.1e-4`; the engine gives the converged one to `1.6e-6` of the field at the
//! tolerance of the record (`1e-6`) now that the sensitivities are in the error test of a step
//! (see `the_fisher_information_of_the_sensitivities_is_the_converged_one`).
//! The Fisher information of the Laplace likelihood of `likelihood_laplace` weighs the rows
//! with the inverse of their residuals and moves by `3e-3` between the relative tolerances
//! `1e-10` and `1e-12`, in the record's integration as in the engine's; at the recorded `1e-12`
//! the two are `1.5e-4` apart.
//!
//! The profile of `KI__HCTZEX_k` of `hctz_pk` fits `Ka_dis_hctz` and `GU__HCTZABS_k` again at
//! every point, which end on the ridge of their product, where a fit ends depends on the noise of
//! its steps: sbmlsim's own profiles from the parameter set moved by `1e-13` to `1e-9` end up
//! about 6 % apart in `Ka_dis_hctz` (`testdata/fit/analyses/hctz_pk_profile_nudged.json`,
//! written by sbmlsim's `scripts/analysis_oracles.py`, 75 profiles). The values of the
//! parameters at a point are held to the envelope of those profiles widened by `1e-3` of their
//! field, the rule of the profile: of the 45 values of the path 3 lie outside the envelope
//! itself (by at most 7.9e-4 of the field) and none outside it widened by `1e-3`; everything
//! else of the profile, its
//! costs, the held parameter and the interval, to the rule of the record.
//!
//! The predictive checks of `testdata/fit/analyses/predictive_check.json`, sbmlsim's `predictive_check` of
//! the problems of `toy_decay` and `hctz_pk` (correlated factors of a parameter of the fit and of
//! a compartment no simulation sets, a variability between studies of two parameter vectors, and
//! the virtual groups of the counts of the HCTZ data), are the ones of sbmlsim within `1e-9` of
//! their field.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use serde_json::Value;

use sbmlsim_fitproblem::analyses::{
    Analyses, FisherOptions, ParameterSet, PosteriorOptions, ProfileSettings, fisher_information,
    fit_metrics, posterior_laplace, profile_likelihood,
};
use sbmlsim_fitproblem::build;
use sbmlsim_fitproblem::native::Engines;
use sbmlsim_scan::Ordered;
use support::engine::loaded;
use support::{Case, converged_field_differences, field_differences};

use sbmlsim_fitproblem::analyses::{PredictiveOptions, Variability, predictive_check};

/// The cases whose record has analyses.
const CASES: [&str; 4] = [
    "toy_decay",
    "posterior_correlated",
    "likelihood_gsd",
    "hctz_pk",
];

/// The rule of the analyses: within `1e-9` of the field where the C library is the one of the
/// record (`Case::glibc`), `1e-5` with another C library; besides the error of the integration
/// (`converged_field_differences`).
fn analyses_tolerance() -> f64 {
    if Case::glibc() { 1e-9 } else { 1e-5 }
}

/// The rule of the analyses out of the forward sensitivities of the record, the Fisher
/// information and the posterior: within `1e-3` of the field, the accuracy of the
/// sensitivities of the record (see the top of this file).
fn sensitivity_tolerance() -> f64 {
    1e-3
}

/// The profile within `1e-3` of its field.
const PROFILE_TOLERANCE: f64 = 1e-3;

struct Setup {
    analyses: Analyses,
    engines: Engines,
    set: ParameterSet,
    record: Value,
}

fn setup(name: &str, threads: usize) -> Setup {
    setup_of(name, Case::read(name).document(), threads)
}

/// The setup of a case at tolerances of the integration `TIGHTER` times tighter, the analyses
/// the integrations converge to (`Case::converged_document`).
fn converged_setup(name: &str, threads: usize) -> Setup {
    setup_of(name, Case::read(name).converged_document(), threads)
}

fn setup_of(name: &str, document: sbmlsim_fitproblem::FitProblem, threads: usize) -> Setup {
    let case = Case::read(name);
    let built = build(&document, &case.models()).unwrap();
    let analyses = Analyses::new(&document, &built).unwrap();
    let evaluation = built.evaluation.as_ref().ok().map(loaded);
    let engines = Engines::new(
        &analyses,
        loaded(&built.cost),
        evaluation,
        Some(threads),
        None,
    );
    let record = case.record["analyses"].clone();
    let values: Ordered<f64> = Ordered(
        record["parameter_set"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_f64().unwrap()))
            .collect(),
    );
    // the order of the parameters of the document, which the record keeps sorted
    let values = Ordered(
        document
            .parameters
            .iter()
            .map(|p| (p.id.clone(), *values.get(&p.id).unwrap()))
            .collect(),
    );
    Setup {
        analyses,
        engines,
        set: ParameterSet {
            sid: "recorded".to_string(),
            values,
        },
        record,
    }
}

fn check(name: &str, what: &str, got: &Value, want: &Value, tolerance: f64) -> Vec<String> {
    check_converged(name, what, got, None, want, tolerance)
}

/// [`check`] of an analysis whose `converged` value at tighter tolerances measures the error of
/// its integration (`converged_field_differences`).
fn check_converged(
    name: &str,
    what: &str,
    got: &Value,
    converged: Option<&Value>,
    want: &Value,
    tolerance: f64,
) -> Vec<String> {
    let mut found = Vec::new();
    converged_field_differences(
        got,
        converged,
        want,
        &format!("{name}.{what}"),
        tolerance,
        &mut found,
    );
    if std::env::var("ANALYSES_ALL").is_err() {
        found.truncate(10);
    }
    found
}

#[test]
fn the_fisher_information_is_the_one_of_sbmlsim() {
    let mut failed = Vec::new();
    for name in CASES {
        let mut s = setup(name, 2);
        let fisher = fisher_information(
            &s.analyses,
            &mut s.engines,
            &s.set,
            &FisherOptions::default(),
        )
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let got = serde_json::to_value(&fisher).unwrap();
        failed.extend(check(
            name,
            "fisher",
            &got,
            &s.record["fisher"],
            sensitivity_tolerance(),
        ));
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn the_posterior_is_the_one_of_sbmlsim() {
    let mut failed = Vec::new();
    for name in CASES {
        let mut s = setup(name, 2);
        let posterior = posterior_laplace(
            &s.analyses,
            &mut s.engines,
            &s.set,
            None,
            &PosteriorOptions::default(),
        )
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let got = serde_json::to_value(&posterior).unwrap();
        failed.extend(check(
            name,
            "posterior",
            &got,
            &s.record["posterior"],
            sensitivity_tolerance(),
        ));
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The Fisher information of the forward sensitivities of `hctz_pk` at the tolerances of its
/// record (relative `1e-6`) is the converged one, the one at the relative tolerance `1e-12`,
/// to `1e-5` of the field (`1.6e-6`): the sensitivities are in the error test of a step. In the
/// steps of the states alone it was `7.1e-5` of the field away from it (the one of the record).
#[test]
fn the_fisher_information_of_the_sensitivities_is_the_converged_one() {
    let case = Case::read("hctz_pk");
    let fisher = |document: sbmlsim_fitproblem::FitProblem| {
        let built = build(&document, &case.models()).unwrap();
        let analyses = Analyses::new(&document, &built).unwrap();
        let mut engines = Engines::new(
            &analyses,
            loaded(&built.cost),
            built.evaluation.as_ref().ok().map(loaded),
            Some(2),
            None,
        );
        let set = setup("hctz_pk", 2).set;
        let fisher =
            fisher_information(&analyses, &mut engines, &set, &FisherOptions::default()).unwrap();
        serde_json::to_value(&fisher).unwrap()
    };
    let recorded = fisher(case.document());
    let converged = fisher(case.document_replaced(
        "\"relative_tolerance\": 1e-06",
        "\"relative_tolerance\": 1e-12",
    ));
    let mut found = Vec::new();
    field_differences(
        &recorded["matrix"],
        &converged["matrix"],
        "hctz_pk.fisher.matrix",
        1e-5,
        &mut found,
    );
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn the_metrics_are_the_ones_of_sbmlsim() {
    let mut failed = Vec::new();
    for name in CASES {
        let metrics = |mut s: Setup| {
            let metrics = fit_metrics(&s.analyses, &mut s.engines, &s.set)
                .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            (serde_json::to_value(&metrics).unwrap(), s.record)
        };
        let (got, record) = metrics(setup(name, 2));
        let (converged, _) = metrics(converged_setup(name, 2));
        failed.extend(check_converged(
            name,
            "metrics",
            &got,
            Some(&converged),
            &record["metrics"],
            analyses_tolerance(),
        ));
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Where the paths of the profile of `KI__HCTZEX_k` of `hctz_pk` leave the envelope of the
/// profiles of sbmlsim from its moved parameter set, widened by `1e-3` of the field.
fn on_the_ridge(paths: &Value) -> Vec<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fit/analyses/hctz_pk_profile_nudged.json");
    let nudged: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let runs = nudged["runs"].as_array().unwrap();
    let got: Vec<Vec<f64>> = serde_json::from_value(paths.clone()).unwrap();
    let scale = runs
        .iter()
        .flat_map(|r| r["paths"].as_array().unwrap())
        .flat_map(|row| row.as_array().unwrap())
        .filter_map(Value::as_f64)
        .fold(0.0_f64, |m, v| m.max(v.abs()));
    let mut found = Vec::new();
    for (i, row) in got.iter().enumerate() {
        for (j, value) in row.iter().enumerate() {
            let of: Vec<f64> = runs
                .iter()
                .filter_map(|r| r["paths"][i][j].as_f64())
                .collect();
            if of.len() != runs.len() {
                found.push(format!(
                    "hctz_pk.paths[{i}][{j}]: no point of every nudged profile"
                ));
                continue;
            }
            let low = of.iter().copied().fold(f64::INFINITY, f64::min);
            let high = of.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            // the envelope of the 75 profiles of sbmlsim, widened by the rule of the profile:
            // 3 of the 45 values lie outside the envelope itself, by at most 7.9e-4 of the
            // field, and none outside it widened by `1e-3`
            let margin = PROFILE_TOLERANCE * scale;
            if *value < low - margin || *value > high + margin {
                found.push(format!(
                    "hctz_pk.paths[{i}][{j}]: {value} outside of [{low}, {high}] of sbmlsim's \
                     nudged profiles"
                ));
            }
        }
    }
    found
}

#[test]
fn the_profile_is_the_one_of_sbmlsim() {
    let mut failed = Vec::new();
    for name in CASES {
        let mut s = setup(name, 2);
        let recorded = &s.record["profile"];
        let settings: ProfileSettings =
            serde_json::from_value(recorded["settings"].clone()).unwrap();
        let want = &recorded["result"];
        let pids: Vec<String> = want["profiles"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        let result = profile_likelihood(&s.analyses, &mut s.engines, &s.set, &settings, &pids)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let got = serde_json::to_value(&result).unwrap();
        for field in ["opid", "settings", "fit_settings", "cost", "incomplete"] {
            failed.extend(check(
                name,
                field,
                &got[field],
                &want[field],
                PROFILE_TOLERANCE,
            ));
        }
        for pid in &pids {
            let (got, want) = (&got["profiles"][pid], &want["profiles"][pid]);
            for field in [
                "pid",
                "values",
                "costs",
                "converged",
                "index_optimum",
                "ci_lower",
                "ci_upper",
                "identifiability",
            ] {
                failed.extend(check(
                    name,
                    field,
                    &got[field],
                    &want[field],
                    PROFILE_TOLERANCE,
                ));
            }
            if name == "hctz_pk" {
                failed.extend(on_the_ridge(&got["paths"]));
            } else {
                failed.extend(check(
                    name,
                    "paths",
                    &got["paths"],
                    &want["paths"],
                    PROFILE_TOLERANCE,
                ));
            }
        }
        for field in ["sid", "values", "units"] {
            failed.extend(check(
                name,
                field,
                &got["parameter_set"][field],
                &want["parameter_set"][field],
                PROFILE_TOLERANCE,
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn the_predictive_checks_are_the_ones_of_sbmlsim() {
    let path = std::env::var("ANALYSES_CHECKS").map_or_else(
        |_| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../testdata/fit/analyses/predictive_check.json")
        },
        std::path::PathBuf::from,
    );
    // read from the text, so the factors of a variability keep their order
    let record: Record = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut failed = Vec::new();
    for check in &record.checks {
        let name = check.name.as_str();
        let case = Case::read(&check.case);
        let models = case.models();
        let variability = &check.variability;
        let run = |document: sbmlsim_fitproblem::FitProblem| {
            let built = build(&document, &models).unwrap();
            let analyses = Analyses::new(&document, &built)
                .unwrap()
                .with_variability(&models, variability, check.options.indices.as_deref())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let mut engines = Engines::new(
                &analyses,
                loaded(&built.cost),
                built.evaluation.as_ref().ok().map(loaded),
                Some(2),
                None,
            );
            let result = predictive_check(
                &analyses,
                &mut engines,
                &check.parameters,
                variability,
                &check.options,
            )
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            serde_json::to_value(&result).unwrap()
        };
        let got = run(case.document());
        let converged = run(case.converged_document());
        failed.extend(check_converged(
            name,
            "predictive_check",
            &got,
            Some(&converged),
            &check.result,
            analyses_tolerance(),
        ));
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The record of the predictive checks.
#[derive(serde::Deserialize)]
struct Record {
    checks: Vec<CheckRecord>,
}

/// A predictive check of the record: its inputs and its result.
#[derive(serde::Deserialize)]
struct CheckRecord {
    name: String,
    case: String,
    parameters: Vec<Vec<f64>>,
    variability: Variability,
    options: PredictiveOptions,
    result: Value,
}

/// Every analysis of a request at the recorded parameter set of a case, with `threads`.
fn every_analysis(name: &str, threads: usize) -> Value {
    use sbmlsim_fitproblem::analyses::{
        AnalysisRequest, PredictiveRequest, ProfileRequest, run_analyses,
    };
    let mut s = setup(name, threads);
    // a predictive check of the toy, of a parameter of the fit and a compartment
    let toy = name == "toy_decay";
    let variability: Variability = serde_json::from_str(
        r#"{"factors": {"k": {"type": "LogNormal", "median": null, "cv": 0.3},
            "Vc": {"type": "LogNormal", "median": null, "cv": 0.2}}}"#,
    )
    .unwrap();
    if toy {
        let case = Case::read(name);
        let document = case.document();
        let models = case.models();
        let built = build(&document, &models).unwrap();
        s.analyses = s
            .analyses
            .with_variability(&models, &variability, None)
            .unwrap();
        s.engines = Engines::new(
            &s.analyses,
            loaded(&built.cost),
            built.evaluation.as_ref().ok().map(loaded),
            Some(threads),
            None,
        );
    }
    let request = AnalysisRequest {
        sample: None,
        parameter_set: Some(s.set.clone()),
        fisher: Some(FisherOptions::default()),
        posterior: Some(PosteriorOptions::default()),
        metrics: true,
        profile: Some(ProfileRequest {
            settings: ProfileSettings {
                max_points: 3,
                ..ProfileSettings::default()
            },
            pids: Vec::new(),
        }),
        predictive_check: toy.then(|| PredictiveRequest {
            parameters: vec![vec![0.2], vec![0.22]],
            variability: variability.clone(),
            options: PredictiveOptions {
                groups: 20,
                ..PredictiveOptions::new(16, 7)
            },
        }),
    };
    let answer = run_analyses(&s.analyses, &mut s.engines, &request, None)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    serde_json::to_value(&answer).unwrap()
}

/// Independent directions may finish in any order. Keep the requested parameter order
/// and exactly the same paths, costs and confidence intervals, including for a subset.
#[test]
fn parallel_profile_walks_match_ordered_walks() {
    use sbmlsim_fitproblem::analyses::Source;

    let mut serial = setup("posterior_correlated", 1);
    let mut parallel = setup("posterior_correlated", 4);
    let settings = ProfileSettings {
        max_points: 5,
        ..ProfileSettings::default()
    };
    for pids in [vec!["p2".into(), "p1".into()], vec!["p1".into()]] {
        let run = |s: &mut Setup| {
            profile_likelihood(&s.analyses, &mut s.engines, &s.set, &settings, &pids).unwrap()
        };
        let expected = run(&mut serial);
        let got = run(&mut parallel);
        assert!(serial.engines.parallel_cost().is_none());
        assert_eq!(parallel.engines.parallel_cost().unwrap().threads(), 4);
        assert_eq!(got, expected);
        assert!(got.profiles.0.iter().map(|(pid, _)| pid).eq(&pids));
    }
}

/// Every analysis of a toy and of a posterior, the predictive check of the toy included, for 1, 2
/// and 8 threads; `hctz_pk` stays out for its cost (a profile of three parameters).
#[test]
fn every_analysis_is_the_same_for_every_number_of_threads() {
    for name in ["toy_decay", "posterior_correlated"] {
        let one = every_analysis(name, 1);
        assert_eq!(one, every_analysis(name, 2), "{name}");
        assert_eq!(one, every_analysis(name, 8), "{name}");
    }
}

#[test]
fn a_fit_of_a_document_analyses_its_best_run() {
    use sbmlsim_fitproblem::analyses::{AnalysisRequest, run_analyses};
    use sbmlsim_fitproblem::native::fit_document;
    use sbmlsim_fitproblem::{FitOptions, Options, build_with};
    let case = Case::read("toy_decay");
    let document = case.document();
    let models = case.models();
    let options: FitOptions =
        serde_json::from_value(serde_json::json!({"seed": 5, "size": 2})).unwrap();
    let built = build_with(
        &document,
        &models,
        &Options {
            fit: Some(options),
            ..Options::default()
        },
    )
    .unwrap();
    let analyses = Analyses::new(&document, &built).unwrap();
    let request = AnalysisRequest {
        fisher: Some(FisherOptions::default()),
        posterior: Some(PosteriorOptions::default()),
        metrics: true,
        ..AnalysisRequest::default()
    };
    let evaluation = built.evaluation.as_ref().ok().map(loaded);
    let mut engines = Engines::new(
        &analyses,
        loaded(&built.cost),
        evaluation.clone(),
        Some(2),
        None,
    );
    let fitted = fit_document(
        &analyses,
        &mut engines,
        loaded(&built.cost),
        Some(2),
        &sbmlsim_fit::Stop::new(),
        None,
        None,
        Some(&request),
    )
    .unwrap();
    let identifiability = fitted.identifiability.unwrap();
    assert_eq!(fitted.fit.runs.len(), 2);
    // the analyses are the ones of the parameter set of the best run
    let set = ParameterSet {
        sid: "fit".to_string(),
        values: Ordered(vec![("k".to_string(), fitted.fit.parameters[0].value)]),
    };
    let mut engines = Engines::new(&analyses, loaded(&built.cost), evaluation, Some(1), None);
    let again = run_analyses(&analyses, &mut engines, &request, Some(&set)).unwrap();
    assert_eq!(
        serde_json::to_value(&identifiability).unwrap(),
        serde_json::to_value(&again).unwrap()
    );
    assert!(identifiability.fisher.is_some() && identifiability.posterior.is_some());
    assert!(identifiability.metrics.is_some() && identifiability.profile.is_none());
}

#[test]
fn what_an_analysis_cannot_run_is_refused_before_the_first_start() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use sbmlsim_fitproblem::analyses::{AnalysisRequest, JacobianOf, ProfileRequest};
    use sbmlsim_fitproblem::native::fit_document;
    use sbmlsim_fitproblem::{ErrorKind, FitOptions, Options, build_with};
    let fit = |name: &str, request: AnalysisRequest| -> (String, usize) {
        let case = Case::read(name);
        let document = case.document();
        let models = case.models();
        let options: FitOptions =
            serde_json::from_value(serde_json::json!({"seed": 5, "size": 2})).unwrap();
        let built = build_with(
            &document,
            &models,
            &Options {
                fit: Some(options),
                ..Options::default()
            },
        )
        .unwrap();
        let analyses = Analyses::new(&document, &built).unwrap();
        let evaluation = built.evaluation.as_ref().ok().map(loaded);
        let observe: std::sync::Arc<sbmlsim_fit::Observe> =
            std::sync::Arc::new(support::engine::observe);
        let mut engines = Engines::new(
            &analyses,
            loaded(&built.cost),
            evaluation,
            Some(1),
            Some(observe.clone()),
        );
        let runs = AtomicUsize::new(0);
        let counted = |_: usize, _: &sbmlsim_fit::RunAnswer| {
            runs.fetch_add(1, Ordering::Relaxed);
        };
        let err = fit_document(
            &analyses,
            &mut engines,
            loaded(&built.cost),
            Some(1),
            &sbmlsim_fit::Stop::new(),
            Some(&counted),
            Some(observe),
            Some(&request),
        )
        .unwrap_err();
        // a refusal of the analyses keeps its kind
        let sbmlsim_fitproblem::native::DocumentFitError::Analyses(err) = err else {
            panic!("a refusal of the analyses, not {err}")
        };
        assert!(matches!(
            err.kind,
            ErrorKind::Analysis | ErrorKind::Unsupported
        ));
        (err.message, runs.load(Ordering::Relaxed))
    };
    // the sensitivities required of a problem which has none (an interpolation over another
    // column on the steps of the integrator)
    let (message, runs) = fit(
        "gap_observable_x",
        AnalysisRequest {
            fisher: Some(FisherOptions {
                jacobian: JacobianOf::Sensitivities,
                ..FisherOptions::default()
            }),
            ..AnalysisRequest::default()
        },
    );
    assert!(message.contains("cannot come from the engine"), "{message}");
    assert_eq!(runs, 0);
    // a profile of no parameter of the problem, and settings of no walk
    let (message, runs) = fit(
        "toy_decay",
        AnalysisRequest {
            profile: Some(ProfileRequest {
                pids: vec!["V".to_string()],
                ..ProfileRequest::default()
            }),
            ..AnalysisRequest::default()
        },
    );
    assert!(message.contains("'V'"), "{message}");
    assert_eq!(runs, 0);
    let (message, runs) = fit(
        "toy_decay",
        AnalysisRequest {
            profile: Some(ProfileRequest {
                settings: ProfileSettings {
                    step_factor: 1.0,
                    ..ProfileSettings::default()
                },
                pids: Vec::new(),
            }),
            ..AnalysisRequest::default()
        },
    );
    assert!(
        message.contains("'step_factor' must be larger than 1"),
        "{message}"
    );
    assert_eq!(runs, 0);
}

#[test]
fn a_factor_of_a_target_a_simulation_sets_by_a_formula_is_refused_naming_it() {
    // a target a simulation sets to a number is scaled (`hctz_doses` of the predictive checks),
    // one it sets by a formula has no value to scale, as in sbmlsim
    let case = Case::read("change_form");
    let document = case.document();
    let models = case.models();
    let built = build(&document, &models).unwrap();
    let variability: Variability = serde_json::from_str(
        r#"{"factors": {"Aurine": {"type": "LogNormal", "median": null, "cv": 0.2}}}"#,
    )
    .unwrap();
    let err = Analyses::new(&document, &built)
        .unwrap()
        .with_variability(&models, &variability, None)
        .unwrap_err();
    assert_eq!(err.kind, sbmlsim_fitproblem::ErrorKind::Unsupported);
    assert!(
        err.message
            .contains("sets 'Aurine' at a change by a formula"),
        "{}",
        err.message
    );
    let case = Case::read("hctz_pk");
    let document = case.document();
    let models = case.models();
    let built = build(&document, &models).unwrap();
    let variability: Variability = serde_json::from_str(
        r#"{"factors": {"IVDOSE_hctz": {"type": "LogNormal", "median": null, "cv": 0.2}}}"#,
    )
    .unwrap();
    Analyses::new(&document, &built)
        .unwrap()
        .with_variability(&models, &variability, None)
        .unwrap();
    // a covariance of the factors, of which the check takes the correlation only
    let variability: Variability = serde_json::from_str(
        r#"{"factors": {"KI__HCTZEX_k": {"type": "LogNormal", "median": null, "cv": 0.2}},
            "covariance": [{"targets": ["KI__HCTZEX_k"], "matrix": [[0.04]], "kind":
            "covariance", "scale": "log", "units": null}]}"#,
    )
    .unwrap();
    let err = Analyses::new(&document, &built)
        .unwrap()
        .with_variability(&models, &variability, None)
        .unwrap_err();
    assert!(
        err.message.contains("takes a correlation"),
        "{}",
        err.message
    );
}

#[test]
fn the_analyses_of_a_page_are_the_ones_of_the_engine() {
    use sbmlsim_fitproblem::analyses::{
        AnalysisAsking, AnalysisRequest, JacobianOf, PredictiveRequest, ProfileRequest,
        run_analyses,
    };
    for name in ["toy_decay", "posterior_correlated"] {
        let case = Case::read(name);
        let document = case.document();
        let models = case.models();
        let built = build(&document, &models).unwrap();
        let s = setup(name, 2);
        let variability: Variability = serde_json::from_str(
            r#"{"factors": {"Vc": {"type": "LogNormal", "median": null, "cv": 0.2}}}"#,
        )
        .unwrap();
        let toy = name == "toy_decay";
        let analyses = if toy {
            s.analyses
                .with_variability(&models, &variability, None)
                .unwrap()
        } else {
            s.analyses.clone()
        };
        let request = AnalysisRequest {
            sample: None,
            parameter_set: Some(s.set.clone()),
            // the differences of ordinary tables
            fisher: Some(FisherOptions {
                jacobian: JacobianOf::CentralDifferences,
                ..FisherOptions::default()
            }),
            posterior: Some(PosteriorOptions {
                step: Some(1e-3),
                ..PosteriorOptions::default()
            }),
            metrics: true,
            profile: Some(ProfileRequest {
                settings: ProfileSettings {
                    max_points: 3,
                    ..ProfileSettings::default()
                },
                pids: Vec::new(),
            }),
            predictive_check: toy.then(|| PredictiveRequest {
                parameters: Vec::new(),
                variability: variability.clone(),
                options: PredictiveOptions {
                    groups: 5,
                    ..PredictiveOptions::new(4, 3)
                },
            }),
        };
        let cost = loaded(&built.cost);
        let evaluation = loaded(built.evaluation.as_ref().unwrap());
        // the first steps of the profiles come from the information of the sensitivities, as
        // the ones of a page
        let mut engines = Engines::new(
            &analyses,
            cost.clone(),
            Some(evaluation.clone()),
            Some(2),
            None,
        );
        let native = run_analyses(&analyses, &mut engines, &request, None).unwrap();
        let (answer, asks) = asked(
            AnalysisAsking::new(analyses.clone(), request.clone(), None).unwrap(),
            &cost,
            &evaluation,
        );
        assert!(asks > 3, "{name}: {asks}");
        assert_eq!(
            serde_json::to_value(&answer).unwrap(),
            serde_json::to_value(&native).unwrap(),
            "{name}"
        );
        // the jacobian `auto` of a page is the one of the forward sensitivities of the tables
        // it is asked for, which the native one of the sensitivities is to the bit
        let mut auto = request.clone();
        auto.fisher = Some(FisherOptions::default());
        let native = run_analyses(&analyses, &mut engines, &auto, None).unwrap();
        assert_eq!(native.fisher.as_ref().unwrap().jacobian_of, "sensitivities");
        let (answer, _) = asked(
            AnalysisAsking::new(analyses.clone(), auto, None).unwrap(),
            &cost,
            &evaluation,
        );
        assert_eq!(
            serde_json::to_value(&answer).unwrap(),
            serde_json::to_value(&native).unwrap(),
            "{name}: auto"
        );
    }
}

#[test]
fn the_analyses_of_the_cases_without_a_record_of_them_are_the_ones_of_sbmlsim() {
    // `testdata/fit/analyses/cases.json`: missing data, weights of zero and the likelihoods of
    // a fixed normal and Laplace noise, at the first point of their record
    #[derive(serde::Deserialize)]
    struct Record {
        cases: Vec<Entry>,
    }
    #[derive(serde::Deserialize)]
    struct Entry {
        case: String,
        parameter_set: Ordered<f64>,
        fisher: Value,
        posterior: Value,
        metrics: Value,
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fit/analyses/cases.json");
    let record: Record = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut failed = Vec::new();
    for entry in &record.cases {
        let name = entry.case.as_str();
        let case = Case::read(name);
        let set = ParameterSet {
            sid: "recorded".to_string(),
            values: entry.parameter_set.clone(),
        };
        let message = |miss: sbmlsim_fitproblem::analyses::Miss| match miss {
            sbmlsim_fitproblem::analyses::Miss::Failed(error) => error.message,
            sbmlsim_fitproblem::analyses::Miss::Pending => "pending".to_string(),
        };
        // the Fisher information, the posterior and the metrics of the document
        let run = |document: sbmlsim_fitproblem::FitProblem| -> [Result<Value, String>; 3] {
            let built = build(&document, &case.models()).unwrap();
            let analyses = Analyses::new(&document, &built).unwrap();
            let mut engines = Engines::new(
                &analyses,
                loaded(&built.cost),
                built.evaluation.as_ref().ok().map(loaded),
                Some(2),
                None,
            );
            let fisher =
                fisher_information(&analyses, &mut engines, &set, &FisherOptions::default());
            let posterior = posterior_laplace(
                &analyses,
                &mut engines,
                &set,
                fisher.as_ref().ok(),
                &PosteriorOptions::default(),
            );
            let metrics = fit_metrics(&analyses, &mut engines, &set);
            [
                fisher
                    .map(|f| serde_json::to_value(f).unwrap())
                    .map_err(message),
                posterior
                    .map(|p| serde_json::to_value(p).unwrap())
                    .map_err(message),
                metrics
                    .map(|m| serde_json::to_value(m).unwrap())
                    .map_err(message),
            ]
        };
        let [fisher, posterior, metrics] = run(case.document());
        let [converged_fisher, converged_posterior, converged_metrics] =
            run(case.converged_document());
        let mut compare = |what: &str,
                           got: Result<Value, String>,
                           converged: Result<Value, String>,
                           want: &Value| match (got, want.get("error")) {
            (Ok(got), None) => {
                let tolerance = if what == "metrics" {
                    analyses_tolerance()
                } else {
                    sensitivity_tolerance()
                };
                failed.extend(check_converged(
                    name,
                    what,
                    &got,
                    converged.as_ref().ok(),
                    want,
                    tolerance,
                ))
            }
            (Err(message), Some(error)) => {
                if error["message"].as_str() != Some(message.as_str()) {
                    failed.push(format!("{name}.{what}: '{message}' != {error}"));
                }
            }
            (got, _) => failed.push(format!("{name}.{what}: {got:?} against {want}")),
        };
        compare("fisher", fisher, converged_fisher, &entry.fisher);
        compare(
            "posterior",
            posterior,
            converged_posterior,
            &entry.posterior,
        );
        compare("metrics", metrics, converged_metrics, &entry.metrics);
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The analyses of `toy_decay` whose integrations fail at a rate of the decay of 1: the
/// integrator of every group allowed 25 steps, which the start of the fit (0.5) and the rates
/// 0.01 to 0.2 take and the rate 1 does not, at the parameter set `k`.
fn failing(k: f64) -> Setup {
    let case = Case::read("toy_decay");
    let mut document = case.document();
    for group in &mut document.groups {
        group.scan.settings.maximum_num_steps = 25;
    }
    let built = build(&document, &case.models()).unwrap();
    let analyses = Analyses::new(&document, &built).unwrap();
    let evaluation = built.evaluation.as_ref().ok().map(loaded);
    let engines = Engines::new(&analyses, loaded(&built.cost), evaluation, Some(1), None);
    let set = ParameterSet {
        sid: "failing".to_string(),
        values: Ordered(vec![("k".to_string(), k)]),
    };
    Setup {
        analyses,
        engines,
        set,
        record: Value::Null,
    }
}

#[test]
fn an_evaluation_which_fails_is_refused_by_the_metrics_and_the_fisher_information() {
    let mut s = failing(1.0);
    let failed = |miss: sbmlsim_fitproblem::analyses::Miss| match miss {
        sbmlsim_fitproblem::analyses::Miss::Failed(error) => error,
        sbmlsim_fitproblem::analyses::Miss::Pending => panic!("pending"),
    };
    // sbmlsim raises for the complete data of a failed simulation
    let err = failed(fit_metrics(&s.analyses, &mut s.engines, &s.set).unwrap_err());
    assert_eq!(err.kind, sbmlsim_fitproblem::ErrorKind::Analysis);
    assert!(err.message.contains("failed"), "{}", err.message);
    // the information of the residuals of a failure is no information of the data
    let err = failed(
        fisher_information(
            &s.analyses,
            &mut s.engines,
            &s.set,
            &FisherOptions::default(),
        )
        .unwrap_err(),
    );
    assert!(
        err.message.contains("Fisher information"),
        "{}",
        err.message
    );
}

#[test]
fn a_profile_of_a_failed_evaluation_has_points_which_did_not_converge() {
    // sbmlsim's cost of a failed evaluation is infinite: the scan above the optimum walks into
    // the rates whose integration fails, ends at the first such point, which did not converge,
    // and the profile has no class; the side below it is the one of a profile
    let mut s = failing(0.2);
    let settings = ProfileSettings {
        max_points: 10,
        ..ProfileSettings::default()
    };
    let result = profile_likelihood(&s.analyses, &mut s.engines, &s.set, &settings, &[]).unwrap();
    assert!(result.cost.is_finite());
    let profile = &result.profiles.0[0].1;
    let last = profile.costs.len() - 1;
    assert!(profile.costs[last].is_infinite(), "{:?}", profile.costs);
    assert!(!profile.converged[last]);
    assert!(
        profile.costs[..last].iter().all(|c| c.is_finite()),
        "{:?}",
        profile.costs
    );
    assert!(profile.converged[..last].iter().all(|c| *c));
    assert_eq!(profile.identifiability, None);
}

/// A source which marks the evaluations of some subjects of a predictive check as failed, and
/// gives another one the prediction `1e3` at every point, the residual of a failure.
struct FailingSubjects<'a> {
    engines: &'a mut Engines,
    calls: usize,
}

impl sbmlsim_fitproblem::analyses::Source for FailingSubjects<'_> {
    fn residuals(
        &mut self,
        of: sbmlsim_fitproblem::analyses::Of,
        points: &[Vec<f64>],
    ) -> Result<Vec<sbmlsim_fitproblem::analyses::Rows>, sbmlsim_fitproblem::analyses::Miss> {
        let mut rows = self.engines.residuals(of, points)?;
        if of == sbmlsim_fitproblem::analyses::Of::Subjects && points.len() > 1 {
            self.calls += 1;
            rows[0].failed = true;
            rows[1]
                .values
                .iter_mut()
                .for_each(|v| *v = sbmlsim_fit::FAILED_RESIDUAL);
        }
        Ok(rows)
    }

    fn sensitivities(
        &mut self,
        point: &[f64],
    ) -> Result<Vec<f64>, sbmlsim_fitproblem::analyses::Miss> {
        self.engines.sensitivities(point)
    }
}

#[test]
fn a_subject_which_fails_is_counted_by_its_flag() {
    let case = Case::read("toy_decay");
    let document = case.document();
    let models = case.models();
    let built = build(&document, &models).unwrap();
    let variability: Variability = serde_json::from_str(
        r#"{"factors": {"k": {"type": "LogNormal", "median": null, "cv": 0.3}}}"#,
    )
    .unwrap();
    let analyses = Analyses::new(&document, &built)
        .unwrap()
        .with_variability(&models, &variability, None)
        .unwrap();
    let mut engines = Engines::new(
        &analyses,
        loaded(&built.cost),
        built.evaluation.as_ref().ok().map(loaded),
        Some(1),
        None,
    );
    let mut source = FailingSubjects {
        engines: &mut engines,
        calls: 0,
    };
    let check = predictive_check(
        &analyses,
        &mut source,
        &[vec![0.2]],
        &variability,
        &PredictiveOptions::new(4, 3),
    )
    .unwrap();
    assert_eq!(source.calls, 1);
    // the flagged subject, and not the one whose predictions are the number 1e3
    assert_eq!(check.failed, 1);
    let n = check.points.columns.iter().position(|c| c == "n").unwrap();
    assert!(
        check
            .points
            .rows
            .iter()
            .all(|r| r[n] == serde_json::json!(3))
    );
}

/// The answer of analyses ask/tell, the host the native engine of the loaded models of the two
/// requests, and the number of its asks.
fn asked(
    mut asking: sbmlsim_fitproblem::analyses::AnalysisAsking,
    cost: &[(String, std::sync::Arc<sbmlsim_host::LoadedModel>)],
    evaluation: &[(String, std::sync::Arc<sbmlsim_host::LoadedModel>)],
) -> (sbmlsim_fitproblem::analyses::AnalysisAnswer, usize) {
    use sbmlsim_fitproblem::analyses::{AnalysisAsk, Of};
    let mut asks = 0;
    loop {
        match asking.ask().unwrap() {
            AnalysisAsk::Simulate(of, simulations) => {
                asks += 1;
                let models = if of == Of::Cost { cost } else { evaluation };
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
            AnalysisAsk::Observe(..) => panic!("no observable of the host"),
            AnalysisAsk::Done(answer) => return (*answer, asks),
        }
    }
}

#[test]
fn a_failed_evaluation_of_a_page_is_the_one_of_the_engine() {
    // the flag of a failed integration reaches the analyses of a page as it reaches the native
    // ones: the profile above the optimum ends at the first failed point alike
    use sbmlsim_fitproblem::analyses::{AnalysisAsking, AnalysisRequest, ProfileRequest};
    let s = failing(0.2);
    let request = AnalysisRequest {
        sample: None,
        parameter_set: Some(s.set.clone()),
        profile: Some(ProfileRequest {
            settings: ProfileSettings {
                max_points: 10,
                ..ProfileSettings::default()
            },
            pids: Vec::new(),
        }),
        ..AnalysisRequest::default()
    };
    let mut native = Engines::new(&s.analyses, loaded(s.analyses.cost()), None, Some(1), None)
        .without_sensitivities();
    let want = sbmlsim_fitproblem::analyses::run_analyses(&s.analyses, &mut native, &request, None)
        .unwrap();
    let cost = loaded(s.analyses.cost());
    let (got, _) = asked(
        AnalysisAsking::new(s.analyses.clone(), request, None).unwrap(),
        &cost,
        &cost,
    );
    assert_eq!(
        serde_json::to_value(&got).unwrap(),
        serde_json::to_value(&want).unwrap()
    );
    let profile = &got.profile.as_ref().unwrap().profiles.0[0].1;
    assert!(profile.costs.iter().any(|c| c.is_infinite()));
}

/// A source of the engines whose clock reads `start` and then one second more at every read.
struct Clocked<'a> {
    engines: &'a mut Engines,
    now: std::cell::Cell<f64>,
    asked: std::cell::RefCell<Vec<Vec<u64>>>,
}

impl sbmlsim_fitproblem::analyses::Source for Clocked<'_> {
    fn residuals(
        &mut self,
        of: sbmlsim_fitproblem::analyses::Of,
        points: &[Vec<f64>],
    ) -> Result<Vec<sbmlsim_fitproblem::analyses::Rows>, sbmlsim_fitproblem::analyses::Miss> {
        if of == sbmlsim_fitproblem::analyses::Of::Cost {
            for point in points {
                self.asked
                    .borrow_mut()
                    .push(point.iter().map(|v| v.to_bits()).collect());
            }
        }
        self.engines.residuals(of, points)
    }

    fn sensitivities(
        &mut self,
        point: &[f64],
    ) -> Result<Vec<f64>, sbmlsim_fitproblem::analyses::Miss> {
        self.engines.sensitivities(point)
    }

    fn parallel_cost(&self) -> Option<&sbmlsim_fit::Problem> {
        self.engines.parallel_cost()
    }

    fn seconds(&self) -> Option<f64> {
        let now = self.now.get();
        self.now.set(now + 1.0);
        Some(now)
    }
}

#[test]
fn the_timeout_of_the_profiles_counts_from_their_scans() {
    // a clock which reads 100 s when the analysis begins, as after a fit of 100 s, and a second
    // more at every read: the scans begin at 101 s, the two scans of `p1` begin 1 and 2 s later,
    // within the timeout of 2.5 s, and the ones of `p2` 3 and 4 s later, after it
    // The engine has parallel workers, but the deadline must admit the scans in order.
    let mut s = setup("posterior_correlated", 4);
    let mut source = Clocked {
        engines: &mut s.engines,
        now: std::cell::Cell::new(100.0),
        asked: std::cell::RefCell::new(Vec::new()),
    };
    let settings = ProfileSettings {
        max_points: 2,
        timeout: Some(2.5),
        ..ProfileSettings::default()
    };
    let result = profile_likelihood(
        &s.analyses,
        &mut source,
        &s.set,
        &settings,
        &["p1".to_string(), "p2".to_string()],
    )
    .unwrap();
    assert_eq!(result.profiles.0.len(), 1, "{:?}", result.incomplete);
    assert_eq!(result.profiles.0[0].0, "p1");
    let (pid, why) = &result.incomplete.0[0];
    assert_eq!(pid, "p2");
    assert!(
        why.contains("the scan below the optimum") && why.contains("timeout of 2.5 s"),
        "{why}"
    );
}

#[test]
fn the_cost_of_a_point_of_a_profile_is_the_one_its_fit_evaluated() {
    // the fit of the other parameters evaluated its optimum, whose residuals and failure are
    // the ones of the point: a profile asks for no point of a scan twice (a likelihood whose
    // residual vector carries the constant rows of a fixed noise, which the request does not
    // send); the optimum is evaluated twice, by the cost of the analysis and by the Fisher
    // information of its first steps, as sbmlsim evaluates it
    let mut s = setup("posterior_correlated", 1);
    let mut source = Clocked {
        engines: &mut s.engines,
        now: std::cell::Cell::new(0.0),
        asked: std::cell::RefCell::new(Vec::new()),
    };
    let settings = ProfileSettings {
        max_points: 3,
        ..ProfileSettings::default()
    };
    profile_likelihood(
        &s.analyses,
        &mut source,
        &s.set,
        &settings,
        &["p1".to_string()],
    )
    .unwrap();
    let asked = source.asked.borrow();
    let optimum: Vec<u64> = s
        .analyses
        .engine_point(&s.analyses.to_scale(&s.analyses.values_of(&s.set).unwrap()))
        .iter()
        .map(|v| v.to_bits())
        .collect();
    let mut twice: Vec<&Vec<u64>> = asked
        .iter()
        .filter(|point| asked.iter().filter(|other| other == point).count() > 1)
        .collect();
    twice.dedup();
    assert_eq!(
        twice,
        vec![&optimum],
        "a point of a scan was asked for twice"
    );
}

#[test]
fn a_predictive_check_simulates_the_groups_of_its_mappings_alone() {
    // `two_models`, of one mapping per group, the integration of the second group allowed one
    // step, which fails: a check of the first mapping simulates no condition of the second, as
    // sbmlsim simulates no group of no chosen mapping, and answers with no failed subject; a
    // check of the second mapping fails where its simulations fail
    let case = Case::read("two_models");
    let mut document = case.document();
    document.groups[1].scan.settings.maximum_num_steps = 1;
    let models = case.models();
    let built = build(&document, &models).unwrap();
    let variability: Variability = serde_json::from_str(
        r#"{"factors": {"ka": {"type": "LogNormal", "median": null, "cv": 0.2}}}"#,
    )
    .unwrap();
    let values: Vec<f64> = document.parameters.iter().map(|p| p.start).collect();
    let check = |indices: Option<Vec<usize>>| {
        let analyses = Analyses::new(&document, &built)
            .unwrap()
            .with_variability(&models, &variability, indices.as_deref())
            .unwrap();
        let mut engines = Engines::new(
            &analyses,
            loaded(&built.cost),
            built.evaluation.as_ref().ok().map(loaded),
            Some(1),
            None,
        );
        let options = PredictiveOptions {
            indices,
            groups: 5,
            ..PredictiveOptions::new(4, 2)
        };
        predictive_check(
            &analyses,
            &mut engines,
            std::slice::from_ref(&values),
            &variability,
            &options,
        )
    };
    let first = check(Some(vec![0])).unwrap();
    assert_eq!(first.failed, 0);
    let index = first
        .points
        .columns
        .iter()
        .position(|c| c == "index")
        .unwrap();
    let pred = first
        .points
        .columns
        .iter()
        .position(|c| c == "PRED")
        .unwrap();
    assert!(
        first
            .points
            .rows
            .iter()
            .all(|r| r[index] == serde_json::json!(0))
    );
    assert!(first.points.rows.iter().all(|r| r[pred].is_number()));
    for indices in [Some(vec![1]), None] {
        let sbmlsim_fitproblem::analyses::Miss::Failed(err) = check(indices.clone()).unwrap_err()
        else {
            panic!("a failure")
        };
        assert!(
            err.message.contains("cannot be simulated") || err.message.contains("failed"),
            "{indices:?}: {}",
            err.message
        );
    }
}

/// A measurement at the end of the short arm precedes a dose in the long arm.
/// Measurements at earlier doses see the state after the dose in both arms.
#[test]
fn subjects_share_only_compatible_dose_prefixes() {
    use sbmlsim_fitproblem::analyses::{Of, Source};
    use serde_json::json;

    let case = Case::read("toy_decay");
    let models = case.models();
    let mut doc = case.problem()["problem"].clone();
    doc["settings"]["data_at_change"] = json!("after");
    doc["parameters"][0]["groups"] = json!([0, 1]);
    let group = doc["groups"][0].clone();
    doc["groups"].as_array_mut().unwrap().push(group);
    doc["groups"][1]["id"] = json!("ToyDecay|short");
    doc["groups"][1]["simulation"] = json!("short");
    doc["groups"][1]["mappings"] = json!([1]);
    let mapping = doc["mappings"][0].clone();
    doc["mappings"].as_array_mut().unwrap().push(mapping);
    doc["mappings"][1]["id"] = json!("ToyDecay.short");
    doc["mappings"][1]["mapping"] = json!("short");
    doc["mappings"][1]["group"] = json!(1);
    doc["mappings"][1]["data"]["x"] = json!([0, 1, 2, 3, 4]);
    for (group, end) in [(0, 8), (1, 4)] {
        let sim = &mut doc["groups"][group]["scan"]["scan"]["simulation"];
        sim["end"] = json!(end);
        sim["steps"] = Value::Null;
        let times: Vec<_> = (0..end).collect();
        sim["changes"] = json!([{"times": times, "values": {"A": 1.0}}]);
    }
    let variability = serde_json::from_value(json!({"factors": {}})).unwrap();
    let evaluate = |doc: &Value, indices: Option<&[usize]>| {
        let document = serde_json::from_value(doc.clone()).unwrap();
        let built = build(&document, &models).unwrap();
        let analyses = Analyses::new(&document, &built)
            .unwrap()
            .with_variability(&models, &variability, indices)
            .unwrap();
        let mut engines = Engines::new(
            &analyses,
            loaded(&built.cost),
            built.evaluation.as_ref().ok().map(loaded),
            Some(1),
            None,
        );
        let rows = engines.residuals(Of::Subjects, &[vec![0.2]]).unwrap();
        assert!(!rows[0].failed);
        (
            analyses.request(Of::Subjects).unwrap().conditions.len(),
            rows[0].values.clone(),
        )
    };
    let (n, together) = evaluate(&doc, None);
    let mut separate = evaluate(&doc, Some(&[0])).1;
    separate.extend(evaluate(&doc, Some(&[1])).1);
    assert_eq!(together, separate);
    assert!(together[2] > together[9]);
    assert_eq!(n, 1);
    doc["groups"][1]["scan"]["scan"]["simulation"]["changes"][0]["values"]["A"] = json!(2.0);
    assert_eq!(evaluate(&doc, None).0, 2);
}
