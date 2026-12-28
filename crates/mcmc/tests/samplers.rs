//! The samplers on analytic targets: the mean and the covariance of a correlated normal
//! distribution within their Monte Carlo errors, both modes of a bimodal target, the box of
//! the bounds, and the chains of a seed, which are the same on every target (the hashes of
//! their bits hold natively and under wasmtime), and whose stop answers the iterations it
//! completed.

use sbmlsim_mcmc::nuts::{Gradient, sample_nuts};
use sbmlsim_mcmc::{
    Ask, Chains, EnsembleSettings, LogDensity, MassMatrix, Method, NutsSettings, ProposalSettings,
    SampleSettings, Sampler, TemperingSettings, sample,
};

/// The mean and the covariance of the correlated normal target.
const MEAN: [f64; 2] = [1.0, -2.0];
const COVARIANCE: [[f64; 2]; 2] = [[1.0, 1.6], [1.6, 4.0]];

/// The log density of the correlated normal target.
fn normal(x: &[f64]) -> f64 {
    let det = COVARIANCE[0][0] * COVARIANCE[1][1] - COVARIANCE[0][1] * COVARIANCE[1][0];
    let precision = [
        [COVARIANCE[1][1] / det, -COVARIANCE[0][1] / det],
        [-COVARIANCE[1][0] / det, COVARIANCE[0][0] / det],
    ];
    let dx = [x[0] - MEAN[0], x[1] - MEAN[1]];
    let mut q = 0.0;
    for i in 0..2 {
        for j in 0..2 {
            q += dx[i] * precision[i][j] * dx[j];
        }
    }
    -0.5 * q
}

fn densities(f: fn(&[f64]) -> f64) -> impl FnMut(&[Vec<f64>]) -> Vec<LogDensity> {
    move |points| points.iter().map(|x| LogDensity::of(f(x))).collect()
}

const WIDE: ([f64; 2], [f64; 2]) = ([-30.0, -30.0], [30.0, 30.0]);

/// The samples of the chains of the posterior after the burn-in.
fn posterior(chains: &Chains) -> Vec<&Vec<f64>> {
    let from = chains.diagnostics.burn_in;
    let tempered = matches!(
        chains.method,
        Method::ParallelTempering | Method::AdaptiveParallelTempering
    );
    let of = if tempered { 1 } else { chains.chains.len() };
    chains.chains[..of]
        .iter()
        .flat_map(|chain| chain.x[from..].iter())
        .collect()
}

/// Asserts that the samples have the mean and the covariance of the target within their
/// Monte Carlo errors: four standard errors of the effective sample size.
fn assert_normal(chains: &Chains, label: &str) {
    assert!(
        chains.diagnostics.converged,
        "{label}: {:?}",
        chains.diagnostics
    );
    let samples = posterior(chains);
    let n = samples.len() as f64;
    let mean: Vec<f64> = (0..2)
        .map(|j| samples.iter().map(|x| x[j]).sum::<f64>() / n)
        .collect();
    let ess = &chains.diagnostics.ess;
    for j in 0..2 {
        let error = (COVARIANCE[j][j] / ess[j]).sqrt();
        assert!(
            (mean[j] - MEAN[j]).abs() < 4.0 * error,
            "{label}: the mean {mean:?} (error {error}, ess {ess:?})"
        );
    }
    eprintln!(
        "{label}: mean {mean:?}, ess {ess:?}, burn-in {}, tau {:?}",
        chains.diagnostics.burn_in, chains.diagnostics.autocorrelation
    );
    let smallest = ess[0].min(ess[1]);
    for i in 0..2 {
        for j in 0..2 {
            let c = samples
                .iter()
                .map(|x| (x[i] - mean[i]) * (x[j] - mean[j]))
                .sum::<f64>()
                / (n - 1.0);
            // the standard error of a covariance of normal samples:
            // sqrt((s_ij^2 + s_ii s_jj) / n)
            let error = ((COVARIANCE[i][j].powi(2) + COVARIANCE[i][i] * COVARIANCE[j][j])
                / smallest)
                .sqrt();
            assert!(
                (c - COVARIANCE[i][j]).abs() < 4.0 * error,
                "{label}: the covariance {i} {j} {c} (error {error}, ess {ess:?})"
            );
        }
    }
}

