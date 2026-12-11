//! The starts of a fit drawn from the priors and uniformly in the space of the fit: every kind
//! of prior of PEtab, truncated at its bounds, against its distribution function; the same
//! starts of a seed on every call and number of threads; and the fit of several starts on the
//! batch.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sbmlsim_fit::Settings;
use sbmlsim_petab::starts::StartSampling;
use sbmlsim_petab::{Executor, InMemory, Options, PetabProblem, Plan, Prior, PriorKind};
use sbmlsim_sensitivity::random::Stream;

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

/// The conversion problem of the live demo of the documentation with a parameter table.
fn conversion_with(parameters: &str) -> Plan {
    let mut files = files_of(&root().join("docs/demo/conversion"));
    files.insert("parameters.tsv".into(), parameters.as_bytes().to_vec());
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    Plan::new(&problem, &Options::default()).unwrap()
}

/// The conversion problem with a normal prior on `k1` and none on `k2`.
fn with_a_prior() -> Plan {
    conversion_with(
        "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tpriorDistribution\tpriorParameters
k1\t0.01\t10\t0.6\ttrue\tnormal\t0.5;0.05
k2\t0.01\t10\t0.25\ttrue\t\t
",
    )
}

/// A uniform number of `(0, 1)` of a stream, as the starts draw them.
fn uniform(stream: &mut Stream) -> f64 {
    ((stream.next_u64() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
}

/// The distribution function of a prior truncated at its bounds, of the tail its draws come
/// from.
fn truncated_cdf(prior: &Prior, x: f64) -> f64 {
    let (low, high) = prior.support();
    let (lower, upper) = (prior.lower.max(low), prior.upper.min(high));
    if prior.cdf(lower) >= 0.5 {
        (prior.sf(lower) - prior.sf(x)) / (prior.sf(lower) - prior.sf(upper))
    } else {
        (prior.cdf(x) - prior.cdf(lower)) / (prior.cdf(upper) - prior.cdf(lower))
    }
}

/// The statistic of Kolmogorov and Smirnov of draws against a distribution function.
fn kolmogorov_smirnov(draws: &mut [f64], cdf: impl Fn(f64) -> f64) -> f64 {
    draws.sort_by(f64::total_cmp);
    let n = draws.len() as f64;
    draws
        .iter()
        .enumerate()
        .map(|(k, &x)| {
            let f = cdf(x);
            (f - k as f64 / n).abs().max(((k + 1) as f64 / n - f).abs())
        })
        .fold(0.0, f64::max)
}

#[test]
fn the_draws_of_every_kind_of_prior_follow_its_truncated_distribution() {
    let inf = f64::INFINITY;
    let cases = [
        (PriorKind::Normal, vec![0.5, 0.2], 0.0, 1.0),
        (PriorKind::Normal, vec![0.0, 1.0], -inf, inf),
        // far in a tail, where the distribution function rounds to one
        (PriorKind::Normal, vec![0.0, 1.0], 8.0, 9.0),
        (PriorKind::Normal, vec![0.0, 1.0], -9.0, -8.0),
        (PriorKind::LogNormal, vec![-1.0, 0.5], 0.01, 10.0),
        (PriorKind::Laplace, vec![1.0, 0.5], 0.0, 3.0),
        (PriorKind::Laplace, vec![1.0, 0.5], 4.0, 9.0),
        (PriorKind::LogLaplace, vec![0.0, 0.5], 0.1, 10.0),
        (PriorKind::Cauchy, vec![0.0, 1.0], -5.0, 50.0),
        (PriorKind::Cauchy, vec![0.0, 1.0], 100.0, inf),
        (PriorKind::Uniform, vec![1.0, 3.0], 0.0, 2.0),
        (PriorKind::LogUniform, vec![0.01, 100.0], 0.1, 1000.0),
        (PriorKind::Exponential, vec![2.0], 1.0, 20.0),
        (PriorKind::Exponential, vec![1.0], 30.0, inf),
        (PriorKind::Rayleigh, vec![1.0], 0.0, inf),
        (PriorKind::Rayleigh, vec![1.0], 5.0, 6.0),
        (PriorKind::Gamma, vec![2.0, 0.5], 0.0, 10.0),
        (PriorKind::Gamma, vec![0.5, 1.0], 0.0, inf),
        (PriorKind::Gamma, vec![3.0, 1.0], 30.0, 40.0),
        (PriorKind::ChiSquare, vec![4.0], 0.5, 30.0),
        (PriorKind::ChiSquare, vec![3.0], 60.0, inf),
    ];
    let n = 4000;
    // the critical value of the statistic at a level of 0.1%
    let critical = 1.95 / f64::from(n).sqrt();
    for (kind, parameters, lower, upper) in cases {
        let prior = Prior::new(kind, parameters.clone(), lower, upper).unwrap();
        let (low, high) = prior.support();
        let mut stream = Stream::new(7);
        let mut draws: Vec<f64> = (0..n).map(|_| prior.draw(uniform(&mut stream))).collect();
        for &x in &draws {
            assert!(
                x.is_finite() && x >= lower.max(low) && x <= upper.min(high),
                "{kind:?}{parameters:?} in [{lower}, {upper}]: {x}"
            );
        }
        // a truncation far in a tail keeps the digits of its draws
        let distinct = {
            let mut sorted = draws.clone();
            sorted.sort_by(f64::total_cmp);
            sorted.dedup();
            sorted.len()
        };
        assert!(
            distinct > n as usize * 9 / 10,
            "{kind:?}: {distinct} distinct draws"
        );
        let statistic = kolmogorov_smirnov(&mut draws, |x| truncated_cdf(&prior, x));
        assert!(
            statistic < critical,
            "{kind:?}{parameters:?} in [{lower}, {upper}]: {statistic} >= {critical}"
        );
    }
}

#[test]
fn the_draws_of_a_prior_have_its_moments() {
    let mut stream = Stream::new(3);
    let n = 200_000;
    let mean_and_variance = |prior: &Prior, stream: &mut Stream| {
        let draws: Vec<f64> = (0..n).map(|_| prior.draw(uniform(stream))).collect();
        let mean = draws.iter().sum::<f64>() / f64::from(n);
        let variance = draws.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / f64::from(n - 1);
        (mean, variance)
    };
    let inf = f64::INFINITY;
    // normal(2, 3): mean 2, variance 9
    let prior = Prior::new(PriorKind::Normal, vec![2.0, 3.0], -inf, inf).unwrap();
    let (mean, variance) = mean_and_variance(&prior, &mut stream);
    assert!((mean - 2.0).abs() < 0.03 && (variance / 9.0 - 1.0).abs() < 0.02);
    // gamma(3, 2): mean 6, variance 12
    let prior = Prior::new(PriorKind::Gamma, vec![3.0, 2.0], 0.0, inf).unwrap();
    let (mean, variance) = mean_and_variance(&prior, &mut stream);
    assert!((mean - 6.0).abs() < 0.03 && (variance / 12.0 - 1.0).abs() < 0.02);
    // the normal distribution truncated at its mean: mean sqrt(2 / pi), variance 1 - 2 / pi
    let prior = Prior::new(PriorKind::Normal, vec![0.0, 1.0], 0.0, inf).unwrap();
    let (mean, variance) = mean_and_variance(&prior, &mut stream);
    let pi = std::f64::consts::PI;
    assert!((mean - (2.0 / pi).sqrt()).abs() < 0.005, "{mean}");
    assert!(
        (variance / (1.0 - 2.0 / pi) - 1.0).abs() < 0.02,
        "{variance}"
    );
    // exponential(4) above 1: memoryless, mean 1 + 4
    let prior = Prior::new(PriorKind::Exponential, vec![4.0], 1.0, inf).unwrap();
    let (mean, _) = mean_and_variance(&prior, &mut stream);
    assert!((mean - 5.0).abs() < 0.04, "{mean}");
}

#[test]
fn the_starts_of_a_seed_are_the_same_and_the_first_of_more() {
    let plan = with_a_prior();
    for sampling in [StartSampling::Uniform, StartSampling::Prior] {
        let starts = plan.draw_starts(20, 5, sampling).unwrap();
        let again = plan.draw_starts(20, 5, sampling).unwrap();
        let bits = |points: &[Vec<f64>]| -> Vec<Vec<u64>> {
            points
                .iter()
                .map(|p| p.iter().map(|x| x.to_bits()).collect())
                .collect()
        };
        assert_eq!(bits(&starts), bits(&again));
        assert_eq!(
            bits(&plan.draw_starts(7, 5, sampling).unwrap()),
            bits(&starts[..7])
        );
        assert_ne!(
            bits(&plan.draw_starts(20, 6, sampling).unwrap()),
            bits(&starts)
        );
        for start in &starts {
            assert!(start[0] >= 0.01 && start[0] <= 10.0 && start[1] >= 0.01 && start[1] <= 10.0);
        }
        // a fit of n starts starts at the nominal values, then at n - 1 of these
        let fit = plan.fit_starts(5, 5, sampling).unwrap();
        assert_eq!(fit[0], plan.nominal());
        assert_eq!(bits(&fit[1..]), bits(&starts[..4]));
    }
    // the parameter without a prior takes the same values under both samplings, the one with
    // a prior the values of its prior
    let uniform = plan.draw_starts(500, 1, StartSampling::Uniform).unwrap();
    let prior = plan.draw_starts(500, 1, StartSampling::Prior).unwrap();
    for (a, b) in uniform.iter().zip(&prior) {
        assert_eq!(a[1].to_bits(), b[1].to_bits());
    }
    let mean = prior.iter().map(|p| p[0]).sum::<f64>() / 500.0;
    assert!((mean - 0.5).abs() < 0.01, "{mean}");
    // uniformly in log10 of the bounds: about half of the starts below the geometric middle
    let below = uniform.iter().filter(|p| p[0] < 0.316_227_766).count();
    assert!((200..300).contains(&below), "{below}");
    assert!(plan.fit_starts(0, 1, StartSampling::Prior).is_err());
}

#[test]
fn a_parameter_of_an_infinite_bound_is_drawn_from_its_prior_alone() {
    let plan = conversion_with(
        "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tpriorDistribution\tpriorParameters
k1\t-inf\tinf\t0.6\ttrue\tnormal\t0.5;0.05
k2\t0.01\t10\t0.25\ttrue\t\t
",
    );
    let error = plan
        .draw_starts(3, 0, StartSampling::Uniform)
        .unwrap_err()
        .to_string();
    assert!(error.contains("k1") && error.contains("prior"), "{error}");
    let starts = plan.draw_starts(3, 0, StartSampling::Prior).unwrap();
    assert!(starts.iter().all(|start| start[0].is_finite()));
}

#[test]
fn a_fit_of_several_starts_runs_every_start_the_same_on_any_number_of_threads() {
    let plan = with_a_prior();
    let starts = plan.fit_starts(4, 2, StartSampling::Prior).unwrap();
    let executor = Executor::new(plan).unwrap();
    let settings = Settings {
        max_iterations: 50,
        ..Settings::default()
    };
    let one = executor.fit_runs(&starts, &settings, 1, false).unwrap();
    let four = executor.fit_runs(&starts, &settings, 4, false).unwrap();
    assert_eq!(one.runs.len(), 4);
    for (a, b) in one.runs.iter().zip(&four.runs) {
        assert_eq!(a.start, b.start);
        assert_eq!(
            a.x.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
            b.x.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
        );
        assert_eq!(a.objective.to_bits(), b.objective.to_bits());
        assert_eq!(a.trace.len() as u64, a.iterations + 1);
        assert!(a.error.is_none());
    }
    let best = one.best().unwrap();
    assert!(one.runs.iter().all(|run| best.objective <= run.objective));
    // the run of the nominal values is the fit of the problem from them
    let fit = executor.fit(&settings, 2).unwrap();
    assert_eq!(
        one.runs[0]
            .x
            .iter()
            .map(|x| x.to_bits())
            .collect::<Vec<_>>(),
        fit.x.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
    );
    assert_eq!(one.runs[0].objective.to_bits(), fit.objective.to_bits());
    assert_eq!(one.runs[0].evaluations, fit.fit.evaluations);
    // a start outside of the bounds is refused
    let error = executor
        .fit_runs(&[starts[0].clone(), vec![100.0, 0.5]], &settings, 1, false)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("the start 1") && error.contains("outside its bounds"),
        "{error}"
    );
}

/// A fit of the nominal values alone is the fit of `Executor::fit`, of a parameter of an
/// infinite bound and of a nominal value outside the bounds as well (cases 0025 and 0026 of the
/// PEtab test suite).
#[test]
fn a_fit_of_the_nominal_values_needs_no_draw_and_takes_them_as_they_are() {
    let plan = conversion_with(
        "parameterId\tlowerBound\tupperBound\tnominalValue\testimate
k1\t-inf\tinf\t0.6\ttrue
k2\t0.3\t10\t0.25\ttrue
",
    );
    let starts = plan.fit_starts(1, 0, StartSampling::Uniform).unwrap();
    assert_eq!(starts, vec![plan.nominal()]);
    let executor = Executor::new(plan).unwrap();
    let settings = Settings::default();
    let runs = executor.fit_runs(&starts, &settings, 1, false).unwrap();
    let fit = executor.fit(&settings, 1).unwrap();
    let bits = |x: &[f64]| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&runs.runs[0].x), bits(&fit.x));
    assert_eq!(runs.runs[0].objective.to_bits(), fit.objective.to_bits());
}

