//! The forward sensitivities of a stiff problem of the PEtab benchmark collection, when it is
//! downloaded (see `tests/benchmark.rs`): `Fujita_SciSignal2010`, 19 parameters searched on
//! `log10` between `1e-8` and `1e8`.
//!
//! At points drawn in those bounds, the sensitivities of some experiments stopped at their
//! maximum number of steps where the simulation of the same point succeeded: the corrector of
//! a component near zero of a sensitivity stalled at the rounding of its largest component,
//! far above the absolute tolerance of the states (see `SENSITIVITY_WEIGHTS_PATCH` of
//! `sbmlsim-csolvers`). The jacobian of a fit then had failed rows, which stalled its
//! optimizer. With the absolute tolerance of a component at least a thousand roundings of the
//! largest one, every such point integrates at the default tolerances, and a condition which
//! still fails, at tolerances near the rounding, takes the central differences instead.

use sbmlsim_fit::{JacobianChoice, Problem};
use sbmlsim_petab::{Executor, InMemory, Options, PetabProblem, Plan};

/// The points of the test, drawn uniformly in the bounds of the search space by a splitmix64
/// of a fixed seed.
fn points(lower: &[f64], upper: &[f64], n: usize) -> Vec<Vec<f64>> {
    let mut state: u64 = 0x5eed;
    let mut uniform = || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    };
    (0..n)
        .map(|_| {
            lower
                .iter()
                .zip(upper)
                .map(|(lower, upper)| lower + (upper - lower) * uniform())
                .collect()
        })
        .collect()
}

/// The gradient of half the sum of the squares of the residuals, `J' r`.
fn gradient(jacobian: &[f64], residuals: &[f64]) -> Vec<f64> {
    let k = jacobian.len() / residuals.len();
    (0..k)
        .map(|column| {
            residuals
                .iter()
                .enumerate()
                .map(|(row, r)| jacobian[row * k + column] * r)
                .sum()
        })
        .collect()
}

fn norm(values: &[f64]) -> f64 {
    values.iter().map(|value| value * value).sum::<f64>().sqrt()
}

/// The problems of the fit of every parameter of Fujita at the tolerances of the integrator,
/// of the sensitivities and of the central differences, and its executor.
fn fujita(tolerances: Option<(f64, f64)>) -> Option<(Problem, Problem, Executor)> {
    let directory = benchmark("Fujita_SciSignal2010")?;
    let mut files: InMemory = std::collections::HashMap::new();
    for entry in std::fs::read_dir(&directory).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        files.insert(name, std::fs::read(&path).unwrap());
    }
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    let mut options = Options::default();
    if let Some((relative, absolute)) = tolerances {
        options.integrator = Some(sbmlsim_abi::IntegratorSettings {
            relative_tolerance: relative,
            absolute_tolerance: sbmlsim_abi::Tolerance::Scalar(absolute),
            ..sbmlsim_abi::IntegratorSettings::default()
        });
    }
    let executor = Executor::new(Plan::new(&problem, &options).unwrap()).unwrap();
    let plan = executor.plan();
    let of = |jacobian: JacobianChoice| {
        let mut definition = plan.definition(&plan.nominal()).unwrap();
        definition.jacobian = jacobian;
        executor.problem_of(definition, 4).unwrap()
    };
    let (sensitivities, central) = (
        of(JacobianChoice::Sensitivities),
        of(JacobianChoice::CentralDifferences),
    );
    Some((sensitivities, central, executor))
}

