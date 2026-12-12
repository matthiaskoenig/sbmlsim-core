//! The forward sensitivities of a stiff problem of the PEtab benchmark collection, when it is
//! downloaded (see `tests/benchmark.rs`): `Fujita_SciSignal2010`, 19 parameters searched on
//! `log10` between `1e-8` and `1e8`.
//!
//! At points drawn in those bounds, the sensitivities of some experiments stopped at their
//! maximum number of steps where the simulation of the same point succeeded: the corrector of
//! a component of a sensitivity stalled at its rounding, far above the absolute tolerance of
//! the states. The jacobian of a fit then had failed rows, which stalled its optimizer. With
//! the absolute tolerance of a component raised to its rounding (see
//! `SENSITIVITY_WEIGHTS_PATCH` of `sbmlsim-csolvers`), every such point integrates, and a
//! condition which still fails takes the central differences instead.
//!
//! The sensitivities take part in the error test of a step. Out of it, the gradient at a point
//! where it is a small difference of large terms was 3.2 times its own size away from the one
//! of AMICI at the default tolerances, and the gradients at the points drawn here up to
//! `4e-3` of themselves.
//!
//! The gradient of `Liu_IFACPapersOnLine2025` checks a parameter far below 1 (`psi` of `3e-9`),
//! whose differences along its sensitivity take a step relative to its value.
//!
//! The log-likelihoods of `Zheng_PNAS2012` and `Isensee_JCB2018`, whose pre-equilibrations have
//! slow modes, are the same without and with the sensitivities.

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
/// of the sensitivities and of the central differences, and its executor; the models with the
/// analytic `df/dp` (`parameter_jacobian`, as pyPESTO compiles them for its gradients) or
/// with the difference quotient of the right hand side.
fn fujita(
    tolerances: Option<(f64, f64)>,
    parameter_jacobian: bool,
) -> Option<(Problem, Problem, Executor)> {
    problems("Fujita_SciSignal2010", tolerances, parameter_jacobian)
}

/// The problems of the fit of every parameter of a problem of the benchmark collection, as
/// [`fujita`].
fn problems(
    name: &str,
    tolerances: Option<(f64, f64)>,
    parameter_jacobian: bool,
) -> Option<(Problem, Problem, Executor)> {
    let directory = benchmark(name)?;
    let mut files: InMemory = std::collections::HashMap::new();
    for entry in std::fs::read_dir(&directory).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        files.insert(name, std::fs::read(&path).unwrap());
    }
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    let mut options = Options {
        parameter_jacobian,
        ..Options::default()
    };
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

