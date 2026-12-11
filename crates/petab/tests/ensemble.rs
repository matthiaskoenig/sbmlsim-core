//! The prediction bands of an ensemble: the statistics of the members against a direct
//! computation from the predictions of every member, the quantiles of `sbmlsim-stats` and of
//! numpy's weighted `inverted_cdf`, the weights, failed members, the observation of the noise
//! model as a mixture, ask/tell as a page runs it (the answer of the batch to the bit), and the
//! members of profiles, runs and samples. The problems are the conversion problem of the live
//! demo of the documentation, with other noise models, and the problem of Boehm et al. 2014.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sbmlsim_abi::SimulationResult;
use sbmlsim_host::{LoadedModel, ModuleCache, NativeCRuntime};
use sbmlsim_petab::analyses::{PredictedCurve, ProfileRequest};
use sbmlsim_petab::ensemble::{
    BandSettings, EnsembleAsk, EnsembleAsking, EnsemblePrediction, profile_members, run_members,
    sample_members, weighted_quantile,
};
use sbmlsim_petab::sample::{Method, SampleSettings};
use sbmlsim_petab::{Executor, InMemory, Options, PetabProblem, Plan};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn files_of(directory: &Path) -> InMemory {
    let mut files: InMemory = HashMap::new();
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        files.insert(name, std::fs::read(&path).unwrap());
    }
    files
}

fn plan_of(files: &InMemory) -> Plan {
    let problem = PetabProblem::read("problem.yaml", files).unwrap();
    Plan::new(&problem, &Options::default()).unwrap()
}

/// The conversion problem of the live demo, its observables of the noise `noise` of the scale
/// `sigma` (a number, or the observable times a number).
fn conversion(distribution: &str, sigma: &str) -> Plan {
    let mut files = files_of(&root().join("docs/demo/conversion"));
    files.insert(
        "observables.tsv".into(),
        format!(
            "observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution\n\
             obs_a\tA\t{sigma}\t{distribution}\nobs_b\tB\t{sigma}\t{distribution}\n"
        )
        .into_bytes(),
    );
    plan_of(&files)
}

fn boehm() -> Plan {
    let path = root().join("apps/petab-dashboard/examples/Boehm_JProteomeRes2014/problem.yaml");
    Plan::new(&PetabProblem::from_path(path).unwrap(), &Options::default()).unwrap()
}

/// `n` members around a point, every value scaled by a factor between 0.7 and 1.3.
fn members_around(x: &[f64], n: usize) -> Vec<Vec<f64>> {
    (0..n)
        .map(|k| {
            x.iter()
                .enumerate()
                .map(|(j, v)| {
                    let u = ((k * 7 + j * 13 + 3) % 17) as f64 / 16.0;
                    v * (0.7 + 0.6 * u)
                })
                .collect()
        })
        .collect()
}

/// The text of an answer, the same for the same bits (`NaN` included, which `==` is not).
fn bits(answer: &EnsemblePrediction) -> String {
    format!("{answer:?}")
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a == b || (a - b).abs() <= tolerance * a.abs().max(b.abs())
}

/// The predictions of every member, by member and curve.
fn predictions(
    executor: &Executor,
    members: &[Vec<f64>],
    points: usize,
) -> Vec<Vec<PredictedCurve>> {
    members
        .iter()
        .map(|x| executor.predict(x, points).unwrap())
        .collect()
}

