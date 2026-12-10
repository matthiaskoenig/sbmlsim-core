//! The sampling of the posterior of a problem (`sample/1`): natively on the batch, the same on
//! any number of threads, and ask/tell as a page runs it, whose chains are the ones of the
//! batch to the bit. The problems are the conversion problem of the live demo of the
//! documentation and the benchmark problem of Boehm et al. 2014 of the examples of the
//! dashboard.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sbmlsim_abi::SimulationResult;
use sbmlsim_fit::Settings;
use sbmlsim_host::{LoadedModel, ModuleCache, NativeCRuntime};
use sbmlsim_petab::sample::{
    Covariance, EnsembleSettings, Method, ProposalSettings, SampleAnswer, SampleAsk, SampleAsking,
    SampleRequest, SampleSettings, TemperingSettings,
};
use sbmlsim_petab::{Executor, InMemory, Options, PetabProblem, Plan};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The files of a problem in a directory, by their names.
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

/// The conversion problem of the live demo of the documentation.
fn conversion() -> Plan {
    plan_of(&files_of(&root().join("docs/demo/conversion")))
}

/// The conversion problem with a normal prior on `k1` and a log-normal prior on `k2`.
fn with_priors() -> Plan {
    let mut files = files_of(&root().join("docs/demo/conversion"));
    files.insert(
        "parameters.tsv".into(),
        b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tpriorDistribution\tpriorParameters
k1\t0.01\t10\t0.6\ttrue\tnormal\t0.5;0.05
k2\t0.01\t10\t0.25\ttrue\tlog-normal\t-1.2;0.2
"
        .to_vec(),
    );
    plan_of(&files)
}

/// The best fit of a plan.
fn fitted(executor: &Executor) -> Vec<f64> {
    let settings = Settings {
        max_iterations: 200,
        ..Settings::default()
    };
    executor.fit(&settings, 2).unwrap().x
}

fn settings_of(method: Method, samples: usize) -> SampleSettings {
    SampleSettings {
        method,
        samples,
        seed: 11,
        proposal: method.metropolis().then(|| ProposalSettings {
            cov0: Some(Covariance::Scale(1e-3)),
            ..ProposalSettings::default()
        }),
        ..SampleSettings::default()
    }
}

const METHODS: [Method; 4] = [
    Method::AdaptiveMetropolis,
    Method::ParallelTempering,
    Method::AdaptiveParallelTempering,
    Method::Ensemble,
];

#[test]
fn a_sampling_keeps_to_the_bounds_and_gives_the_values_of_its_samples() {
    let executor = Executor::new(conversion()).unwrap();
    let x = fitted(&executor);
    let answer = executor
        .sample(
            std::slice::from_ref(&x),
            &settings_of(Method::AdaptiveMetropolis, 3000),
        )
        .unwrap();
    assert_eq!(answer.contract, "sample/1");
    assert_eq!(answer.parameters, ["k1", "k2"]);
    assert_eq!(answer.scales, ["log10", "log10"]);
    assert_eq!(answer.lower, [-2.0, -2.0]);
    assert_eq!(answer.upper, [1.0, 1.0]);
    let chain = &answer.chains.chains[0];
    assert_eq!(chain.x.len(), 3001);
    assert_eq!(answer.values[0][0], x);
    for (row, values) in chain.x.iter().zip(&answer.values[0]) {
        for ((&v, &value), (&low, &high)) in row
            .iter()
            .zip(values)
            .zip(answer.lower.iter().zip(&answer.upper))
        {
            assert!(v >= low && v <= high);
            assert_eq!(value, libm::pow(10.0, v));
        }
    }
    // the log posterior of a sample is its evaluation
    let evaluation = executor.evaluate(&answer.values[0][1500]);
    assert_eq!(chain.log_posterior[1500], evaluation.unnorm_log_posterior());
    // the posterior is around the best fit
    let d = &answer.chains.diagnostics;
    assert!(d.converged, "{d:?}");
    for j in 0..2 {
        let samples: Vec<f64> = chain.x[d.burn_in..].iter().map(|row| row[j]).collect();
        let mean = samples.iter().sum::<f64>() / samples.len() as f64;
        assert!(
            (mean - x[j].log10()).abs() < 0.05,
            "{j}: {mean} {}",
            x[j].log10()
        );
    }
    assert!(
        chain.acceptance > 0.1 && chain.acceptance < 0.5,
        "{}",
        chain.acceptance
    );
    assert_eq!(
        answer.settings.proposal.as_ref().unwrap().decay_constant,
        0.51
    );
    // the answer is JSON of the contract and back
    let text = serde_json::to_string(&answer).unwrap();
    let back: SampleAnswer = serde_json::from_str(&text).unwrap();
    assert_eq!(back, answer);
}

