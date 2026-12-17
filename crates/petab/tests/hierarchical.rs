//! The hierarchical fit of a problem of relative data: offsets, scaling factors and standard
//! deviations of the noise solved in closed form at every evaluation, the optimizer searching
//! the other parameters alone.
//!
//! The problem is the conversion `A <-> B` of the tests of `problems.rs` with four observables
//! of relative data over two experiments:
//!
//! - `obs_a = scale_a * A + offset_a` through its placeholders, of the noise `sigma_a`: an
//!   offset with its scaling and a sigma, all three inner parameters,
//! - `obs_b = scale_b * B` of the noise `0.05`: a scaling alone, which the extension `sbmlsim`
//!   marks,
//! - `obs_c = A + B + offset_c` of the noise `sd_c`, an estimated parameter which is no inner
//!   one: an offset of a noise which moves with the outer parameters,
//! - `obs_d = B` of the noise `sigma_d`: a sigma alone.
//!
//! The problem is the one of `tests/data/hierarchical`, which the tests of the JavaScript host
//! fit as well. Its data is the simulation at known values with a noise of fixed draws (a
//! standard deviation of 0.05). The hierarchical
//! fit searches `k1`, `k2` and `sd_c`, the full fit those and the six inner parameters, and
//! both reach the same optimum.

use std::collections::HashMap;

use sbmlsim_abi::{EngineError, IntegratorSettings, SimulationResult};
use sbmlsim_fit::{
    Ask, Asking, Hessian, JacobianChoice, Opening, Settings, Simulation, Subproblem,
};
use sbmlsim_host::{ModuleCache, NativeRuntime};
use sbmlsim_petab::{Executor, Hierarchical, InMemory, Options, PetabProblem, Plan};

/// The directory of the problem.
fn directory() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/hierarchical")
}

/// The files of the problem, the text of a file replaced by `changes` of `(file, from, to)`.
fn files(changes: &[(&str, &str, &str)]) -> InMemory {
    let mut files: InMemory = HashMap::new();
    for entry in std::fs::read_dir(directory()).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let mut text = std::fs::read_to_string(&path).unwrap();
        for (file, from, to) in changes {
            if *file == name {
                assert!(text.contains(from), "{name}: {from}");
                text = text.replace(from, to);
            }
        }
        files.insert(name, text.into_bytes());
    }
    files
}

fn plan_of(changes: &[(&str, &str, &str)]) -> Plan {
    let problem = PetabProblem::read("problem.yaml", &files(changes)).unwrap();
    Plan::new(&problem, &Options::default()).unwrap()
}

fn executor() -> Executor {
    let problem = PetabProblem::from_path(directory().join("problem.yaml")).unwrap();
    Executor::new(Plan::new(&problem, &Options::default()).unwrap()).unwrap()
}

/// The values the data was simulated at, in the order of the estimated parameters, with a
/// noise of a standard deviation of 0.05 on every measurement.
const TRUTH: [f64; 9] = [0.8, 0.3, 0.05, 2.5, 0.4, 0.05, 3.0, 1.2, 0.05];

/// The measurements of the problem.
const MEASUREMENTS: usize = 48;

fn settings() -> Settings {
    Settings {
        max_iterations: 500,
        gradient_tolerance: Some(1e-10),
        step_tolerance: Some(1e-10),
        cost_tolerance: Some(1e-12),
        ..Settings::default()
    }
}

#[test]
fn the_plan_reads_the_inner_parameters_of_the_column_and_the_extension() {
    let executor = executor();
    let plan = executor.plan();
    let Hierarchical::Ready(inner) = &plan.hierarchical else {
        panic!("{:?}", plan.hierarchical)
    };
    let ids: Vec<&str> = inner
        .parameters
        .iter()
        .map(|(k, _)| plan.parameters[*k].id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "scale_a", "offset_a", "sigma_a", "scale_b", "offset_c", "sigma_d"
        ]
    );
    let (definition, problem) = plan.hierarchical_definition(&plan.nominal()).unwrap();
    let outer: Vec<&str> = definition
        .parameters
        .iter()
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(outer, ["k1", "k2", "sd_c"]);
    assert_eq!(problem.measurements.len(), MEASUREMENTS);
}

