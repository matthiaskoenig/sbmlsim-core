//! The samples of the posterior of a document (`analyses::posterior_sample`): the chains of the
//! samplers of `sbmlsim-mcmc` on the cost of the problem sample the posterior its Laplace
//! approximation expands, start at the density of the parameter set, and are the same on any
//! number of threads and of a host which simulates their batches itself, as a page does.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::analyses::{
    Analyses, AnalysisAsk, AnalysisAsking, AnalysisRequest, FisherOptions, Of, ParameterSet,
    PosteriorOptions, SampleOptions, posterior_laplace, posterior_sample, run_analyses,
};
use sbmlsim_fitproblem::build;
use sbmlsim_fitproblem::native::Engines;
use sbmlsim_mcmc::{Method, NutsSettings, ProposalSettings, SampleSettings};
use sbmlsim_scan::Ordered;
use support::Case;
use support::engine::loaded;

struct Setup {
    analyses: Analyses,
    engines: Engines,
    set: ParameterSet,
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
    let recorded = case.record["analyses"]["parameter_set"]
        .as_object()
        .unwrap()
        .clone();
    let values = Ordered(
        document
            .parameters
            .iter()
            .map(|p| (p.id.clone(), recorded[&p.id].as_f64().unwrap()))
            .collect(),
    );
    Setup {
        analyses,
        engines,
        set: ParameterSet {
            sid: "recorded".to_string(),
            values,
        },
    }
}

/// The mean and the standard deviation of every column of the samples of chains from `from`.
fn moments(chains: &[&Vec<Vec<f64>>], from: usize, k: usize) -> (Vec<f64>, Vec<f64>) {
    let rows: Vec<&Vec<f64>> = chains.iter().flat_map(|c| c[from..].iter()).collect();
    let n = rows.len() as f64;
    let mean: Vec<f64> = (0..k)
        .map(|j| rows.iter().map(|r| r[j]).sum::<f64>() / n)
        .collect();
    let sd = (0..k)
        .map(|j| (rows.iter().map(|r| (r[j] - mean[j]).powi(2)).sum::<f64>() / (n - 1.0)).sqrt())
        .collect();
    (mean, sd)
}

/// The chains of every sampler sample the posterior the Laplace approximation expands, where
/// that one is a normal inside the bounds: their standard deviations within 35 % of its, the
/// means of the samplers within a quarter of it of each other, and at a parameter set which is
/// the optimum (`toy_decay`) within a third of it of the set.
#[test]
fn the_samples_are_the_ones_of_the_posterior_of_the_laplace_approximation() {
    for name in ["toy_decay", "posterior_correlated"] {
        let mut s = setup(name, 4);
        let laplace = posterior_laplace(
            &s.analyses,
            &mut s.engines,
            &s.set,
            None,
            &PosteriorOptions::default(),
        )
        .unwrap();
        assert!(
            laplace.problems.is_empty(),
            "{name}: {:?}",
            laplace.problems
        );
        let k = laplace.pids.len();
        let z = s.analyses.to_scale(&laplace.values);
        let sd: Vec<f64> = (0..k).map(|i| laplace.covariance[i][i].sqrt()).collect();
        let mut means: Vec<Vec<f64>> = Vec::new();
        for method in [Method::AdaptiveMetropolis, Method::Ensemble, Method::Nuts] {
            let metropolis = method == Method::AdaptiveMetropolis;
            let options = SampleOptions {
                // the chains of an adaptive Metropolis sampling, one per start
                starts: if metropolis {
                    vec![laplace.values.clone(); 4]
                } else {
                    Vec::new()
                },
                settings: SampleSettings {
                    method,
                    samples: match method {
                        Method::AdaptiveMetropolis => 6000,
                        Method::Nuts => 500,
                        _ => 1500,
                    },
                    nuts: (method == Method::Nuts).then(|| NutsSettings {
                        tune: 300,
                        ..NutsSettings::default()
                    }),
                    seed: 3,
                    proposal: metropolis.then(|| ProposalSettings {
                        cov0: Some(sbmlsim_mcmc::Covariance::Matrix(laplace.covariance.clone())),
                        ..ProposalSettings::default()
                    }),
                    ..SampleSettings::default()
                },
            };
            let sample = posterior_sample(&s.analyses, &mut s.engines, &s.set, &options)
                .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(sample.sigma2, laplace.sigma2, "{name}");
            assert_eq!(sample.pids, laplace.pids);
            let chains: Vec<&Vec<Vec<f64>>> = sample.chains.chains.iter().map(|c| &c.x).collect();
            let from = sample
                .chains
                .diagnostics
                .burn_in
                .max(sample.chains.iterations / 5);
            let (mean, spread) = moments(&chains, from, k);
            for i in 0..k {
                // the parameter set of `posterior_correlated` is not the mode of its posterior
                assert!(
                    name != "toy_decay" || (mean[i] - z[i]).abs() < sd[i] / 3.0,
                    "{name} {method:?} {}: mean {} of {} +- {}",
                    laplace.pids[i],
                    mean[i],
                    z[i],
                    sd[i]
                );
                assert!(
                    (spread[i] / sd[i] - 1.0).abs() < 0.35,
                    "{name} {method:?} {}: sd {} of {}",
                    laplace.pids[i],
                    spread[i],
                    sd[i]
                );
                let rhat = sample.chains.diagnostics.rhat[i];
                assert!(
                    rhat < 1.1,
                    "{name} {method:?} {}: rhat {rhat}",
                    laplace.pids[i]
                );
            }
            means.push(mean);
        }
        // the samplers sample one posterior, the one of the gradient included
        for i in 0..k {
            for other in [1, 2] {
                assert!(
                    (means[0][i] - means[other][i]).abs() < sd[i] / 4.0,
                    "{name} {}: the means {} and {} of the samplers",
                    laplace.pids[i],
                    means[0][i],
                    means[other][i]
                );
            }
        }
    }
}