#[test]
fn the_prior_of_a_sample_is_part_of_its_posterior() {
    let executor = Executor::new(with_priors()).unwrap();
    let x = vec![0.5, 0.3];
    let answer = executor
        .sample(&[x], &settings_of(Method::AdaptiveMetropolis, 500))
        .unwrap();
    let chain = &answer.chains.chains[0];
    for k in [0, 250, 500] {
        let evaluation = executor.evaluate(&answer.values[0][k]);
        assert_eq!(chain.log_prior[k], evaluation.log_prior);
        assert_eq!(
            chain.log_posterior[k],
            evaluation.llh + evaluation.log_prior
        );
        assert!(chain.log_prior[k].is_finite());
    }
}

/// The sampling of a fresh executor on a pool of `threads` threads.
fn sampled_on(threads: usize, plan: &Plan, x: &[f64], settings: &SampleSettings) -> SampleAnswer {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    pool.install(|| {
        let executor = Executor::new(plan.clone()).unwrap();
        executor.sample(&[x.to_vec()], settings).unwrap()
    })
}

#[test]
fn a_sampling_is_the_same_on_any_number_of_threads() {
    let plan = conversion();
    let x = vec![0.5, 0.3];
    for method in METHODS {
        let settings = settings_of(method, 200);
        let one = sampled_on(1, &plan, &x, &settings);
        let four = sampled_on(4, &plan, &x, &settings);
        assert_eq!(one.chains, four.chains, "{}", method.name());
        assert_eq!(one.values, four.values);
    }
}

/// The models of a plan loaded as the executor loads them.
fn models(plan: &Plan) -> Vec<Arc<LoadedModel>> {
    let runtime = NativeCRuntime::new(None, ModuleCache::Default).unwrap();
    (0..plan.models.len())
        .map(|k| {
            Arc::new(
                runtime
                    .load_document(&plan.models[k].document, &[])
                    .unwrap(),
            )
        })
        .collect()
}

/// A sampling driven ask/tell, its simulations run on the native engine one after the other,
/// as a page drives it; stopped after `stop` asks.
fn asked(
    plan: &Plan,
    starts: &[Vec<f64>],
    settings: &SampleSettings,
    stop: Option<usize>,
) -> SampleAnswer {
    let models = models(plan);
    let mut instances: Vec<_> = models
        .iter()
        .map(|model| model.instantiate_native().unwrap())
        .collect();
    let mut asking = SampleAsking::new(plan, starts, settings).unwrap();
    let mut asks = 0;
    loop {
        asks += 1;
        if Some(asks) == stop {
            asking.stop();
        }
        match asking.ask() {
            SampleAsk::Simulate(simulations) => {
                let results: Vec<Result<SimulationResult, String>> = simulations
                    .iter()
                    .map(|simulation| {
                        instances[simulation.model]
                            .simulate(&simulation.request)
                            .map_err(|error| error.to_string())
                    })
                    .collect();
                asking.tell(&results).unwrap();
            }
            SampleAsk::Done(answer) => return *answer,
        }
    }
}