#[test]
fn the_hierarchical_fit_reaches_the_optimum_of_the_full_fit() {
    let executor = executor();
    let plan = executor.plan();
    let full = executor.fit(&settings(), 2).unwrap();
    let hierarchical = executor.fit_hierarchical(&settings(), 2).unwrap();
    assert_eq!(full.fit.values.len(), 9);
    assert_eq!(hierarchical.fit.values.len(), 3);
    assert_eq!(
        hierarchical.inner_parameters,
        [
            "scale_a", "offset_a", "sigma_a", "scale_b", "offset_c", "sigma_d"
        ]
    );
    eprintln!(
        "full: {} in {} iterations, hierarchical: {} in {} iterations",
        full.objective, full.fit.iterations, hierarchical.objective, hierarchical.fit.iterations
    );
    assert!(
        (full.objective - hierarchical.objective).abs() < 1e-6 * full.objective.abs().max(1.0),
        "{} != {}",
        full.objective,
        hierarchical.objective
    );
    for ((id, a), b) in plan
        .estimated()
        .iter()
        .map(|k| &plan.parameters[*k].id)
        .zip(&full.x)
        .zip(&hierarchical.x)
    {
        assert!((a - b).abs() < 1e-4 * a.abs().max(1.0), "{id}: {a} != {b}");
    }
    // the objective is PEtab's at the full vector, the inner parameters at their optimum: the
    // negative log-likelihood of a problem without priors
    let evaluation = executor.evaluate(&hierarchical.x);
    assert!(
        (hierarchical.objective + evaluation.llh).abs()
            < 1e-9 * hierarchical.objective.abs().max(1.0),
        "{} != {}",
        hierarchical.objective,
        -evaluation.llh
    );
    // the data is the simulation at the truth with a noise of 0.05
    for (k, (fitted, truth)) in hierarchical.x.iter().zip(TRUTH).enumerate() {
        assert!(
            (fitted - truth).abs() < 0.3 * truth.abs().max(0.2),
            "{k}: {fitted} != {truth}"
        );
    }
}

#[test]
fn the_rows_of_the_data_of_a_hierarchical_fit_are_the_ones_of_the_full_fit() {
    // the inner problem writes the two rows of the likelihood of its measurements into rows
    // of least squares, whose rows of the scales carry the constants of the cost as those of
    // the full fit do: the misfit the cost tolerance is relative to is the same
    let executor = executor();
    let start = executor.plan().nominal();
    let full = executor.problem(2).unwrap();
    let hierarchical = executor
        .hierarchical_problem(&start, JacobianChoice::Auto, 2)
        .unwrap();
    let rows = full.data_rows().unwrap();
    assert_eq!(rows.iter().filter(|data| **data).count(), MEASUREMENTS);
    assert_eq!(hierarchical.data_rows(), Some(rows));
}

#[test]
fn the_jacobian_of_the_sensitivities_is_the_one_of_the_differences() {
    let executor = executor();
    let plan = executor.plan();
    let start = plan.nominal();
    let sensitive = executor
        .hierarchical_problem(&start, JacobianChoice::Sensitivities, 2)
        .unwrap();
    let central = executor
        .hierarchical_problem(&start, JacobianChoice::CentralDifferences, 2)
        .unwrap();
    assert_eq!(sensitive.jacobian_of(), JacobianChoice::Sensitivities);
    let x = sensitive.start();
    let exact = sensitive.jacobian(&x).unwrap();
    let differences = central.jacobian(&x).unwrap();
    let largest = differences.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    for (row, (a, b)) in exact.iter().zip(&differences).enumerate() {
        assert!(
            (a - b).abs() <= 1e-4 * largest,
            "row {}: {a} != {b}",
            row / x.len()
        );
    }
    // the fit of the sensitivities reaches the optimum of the differences
    let fit = sensitive.optimize(&plan.fit_settings(&settings())).unwrap();
    let reference = executor.fit_hierarchical(&settings(), 2).unwrap();
    let offset = plan.cost_offset().unwrap();
    assert!(
        (fit.cost - offset - reference.objective).abs() < 1e-6 * reference.objective.abs(),
        "{} != {}",
        fit.cost - offset,
        reference.objective
    );
    let inner = sensitive.inner_at(&fit.x).unwrap();
    let point = plan.hierarchical_point(&fit.values, &inner).unwrap();
    for (a, b) in point.iter().zip(&reference.x) {
        assert!(
            (a - b).abs() < 1e-4 * a.abs().max(1.0),
            "{point:?} != {:?}",
            reference.x
        );
    }
}