#[test]
fn adaptive_metropolis_samples_a_correlated_normal_distribution() {
    let settings = SampleSettings {
        samples: 20_000,
        seed: 1,
        ..SampleSettings::default()
    };
    let chains = sample(
        &settings,
        &WIDE.0,
        &WIDE.1,
        &[vec![5.0, 5.0]],
        densities(normal),
    )
    .unwrap();
    assert_eq!(chains.chains.len(), 1);
    assert_eq!(chains.chains[0].x.len(), 20_001);
    let acceptance = chains.chains[0].acceptance;
    // the scale of the proposal adapts to the target rate of 0.234
    assert!((acceptance - 0.234).abs() < 0.05, "{acceptance}");
    assert_normal(&chains, "adaptive metropolis");
}

#[test]
fn the_chains_of_several_starts_are_independent_and_one_batch() {
    let settings = SampleSettings {
        samples: 5_000,
        seed: 2,
        ..SampleSettings::default()
    };
    let starts = vec![vec![0.0, 0.0], vec![3.0, 3.0], vec![-3.0, -6.0]];
    let mut batches = Vec::new();
    let chains = sample(&settings, &WIDE.0, &WIDE.1, &starts, |points| {
        batches.push(points.len());
        points.iter().map(|x| LogDensity::of(normal(x))).collect()
    })
    .unwrap();
    assert_eq!(chains.chains.len(), 3);
    assert_eq!(batches[0], 3, "the starts are the first batch");
    assert!(batches.iter().all(|&n| n <= 3));
    for (chain, start) in chains.chains.iter().zip(&starts) {
        assert_eq!(&chain.x[0], start);
    }
    assert_eq!(chains.diagnostics.burn_ins.len(), 3);
    assert_normal(&chains, "three chains");
}

#[test]
fn parallel_tempering_samples_the_posterior_with_its_first_chain() {
    for method in [Method::ParallelTempering, Method::AdaptiveParallelTempering] {
        let settings = SampleSettings {
            method,
            samples: 10_000,
            seed: 3,
            ..SampleSettings::default()
        };
        let chains = sample(
            &settings,
            &WIDE.0,
            &WIDE.1,
            &[MEAN.to_vec()],
            densities(normal),
        )
        .unwrap();
        assert_eq!(chains.chains.len(), 4);
        assert_eq!(chains.swap_rates.len(), 3);
        assert_eq!(chains.chains[0].beta, 1.0);
        assert!(
            chains
                .swap_rates
                .iter()
                .all(|&rate| rate > 0.0 && rate < 1.0)
        );
        assert_normal(&chains, method.name());
    }
}

#[test]
fn the_ensemble_samples_a_correlated_normal_distribution() {
    let settings = SampleSettings {
        method: Method::Ensemble,
        samples: 4_000,
        seed: 4,
        ensemble: Some(EnsembleSettings {
            walkers: Some(16),
            ..EnsembleSettings::default()
        }),
        ..SampleSettings::default()
    };
    let mut batches = Vec::new();
    let chains = sample(&settings, &WIDE.0, &WIDE.1, &[vec![4.0, 4.0]], |points| {
        batches.push(points.len());
        points.iter().map(|x| LogDensity::of(normal(x))).collect()
    })
    .unwrap();
    assert_eq!(chains.chains.len(), 16);
    // the walkers start in the ball of the start, a thousandth of the bounds around it
    assert_eq!(chains.chains[0].x[0], vec![4.0, 4.0]);
    for chain in &chains.chains {
        assert!(
            chain.x[0].iter().all(|v| (v - 4.0).abs() <= 0.06),
            "{:?}",
            chain.x[0]
        );
    }
    // the walkers of a half are one batch
    assert_eq!(batches[0], 16);
    assert!(batches[1..].iter().all(|&n| n <= 8));
    assert_eq!(batches.len(), 1 + 2 * 4_000);
    assert_normal(&chains, "ensemble");
}

/// Two narrow modes at `x = -4` and `x = 4`.
fn bimodal(x: &[f64]) -> f64 {
    let mode = |m: f64| -0.5 * ((x[0] - m).powi(2) + x[1].powi(2)) / 0.25;
    let (a, b) = (mode(-4.0), mode(4.0));
    a.max(b) + (-(a - b).abs()).exp().ln_1p()
}

/// The fraction of the samples of the posterior in the mode at `x = 4`.
fn right(chains: &Chains) -> f64 {
    let x = &chains.chains[0].x;
    x.iter().filter(|x| x[0] > 0.0).count() as f64 / x.len() as f64
}