#[test]
fn the_statistics_are_the_ones_of_the_predictions_of_the_members() {
    let plan = conversion("normal", "0.04");
    let executor = Executor::new(plan).unwrap();
    let members = members_around(&[0.6, 0.25], 25);
    let settings = BandSettings {
        points: 60,
        levels: vec![0.5, 0.9],
        quantiles: vec![0.0, 0.1, 1.0],
        batch: 7,
        ..BandSettings::default()
    };
    let answer = executor.predict_ensemble(&members, &settings).unwrap();
    let curves = predictions(&executor, &members, 60);
    assert_eq!(answer.members, 25);
    assert!(answer.failures.is_empty());
    assert!(!answer.weighted);
    assert_eq!(answer.parameters, ["k1", "k2"]);
    assert_eq!(answer.curves.len(), curves[0].len());
    for (c, curve) in answer.curves.iter().enumerate() {
        let first = &curves[0][c];
        assert_eq!(
            (&curve.observable, &curve.experiment),
            (&first.observable, &first.experiment)
        );
        assert_eq!(curve.simulation, first.simulation);
        assert_eq!(curve.time, first.time);
        assert_eq!(curve.distribution, "normal");
        assert!(curve.observation.is_none());
        // the change of the dose at 5 has two rows of its time, before and after it
        assert_eq!(curve.time.iter().filter(|t| **t == 5.0).count(), 2);
        let p = &curve.prediction;
        assert_eq!(p.bands.len(), 2);
        assert_eq!(p.quantiles.len(), 3);
        for t in 0..curve.time.len() {
            let values: Vec<f64> = curves.iter().map(|m| m[c].values[t]).collect();
            let n = values.len() as f64;
            let mean = values.iter().sum::<f64>() / n;
            let std = (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt();
            assert!(close(p.mean[t], mean, 1e-13), "{} {mean}", p.mean[t]);
            assert!(
                close(p.std[t], std, 1e-9) || std < 1e-15,
                "{} {std}",
                p.std[t]
            );
            let q = |q: f64| sbmlsim_stats::uncertainty::quantile(&values, q).unwrap();
            assert_eq!(p.median[t], q(0.5));
            assert_eq!(
                (p.bands[0].lower[t], p.bands[0].upper[t]),
                (q(0.25), q(0.75))
            );
            assert_eq!(p.bands[1].lower[t], q((1.0 - 0.9) / 2.0));
            assert_eq!(p.bands[1].upper[t], q((1.0 + 0.9) / 2.0));
            let min = values.iter().copied().fold(f64::INFINITY, f64::min);
            let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            assert_eq!(p.quantiles[0][t], min);
            assert_eq!(p.quantiles[1][t], q(0.1));
            assert_eq!(p.quantiles[2][t], max);
        }
    }
    // an ensemble of one member is its prediction
    let one = executor.predict_ensemble(&members[..1], &settings).unwrap();
    for (curve, predicted) in one.curves.iter().zip(&curves[0]) {
        assert_eq!(curve.prediction.median, predicted.values);
        assert_eq!(curve.prediction.mean, predicted.values);
        assert!(curve.prediction.std.iter().all(|s| *s == 0.0));
    }
}

#[test]
fn the_batches_and_the_threads_do_not_change_the_answer() {
    let plan = conversion("normal", "0.04");
    let executor = Executor::new(plan).unwrap();
    let members = members_around(&[0.6, 0.25], 30);
    let of = |batch: usize, threads: usize| {
        let settings = BandSettings {
            batch,
            noise: true,
            ..BandSettings::default()
        };
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| executor.predict_ensemble(&members, &settings).unwrap())
    };
    let reference = bits(&of(1024, 4));
    assert_eq!(bits(&of(1, 4)), reference);
    assert_eq!(bits(&of(5, 1)), reference);
}

/// The quantile `q` of values with weights, directly: the smallest value whose share of the
/// total weight of the values up to it reaches `q`.
fn inverted_cdf(values: &[f64], weights: &[f64], q: f64) -> f64 {
    let mut pairs: Vec<(f64, f64)> = values
        .iter()
        .copied()
        .zip(weights.iter().copied())
        .collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = weights.iter().sum();
    let mut sum = 0.0;
    for (value, weight) in &pairs {
        sum += weight;
        if weight > &0.0 && sum / total >= q {
            return *value;
        }
    }
    pairs.last().unwrap().0
}