/// The sensitivities of 20 points drawn in the bounds at the default tolerances, of the
/// models with the analytic `df/dp` (in the error test of a step) and with its difference
/// quotient (out of it).
fn integrate_where_the_simulations_do(parameter_jacobian: bool) {
    let Some((sensitivities, central, _)) = fujita(None, parameter_jacobian) else {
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
    eprintln!("the gradients against the central differences ({parameter_jacobian}): {shown:?}");
    // the central differences are exact to about 1e-6 of themselves, less where the error of
    // the integrator shows in their step, and not at all at a few points where a step of
    // 1e-3 of a decade is not small (a gradient of 1e22 at a cost of 3e21, which the
    // sensitivities match to 1e-8 at tighter tolerances)
    assert!(errors[errors.len() / 2] < 1e-4, "{errors:?}");
}

#[test]
fn the_sensitivities_of_a_benchmark_problem_integrate_where_its_simulations_do() {
    integrate_where_the_simulations_do(true);
}

#[test]
fn the_sensitivities_of_the_difference_quotient_integrate_where_the_simulations_do() {
    integrate_where_the_simulations_do(false);
}

/// At tolerances near the rounding the corrector of a sensitivity can still stall: such a
/// condition takes the central differences, in a fit and in an evaluation with sensitivities,
/// and no point whose simulations succeed fails. Before the floors of the tolerances of a
/// sensitivity were the rounding of its residual and of its state as well, six experiments of
/// one of these points fell back; now none does (`tests/sensitivity_fallback.rs` of
/// `sbmlsim-fit` checks the fallback itself).
fn fall_back_to_the_differences(parameter_jacobian: bool) {
    let Some((sensitivities, central, executor)) = fujita(Some((1e-12, 1e-20)), parameter_jacobian)
    else {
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

#[test]
fn a_benchmark_problem_whose_sensitivities_fail_falls_back_to_the_differences() {
    fall_back_to_the_differences(true);
    fall_back_to_the_differences(false);
}

/// A point of the bounds (`log10` of the parameters) whose objective is about 1e4 and whose
/// gradient is about 9e-3: a sum of terms of the size of the objective which cancel, so its
/// sensitivities have to be right to much less than the objective needs.
const FLAT_POINT: [(&str, f64); 19] = [
    ("EGFR_turnover", 2.191386997143269),
    ("init_AKT", -3.683412579778075),
    ("init_EGFR", -7.344423617020885),
    ("init_S6", -7.7355578315435345),
    ("reaction_1_k1", 5.012323827204359),
    ("reaction_1_k2", 6.6040892364435475),
    ("reaction_2_k1", 1.7061724122748778),
    ("reaction_2_k2", 3.6719449757439744),
    ("reaction_3_k1", 0.6979998634467659),
    ("reaction_4_k1", 6.961158780604292),
    ("reaction_5_k1", 5.0536568659445145),
    ("reaction_5_k2", -7.9561839972776305),
    ("reaction_6_k1", 5.71846842540111),
    ("reaction_7_k1", -7.46263079511257),
    ("reaction_8_k1", 3.674487142879105),
    ("reaction_9_k1", -5.189510070359056),
    ("scaling_pAkt_tot", 7.749854856031348),
    ("scaling_pEGFR_tot", 6.056548975683823),
    ("scaling_pS6_tot", 8.0),
];

/// The gradient of the objective at [`FLAT_POINT`] in the `log10` of the parameters: AMICI
/// 1.2.0 (forward sensitivities in its error test) at the tolerances `1e-12` and `1e-14`, which
/// its gradients at `1e-10` and `1e-14` match to `8e-7` of themselves.
const FLAT_GRADIENT: [(&str, f64); 19] = [
    ("EGFR_turnover", -2.6125878594e-03),
    ("init_AKT", 2.4738920233e-03),
    ("init_EGFR", -1.0977209246e-15),
    ("init_S6", -2.1285058027e-04),
    ("reaction_1_k1", 3.1513240421e-03),
    ("reaction_1_k2", -3.1513879901e-03),
    ("reaction_2_k1", 2.1931193020e-03),
    ("reaction_2_k2", -2.2453885593e-03),
    ("reaction_3_k1", 2.1907495310e-03),
    ("reaction_4_k1", -2.1931480348e-03),
    ("reaction_5_k1", -2.1285057854e-04),
    ("reaction_5_k2", 4.5021754054e-18),
    ("reaction_6_k1", -1.6761094018e-11),
    ("reaction_7_k1", -3.8617025572e-03),
    ("reaction_8_k1", 2.1285053520e-04),
    ("reaction_9_k1", 2.1914580454e-03),
    ("scaling_pAkt_tot", 2.6867429981e-03),
    ("scaling_pEGFR_tot", 1.0018652574e-12),
    ("scaling_pS6_tot", -2.1285059648e-04),
];

/// The gradient of the forward sensitivities at a point where it is a small difference of
/// large terms, at the default tolerances and tighter ones. With the sensitivities out of the
/// error test of a step it was 3.2 times its own size away from the reference at the default
/// tolerances (`1e-8` and `1e-12`), 0.61 at `1e-10` and still 0.043 at `1e-12`.
#[test]
fn the_gradient_of_a_benchmark_problem_is_right_where_it_is_small() {
    for tolerances in [None, Some((1e-10, 1e-14)), Some((1e-12, 1e-16))] {
        let Some((sensitivities, _, _)) = fujita(tolerances, true) else {
            eprintln!("the PEtab benchmark collection is not downloaded: skipped");
            return;
        };
        let value = |table: &[(&str, f64)], id: &str| {
            table
                .iter()
                .find(|(name, _)| *name == id)
                .unwrap_or_else(|| panic!("no {id}"))
                .1
        };
        let ids: Vec<&str> = sensitivities
            .parameters()
            .iter()
            .map(|parameter| parameter.id.as_str())
            .collect();
        let x: Vec<f64> = ids.iter().map(|id| value(&FLAT_POINT, id)).collect();
        let expected: Vec<f64> = ids.iter().map(|id| value(&FLAT_GRADIENT, id)).collect();
        let linearized = sensitivities.linearize(&x).unwrap();
        assert!(!linearized.failed);
        assert_eq!(linearized.fallbacks, 0);
        let g = gradient(&linearized.jacobian, &linearized.residuals);
        let apart: Vec<f64> = g.iter().zip(&expected).map(|(a, b)| a - b).collect();
        let error = norm(&apart) / norm(&expected);
        eprintln!("the gradient at {tolerances:?} is {error:.1e} of itself from the reference");
        assert!(error < 1e-3, "{tolerances:?}: {error:.2e}, {g:?}");
    }
}

/// The gradient of the objective of `Liu_IFACPapersOnLine2025` at its nominal parameters in
/// the `log10` of the parameters: AMICI 1.2.0 (forward sensitivities) at the tolerances `1e-12`
/// and `1e-16`.
const LIU_GRADIENT: [(&str, f64); 9] = [
    ("rho", -1.5212500813e-03),
    ("kappa", -6.6385031747e-03),
    ("psi", -6.0318972400e-04),
    ("phi", 6.5218955076e-04),
    ("alpha", 4.9778448955e-05),
    ("beta", 1.4819948279e-07),
    ("delta", 4.0821739834e-04),
    ("sigma_a", -1.0208679644e-04),
    ("sigma_b", -1.9958359755e-03),
];

/// The gradient of a problem with a parameter far below 1 (`psi` of `3e-9`, which multiplies
/// a virus of `1e9`) and a noise formula which is not linear in the observable. The step of
/// the differences along the sensitivities was `1.5e-8` absolute for a parameter below 1, five
/// times `psi` itself: the derivative of the noise was the secant over a span on which the
/// observable changed sign, and the derivative in `psi` was -0.124 where it is -6.0e-4 (the
/// central differences of the objective of sbmlsim-core itself as well).
#[test]
fn the_gradient_in_a_parameter_far_below_one_is_right() {
    for tolerances in [None, Some((1e-12, 1e-16))] {
        let Some((sensitivities, _, _)) = problems("Liu_IFACPapersOnLine2025", tolerances, true)
        else {
            eprintln!("the PEtab benchmark collection is not downloaded: skipped");
            return;
        };
        let expected: Vec<f64> = sensitivities
            .parameters()
            .iter()
            .map(|parameter| {
                LIU_GRADIENT
                    .iter()
                    .find(|(id, _)| *id == parameter.id)
                    .unwrap_or_else(|| panic!("no {}", parameter.id))
                    .1
            })
            .collect();
        let linearized = sensitivities.linearize(&sensitivities.start()).unwrap();
        assert!(!linearized.failed);
        assert_eq!(linearized.fallbacks, 0);
        let g = gradient(&linearized.jacobian, &linearized.residuals);
        let apart: Vec<f64> = g.iter().zip(&expected).map(|(a, b)| a - b).collect();
        let error = norm(&apart) / norm(&expected);
        eprintln!("the gradient at {tolerances:?} is {error:.1e} of itself from the reference");
        assert!(error < 1e-3, "{tolerances:?}: {error:.2e}, {g:?}");
    }
}

/// The log-likelihood of a problem of a pre-equilibration with a slow mode, of its simulations
/// without and with the sensitivities, at the default tolerances: AMICI 1.2.0 gives
/// `278.33353271` for `Zheng_PNAS2012` and `-3949.37596655` for `Isensee_JCB2018`
/// (`amici.yaml` of the collection). With the steady state at the relative tolerance `1e-6` of
/// the engine, the simulations without the sensitivities stopped it early, `2.8e-5` and
/// `1.6e-3` away, while the criterion of the sensitivities integrated on.
#[test]
fn a_slow_preequilibration_is_the_same_without_and_with_the_sensitivities() {
    for (name, amici) in [
        ("Zheng_PNAS2012", 278.33353271001477),
        ("Isensee_JCB2018", -3949.375966548649),
    ] {
        let Some(directory) = benchmark(name) else {
            eprintln!("the PEtab benchmark collection is not downloaded: skipped");
            return;
        };
        let problem = PetabProblem::from_path(directory.join("problem.yaml")).unwrap();
        let executor = Executor::new(Plan::new(&problem, &Options::default()).unwrap()).unwrap();
        let x = executor.plan().nominal();
        let plain = executor.evaluate(&x);
        let sensitivities = executor.evaluate_sensitivities(&x).unwrap();
        assert!(sensitivities.fallbacks.is_empty(), "{name}");
        let with = sensitivities.evaluation.llh;
        assert!(
            (plain.llh - with).abs() < 1e-5,
            "{name}: {} without, {with} with the sensitivities",
            plain.llh
        );
        assert!(
            (plain.llh - amici).abs() < 1e-5,
            "{name}: {}, AMICI {amici}",
            plain.llh
        );
    }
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