#[test]
fn parallel_tempering_visits_both_modes_of_a_bimodal_target() {
    let bounds = ([-10.0, -10.0], [10.0, 10.0]);
    let start = vec![-4.0, 0.0];
    let metropolis = SampleSettings {
        samples: 10_000,
        seed: 5,
        ..SampleSettings::default()
    };
    let stuck = sample(
        &metropolis,
        &bounds.0,
        &bounds.1,
        std::slice::from_ref(&start),
        densities(bimodal),
    )
    .unwrap();
    assert_eq!(right(&stuck), 0.0, "a single chain stays in its mode");
    for method in [Method::ParallelTempering, Method::AdaptiveParallelTempering] {
        let settings = SampleSettings {
            method,
            samples: 10_000,
            seed: 5,
            tempering: Some(TemperingSettings {
                chains: Some(6),
                ..TemperingSettings::default()
            }),
            ..SampleSettings::default()
        };
        let chains = sample(
            &settings,
            &bounds.0,
            &bounds.1,
            std::slice::from_ref(&start),
            densities(bimodal),
        )
        .unwrap();
        let fraction = right(&chains);
        assert!(
            (0.3..0.7).contains(&fraction),
            "{}: {fraction} of the samples in the second mode",
            method.name()
        );
    }
}

#[test]
fn a_proposal_outside_of_the_bounds_is_rejected_without_being_asked() {
    for method in [
        Method::AdaptiveMetropolis,
        Method::ParallelTempering,
        Method::Ensemble,
    ] {
        let settings = SampleSettings {
            method,
            samples: 3_000,
            seed: 6,
            ..SampleSettings::default()
        };
        let (lower, upper) = ([0.0, 0.0], [1.0, 2.0]);
        let mut asked = 0;
        let chains = sample(&settings, &lower, &upper, &[vec![0.5, 0.5]], |points| {
            for x in points {
                assert!(
                    x[0] >= 0.0 && x[0] <= 1.0 && x[1] >= 0.0 && x[1] <= 2.0,
                    "{x:?}"
                );
            }
            asked += points.len();
            vec![LogDensity::of(0.0); points.len()]
        })
        .unwrap();
        assert_eq!(chains.evaluations, asked);
        // a flat density in the box: its samples are uniform
        let x = &chains.chains[0].x;
        let mean = x.iter().map(|x| x[1]).sum::<f64>() / x.len() as f64;
        assert!((mean - 1.0).abs() < 0.15, "{}: {mean}", method.name());
    }
}

/// The FNV-1a hash of the bits of the samples and densities of every chain.
fn hash(chains: &Chains) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |value: f64| {
        for byte in value.to_bits().to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for chain in &chains.chains {
        for x in &chain.x {
            x.iter().copied().for_each(&mut add);
        }
        chain.log_posterior.iter().copied().for_each(&mut add);
    }
    hash
}

fn settings_of(method: Method) -> SampleSettings {
    SampleSettings {
        method,
        samples: 300,
        seed: 7,
        proposal: method.metropolis().then(|| ProposalSettings {
            cov0: Some(sbmlsim_mcmc::Covariance::Scale(0.5)),
            ..ProposalSettings::default()
        }),
        ..SampleSettings::default()
    }
}

#[test]
fn a_seed_gives_the_same_bits_on_every_target() {
    // the hashes hold natively and under wasmtime
    let expected = [
        (Method::AdaptiveMetropolis, 7_188_238_735_096_237_105u64),
        (Method::ParallelTempering, 11_538_492_737_108_747_619),
        (
            Method::AdaptiveParallelTempering,
            12_285_164_518_812_952_041,
        ),
        (Method::Ensemble, 14_040_085_276_944_396_332),
    ];
    let mut found = Vec::new();
    for (method, _) in expected {
        let settings = settings_of(method);
        let run = || {
            sample(
                &settings,
                &WIDE.0,
                &WIDE.1,
                &[vec![0.5, 0.5]],
                densities(normal),
            )
            .unwrap()
        };
        let (a, b) = (run(), run());
        assert_eq!(a, b, "{}", method.name());
        let other = sample(
            &SampleSettings {
                seed: 8,
                ..settings.clone()
            },
            &WIDE.0,
            &WIDE.1,
            &[vec![0.5, 0.5]],
            densities(normal),
        )
        .unwrap();
        assert_ne!(hash(&a), hash(&other), "{}", method.name());
        found.push((method, hash(&a)));
    }
    assert_eq!(found, expected);
}

