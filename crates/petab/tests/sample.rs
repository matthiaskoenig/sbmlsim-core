//! The sampling of the posterior of a problem (`sample/1`): natively on the batch, the same on
//! any number of threads, and ask/tell as a page runs it, whose chains are the ones of the
//! batch to the bit. The problems are the conversion problem of the live demo of the
//! documentation and the benchmark problem of Boehm et al. 2014 (`testdata/petab`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sbmlsim_abi::SimulationResult;
use sbmlsim_fit::Settings;
use sbmlsim_host::{LoadedModel, ModuleCache, NativeRuntime};
use sbmlsim_petab::sample::{
    Covariance, EnsembleSettings, Method, NutsSettings, ProposalSettings, SampleAnswer, SampleAsk,
    SampleAsking, SampleRequest, SampleSettings, TemperingSettings,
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

/// The conversion problem with the scale of the noise of both observables estimated, `sd`
/// searched as itself, and a Laplace noise of the second observable.
fn with_noise() -> InMemory {
    let mut files = files_of(&root().join("docs/demo/conversion"));
    files.insert(
        "observables.tsv".into(),
        b"observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution
obs_a\tA\tsd\tlog-normal
obs_b\tB\tsd * (0.5 + obs_b)\tlaplace
"
        .to_vec(),
    );
    files.insert(
        "parameters.tsv".into(),
        b"parameterId\tlowerBound\tupperBound\tnominalValue\testimate
k1\t0.01\t10\t0.6\ttrue
k2\t0.01\t10\t0.25\ttrue
sd\t0\t2\t0.1\ttrue
"
        .to_vec(),
    );
    files
}

/// The conversion problem with the priors `priors` (their kind and parameters) of its two rates.
fn with_many_priors(priors: [&str; 2]) -> InMemory {
    let mut files = files_of(&root().join("docs/demo/conversion"));
    files.insert(
        "parameters.tsv".into(),
        format!(
            "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tpriorDistribution\tpriorParameters
k1\t0.01\t10\t0.6\ttrue\t{}
k2\t0.01\t10\t0.25\ttrue\t{}
",
            priors[0], priors[1]
        )
        .into_bytes(),
    );
    files
}

/// A plan of tolerances of the integrator far below the differences of a test.
fn tight(files: &InMemory) -> Plan {
    let problem = PetabProblem::read("problem.yaml", files).unwrap();
    let options = Options {
        integrator: Some(sbmlsim_abi::IntegratorSettings {
            relative_tolerance: 1e-12,
            absolute_tolerance: sbmlsim_abi::Tolerance::Scalar(1e-14),
            ..sbmlsim_abi::IntegratorSettings::default()
        }),
        ..Options::default()
    };
    Plan::new(&problem, &options).unwrap()
}

/// The gradient of the log posterior of a sampling at the values `x`, and the central
/// differences of the log posterior of the evaluations of the problem in the space of the
/// sampling.
fn gradient_and_differences(executor: &Executor, x: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let space = executor.plan().search_space();
    let u = space.to_search(x);
    let answer = executor.log_posterior_gradient(x).unwrap().unwrap();
    // the density of the gradient is the one of the evaluation of the point
    let evaluation = executor.evaluate(x);
    let posterior = evaluation.unnorm_log_posterior();
    assert!(
        (answer.density.posterior - posterior).abs() < 1e-8 * posterior.abs().max(1.0),
        "{} {posterior}",
        answer.density.posterior
    );
    assert_eq!(answer.density.prior, evaluation.log_prior);
    let differences = (0..x.len())
        .map(|j| {
            let h = 1e-5 * u[j].abs().max(1.0);
            let at = |shift: f64| {
                let mut point = u.clone();
                point[j] += shift;
                executor
                    .evaluate(&space.to_model(&point))
                    .unnorm_log_posterior()
            };
            (at(h) - at(-h)) / (2.0 * h)
        })
        .collect();
    (answer.gradient, differences)
}

fn assert_close(gradient: &[f64], differences: &[f64], context: &str) {
    for (g, d) in gradient.iter().zip(differences) {
        assert!(
            (g - d).abs() < 1e-5 * d.abs().max(1.0),
            "{context}: {gradient:?} {differences:?}"
        );
    }
}

#[test]
fn the_gradient_of_a_sampling_is_the_one_of_its_log_posterior() {
    // an estimated scale of the noise, of a parameter searched as itself, in a noise formula
    // which reads the simulation, of a logarithmic and of a Laplace distribution
    let plan = tight(&with_noise());
    assert_eq!(plan.search_space().scales[2], sbmlsim_fit::Scale::Lin);
    let executor = Executor::new(plan).unwrap();
    for x in [[0.6, 0.25, 0.1], [0.9, 0.12, 0.35], [0.2, 1.4, 0.05]] {
        let (gradient, differences) = gradient_and_differences(&executor, &x);
        assert!(
            differences.iter().all(|d| d.abs() > 1e-3),
            "{differences:?}"
        );
        assert_close(&gradient, &differences, "noise");
    }
    // the priors, read at the values of parameters searched on a logarithmic scale
    for priors in [
        ["normal\t0.5;0.05", "log-normal\t-1.2;0.2"],
        ["laplace\t0.5;0.1", "log-laplace\t-1.2;0.3"],
        ["cauchy\t0.5;0.1", "gamma\t2.5;0.2"],
        ["chisquare\t3", "exponential\t0.4"],
        ["rayleigh\t0.5", "log-uniform\t0.02;5"],
        ["uniform\t0.02;5", "normal\t0.3;0.1"],
    ] {
        let executor = Executor::new(tight(&with_many_priors(priors))).unwrap();
        for x in [[0.6, 0.25], [0.31, 0.7]] {
            let (gradient, differences) = gradient_and_differences(&executor, &x);
            assert_close(&gradient, &differences, &priors.join(" "));
        }
    }
    // a failed simulation has no gradient
    let executor = Executor::new(conversion()).unwrap();
    assert!(
        executor
            .log_posterior_gradient(&[f64::NAN, 0.25])
            .unwrap()
            .is_none()
    );
}

/// The settings of a sampling of the No-U-Turn sampler of two chains.
fn nuts_of(samples: usize, tune: usize) -> SampleSettings {
    SampleSettings {
        method: Method::Nuts,
        samples,
        seed: 11,
        nuts: Some(NutsSettings {
            chains: 2,
            tune,
            ..NutsSettings::default()
        }),
        ..SampleSettings::default()
    }
}

#[test]
fn the_no_u_turn_sampler_samples_the_posterior_of_the_other_samplers() {
    let executor = Executor::new(with_priors()).unwrap();
    let x = vec![0.5, 0.3];
    let nuts = executor
        .sample(std::slice::from_ref(&x), &nuts_of(600, 300))
        .unwrap();
    let statistics = nuts.chains.nuts.as_ref().expect("the statistics of nuts");
    assert_eq!(nuts.chains.method, Method::Nuts);
    assert_eq!(nuts.chains.chains.len(), 2);
    assert_eq!(nuts.chains.iterations, 600);
    assert_eq!(statistics.tuned, 300);
    assert_eq!(statistics.divergences, [0, 0]);
    assert!(statistics.step_size.iter().all(|step| *step > 0.0));
    // the gradients of the chains and the starts are the evaluations
    assert_eq!(
        statistics.gradients.iter().sum::<u64>() + 2,
        nuts.chains.evaluations as u64
    );
    assert_eq!(nuts.settings.nuts.as_ref().unwrap().max_depth, 8);
    // the samples keep to the bounds and the density of a sample is its evaluation
    for (chain, values) in nuts.chains.chains.iter().zip(&nuts.values) {
        assert_eq!(chain.x.len(), 601);
        for k in [0, 300, 600] {
            let evaluation = executor.evaluate(&values[k]);
            let posterior = evaluation.unnorm_log_posterior();
            assert!((chain.log_posterior[k] - posterior).abs() < 1e-6, "{k}");
            assert_eq!(chain.log_prior[k], evaluation.log_prior);
        }
        assert!(chain.x.iter().flatten().all(|v| *v > -2.0 && *v < 1.0));
        assert!(
            chain.acceptance > 0.6 && chain.acceptance < 0.99,
            "{}",
            chain.acceptance
        );
    }
    let diagnostics = &nuts.chains.diagnostics;
    assert!(
        diagnostics.rhat.iter().all(|rhat| *rhat < 1.05),
        "{diagnostics:?}"
    );
    assert!(
        diagnostics.ess.iter().all(|ess| *ess > 200.0),
        "{diagnostics:?}"
    );
    // the moments of the posterior are the ones of a long ensemble
    let ensemble = executor
        .sample(
            std::slice::from_ref(&x),
            &settings_of(Method::Ensemble, 4000),
        )
        .unwrap();
    let moments = |answer: &SampleAnswer, j: usize, from: usize| {
        let values: Vec<f64> = answer
            .chains
            .chains
            .iter()
            .flat_map(|chain| chain.x[from..].iter().map(|x| x[j]))
            .collect();
        let n = values.len() as f64;
        let mean = values.iter().sum::<f64>() / n;
        let variance = values.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / (n - 1.0);
        (mean, variance.sqrt())
    };
    for j in 0..2 {
        let (mean, sd) = moments(&nuts, j, 1);
        let (expected, expected_sd) = moments(&ensemble, j, 1000);
        assert!(
            (mean - expected).abs() < 0.2 * expected_sd,
            "{j}: {mean} {expected}"
        );
        assert!(
            (sd / expected_sd - 1.0).abs() < 0.15,
            "{j}: {sd} {expected_sd}"
        );
    }
    // the answer is JSON of the contract and back, with the statistics of the sampler
    let text = serde_json::to_string(&nuts).unwrap();
    assert!(
        text.contains("\"nuts\":{\"tuned\":300"),
        "{}",
        &text[text.len() - 600..]
    );
    let back: SampleAnswer = serde_json::from_str(&text).unwrap();
    assert_eq!(back, nuts);
}

#[test]
fn the_mass_matrix_starts_at_the_covariance_of_the_posterior_at_the_start() {
    // the covariance of the Laplace approximation at the best fit is the one of the samples
    // of the posterior, of rates with priors and of an estimated scale of the noise, whose
    // information is the one of its distribution
    for plan in [with_priors(), plan_of(&with_noise())] {
        let executor = Executor::new(plan).unwrap();
        let x = fitted(&executor);
        let d = x.len();
        let covariance = executor.laplace_covariance(&x).unwrap().unwrap();
        let answer = executor
            .sample(std::slice::from_ref(&x), &nuts_of(1000, 200))
            .unwrap();
        assert_eq!(answer.chains.nuts.as_ref().unwrap().divergences, [0, 0]);
        let samples: Vec<&Vec<f64>> = answer
            .chains
            .chains
            .iter()
            .flat_map(|chain| &chain.x[1..])
            .collect();
        let n = samples.len() as f64;
        let mean: Vec<f64> = (0..d)
            .map(|j| samples.iter().map(|x| x[j]).sum::<f64>() / n)
            .collect();
        let sampled = |i: usize, j: usize| {
            samples
                .iter()
                .map(|x| (x[i] - mean[i]) * (x[j] - mean[j]))
                .sum::<f64>()
                / (n - 1.0)
        };
        for i in 0..d {
            let (sd, expected) = (covariance[i][i].sqrt(), sampled(i, i).sqrt());
            assert!((sd / expected - 1.0).abs() < 0.25, "{i}: {sd} {expected}");
            for j in 0..i {
                let correlation = covariance[i][j] / (sd * covariance[j][j].sqrt());
                let expected = sampled(i, j) / (expected * sampled(j, j).sqrt());
                assert!(
                    (correlation - expected).abs() < 0.15,
                    "{i} {j}: {correlation} {expected}"
                );
            }
        }
    }
    // a posterior with a direction which nothing holds has none: the unit matrix is kept
    let mut files = files_of(&root().join("docs/demo/conversion"));
    files.insert(
        "observables.tsv".into(),
        b"observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution
obs_a\tA + B\t0.04\tnormal
obs_b\tA + B\t0.04\tnormal
"
        .to_vec(),
    );
    let executor = Executor::new(plan_of(&files)).unwrap();
    assert!(executor.laplace_covariance(&[0.6, 0.25]).unwrap().is_none());
    let answer = executor
        .sample(&[vec![0.6, 0.25]], &nuts_of(20, 20))
        .unwrap();
    assert_eq!(answer.chains.iterations, 20);
}

#[test]
fn a_start_without_a_gradient_and_a_tell_of_densities_are_refused_by_nuts() {
    let plan = conversion();
    let executor = Executor::new(plan.clone()).unwrap();
    // settings of another method
    let refused = executor
        .sample(
            &[vec![0.5, 0.3]],
            &SampleSettings {
                tempering: Some(TemperingSettings::default()),
                ..nuts_of(10, 10)
            },
        )
        .unwrap_err();
    assert!(refused.to_string().contains("tempering"), "{refused}");
    // a gradient sampler is told the results of its simulations
    let mut asking = SampleAsking::new(&plan, &[vec![0.5, 0.3]], &nuts_of(10, 10)).unwrap();
    assert!(asking.sampling().gradients());
    let SampleAsk::Simulate(simulations) = asking.ask() else {
        panic!("the starts are asked");
    };
    assert_eq!(simulations.len(), 2, "the start of every chain");
    assert_eq!(simulations[0].request.sensitivities, ["k1", "k2"]);
    // a start whose simulation fails names the failure
    let failed = vec![Err("no steps".to_string()); 2];
    let refused = asking.tell(&failed).unwrap_err().to_string();
    assert!(
        refused.contains("the start 0 has no finite log posterior and gradient")
            && refused.contains("no steps"),
        "{refused}"
    );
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
    let settings = nuts_of(60, 60);
    let one = sampled_on(1, &plan, &x, &settings);
    let four = sampled_on(4, &plan, &x, &settings);
    assert_eq!(one.chains, four.chains, "nuts");
    assert_eq!(one.values, four.values);
}

/// The models of a plan loaded as the executor loads them.
fn models(plan: &Plan) -> Vec<Arc<LoadedModel>> {
    let runtime = NativeRuntime::new(None, ModuleCache::Default).unwrap();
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
fn the_chains_of_nuts_of_a_page_are_the_ones_of_the_batch_to_the_bit() {
    // the priors and the estimated noise, whose gradients read every part of a sensitivity
    for plan in [with_priors(), plan_of(&with_noise())] {
        let executor = Executor::new(plan.clone()).unwrap();
        let x = executor.plan().nominal();
        let settings = nuts_of(80, 60);
        let native = executor
            .sample(std::slice::from_ref(&x), &settings)
            .unwrap();
        let page = asked(&plan, std::slice::from_ref(&x), &settings, None);
        assert_eq!(page.chains, native.chains);
        assert_eq!(page.values, native.values);
        assert_eq!(page.settings, native.settings);
        assert!(page.chains.nuts.is_some());
        // a page which stops during the adaptation has the starts, and one which stops after
        // it the iterations all chains completed, the start of the chains of the batch
        let early = asked(&plan, std::slice::from_ref(&x), &settings, Some(20));
        assert!(early.chains.stopped);
        assert_eq!(early.chains.iterations, 0);
        let asks = native.chains.evaluations / 2;
        let late = asked(&plan, std::slice::from_ref(&x), &settings, Some(asks - 20));
        assert!(late.chains.stopped);
        let n = late.chains.iterations + 1;
        assert!(n > 1 && n < 81, "{n}");
        for (a, b) in late.chains.chains.iter().zip(&native.chains.chains) {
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

/// The Boehm problem of the PEtab benchmark collection (`testdata/petab`): 9 parameters, one
/// experiment of 48 measurements of 3 observables.
fn boehm() -> Plan {
    let path = root().join("testdata/petab/Boehm_JProteomeRes2014/problem.yaml");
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