#[test]
fn the_sensitivities_of_a_benchmark_problem_integrate_where_its_simulations_do() {
    let Some((sensitivities, central, _)) = fujita(None) else {
        eprintln!("the PEtab benchmark collection is not downloaded: skipped");
        return;
    };
    let (lower, upper) = sensitivities.bounds();
    let mut errors = Vec::new();
    for (at, x) in points(&lower, &upper, 20).iter().enumerate() {
        let (_, failed) = sensitivities
            .residuals_failed(std::slice::from_ref(x))
            .unwrap()
            .remove(0);
        assert!(!failed, "the simulation of point {at} failed");
        let linearized = sensitivities.linearize(x).unwrap();
        assert!(!linearized.failed, "the sensitivities of point {at} failed");
        assert_eq!(
            linearized.fallbacks, 0,
            "the sensitivities of point {at} fell back to the differences"
        );
        let differences = central.linearize(x).unwrap();
        let g = gradient(&linearized.jacobian, &linearized.residuals);
        let expected = gradient(&differences.jacobian, &differences.residuals);
        let apart: Vec<f64> = g.iter().zip(&expected).map(|(a, b)| a - b).collect();
        errors.push(norm(&apart) / norm(&expected));
    }
    errors.sort_by(f64::total_cmp);
    let shown: Vec<String> = errors.iter().map(|error| format!("{error:.1e}")).collect();
    eprintln!("the gradients against the central differences: {shown:?}");
    // the central differences are exact to about 1e-6 of themselves, less where the error of
    // the integrator shows in their step, and not at all at a few points where a step of
    // 1e-3 of a decade is not small (a gradient of 1e22 at a cost of 3e21, which the
    // sensitivities match to 1e-8 at tighter tolerances)
    assert!(errors[errors.len() / 2] < 1e-4, "{errors:?}");
}

/// At tolerances near the rounding the corrector of a sensitivity can still stall: such a
/// condition takes the central differences, in a fit and in an evaluation with sensitivities,
/// and no point whose simulations succeed fails.
#[test]
fn a_benchmark_problem_whose_sensitivities_fail_falls_back_to_the_differences() {
    let Some((sensitivities, central, executor)) = fujita(Some((1e-12, 1e-20))) else {
        eprintln!("the PEtab benchmark collection is not downloaded: skipped");
        return;
    };
    let (lower, upper) = sensitivities.bounds();
    let space = executor.plan().search_space();
    let mut evaluated = 0;
    for (at, x) in points(&lower, &upper, 10).iter().enumerate() {
        let (_, failed) = sensitivities
            .residuals_failed(std::slice::from_ref(x))
            .unwrap()
            .remove(0);
        assert!(!failed, "the simulation of point {at} failed");
        let linearized = sensitivities.linearize(x).unwrap();
        assert!(!linearized.failed, "the jacobian of point {at} failed");
        let evaluation = executor.evaluate_sensitivities(&space.to_model(x)).unwrap();
        assert!(
            evaluation.evaluation.failures.is_empty(),
            "the evaluation of point {at}: {:?}",
            evaluation.evaluation.failures
        );
        assert!(evaluation.derivatives.iter().all(|d| d.is_finite()));
        evaluated += evaluation.fallbacks.len();
        if linearized.fallbacks > 0 {
            let differences = central.linearize(x).unwrap();
            let g = gradient(&linearized.jacobian, &linearized.residuals);
            let expected = gradient(&differences.jacobian, &differences.residuals);
            let apart: Vec<f64> = g.iter().zip(&expected).map(|(a, b)| a - b).collect();
            eprintln!(
                "point {at}: {} experiments fell back, the gradient is {:.1e} of itself from \
                 the central differences",
                linearized.fallbacks,
                norm(&apart) / norm(&expected)
            );
            assert!(norm(&apart) < 1e-3 * norm(&expected));
        }
    }
    eprintln!(
        "{} experiments fell back to the differences in the jacobians, {evaluated} in the \
         evaluations",
        sensitivities.sensitivity_fallbacks()
    );
}

/// A problem of the PEtab benchmark collection converted to v2, where `tests/benchmark.rs`
/// finds it.
fn benchmark(name: &str) -> Option<std::path::PathBuf> {
    const COMMIT: &str = "c44d5ede9bf979db5aa8ae4e94fc31fba9776675";
    let root = match std::env::var("SBMLSIM_BENCHMARK_PATH") {
        Ok(path) => std::path::PathBuf::from(path),
        Err(_) => std::env::var("XDG_CACHE_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|_| {
                std::env::var("HOME").map(|home| std::path::PathBuf::from(home).join(".cache"))
            })
            .ok()?
            .join("sbmlsim")
            .join("petab-benchmark")
            .join(COMMIT),
    };
    let path = root.join("v2").join(name);
    path.join("problem.yaml").is_file().then_some(path)
}