#[test]
fn a_stopped_sampling_answers_the_iterations_it_completed() {
    for method in [
        Method::AdaptiveMetropolis,
        Method::ParallelTempering,
        Method::Ensemble,
    ] {
        let settings = settings_of(method);
        let full = sample(
            &settings,
            &WIDE.0,
            &WIDE.1,
            &[vec![0.5, 0.5]],
            densities(normal),
        )
        .unwrap();
        let mut sampler = Sampler::new(&settings, &WIDE.0, &WIDE.1, &[vec![0.5, 0.5]]).unwrap();
        let mut asks = 0;
        while let Ask::Evaluate(points) = sampler.ask() {
            asks += 1;
            if asks == 102 {
                // in the middle of an iteration of an ensemble, after its first half
                sampler.stop();
                continue;
            }
            // an ask without a tell asks for the same points
            assert_eq!(sampler.ask(), Ask::Evaluate(points.clone()));
            let told: Vec<LogDensity> = points.iter().map(|x| LogDensity::of(normal(x))).collect();
            sampler.tell(&told).unwrap();
        }
        let stopped = sampler.chains();
        assert!(stopped.stopped);
        let n = stopped.iterations + 1;
        assert!(n > 40 && n < 102, "{} {n}", method.name());
        for (a, b) in stopped.chains.iter().zip(&full.chains) {
            assert_eq!(a.x[..], b.x[..n], "{}", method.name());
            assert_eq!(a.log_posterior[..], b.log_posterior[..n]);
        }
        assert!(!full.stopped);
    }
}

#[test]
fn a_tell_of_other_points_and_a_start_of_no_density_are_refused() {
    let settings = SampleSettings::default();
    let mut sampler = Sampler::new(&settings, &WIDE.0, &WIDE.1, &[vec![0.0, 0.0]]).unwrap();
    assert!(
        sampler.tell(&[LogDensity::of(0.0)]).is_err(),
        "a tell without an ask"
    );
    assert_eq!(sampler.ask(), Ask::Evaluate(vec![vec![0.0, 0.0]]));
    let message = sampler.tell(&[]).unwrap_err().to_string();
    assert!(message.contains("0 densities of 1 points"), "{message}");
    let message = sampler
        .tell(&[LogDensity::of(f64::NAN)])
        .unwrap_err()
        .to_string();
    assert!(message.contains("no finite log posterior"), "{message}");
    let outside = Sampler::new(&settings, &WIDE.0, &WIDE.1, &[vec![0.0, 31.0]]).unwrap_err();
    assert!(
        outside.to_string().contains("inside the bounds"),
        "{outside}"
    );
    let tempering = SampleSettings {
        method: Method::ParallelTempering,
        ..SampleSettings::default()
    };
    let starts =
        Sampler::new(&tempering, &WIDE.0, &WIDE.1, &[vec![0.0; 2], vec![1.0; 2]]).unwrap_err();
    assert!(
        starts.to_string().contains("2 starts of 4 chains"),
        "{starts}"
    );
}

/// The normal target cut at `x0 = 0`: no density to the right of it.
fn half_normal(x: &[f64]) -> f64 {
    if x[0] > 0.0 {
        f64::NEG_INFINITY
    } else {
        normal(x)
    }
}