/// The hierarchical fit driven ask/tell, as a page drives it: its simulations run by a host
/// (here the native engine) and the inner parameters of its optimum out of one more
/// evaluation of it, is the fit of the batch to the bit.
#[test]
fn the_hierarchical_fit_asked_for_its_simulations_is_the_one_of_the_batch() {
    let executor = executor();
    let plan = executor.plan();
    let runtime = NativeRuntime::new(None, ModuleCache::Default).unwrap();
    let batch = Executor::with_native_runtime(plan.clone(), &runtime)
        .unwrap()
        .fit_hierarchical(&Settings::default(), 2)
        .unwrap();
    let models: Vec<_> = plan
        .models
        .iter()
        .map(|model| runtime.load_document(&model.document, &[]).unwrap())
        .collect();
    let mut instances: Vec<_> = models
        .iter()
        .map(|model| model.instantiate_native().unwrap())
        .collect();
    let mut simulate = |simulations: &[Simulation]| -> Vec<Result<SimulationResult, EngineError>> {
        simulations
            .iter()
            .map(|simulation| instances[simulation.model].simulate(&simulation.request))
            .collect()
    };
    let (definition, inner) = plan.hierarchical_definition(&plan.nominal()).unwrap();
    let ids: Vec<String> = plan.models.iter().map(|model| model.id.clone()).collect();
    let opening = Opening::new(definition, &ids)
        .unwrap()
        .with_inner(inner)
        .unwrap();
    let mut asking = Asking::open(opening, plan.fit_settings(&Settings::default()), Vec::new());
    let fit = loop {
        match asking.ask().unwrap() {
            Ask::Simulate(simulations) => asking.tell(simulate(&simulations)).unwrap(),
            Ask::Done(fit) => break fit,
            _ => unreachable!("the fit has no observable of the host"),
        }
    };
    assert_eq!(fit.x, batch.fit.x);
    assert_eq!(fit.cost.to_bits(), batch.fit.cost.to_bits());
    assert_eq!(fit.iterations, batch.fit.iterations);
    assert_eq!(fit.evaluations, batch.fit.evaluations);
    let problem = asking.problem().unwrap();
    let values = problem.values(&fit.x);
    let simulations: Vec<Simulation> = (0..problem.n_conditions())
        .map(|condition| problem.simulation(condition, &values))
        .collect();
    let tables: Vec<Option<SimulationResult>> =
        simulate(&simulations).into_iter().map(Result::ok).collect();
    let inner = problem.inner_values(&values, &tables).unwrap();
    let x = plan.hierarchical_point(&fit.values, &inner).unwrap();
    let bits = |x: &[f64]| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&x), bits(&batch.x));
    // the asked fit remembers them from the evaluation of its optimum: a page needs no more
    // simulations of it
    let remembered = problem.inner_remembered(&fit.x).unwrap().unwrap();
    assert_eq!(bits(&remembered), bits(&inner));
}

/// The inner parameters of the answer are the ones of the evaluation the fit ended at, the
/// one its objective is of, without another simulation of the optimum: the negative
/// log-likelihood of PEtab at `x` is the objective of the answer.
#[test]
fn the_inner_parameters_are_the_ones_of_the_evaluation_of_the_optimum() {
    let executor = executor();
    let plan = executor.plan();
    for jacobian in [JacobianChoice::Auto, JacobianChoice::DifferenceQuotient] {
        let problem = executor
            .hierarchical_problem(&plan.nominal(), jacobian, 2)
            .unwrap();
        let fit = problem.optimize(&plan.fit_settings(&settings())).unwrap();
        let remembered = problem.inner_remembered(&fit.x).unwrap().unwrap();
        assert_eq!(
            remembered,
            problem.inner_at(&fit.x).unwrap(),
            "{jacobian:?}"
        );
    }
    let answer = executor.fit_hierarchical(&settings(), 2).unwrap();
    // the problem has no prior of its own: the objective is the negative log-likelihood
    let objective = -executor.evaluate(&answer.x).llh;
    assert!(
        (objective - answer.objective).abs() < 1e-9 * answer.objective.abs().max(1.0),
        "{objective} != {}",
        answer.objective
    );
}

/// A fit which ends where a condition of an inner measurement fails to integrate has no inner
/// parameters there, which the answer says instead of giving their start.
#[test]
fn a_fit_whose_optimum_does_not_integrate_has_no_inner_parameters() {
    let problem = PetabProblem::from_path(directory().join("problem.yaml")).unwrap();
    let options = Options {
        integrator: Some(IntegratorSettings {
            maximum_num_steps: 1,
            ..IntegratorSettings::default()
        }),
        ..Options::default()
    };
    let executor = Executor::new(Plan::new(&problem, &options).unwrap()).unwrap();
    let message = executor
        .fit_hierarchical(&settings(), 2)
        .unwrap_err()
        .to_string();
    assert!(
        message.contains("the hierarchical fit ended at") && message.contains("has no optimum"),
        "{message}"
    );
    // a point the problem did not evaluate is simulated once more, and fails as well
    let problem = executor
        .hierarchical_problem(&executor.plan().nominal(), JacobianChoice::Auto, 2)
        .unwrap();
    let x = problem.start();
    assert!(problem.inner_remembered(&x).is_none());
    let message = problem.inner_optimum(&x).unwrap_err().to_string();
    assert!(message.contains("has no optimum"), "{message}");
    assert!(problem.inner_remembered(&x).is_none());
}