#[test]
fn weights_are_the_members_repeated() {
    let plan = conversion("normal", "0.04");
    let executor = Executor::new(plan).unwrap();
    let members = members_around(&[0.6, 0.25], 12);
    let weights: Vec<f64> = (0..12).map(|k| [1.0, 2.0, 3.0, 0.0][k % 4]).collect();
    let settings = BandSettings {
        points: 40,
        quantiles: vec![0.0, 0.3, 1.0],
        weights: Some(weights.clone()),
        ..BandSettings::default()
    };
    let weighted = executor.predict_ensemble(&members, &settings).unwrap();
    assert!(weighted.weighted);
    let repeated: Vec<Vec<f64>> = members
        .iter()
        .zip(&weights)
        .flat_map(|(x, w)| std::iter::repeat_n(x.clone(), *w as usize))
        .collect();
    let plain = executor
        .predict_ensemble(
            &repeated,
            &BandSettings {
                points: 40,
                quantiles: vec![0.0, 0.3, 1.0],
                ..BandSettings::default()
            },
        )
        .unwrap();
    let curves = predictions(&executor, &members, 40);
    for (c, (a, b)) in weighted.curves.iter().zip(&plain.curves).enumerate() {
        for t in 0..a.time.len() {
            assert!(close(a.prediction.mean[t], b.prediction.mean[t], 1e-13));
            assert!(close(a.prediction.std[t], b.prediction.std[t], 1e-6));
            let values: Vec<f64> = curves.iter().map(|m| m[c].values[t]).collect();
            let (l1, l2) = ((1.0 - 0.68) / 2.0, (1.0 + 0.68) / 2.0);
            let (l3, l4) = ((1.0 - 0.95) / 2.0, (1.0 + 0.95) / 2.0);
            for (k, q) in [0.5, l1, l2, l3, l4, 0.0, 0.3, 1.0].iter().enumerate() {
                let expected = inverted_cdf(&values, &weights, *q);
                let got = match k {
                    0 => a.prediction.median[t],
                    1 | 2 => [
                        a.prediction.bands[0].lower[t],
                        a.prediction.bands[0].upper[t],
                    ][k - 1],
                    3 | 4 => [
                        a.prediction.bands[1].lower[t],
                        a.prediction.bands[1].upper[t],
                    ][k - 3],
                    _ => a.prediction.quantiles[k - 5][t],
                };
                assert_eq!(got, expected, "q {q} at {t}");
            }
        }
    }
}

#[test]
fn a_weighted_quantile_is_the_one_of_numpy() {
    // np.quantile([1, 2, 3, 4], q, weights=[0, 1, 1, 2], method="inverted_cdf")
    let values = [1.0, 2.0, 3.0, 4.0];
    let weights = [0.0, 1.0, 1.0, 2.0];
    let expected = [
        (0.0, 2.0),
        (0.25, 2.0),
        (0.26, 3.0),
        (0.5, 3.0),
        (0.51, 4.0),
        (1.0, 4.0),
    ];
    for (q, value) in expected {
        assert_eq!(weighted_quantile(&values, &weights, q), value, "q {q}");
    }
    assert!(weighted_quantile(&[], &[], 0.5).is_nan());
}

/// A prediction of an ensemble driven ask/tell with the simulations on the native engine one
/// after the other, as a page drives it, the results of the simulations of the member `fail`
/// replaced by a failure.
fn asked(
    plan: &Plan,
    members: &[Vec<f64>],
    settings: &BandSettings,
    fail: Option<usize>,
) -> EnsemblePrediction {
    let runtime = NativeCRuntime::new(None, ModuleCache::Default).unwrap();
    let models: Vec<Arc<LoadedModel>> = (0..plan.models.len())
        .map(|k| {
            Arc::new(
                runtime
                    .load_document(&plan.models[k].document, &[])
                    .unwrap(),
            )
        })
        .collect();
    let mut instances: Vec<_> = models
        .iter()
        .map(|model| model.instantiate_native().unwrap())
        .collect();
    let mut asking = EnsembleAsking::new(plan, members, settings).unwrap();
    let n = plan.simulations.len();
    let mut member = 0;
    loop {
        match asking.ask() {
            EnsembleAsk::Simulate(simulations) => {
                let results: Vec<Result<SimulationResult, String>> = simulations
                    .iter()
                    .enumerate()
                    .map(|(k, simulation)| {
                        if Some(member + k / n) == fail {
                            return Err("the integration failed".to_string());
                        }
                        instances[simulation.model]
                            .simulate(&simulation.request)
                            .map_err(|error| error.to_string())
                    })
                    .collect();
                member += simulations.len() / n;
                // a tell of the wrong number of results is refused
                assert!(asking.tell(&results[1..]).is_err());
                asking.tell(&results).unwrap();
            }
            EnsembleAsk::Done(answer) => return *answer,
        }
    }
}

#[test]
fn a_page_predicts_the_ensemble_of_the_batch_to_the_bit() {
    let plan = boehm();
    let executor = Executor::new(plan.clone()).unwrap();
    let members = members_around(&plan.nominal(), 24);
    let weights: Vec<f64> = (0..24).map(|k| 1.0 + (k % 5) as f64).collect();
    for weights in [None, Some(weights)] {
        let settings = BandSettings {
            points: 50,
            quantiles: vec![0.05, 0.95],
            noise: true,
            batch: 10,
            weights,
            ..BandSettings::default()
        };
        let native = executor.predict_ensemble(&members, &settings).unwrap();
        let page = asked(&plan, &members, &settings, None);
        assert_eq!(bits(&page), bits(&native));
        assert_eq!(native.curves.len(), 3);
        assert!(native.curves.iter().all(|c| c.observation.is_some()));
    }
}

