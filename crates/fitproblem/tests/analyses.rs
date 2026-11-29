//! The analyses of the oracle fixtures through the engine are the ones of sbmlsim 0.57 at the
//! recorded parameter set of every case which has them (`analyses` of a record: `hctz_pk`,
//! `toy_decay`, `posterior_correlated`): the Fisher information, the Laplace posterior and the
//! tables of the metrics within `1e-9` of their field, and the profile of one parameter within
//! `1e-3` of its field, the rule of the record where the C library is glibc, and `1e-5` of the
//! analyses with another one.
//!
//! The profile of `KI__HCTZEX_k` of `hctz_pk` fits `Ka_dis_hctz` and `GU__HCTZABS_k` again at
//! every point, which end on the ridge of their product, where a fit ends depends on the noise of
//! its steps: sbmlsim's own profiles from the parameter set moved by `1e-13` to `1e-9` end up to
//! 6 % apart in `Ka_dis_hctz` (`tests/data/hctz_pk_profile_nudged.json`, written by sbmlsim's
//! `scripts/analysis_oracles.py`, 19 profiles). The values of the parameters at a point are held
//! to the envelope of those profiles, widened by half its width, for what a sample of the noise
//! does not reach, and at least by `1e-3` of their field; everything else of the profile, its
//! costs, the held parameter and the interval, to the rule of the record.
//!
//! The predictive checks of `tests/data/predictive_check.json`, sbmlsim's `predictive_check` of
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
use support::{Case, field_differences};

use sbmlsim_fitproblem::analyses::{PredictiveOptions, Variability, predictive_check};

/// The cases whose record has analyses.
const CASES: [&str; 3] = ["toy_decay", "posterior_correlated", "hctz_pk"];