/// A problem whose marks do not fit the closed forms is planned and fitted as it is, and its
/// hierarchical fit is refused, naming the parameter and the rule.
#[test]
fn a_hierarchical_fit_is_refused_by_name() {
    let refusal = |changes: &[(&str, &str, &str)]| -> String {
        let plan = plan_of(changes);
        assert!(plan.definition(&plan.nominal()).is_ok());
        match &plan.hierarchical {
            Hierarchical::Refused(message) => message.clone(),
            other => panic!("not refused: {other:?}"),
        }
    };
    let observables = "observables.tsv";
    let parameters = "parameters.tsv";
    let message = refusal(&[(
        observables,
        "obs_d\tB\tsigma_d\tnormal",
        "obs_d\tB\tsigma_d\tlaplace",
    )]);
    assert!(
        message.contains("'obs_d'") && message.contains("laplace"),
        "{message}"
    );
    let message = refusal(&[(observables, "scale_b * B", "B ^ scale_b")]);
    assert!(
        message.contains("'scale_b'") && message.contains("linearly"),
        "{message}"
    );
    let message = refusal(&[(observables, "scale_b * B", "scale_b * B + A")]);
    assert!(
        message.contains("'scale_b'") && message.contains("not constant"),
        "{message}"
    );
    let message = refusal(&[(observables, "obs_d\tB\tsigma_d", "obs_d\tB\t2 * sigma_d")]);
    assert!(
        message.contains("'sigma_d'") && message.contains("sigma alone"),
        "{message}"
    );
    let message = refusal(&[(observables, "offset_c\tsd_c", "offset_c\tsd_c * obs_c")]);
    assert!(
        message.contains("'obs_c'") && message.contains("reads the observable"),
        "{message}"
    );
    let message = refusal(&[(
        parameters,
        "sigma_d\t0.001\t10\t0.1\ttrue\tsigma",
        "sigma_d\t0.001\t10\t0.1\ttrue\tordinal",
    )]);
    assert!(
        message.contains("'sigma_d'") && message.contains("'ordinal'"),
        "{message}"
    );
    let message = refusal(&[(
        parameters,
        "k1\t0.01\t10\t0.5\ttrue\t",
        "k1\t0.01\t10\t0.5\ttrue\tscaling",
    )]);
    assert!(
        message.contains("'k1'") && message.contains("entity of the model"),
        "{message}"
    );
    // a fixed parameter of a type is a parameter as any other
    let plan = plan_of(&[(
        parameters,
        "sigma_d\t0.001\t10\t0.1\ttrue\tsigma",
        "sigma_d\t0.001\t10\t0.1\tfalse\tsigma",
    )]);
    let Hierarchical::Ready(inner) = &plan.hierarchical else {
        panic!("{:?}", plan.hierarchical)
    };
    assert_eq!(inner.parameters.len(), 5);
    // a problem which marks nothing has no hierarchical fit
    let plan = plan_of(&[
        (parameters, "\tscaling\n", "\t\n"),
        (parameters, "\toffset\n", "\t\n"),
        (parameters, "\tsigma\n", "\t\n"),
        (
            "problem.yaml",
            "scale_b: {parameter_type: scaling}",
            "scale_b: {scale: lin}",
        ),
    ]);
    assert!(
        matches!(plan.hierarchical, Hierarchical::None),
        "{:?}",
        plan.hierarchical
    );
    let message = Executor::new(plan)
        .unwrap()
        .fit_hierarchical(&Settings::default(), 1)
        .unwrap_err()
        .to_string();
    assert!(
        message.contains("marks no estimated parameter"),
        "{message}"
    );
}

/// The inner parameters solve the full likelihood: at the outer optimum, a change of any of
/// them makes the objective worse.
#[test]
fn the_inner_parameters_are_the_optimum_of_the_likelihood() {
    let executor = executor();
    let plan = executor.plan();
    let fit = executor.fit_hierarchical(&settings(), 2).unwrap();
    let at = executor.evaluate(&fit.x).unnorm_log_posterior();
    let positions: HashMap<&str, usize> = plan
        .estimated()
        .iter()
        .enumerate()
        .map(|(position, k)| (plan.parameters[*k].id.as_str(), position))
        .collect();
    for id in &fit.inner_parameters {
        for step in [-1e-4, 1e-4] {
            let mut moved = fit.x.clone();
            let position = positions[id.as_str()];
            moved[position] += step * moved[position].abs().max(1.0);
            let there = executor.evaluate(&moved).unnorm_log_posterior();
            assert!(there <= at, "{id}: {there} > {at}");
        }
    }
}