#[test]
fn a_failed_member_is_counted_and_left_out() {
    let plan = conversion("normal", "0.04");
    let members = members_around(&[0.6, 0.25], 9);
    let settings = BandSettings {
        points: 30,
        noise: true,
        batch: 4,
        ..BandSettings::default()
    };
    let failed = asked(&plan, &members, &settings, Some(3));
    assert_eq!(failed.failures.len(), 1);
    assert_eq!(failed.failures[0].0, 3);
    assert!(
        failed.failures[0].1.contains("the integration failed"),
        "{}",
        failed.failures[0].1
    );
    let mut without = members.clone();
    without.remove(3);
    let rest = asked(&plan, &without, &settings, None);
    assert_eq!(failed.members, 9);
    assert_eq!(format!("{:?}", failed.curves), format!("{:?}", rest.curves));
    // a failed member of weight 0 changes nothing either
    let weights: Vec<f64> = (0..9).map(|k| if k == 3 { 5.0 } else { 1.0 }).collect();
    let weighted = asked(
        &plan,
        &members,
        &BandSettings {
            weights: Some(weights),
            ..settings.clone()
        },
        Some(3),
    );
    let equal = asked(
        &plan,
        &without,
        &BandSettings {
            weights: Some(vec![1.0; 8]),
            ..settings
        },
        None,
    );
    assert_eq!(
        format!("{:?}", weighted.curves),
        format!("{:?}", equal.curves)
    );
}

/// The distribution function of the observation of a member at `y`.
fn member_cdf(distribution: &str, value: f64, sigma: f64, y: f64) -> f64 {
    let (z, scale) = match distribution {
        "normal" | "laplace" => (y - value, sigma),
        _ => (y.ln() - value.ln(), sigma),
    };
    let u = z / scale;
    if distribution.ends_with("laplace") {
        if u < 0.0 {
            0.5 * u.exp()
        } else {
            1.0 - 0.5 * (-u).exp()
        }
    } else {
        0.5 * libm::erfc(-u / std::f64::consts::SQRT_2)
    }
}

#[test]
fn the_observation_is_the_mixture_of_the_noise_models_of_the_members() {
    for distribution in ["normal", "laplace", "log-normal", "log-laplace"] {
        let plan = conversion(distribution, "0.1");
        let executor = Executor::new(plan).unwrap();
        let members = members_around(&[0.6, 0.25], 15);
        let weights: Vec<f64> = (0..15).map(|k| 0.5 + (k % 3) as f64).collect();
        let settings = BandSettings {
            points: 20,
            quantiles: vec![0.01, 0.3],
            noise: true,
            weights: Some(weights.clone()),
            ..BandSettings::default()
        };
        let answer = executor.predict_ensemble(&members, &settings).unwrap();
        let curves = predictions(&executor, &members, 20);
        let total: f64 = weights.iter().sum();
        for (c, curve) in answer.curves.iter().enumerate() {
            assert_eq!(curve.distribution, distribution);
            let o = curve.observation.as_ref().unwrap();
            for t in 0..curve.time.len() {
                let values: Vec<f64> = curves.iter().map(|m| m[c].values[t]).collect();
                if values.iter().any(|v| v.is_nan() || *v <= 0.0) {
                    continue;
                }
                let cdf = |y: f64| {
                    values
                        .iter()
                        .zip(&weights)
                        .map(|(v, w)| w * member_cdf(distribution, *v, 0.1, y))
                        .sum::<f64>()
                        / total
                };
                let checks = [
                    (0.5, o.median[t]),
                    (0.16, o.bands[0].lower[t]),
                    (0.84, o.bands[0].upper[t]),
                    (0.025, o.bands[1].lower[t]),
                    (0.975, o.bands[1].upper[t]),
                    (0.01, o.quantiles[0][t]),
                    (0.3, o.quantiles[1][t]),
                ];
                for (q, y) in checks {
                    assert!(
                        (cdf(y) - q).abs() < 1e-12,
                        "{distribution} q {q}: F({y}) = {}",
                        cdf(y)
                    );
                }
                // the moments of the mixture
                let (mean, second): (f64, f64) = values
                    .iter()
                    .zip(&weights)
                    .map(|(v, w)| {
                        let s2: f64 = 0.01;
                        let (m, var) = match distribution {
                            "normal" => (*v, s2),
                            "laplace" => (*v, 2.0 * s2),
                            "log-normal" => {
                                let m = v * (0.5 * s2).exp();
                                (m, (s2.exp() - 1.0) * m * m)
                            }
                            _ => {
                                let m = v / (1.0 - s2);
                                (m, v * v / (1.0 - 4.0 * s2) - m * m)
                            }
                        };
                        (w * m, w * (var + m * m))
                    })
                    .fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
                let mean = mean / total;
                let std = (second / total - mean * mean).sqrt();
                assert!(
                    close(o.mean[t], mean, 1e-12),
                    "{distribution} {} {mean}",
                    o.mean[t]
                );
                assert!(
                    close(o.std[t], std, 1e-8),
                    "{distribution} {} {std}",
                    o.std[t]
                );
            }
        }
    }
}