#[test]
fn the_chains_of_a_page_are_the_ones_of_the_batch_to_the_bit() {
    let plan = with_priors();
    let executor = Executor::new(plan.clone()).unwrap();
    let x = vec![0.5, 0.3];
    for method in METHODS {
        let settings = settings_of(method, 300);
        let native = executor
            .sample(std::slice::from_ref(&x), &settings)
            .unwrap();
        let page = asked(&plan, std::slice::from_ref(&x), &settings, None);
        assert_eq!(page.chains, native.chains, "{}", method.name());
        assert_eq!(page.values, native.values);
        assert_eq!(page.settings, native.settings);
        // a page which stops answers the iterations it completed, the start of the chains
        // of the batch
        let stopped = asked(&plan, std::slice::from_ref(&x), &settings, Some(60));
        assert!(stopped.chains.stopped);
        let n = stopped.chains.iterations + 1;
        assert!(n > 20 && n < 60, "{} {n}", method.name());
        for (a, b) in stopped.chains.chains.iter().zip(&native.chains.chains) {
            assert_eq!(a.x[..], b.x[..n]);
        }
    }
}

#[test]
fn a_sampling_of_max_seconds_stops_after_the_batch_which_passes_them() {
    let executor = Executor::new(conversion()).unwrap();
    let settings = SampleSettings {
        max_seconds: Some(0.0),
        ..settings_of(Method::ParallelTempering, 100)
    };
    let answer = executor.sample(&[vec![0.5, 0.3]], &settings).unwrap();
    assert!(answer.chains.stopped);
    assert_eq!(answer.chains.iterations, 0);
    assert_eq!(
        answer.chains.evaluations, 1,
        "the start, once for all chains"
    );
    assert_eq!(answer.chains.chains.len(), 4);
    assert_eq!(answer.chains.chains[3].x.len(), 1);
}

#[test]
fn a_start_outside_of_the_bounds_and_a_contract_of_another_name_are_refused() {
    let executor = Executor::new(conversion()).unwrap();
    let settings = SampleSettings::default();
    let refused = executor.sample(&[vec![20.0, 0.3]], &settings).unwrap_err();
    assert!(refused.to_string().contains("k1"), "{refused}");
    let refused = executor.sample(&[vec![0.5]], &settings).unwrap_err();
    assert!(refused.to_string().contains("2 parameters"), "{refused}");
    let request: SampleRequest =
        serde_json::from_str(r#"{"contract": "sample/2", "settings": {"samples": 5}}"#).unwrap();
    assert!(
        request
            .check()
            .unwrap_err()
            .to_string()
            .contains("sample/1")
    );
    let refused = executor
        .sample(
            &[vec![0.5, 0.3]],
            &SampleSettings {
                method: Method::Ensemble,
                tempering: Some(TemperingSettings::default()),
                ..SampleSettings::default()
            },
        )
        .unwrap_err();
    assert!(refused.to_string().contains("tempering"), "{refused}");
}

/// The Boehm problem of the examples of the dashboard: 9 parameters, one experiment of 48
/// measurements of 3 observables.
fn boehm() -> Plan {
    let path = root().join("apps/petab-dashboard/examples/Boehm_JProteomeRes2014/problem.yaml");
    let problem = PetabProblem::from_path(path).unwrap();
    Plan::new(&problem, &Options::default()).unwrap()
}

#[test]
fn the_samplers_sample_boehm_from_its_best_fit() {
    let executor = Executor::new(boehm()).unwrap();
    let x = executor.fit(&Settings::default(), 4).unwrap().x;
    let mut report = Vec::new();
    for method in METHODS {
        let mut settings = settings_of(method, 400);
        if method == Method::Ensemble {
            settings.ensemble = Some(EnsembleSettings {
                walkers: Some(20),
                ..EnsembleSettings::default()
            });
        }
        let answer = executor
            .sample(std::slice::from_ref(&x), &settings)
            .unwrap();
        let chains = &answer.chains;
        let samples = chains.chains.len() * chains.iterations;
        assert_eq!(chains.iterations, 400);
        let best = chains.chains[0]
            .log_posterior
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(best.is_finite());
        report.push(format!(
            "{}: {} samples of {} evaluations in {:.2} s ({:.0} samples/s, acceptance {:.2})",
            method.name(),
            samples,
            chains.evaluations,
            answer.seconds,
            samples as f64 / answer.seconds,
            chains.chains[0].acceptance,
        ));
    }
    eprintln!("boehm: {}", report.join("; "));
}