/// `Fujita_SciSignal2010` of the PEtab benchmark collection, when it is downloaded (see
/// `tests/benchmark.rs`): 19 estimated parameters, three of them the scaling factors of
/// relative data, which a copy marks with the column `parameterType`.
///
/// The closed form of the scalings is the optimum of the full fit: at the outer parameters of
/// the optimum of the fit of all 19, the scalings of the inner problem are the ones that fit
/// found and the objective of the hierarchical problem is its objective, a little lower, as the
/// full fit stops at the tolerance of its cost (`1e-8`) before its scalings are exactly at
/// their optimum. The hierarchical fit
/// searches 16 parameters and reaches that optimum. The problem has a valley which neither fit
/// walks to its end in the iterations it takes: only the product of `init_EGFR` and
/// `scaling_pEGFR_tot` is determined, and the objective falls by less than 0.2 as `init_EGFR`
/// climbs to its upper bound, so the two fits stop at points of that valley a little apart.
#[test]
fn the_hierarchical_fit_of_a_benchmark_problem_reaches_the_optimum_of_the_full_fit() {
    let Some(executor) = fujita() else {
        eprintln!("the PEtab benchmark collection is not downloaded: skipped");
        return;
    };
    let plan = executor.plan();
    let settings = Settings::default();
    let started = std::time::Instant::now();
    let full = executor.fit(&settings, 4).unwrap();
    let full_seconds = started.elapsed().as_secs_f64();
    let started = std::time::Instant::now();
    let hierarchical = executor.fit_hierarchical(&settings, 4).unwrap();
    let hierarchical_seconds = started.elapsed().as_secs_f64();
    eprintln!(
        "full: {} after {} iterations, {} evaluations in {full_seconds:.2} s ({}); hierarchical: \
         {} after {} iterations, {} evaluations in {hierarchical_seconds:.2} s ({})",
        full.objective,
        full.fit.iterations,
        full.fit.evaluations,
        full.fit.status,
        hierarchical.objective,
        hierarchical.fit.iterations,
        hierarchical.fit.evaluations,
        hierarchical.fit.status,
    );
    assert_eq!(full.fit.values.len(), 19);
    assert_eq!(hierarchical.fit.values.len(), 16);
    assert_eq!(
        hierarchical.inner_parameters,
        ["scaling_pAkt_tot", "scaling_pEGFR_tot", "scaling_pS6_tot"]
    );
    // the inner problem at the outer optimum of the full fit is that optimum
    let estimated = plan.estimated();
    let is_scaling = |position: usize| {
        plan.parameters[estimated[position]]
            .id
            .starts_with("scaling_")
    };
    let outer: Vec<f64> = (0..estimated.len())
        .filter(|&position| !is_scaling(position))
        .map(|position| full.x[position])
        .collect();
    let problem = executor
        .hierarchical_problem(&full.x, JacobianChoice::Auto, 4)
        .unwrap();
    let x = problem.start();
    let profiled = problem.cost(&x).unwrap() - plan.cost_offset().unwrap();
    assert!(
        profiled <= full.objective + 1e-9 * full.objective.abs()
            && full.objective - profiled < 1e-5 * full.objective.abs(),
        "{profiled} != {}",
        full.objective
    );
    let inner = problem.inner_at(&x).unwrap();
    let point = plan.hierarchical_point(&outer, &inner).unwrap();
    for (position, (a, b)) in full.x.iter().zip(&point).enumerate() {
        assert!(
            (a - b).abs() < 1e-3 * a.abs(),
            "{}: {a} != {b}",
            plan.parameters[estimated[position]].id
        );
    }
    // the hierarchical fit reaches it: both stop at their cost tolerance in the valley, at
    // points a little apart
    assert!(
        (hierarchical.objective - full.objective).abs() < 0.05,
        "{} != {}",
        hierarchical.objective,
        full.objective
    );
    let evaluation = executor.evaluate(&hierarchical.x);
    assert!(
        (hierarchical.objective + evaluation.llh).abs() < 1e-9 * hierarchical.objective.abs(),
        "{} != {}",
        hierarchical.objective,
        -evaluation.llh
    );
}

/// The fit of every parameter of `Fujita_SciSignal2010` from its nominal values, with the
/// tolerances `1e-8` and the sensitivities of the measurements of `docs/petab.md`, walks the
/// flat valley of the local optimum (-53.23) to the tolerance of its cost.
///
/// The cost carries the offset 7200 of the rows of the scales of its 144 measurements, a
/// constant: 7147 at the optimum, where the misfit of the data is 380. A cost tolerance
/// relative to the cost stopped the fit at -53.18 after 226 evaluations, where every step
/// still gained more than `1e-8` of the misfit; relative to the misfit it goes on to -53.21.
#[test]
fn the_cost_tolerance_of_a_benchmark_problem_is_relative_to_its_misfit() {
    let Some(executor) = fujita() else {
        eprintln!("the PEtab benchmark collection is not downloaded: skipped");
        return;
    };
    let plan = executor.plan();
    let offset = plan.cost_offset().unwrap();
    let mut definition = plan.definition(&plan.nominal()).unwrap();
    definition.jacobian = JacobianChoice::Sensitivities;
    let full = executor.problem_of(definition, 8).unwrap();
    let fit = full.optimize(&fujita_settings()).unwrap();
    let objective = fit.cost - offset;
    eprintln!(
        "{objective} after {} iterations, {} evaluations ({})",
        fit.iterations, fit.evaluations, fit.status
    );
    assert_eq!(fit.status, "RelativeCostTolerance");
    assert!(objective < -53.2, "the fit stopped at {objective}");
}

/// The fit of every parameter of `Fujita_SciSignal2010` from its nominal values by an optimizer
/// of basin, with the settings of [`fujita_settings`] which it reads, and its objective;
/// `None` without the PEtab benchmark collection.
fn fujita_basin_fit(algorithm: sbmlsim_fit::Algorithm) -> Option<(f64, sbmlsim_fit::Fit)> {
    let executor = fujita()?;
    let plan = executor.plan();
    let offset = plan.cost_offset().unwrap();
    let mut definition = plan.definition(&plan.nominal()).unwrap();
    definition.jacobian = JacobianChoice::Sensitivities;
    let full = executor.problem_of(definition, 8).unwrap();
    let reads = algorithm.method().settings;
    let mut settings = Settings {
        algorithm,
        ..fujita_settings()
    };
    if !reads.contains(&"step_tolerance") {
        settings.step_tolerance = None;
    }
    let fit = full.optimize(&settings).unwrap();
    let objective = fit.cost - offset;
    eprintln!(
        "{}: {objective} after {} iterations, {} evaluations ({})",
        algorithm.name(),
        fit.iterations,
        fit.evaluations,
        fit.status
    );
    Some((objective, fit))
}