/// The first sample of a chain is its start, the parameter set, whose density is the cost of
/// the problem there over the variance of the sampling, and a request of the analyses answers
/// the same samples on any number of threads.
#[test]
fn a_sampling_starts_at_the_parameter_set_and_is_the_same_on_any_number_of_threads() {
    for name in ["toy_decay", "posterior_correlated", "likelihood_gsd"] {
        let mut answers = Vec::new();
        for threads in [1, 3] {
            let mut s = setup(name, threads);
            let request = AnalysisRequest {
                sample: Some(SampleOptions {
                    starts: Vec::new(),
                    settings: SampleSettings {
                        method: Method::ParallelTempering,
                        samples: 60,
                        seed: 11,
                        ..SampleSettings::default()
                    },
                }),
                ..AnalysisRequest::default()
            };
            let answer = run_analyses(&s.analyses, &mut s.engines, &request, Some(&s.set))
                .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let mut sample = answer.sample.unwrap();
            let z = s.analyses.to_scale(&sample.values);
            let first = &sample.chains.chains[0];
            assert_eq!(first.x[0], z, "{name}");
            if name == "toy_decay" {
                // a least squares: the cost over `2 cost / (n - k)`
                let half = (sample.n - z.len() as u64) as f64 / 2.0;
                assert!(
                    (first.log_posterior[0] + half).abs() < 1e-9 * half,
                    "{name}"
                );
                assert_eq!(first.log_prior[0], 0.0);
            } else {
                assert_eq!(sample.sigma2, 1.0, "{name}");
            }
            assert!(first.log_posterior[0].is_finite());
            assert_eq!(sample.chains.iterations, 60);
            assert_eq!(first.x.len(), 61);
            sample.seconds = 0.0;
            answers.push(serde_json::to_string(&sample).unwrap());
        }
        assert_eq!(answers[0], answers[1], "{name}");
    }
}

/// What a sampling cannot run is refused naming it.
#[test]
fn a_sampling_refuses_a_start_outside_of_the_bounds() {
    let mut s = setup("toy_decay", 1);
    let k = s.analyses.document().parameters.len();
    let options = SampleOptions {
        starts: vec![vec![-1.0; k]],
        settings: SampleSettings::default(),
    };
    let error = posterior_sample(&s.analyses, &mut s.engines, &s.set, &options).unwrap_err();
    assert!(
        format!("{error:?}").contains("outside of the bounds"),
        "{error:?}"
    );
    let options = SampleOptions {
        starts: vec![vec![1.0; k + 1]],
        settings: SampleSettings::default(),
    };
    let error = posterior_sample(&s.analyses, &mut s.engines, &s.set, &options).unwrap_err();
    assert!(format!("{error:?}").contains("values of the"), "{error:?}");
}

/// The No-U-Turn sampler reports its adaptation, and a source without the sensitivities of the
/// problem refuses it naming them.
#[test]
fn the_sampler_of_the_gradient_needs_the_sensitivities_of_the_problem() {
    let options = SampleOptions {
        starts: Vec::new(),
        settings: SampleSettings {
            method: Method::Nuts,
            samples: 40,
            seed: 2,
            nuts: Some(NutsSettings {
                chains: 2,
                tune: 60,
                ..NutsSettings::default()
            }),
            ..SampleSettings::default()
        },
    };
    let mut s = setup("posterior_correlated", 2);
    let sample = posterior_sample(&s.analyses, &mut s.engines, &s.set, &options).unwrap();
    let statistics = sample.chains.nuts.as_ref().unwrap();
    assert_eq!(statistics.tuned, 60);
    assert_eq!(sample.chains.chains.len(), 2);
    assert_eq!(sample.chains.iterations, 40);
    assert!(statistics.step_size.iter().all(|step| *step > 0.0));
    assert!(sample.chains.evaluations as u64 >= statistics.gradients.iter().sum::<u64>());
    assert_eq!(sample.settings.nuts.as_ref().unwrap().max_depth, 8);
    // the density of a sample is the cost of its point
    let chain = &sample.chains.chains[1];
    assert!(chain.log_posterior.iter().all(|v| v.is_finite()));
    let s = setup("posterior_correlated", 2);
    let mut without = s.engines.without_sensitivities();
    let error = posterior_sample(&s.analyses, &mut without, &s.set, &options).unwrap_err();
    assert!(
        format!("{error:?}").contains("forward sensitivities"),
        "{error:?}"
    );
}