#[test]
fn the_walkers_drawn_where_the_density_is_none_are_drawn_again() {
    let settings = SampleSettings {
        method: Method::Ensemble,
        samples: 50,
        seed: 5,
        ensemble: Some(EnsembleSettings {
            walkers: Some(12),
            ball: 0.01,
            ..EnsembleSettings::default()
        }),
        ..SampleSettings::default()
    };
    // a start on the edge: about half of the ball around it has no density
    let start = vec![0.0, -2.0];
    let mut batches = Vec::new();
    let mut run = || {
        let mut sizes = Vec::new();
        let chains = sample(
            &settings,
            &WIDE.0,
            &WIDE.1,
            std::slice::from_ref(&start),
            |points| {
                sizes.push(points.len());
                points
                    .iter()
                    .map(|x| LogDensity::of(half_normal(x)))
                    .collect()
            },
        )
        .unwrap();
        batches.push(sizes);
        chains
    };
    let (a, b) = (run(), run());
    // one seed draws the same walkers again
    assert_eq!(a, b);
    assert_eq!(batches[0][0], 12);
    // the walkers of no density are asked for again, and the walkers of a density are not
    let mut sampler =
        Sampler::new(&settings, &WIDE.0, &WIDE.1, std::slice::from_ref(&start)).unwrap();
    let Ask::Evaluate(first) = sampler.ask() else {
        panic!("the starts are asked first")
    };
    let told: Vec<LogDensity> = first
        .iter()
        .map(|x| LogDensity::of(half_normal(x)))
        .collect();
    let none = told.iter().filter(|density| !density.is_finite()).count();
    assert!(none > 0 && none < 12, "{none}");
    sampler.tell(&told).unwrap();
    let Ask::Evaluate(again) = sampler.ask() else {
        panic!("the walkers of no density are asked for again")
    };
    assert_eq!(again.len(), none);
    assert!(again.iter().all(|point| !first.contains(point)));
    for chain in &a.chains {
        assert!(chain.log_posterior[0].is_finite(), "{:?}", chain.x[0]);
        assert!(chain.x[0][0] <= 0.0);
    }

    // walkers which never find a density are refused, naming the walker and its start
    let nowhere = |x: &[f64]| -> f64 {
        if x == [0.0, -2.0] {
            0.0
        } else {
            f64::NEG_INFINITY
        }
    };
    let mut sampler =
        Sampler::new(&settings, &WIDE.0, &WIDE.1, std::slice::from_ref(&start)).unwrap();
    let message = loop {
        let Ask::Evaluate(points) = sampler.ask() else {
            panic!("the sampling is refused before it starts")
        };
        let told: Vec<LogDensity> = points.iter().map(|x| LogDensity::of(nowhere(x))).collect();
        if let Err(error) = sampler.tell(&told) {
            break error.to_string();
        }
    };
    assert!(
        message.contains("the walker 1 of the ensemble") && message.contains("start 0"),
        "{message}"
    );
}

/// The log density of the correlated normal target and its gradient.
fn normal_gradients(points: &[Vec<f64>]) -> Result<Vec<Option<Gradient>>, ()> {
    let det = COVARIANCE[0][0] * COVARIANCE[1][1] - COVARIANCE[0][1] * COVARIANCE[1][0];
    Ok(points
        .iter()
        .map(|x| {
            let dx = [x[0] - MEAN[0], x[1] - MEAN[1]];
            Some(Gradient {
                density: LogDensity::of(normal(x)),
                gradient: vec![
                    -(COVARIANCE[1][1] * dx[0] - COVARIANCE[0][1] * dx[1]) / det,
                    -(COVARIANCE[0][0] * dx[1] - COVARIANCE[1][0] * dx[0]) / det,
                ],
            })
        })
        .collect())
}

#[test]
fn the_no_u_turn_sampler_gives_the_same_bits_on_every_target() {
    // the hashes hold natively and under wasmtime, in a box of a finite, a half open and an
    // open side, whose map takes the logarithms and exponentials of libm
    let expected = [
        (MassMatrix::Diagonal, 6_447_169_135_507_698_185u64),
        (MassMatrix::Dense, 5_258_587_038_297_605_311u64),
    ];
    let mut found = Vec::new();
    for (mass_matrix, _) in expected {
        let settings = SampleSettings {
            method: Method::Nuts,
            samples: 300,
            seed: 7,
            nuts: Some(NutsSettings {
                mass_matrix,
                tune: 200,
                ..NutsSettings::default()
            }),
            ..SampleSettings::default()
        };
        let run = |settings: &SampleSettings| {
            sample_nuts(
                settings,
                &[-20.0, f64::NEG_INFINITY],
                &[20.0, 30.0],
                &[vec![0.5, 0.5]],
                normal_gradients,
                || false,
            )
            .unwrap()
        };
        let (a, b) = (run(&settings), run(&settings));
        assert_eq!(a, b, "{mass_matrix:?}");
        assert_normal(&a, "nuts");
        let other = run(&SampleSettings {
            seed: 8,
            ..settings.clone()
        });
        assert_ne!(hash(&a), hash(&other), "{mass_matrix:?}");
        found.push((mass_matrix, hash(&a)));
    }
    assert_eq!(found, expected);
}