/// The Levenberg-Marquardt of basin tests the change of its cost relative to the misfit of the
/// data, as the trust region does ([`the_cost_tolerance_of_a_benchmark_problem_is_relative_to_its_misfit`]):
/// relative to the cost, with its offset 7200, it stopped at -53.173 after 157 evaluations,
/// relative to the misfit it goes on to -53.195 after 373.
#[test]
fn the_cost_tolerance_of_the_levenberg_marquardt_of_a_benchmark_problem_is_relative_to_its_misfit()
{
    let Some((objective, fit)) = fujita_basin_fit(sbmlsim_fit::Algorithm::LevenbergMarquardt(
        Default::default(),
    )) else {
        eprintln!("the PEtab benchmark collection is not downloaded: skipped");
        return;
    };
    assert_eq!(fit.status, "RelativeCostTolerance");
    assert!(objective < -53.19, "the fit stopped at {objective}");
}

/// L-BFGS-B of basin tests the reduction of its cost relative to the misfit of the data: relative
/// to the cost, with its offset 7200, it stopped at -53.085 after 4 iterations, 7 evaluations,
/// relative to the misfit it goes on, to -53.092 after 36 iterations. Where it stops beyond
/// that depends on the steps of the integrator: a step whose reduction is within the tolerance
/// ends the run on a path which the noise of the integration decides (with the start of the
/// integration bounded by the first output time, as in stock CVODES, it went on to -53.195
/// after 171 iterations).
#[test]
fn the_cost_tolerance_of_l_bfgs_b_of_a_benchmark_problem_is_relative_to_its_misfit() {
    let Some((objective, fit)) =
        fujita_basin_fit(sbmlsim_fit::Algorithm::Lbfgsb(Default::default()))
    else {
        eprintln!("the PEtab benchmark collection is not downloaded: skipped");
        return;
    };
    assert_eq!(fit.status, "RelativeCostTolerance");
    assert!(fit.iterations > 4, "{} iterations", fit.iterations);
    assert!(objective < -53.085, "the fit stopped at {objective}");
}

/// The draw of [`fujita_draws`] (counted from 1) from which the hierarchical fit of
/// `Fujita_SciSignal2010` reaches the lower optimum -66.58, the first of them which does (of
/// the first 99, 7 reach it); the lower optimum lies beyond the flat valley of -53.23 where most fits end, so which
/// start reaches it depends on the steps of the integrator in the residuals and their
/// sensitivities.
const FUJITA_LOWER_DRAW: usize = 40;

/// The lower optimum of `Fujita_SciSignal2010`, -66.58, where the hierarchical fit from
/// draw [`FUJITA_LOWER_DRAW`] ends, with its scalings at their optimum: every estimated parameter
/// in the order of the plan, `reaction_2_k1` (the seventh) at its lower bound `1e-8`.
const FUJITA_LOWER_OPTIMUM: [f64; 19] = [
    -2.830951074881393,
    -4.108646403970339,
    7.551653846924885,
    2.245046595586862,
    -2.295643122004607,
    -1.9301464339831715,
    -7.999999999998894,
    -6.28104134520574,
    -1.2739621422587581,
    -1.3971969917448022,
    -5.436830043185178,
    -4.985377165998207,
    -3.404171705533227,
    -1.7711051610538775,
    -3.027803080992441,
    -1.6222219371851974,
    4.266054353203741,
    -7.11262185046398,
    5.6766180765169345,
];

/// The settings of the fits of `docs/petab.md`: tolerances `1e-8`, at most 1000 iterations.
fn fujita_settings() -> Settings {
    Settings {
        max_iterations: 1000,
        gradient_tolerance: Some(1e-8),
        step_tolerance: Some(1e-8),
        cost_tolerance: Some(1e-8),
        ..Settings::default()
    }
}

/// The hierarchical fit of `Fujita_SciSignal2010` reaches its lower optimum, -66.58 with
/// `reaction_2_k1` at its lower bound, which AMICI confirms and fides and pyPESTO reach from
/// some starts. It stopped in the flat valley of -53.23 before while its cost tolerance was
/// relative to the cost with the offset of the likelihood (at -53.18 after 65 iterations).
#[test]
fn the_hierarchical_fit_reaches_the_lower_optimum_of_a_benchmark_problem() {
    let Some(executor) = fujita() else {
        eprintln!("the PEtab benchmark collection is not downloaded: skipped");
        return;
    };
    let plan = executor.plan();
    let offset = plan.cost_offset().unwrap();
    let hierarchical = executor
        .hierarchical_problem(&plan.nominal(), JacobianChoice::Sensitivities, 8)
        .unwrap();
    let start = fujita_draws(&hierarchical, FUJITA_LOWER_DRAW)
        .pop()
        .unwrap();
    let fit = hierarchical
        .optimize_from(&fujita_settings(), &start)
        .unwrap();
    let objective = fit.cost - offset;
    eprintln!(
        "{objective} after {} iterations, {} evaluations ({})",
        fit.iterations, fit.evaluations, fit.status
    );
    assert!(objective < -66.5, "the fit stopped at {objective}");
    let k1 = hierarchical
        .parameters()
        .iter()
        .position(|p| p.id == "reaction_2_k1")
        .unwrap();
    assert!(fit.x[k1] < -7.99, "reaction_2_k1 at {}", fit.x[k1]);
}