#[test]
fn a_hierarchical_fit_of_several_starts_runs_the_fit_of_the_nominal_values_first() {
    let read = PetabProblem::from_path(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/hierarchical/problem.yaml"),
    )
    .unwrap();
    let plan = Plan::new(&read, &Options::default()).unwrap();
    let starts = plan.fit_starts(3, 5, StartSampling::Uniform).unwrap();
    let executor = Executor::new(plan).unwrap();
    let settings = Settings::default();
    let runs = executor.fit_runs(&starts, &settings, 2, true).unwrap();
    let fit = executor.fit_hierarchical(&settings, 1).unwrap();
    assert_eq!(runs.inner_parameters, fit.inner_parameters);
    assert!(!runs.inner_parameters.is_empty());
    let bits = |x: &[f64]| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&runs.runs[0].x), bits(&fit.x));
    assert_eq!(runs.runs[0].objective.to_bits(), fit.objective.to_bits());
    for run in &runs.runs {
        assert_eq!(run.x.len(), executor.plan().estimated().len());
        assert!(run.error.is_none() && run.objective.is_finite());
    }
    // a fit of every parameter names no inner parameters
    let plain = executor
        .fit_runs(&starts[..1], &settings, 1, false)
        .unwrap();
    assert!(plain.inner_parameters.is_empty());
}