/// The sampler of the settings of a test of a page: few iterations of every method.
fn page_settings(method: Method) -> SampleSettings {
    SampleSettings {
        method,
        samples: 30,
        seed: 5,
        nuts: (method == Method::Nuts).then(|| NutsSettings {
            chains: 2,
            tune: 40,
            ..NutsSettings::default()
        }),
        ..SampleSettings::default()
    }
}

/// Drives analyses ask/tell with the native engine of the loaded models of the cost as their
/// host, stopping them after `stop_after` asks; gives the answer and the number of the asks.
fn asked(
    mut asking: AnalysisAsking,
    cost: &[(String, std::sync::Arc<sbmlsim_host::LoadedModel>)],
    stop_after: Option<usize>,
) -> (sbmlsim_fitproblem::analyses::AnalysisAnswer, usize) {
    let mut asks = 0;
    loop {
        if stop_after == Some(asks) {
            asking.stop();
        }
        match asking.ask().unwrap() {
            AnalysisAsk::Simulate(of, simulations) => {
                assert_eq!(of, Of::Cost);
                asks += 1;
                let results = simulations
                    .iter()
                    .map(|simulation| {
                        cost[simulation.model]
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

/// A host which simulates the batches of a sampling itself samples the chains of the engine,
/// to the bit, of every method: the sampler of the gradient on the sensitivities of the tables
/// it is asked for, its mass matrix started at the Laplace approximation of those
/// sensitivities. The sampling goes on from the batch it asked for, so its asks are the ones of
/// its batches and not their square.
#[test]
fn the_samples_of_a_page_are_the_ones_of_the_engine() {
    for name in ["toy_decay", "posterior_correlated"] {
        for method in [Method::Ensemble, Method::ParallelTempering, Method::Nuts] {
            let case = Case::read(name);
            let built = build(&case.document(), &case.models()).unwrap();
            let cost = loaded(&built.cost);
            let mut s = setup(name, 2);
            let request = AnalysisRequest {
                parameter_set: Some(s.set.clone()),
                fisher: Some(FisherOptions::default()),
                sample: Some(SampleOptions {
                    starts: Vec::new(),
                    settings: page_settings(method),
                }),
                ..AnalysisRequest::default()
            };
            let mut native = run_analyses(&s.analyses, &mut s.engines, &request, None).unwrap();
            let asking = AnalysisAsking::new(s.analyses.clone(), request, None).unwrap();
            let (mut page, asks) = asked(asking, &cost, None);
            let sampled = page.sample.as_ref().unwrap();
            assert_eq!(sampled.chains.iterations, 30, "{name} {method:?}");
            assert!(!sampled.chains.stopped);
            // the Fisher information of the page is the one of the sensitivities as well
            assert_eq!(page.fisher.as_ref().unwrap().jacobian_of, "sensitivities");
            // two asks per batch at most (the residuals and the sensitivities of its points),
            // and the ones of the start
            assert!(
                asks <= 2 * sampled.chains.evaluations + 12,
                "{name} {method:?}: {asks} asks of {} evaluations",
                sampled.chains.evaluations
            );
            native.sample.as_mut().unwrap().seconds = 0.0;
            page.sample.as_mut().unwrap().seconds = 0.0;
            assert_eq!(
                serde_json::to_value(&page).unwrap(),
                serde_json::to_value(&native).unwrap(),
                "{name} {method:?}"
            );
        }
    }
}

/// A host stops the sampling of a page at its next batch, with the samples of the iterations
/// it completed, and watches its time limit itself.
#[test]
fn a_page_stops_its_sampling_at_the_next_batch() {
    let case = Case::read("posterior_correlated");
    let built = build(&case.document(), &case.models()).unwrap();
    let cost = loaded(&built.cost);
    let s = setup("posterior_correlated", 1);
    let mut settings = page_settings(Method::Ensemble);
    settings.max_seconds = Some(1e9);
    let request = AnalysisRequest {
        parameter_set: Some(s.set.clone()),
        sample: Some(SampleOptions {
            starts: Vec::new(),
            settings,
        }),
        ..AnalysisRequest::default()
    };
    let asking = AnalysisAsking::new(s.analyses.clone(), request, None).unwrap();
    let (answer, _) = asked(asking, &cost, Some(8));
    let sample = answer.sample.unwrap();
    assert!(sample.chains.stopped);
    assert!(
        sample.chains.iterations < 30,
        "{}",
        sample.chains.iterations
    );
    assert_eq!(
        sample.chains.chains[0].x.len(),
        sample.chains.iterations + 1
    );
    assert_eq!(sample.settings.max_seconds, Some(1e9));
}