/// The trust region of the fit of every parameter, Gauss-Newton, started at the lower optimum
/// of `Fujita_SciSignal2010` stays there: `reaction_2_k1` keeps its lower bound, where the
/// gradient points into the bound and the scaling of Coleman and Li makes it first-order
/// optimal, and the fit converges after a few iterations instead of walking away.
#[test]
fn the_trust_region_stays_at_an_optimum_on_a_bound_of_a_benchmark_problem() {
    let Some(executor) = fujita() else {
        eprintln!("the PEtab benchmark collection is not downloaded: skipped");
        return;
    };
    let plan = executor.plan();
    let offset = plan.cost_offset().unwrap();
    let mut definition = plan.definition(&plan.nominal()).unwrap();
    definition.jacobian = JacobianChoice::Sensitivities;
    let full = executor.problem_of(definition, 8).unwrap();
    let start = full.cost(&FUJITA_LOWER_OPTIMUM).unwrap() - offset;
    let fit = full
        .optimize_from(&fujita_settings(), &FUJITA_LOWER_OPTIMUM)
        .unwrap();
    let objective = fit.cost - offset;
    eprintln!(
        "{start} to {objective} after {} iterations, {} evaluations ({})",
        fit.iterations, fit.evaluations, fit.status
    );
    assert!(
        sbmlsim_fit::CONVERGED.contains(&fit.status.as_str()),
        "{}",
        fit.status
    );
    assert!(fit.iterations < 20, "{} iterations", fit.iterations);
    assert!(objective <= start, "{objective} > {start}");
    assert!(fit.x[6] < -7.99, "reaction_2_k1 at {}", fit.x[6]);
}

/// The trust region of the fit of every parameter of `Fujita_SciSignal2010`, Gauss-Newton,
/// started next to the lower optimum: at [`FUJITA_LOWER_OPTIMUM`] with `reaction_2_k1` moved
/// from its bound `1e-8` to `1e-6`, an objective of 80000. The optimum lies at the end of a
/// narrow curved valley whose objective has an integration noise of about `2e-3` at the
/// default tolerances of the integrator. The subspace of the Newton step and the gradient
/// (`two_dimensional`) reaches the optimum; the exact subproblem of scipy creeps along the
/// valley until the noise exceeds the reductions it predicts, and stops at -66.56.
#[test]
fn the_subspace_reaches_the_lower_optimum_of_a_benchmark_problem_from_next_to_it() {
    let Some(executor) = fujita() else {
        eprintln!("the PEtab benchmark collection is not downloaded: skipped");
        return;
    };
    let plan = executor.plan();
    let offset = plan.cost_offset().unwrap();
    let mut definition = plan.definition(&plan.nominal()).unwrap();
    definition.jacobian = JacobianChoice::Sensitivities;
    let full = executor.problem_of(definition, 8).unwrap();
    let mut start = FUJITA_LOWER_OPTIMUM;
    start[6] = -6.0;
    let mut ends = Vec::new();
    for subproblem in [Subproblem::TwoDimensional, Subproblem::Exact] {
        let settings = Settings {
            hessian: Some(Hessian::GaussNewton),
            subproblem: Some(subproblem),
            ..fujita_settings()
        };
        let fit = full.optimize_from(&settings, &start).unwrap();
        let objective = fit.cost - offset;
        eprintln!(
            "{subproblem:?}: {objective} after {} iterations, {} evaluations ({}), \
             reaction_2_k1 at {}",
            fit.iterations, fit.evaluations, fit.status, fit.x[6]
        );
        ends.push((objective, fit.x[6]));
    }
    let (subspace, k1) = ends[0];
    assert!(subspace < -66.575, "the subspace stopped at {subspace}");
    assert!(k1 < -7.99, "reaction_2_k1 at {k1}");
}

/// The hierarchical fit of `Fujita_SciSignal2010` (as in the test above) from the nominal
/// values and eleven starts up to two decades from them, with the trust region of its default
/// BFGS model, succeeds from most of them (see [`fujita_hierarchical_starts`]).
#[test]
fn the_bfgs_model_of_a_hierarchical_fit_reaches_the_optimum_from_most_starts() {
    let Some((bfgs, _)) = fujita_hierarchical_starts(Hessian::Bfgs) else {
        eprintln!("the PEtab benchmark collection is not downloaded: skipped");
        return;
    };
    assert!(bfgs >= 10, "{bfgs} of 12 starts reach the optimum");
}