#[test]
fn the_noise_of_one_member_is_its_noise_model() {
    let plan = conversion("normal", "0.04");
    let executor = Executor::new(plan).unwrap();
    let x = vec![0.6, 0.25];
    let answer = executor
        .predict_ensemble(
            std::slice::from_ref(&x),
            &BandSettings {
                points: 20,
                noise: true,
                ..BandSettings::default()
            },
        )
        .unwrap();
    let predicted = executor.predict(&x, 20).unwrap();
    let z = sbmlsim_stats::special::normal_ppf(0.975);
    for (curve, p) in answer.curves.iter().zip(&predicted) {
        let o = curve.observation.as_ref().unwrap();
        for t in 0..p.values.len() {
            assert!(close(o.median[t], p.values[t], 1e-14));
            assert!(close(o.mean[t], p.values[t], 0.0));
            assert!(close(o.std[t], 0.04, 1e-15));
            assert!(close(o.bands[1].upper[t], p.values[t] + 0.04 * z, 1e-13));
            assert!(close(o.bands[1].lower[t], p.values[t] - 0.04 * z, 1e-13));
        }
    }
}

#[test]
fn settings_and_members_out_of_their_range_are_refused() {
    let plan = conversion("normal", "0.04");
    let x = vec![0.6, 0.25];
    let refused = |members: &[Vec<f64>], settings: BandSettings| {
        EnsembleAsking::new(&plan, members, &settings)
            .unwrap_err()
            .to_string()
    };
    let one = std::slice::from_ref(&x);
    assert!(refused(&[], BandSettings::default()).contains("no members"));
    assert!(refused(&[vec![0.6]], BandSettings::default()).contains("member 0"));
    assert!(refused(&[vec![0.6, f64::NAN]], BandSettings::default()).contains("member 0"));
    let level = |levels: Vec<f64>| BandSettings {
        levels,
        ..BandSettings::default()
    };
    assert!(refused(one, level(vec![1.0])).contains("level"));
    assert!(refused(one, level(vec![0.0])).contains("level"));
    let quantile = BandSettings {
        quantiles: vec![1.5],
        ..BandSettings::default()
    };
    assert!(refused(one, quantile).contains("quantile"));
    let weights = |weights: Vec<f64>| BandSettings {
        weights: Some(weights),
        ..BandSettings::default()
    };
    assert!(refused(one, weights(vec![1.0, 1.0])).contains("weights"));
    assert!(refused(one, weights(vec![-1.0])).contains("weights"));
    assert!(refused(one, weights(vec![0.0])).contains("positive sum"));
    assert!(
        refused(
            one,
            BandSettings {
                points: 0,
                ..BandSettings::default()
            }
        )
        .contains("time")
    );
    assert!(
        refused(
            one,
            BandSettings {
                batch: 0,
                ..BandSettings::default()
            }
        )
        .contains("batch")
    );
    // the settings are read from JSON with their defaults, unknown fields refused
    let read: BandSettings = serde_json::from_str(r#"{"levels": [0.9], "noise": true}"#).unwrap();
    assert_eq!(
        read,
        BandSettings {
            levels: vec![0.9],
            noise: true,
            ..BandSettings::default()
        }
    );
    assert!(serde_json::from_str::<BandSettings>(r#"{"level": 0.9}"#).is_err());
}

#[test]
fn the_members_of_a_profile_are_its_points_below_the_threshold() {
    let plan = conversion("normal", "0.04");
    let executor = Executor::new(plan).unwrap();
    let x = executor
        .fit(&sbmlsim_fit::Settings::default(), 2)
        .unwrap()
        .x;
    let profiles = executor
        .profile_likelihood(&x, &ProfileRequest::default(), 2)
        .unwrap();
    let members = profile_members(&profiles, None);
    let below: usize = profiles
        .profiles
        .iter()
        .map(|p| {
            p.objectives
                .iter()
                .filter(|o| **o <= profiles.threshold)
                .count()
        })
        .sum();
    assert!(
        members.len() > 5 && members.len() <= below + 1,
        "{} of {below}",
        members.len()
    );
    assert_eq!(members[0], profiles.x);
    for member in &members {
        // the objective of a problem without priors is the negative log-likelihood, without
        // the uniform densities of the bounds which the log posterior carries
        let objective = -executor.evaluate(member).llh;
        assert!(
            objective <= profiles.threshold + 1e-6,
            "{objective} {}",
            profiles.threshold
        );
    }
    // a lower threshold keeps fewer points, every one of them below it
    let lower = profiles.minimum + 0.25 * (profiles.threshold - profiles.minimum);
    let fewer = profile_members(&profiles, Some(lower));
    assert!(fewer.len() < members.len() && !fewer.is_empty());
    for member in &fewer {
        assert!(-executor.evaluate(member).llh <= lower + 1e-6);
    }
    // each point once
    for (k, a) in members.iter().enumerate() {
        assert!(!members[k + 1..].contains(a));
    }
}

#[test]
fn the_members_of_runs_and_samples() {
    let points = vec![vec![1.0], vec![2.0], vec![3.0], vec![4.0]];
    let objectives = [10.5, 10.0, f64::NAN, 13.0];
    assert_eq!(
        run_members(&objectives, &points, 1.0, None),
        vec![vec![2.0], vec![1.0]]
    );
    assert_eq!(
        run_members(&objectives, &points, f64::INFINITY, None).len(),
        3
    );
    assert_eq!(
        run_members(&objectives, &points, 0.0, None),
        vec![vec![2.0]]
    );
    // the runs whose optimizer converged alone, the best of them the best one
    let statuses: Vec<String> = [
        "RelativeCostTolerance",
        "MaxIterations",
        "PopulationConverged",
        "Failed",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(
        run_members(&objectives, &points, 1.0, Some(&statuses)),
        vec![vec![1.0]]
    );
    assert_eq!(
        run_members(&objectives, &points, f64::INFINITY, Some(&statuses)),
        vec![vec![1.0]]
    );

    let plan = conversion("normal", "0.04");
    let executor = Executor::new(plan).unwrap();
    let settings = SampleSettings {
        method: Method::ParallelTempering,
        samples: 40,
        seed: 3,
        ..SampleSettings::default()
    };
    let answer = executor.sample(&[vec![0.6, 0.25]], &settings).unwrap();
    let posterior = &answer.values[0];
    assert_eq!(answer.chains.chains[0].beta, 1.0);
    assert!(answer.chains.chains[1].beta < 1.0);
    let members = sample_members(&answer, Some(10), 3).unwrap();
    let expected: Vec<Vec<f64>> = posterior.iter().skip(10).step_by(3).cloned().collect();
    assert_eq!(members, expected);
    let burn_in = answer.chains.diagnostics.burn_in;
    assert_eq!(
        sample_members(&answer, None, 1).unwrap().len(),
        41 - burn_in
    );
    assert!(sample_members(&answer, None, 0).is_err());
}

#[test]
fn a_weighted_ensemble_whose_members_of_weight_fail_is_refused() {
    let plan = conversion("normal", "0.04");
    let members = members_around(&[0.6, 0.25], 9);
    // the member 3 alone weighs something, and every simulation fails
    let weights: Vec<f64> = (0..9).map(|k| if k == 3 { 5.0 } else { 0.0 }).collect();
    let settings = BandSettings {
        points: 30,
        batch: 4,
        weights: Some(weights),
        ..BandSettings::default()
    };
    let mut asking = EnsembleAsking::new(&plan, &members, &settings).unwrap();
    let EnsembleAsk::Simulate(simulations) = asking.ask() else {
        panic!("the members are simulated first")
    };
    let results: Vec<Result<SimulationResult, String>> = simulations
        .iter()
        .map(|_| Err("the integration failed".to_string()))
        .collect();
    let message = asking.tell(&results).unwrap_err().to_string();
    assert!(
        message.contains("every member of a positive weight failed")
            && message.contains("member 3, ")
            && message.contains("the integration failed"),
        "{message}"
    );
}