/// The rule of the analyses: within `1e-9` of the field with glibc, `1e-5` otherwise.
fn analyses_tolerance() -> f64 {
    if cfg!(all(target_os = "linux", target_env = "gnu")) {
        1e-9
    } else {
        1e-5
    }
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
    let case = Case::read(name);
    let document = case.document();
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
    let mut found = Vec::new();
    field_differences(got, want, &format!("{name}.{what}"), tolerance, &mut found);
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
            analyses_tolerance(),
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
            analyses_tolerance(),
        ));
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn the_metrics_are_the_ones_of_sbmlsim() {
    let mut failed = Vec::new();
    for name in CASES {
        let mut s = setup(name, 2);
        let metrics = fit_metrics(&s.analyses, &mut s.engines, &s.set)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let got = serde_json::to_value(&metrics).unwrap();
        failed.extend(check(
            name,
            "metrics",
            &got,
            &s.record["metrics"],
            analyses_tolerance(),
        ));
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Where the paths of the profile of `KI__HCTZEX_k` of `hctz_pk` leave the envelope of the
/// profiles of sbmlsim from its moved parameter set, widened by `1e-3` of the field.
fn on_the_ridge(paths: &Value) -> Vec<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/hctz_pk_profile_nudged.json");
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
            // the envelope of a sample of the noise of the steps, widened by half its width
            // for what the sample did not reach, and by the rule of the profile
            let margin = (PROFILE_TOLERANCE * scale).max(0.5 * (high - low));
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
                .join("tests/data/predictive_check.json")
        },
        std::path::PathBuf::from,
    );
    // read from the text, so the factors of a variability keep their order
    let record: Record = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut failed = Vec::new();
    for check in &record.checks {
        let name = check.name.as_str();
        let case = Case::read(&check.case);
        let document = case.document();
        let models = case.models();
        let built = build(&document, &models).unwrap();
        let variability = &check.variability;
        let analyses = Analyses::new(&document, &built)
            .unwrap()
            .with_variability(&models, variability)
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
        let got = serde_json::to_value(&result).unwrap();
        failed.extend(check_fields(name, &got, &check.result));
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

fn check_fields(name: &str, got: &Value, want: &Value) -> Vec<String> {
    check(name, "predictive_check", got, want, analyses_tolerance())
}

/// Every analysis of a request at the recorded parameter set of a case, with `threads`.
fn every_analysis(name: &str, threads: usize) -> Value {
    use sbmlsim_fitproblem::analyses::{AnalysisRequest, ProfileRequest, run_analyses};
    let mut s = setup(name, threads);
    let request = AnalysisRequest {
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
        predictive_check: None,
    };
    let answer = run_analyses(&s.analyses, &mut s.engines, &request, None)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    serde_json::to_value(&answer).unwrap()
}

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
    let built = build_with(&document, &models, &Options { fit: Some(options) }).unwrap();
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
        let built = build_with(&document, &models, &Options { fit: Some(options) }).unwrap();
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
fn a_factor_of_a_target_a_simulation_sets_is_refused_naming_it() {
    let case = Case::read("hctz_pk");
    let document = case.document();
    let models = case.models();
    let built = build(&document, &models).unwrap();
    let variability: Variability = serde_json::from_str(
        r#"{"factors": {"IVDOSE_hctz": {"type": "LogNormal", "median": null, "cv": 0.2}}}"#,
    )
    .unwrap();
    let err = Analyses::new(&document, &built)
        .unwrap()
        .with_variability(&models, &variability)
        .unwrap_err();
    assert_eq!(err.kind, sbmlsim_fitproblem::ErrorKind::Unsupported);
    assert!(
        err.message.contains("sets 'IVDOSE_hctz'") && err.message.contains("Beermann1976"),
        "{}",
        err.message
    );
    // a covariance of the factors, of which the check takes the correlation only
    let variability: Variability = serde_json::from_str(
        r#"{"factors": {"KI__HCTZEX_k": {"type": "LogNormal", "median": null, "cv": 0.2}},
            "covariance": [{"targets": ["KI__HCTZEX_k"], "matrix": [[0.04]], "kind":
            "covariance", "scale": "log", "units": null}]}"#,
    )
    .unwrap();
    let err = Analyses::new(&document, &built)
        .unwrap()
        .with_variability(&models, &variability)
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
        AnalysisAsk, AnalysisAsking, AnalysisRequest, JacobianOf, Of, PredictiveRequest,
        ProfileRequest, run_analyses,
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
            s.analyses.with_variability(&models, &variability).unwrap()
        } else {
            s.analyses.clone()
        };
        let request = AnalysisRequest {
            parameter_set: Some(s.set.clone()),
            // a host hands in tables, which carry no sensitivities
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
                    n_subjects: 4,
                    groups: 5,
                    seed: 3,
                    ..PredictiveOptions::default()
                },
            }),
        };
        let cost = loaded(&built.cost);
        let evaluation = loaded(built.evaluation.as_ref().unwrap());
        // the first steps of the profiles come from the information of the differences, as
        // the ones of a page
        let mut engines = Engines::new(
            &analyses,
            cost.clone(),
            Some(evaluation.clone()),
            Some(2),
            None,
        )
        .without_sensitivities();
        let native = run_analyses(&analyses, &mut engines, &request, None).unwrap();
        let mut asking = AnalysisAsking::new(analyses, request, None).unwrap();
        let mut asks = 0;
        let answer = loop {
            match asking.ask().unwrap() {
                AnalysisAsk::Simulate(of, simulations) => {
                    asks += 1;
                    let models = if of == Of::Cost { &cost } else { &evaluation };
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
                AnalysisAsk::Observe(..) => panic!("{name} has no observable of the host"),
                AnalysisAsk::Done(answer) => break answer,
            }
        };
        assert!(asks > 3, "{name}: {asks}");
        assert_eq!(
            serde_json::to_value(&*answer).unwrap(),
            serde_json::to_value(&native).unwrap(),
            "{name}"
        );
    }
}