/// The starts of the test above with the Gauss-Newton model as well.
///
/// The Gauss-Newton matrix of the profiled residuals is far from the Hessian of their cost on
/// this problem (a relative error of 0.5 to 2.6 at starts, against 0.03 to 0.34 of the fit of
/// every parameter), and a trust region of that model runs into local minima from most
/// starts. The BFGS model of fides, which pyPESTO takes for hierarchical problems, reaches the
/// optimum from more of them with a fraction of the evaluations, see `docs/petab.md`. The
/// Gauss-Newton fits take about a quarter of an hour in a debug build, so this is a
/// measurement, run with `cargo test --release -- --ignored`.
#[test]
#[ignore = "a measurement, see docs/petab.md"]
fn the_bfgs_model_of_a_hierarchical_fit_beats_the_gauss_newton_one() {
    let Some((bfgs, bfgs_evaluations)) = fujita_hierarchical_starts(Hessian::Bfgs) else {
        eprintln!("the PEtab benchmark collection is not downloaded: skipped");
        return;
    };
    let (gauss_newton, gauss_newton_evaluations) =
        fujita_hierarchical_starts(Hessian::GaussNewton).unwrap();
    assert!(bfgs > gauss_newton, "{bfgs} <= {gauss_newton}");
    assert!(bfgs_evaluations < gauss_newton_evaluations);
}

/// The first `count` uniform draws up to two decades from the nominal values of a hierarchical
/// problem of `Fujita_SciSignal2010`, in its bounds, of a generator of its own (a linear
/// congruential one of Knuth, seeded with 1).
fn fujita_draws(hierarchical: &sbmlsim_fit::Problem, count: usize) -> Vec<Vec<f64>> {
    let x0 = hierarchical.start();
    let (lower, upper) = hierarchical.bounds();
    let mut state: u64 = 1;
    let mut uniform = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    (0..count)
        .map(|_| {
            x0.iter()
                .zip(lower.iter().zip(&upper))
                .map(|(x, (l, u))| (x + 4.0 * uniform() - 2.0).clamp(*l, *u))
                .collect()
        })
        .collect()
}

/// The starts of the hierarchical fit of `Fujita_SciSignal2010` with the trust region of a
/// model which succeed, of 12, and the evaluations of all of them; `None` without the PEtab
/// benchmark collection.
fn fujita_hierarchical_starts(hessian: Hessian) -> Option<(usize, u64)> {
    let executor = fujita()?;
    let plan = executor.plan();
    let offset = plan.cost_offset().unwrap();
    let hierarchical = executor
        .hierarchical_problem(&plan.nominal(), JacobianChoice::Sensitivities, 8)
        .unwrap();
    // the starts: the nominal values and 11 draws
    let mut starts = vec![hierarchical.start()];
    starts.extend(fujita_draws(&hierarchical, 11));
    // a start succeeds where it ends within 0.1 of the end of the flat valley of the local
    // optimum (-53.23) or lower: at the global optimum -66.58 (`reaction_2_k1` at its lower
    // bound), or on the way to it
    let valley = -53.23;
    let settings = Settings {
        max_iterations: 1000,
        gradient_tolerance: Some(1e-8),
        step_tolerance: Some(1e-8),
        cost_tolerance: Some(1e-8),
        hessian: Some(hessian),
        ..Settings::default()
    };
    let runs = hierarchical.optimize_starts(&settings, &starts);
    let objectives: Vec<f64> = runs
        .iter()
        .map(|run| {
            run.as_ref()
                .map_or(f64::INFINITY, |(_, fit)| fit.cost - offset)
        })
        .collect();
    let evaluations = runs
        .iter()
        .filter_map(|run| run.as_ref().ok())
        .map(|(_, fit)| fit.evaluations)
        .sum();
    eprintln!("{hessian:?}: {objectives:?}, {evaluations} evaluations");
    Some((
        objectives.iter().filter(|o| **o < valley + 0.1).count(),
        evaluations,
    ))
}

/// The executor of `Fujita_SciSignal2010` of the PEtab benchmark collection, its scaling
/// factors marked as such (the column `parameterType` pyPESTO reads), so that its fit of every
/// parameter and its hierarchical fit share the plan; `None` without the collection.
fn fujita() -> Option<Executor> {
    let directory = benchmark("Fujita_SciSignal2010")?;
    let mut files: InMemory = HashMap::new();
    for entry in std::fs::read_dir(&directory).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let mut text = std::fs::read_to_string(&path).unwrap();
        if name == "parameters.tsv" {
            text = text
                .lines()
                .enumerate()
                .map(|(k, line)| match (k, line.starts_with("scaling_")) {
                    (0, _) => format!("{line}\tparameterType\n"),
                    (_, true) => format!("{line}\tscaling\n"),
                    (_, false) => format!("{line}\t\n"),
                })
                .collect();
        }
        files.insert(name, text.into_bytes());
    }
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    Some(Executor::new(Plan::new(&problem, &Options::default()).unwrap()).unwrap())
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
