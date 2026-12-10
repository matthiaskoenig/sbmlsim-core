//! The fit driven ask/tell ([`Asking`]) is the fit of the batch: the same optimizer, the same
//! evaluations, the same optimum to the bit, when the host simulates as the batch does.
//!
//! The host here is the native engine of the batch, which simulates the plain request of every
//! simulation the fit asks for: the request of its condition with the values of its varying
//! targets as pre-initialization values, which is what the prepared request of the batch
//! executes.

#[path = "support/fixture.rs"]
mod fixture;

use fixture::{K, model, pair};
use sbmlsim_abi::{EngineError, SimulationResult};
use sbmlsim_fit::{
    Algorithm, Ask, Asking, Evolution, Fit, JacobianChoice, Opening, Problem, Scale, Settings,
    Simulation,
};

/// Simulates what a fit asks for on the native engine.
fn simulate(simulations: &[Simulation]) -> Vec<Result<SimulationResult, EngineError>> {
    let model = model();
    let mut instance = model.instantiate_native().unwrap();
    simulations
        .iter()
        .map(|simulation| instance.simulate(&simulation.request))
        .collect()
}

/// Drives a fit to its end, and counts the asks.
fn drive(mut asking: Asking) -> (Fit, usize) {
    let mut asks = 0;
    loop {
        match asking.ask().unwrap() {
            Ask::Simulate(simulations) => {
                asks += 1;
                assert!(!simulations.is_empty());
                asking.tell(simulate(&simulations)).unwrap();
            }
            Ask::Observe(_) => unreachable!("the fit has no observable of the host"),
            Ask::Done(fit) => return (fit, asks),
            _ => unreachable!("an ask of a later release"),
        }
    }
}

/// The fit of the batch, from the start of its parameters.
fn batch(settings: &Settings) -> Fit {
    let problem = Problem::new(pair(1.0, 2.0, Scale::Log10), model(), 2).unwrap();
    problem.optimize(settings).unwrap()
}

/// The fit driven ask/tell, from the definition, which it resolves itself.
fn asked(settings: &Settings) -> (Fit, usize) {
    let opening = Opening::new(pair(1.0, 2.0, Scale::Log10), &["model".to_string()]).unwrap();
    drive(Asking::open(opening, settings.clone(), Vec::new()))
}

fn assert_same(batch: &Fit, asked: &Fit) {
    assert_eq!(batch.x, asked.x);
    assert_eq!(batch.values, asked.values);
    assert_eq!(batch.cost.to_bits(), asked.cost.to_bits());
    assert_eq!(batch.residuals, asked.residuals);
    assert_eq!(batch.iterations, asked.iterations);
    assert_eq!(batch.evaluations, asked.evaluations);
    assert_eq!(batch.jacobians, asked.jacobians);
    assert_eq!(batch.status, asked.status);
    assert_eq!(bits(&batch.trace), bits(&asked.trace));
}

fn bits(values: &[f64]) -> Vec<u64> {
    values.iter().map(|value| value.to_bits()).collect()
}

/// The trace of a run which ended: its cost at the start and after every iteration, the last
/// the cost of the fit.
fn assert_traced(fit: &Fit) {
    assert_eq!(
        fit.trace.len() as u64,
        fit.iterations + 1,
        "{:?}",
        fit.trace
    );
    assert_eq!(fit.trace.last().unwrap().to_bits(), fit.cost.to_bits());
}

/// The three optimizers of a fit.
fn optimizers() -> Vec<Settings> {
    vec![
        Settings::default(),
        Settings {
            algorithm: Algorithm::LevenbergMarquardt(Default::default()),
            ..Settings::default()
        },
        Settings {
            algorithm: Algorithm::DifferentialEvolution(Evolution {
                seed: 7,
                population: Some(8),
                ..Evolution::default()
            }),
            max_iterations: 6,
            ..Settings::default()
        },
    ]
}

#[test]
fn the_trace_of_a_run_is_its_cost_at_the_start_and_after_every_iteration() {
    let problem = Problem::new(pair(1.0, 2.0, Scale::Log10), model(), 1).unwrap();
    let at_start = problem.cost(&problem.start()).unwrap();
    for settings in optimizers() {
        let fit = problem.optimize(&settings).unwrap();
        assert_traced(&fit);
        // a least squares optimizer takes no step which raises the cost, an evolution keeps
        // its best member
        for pair in fit.trace.windows(2) {
            assert!(
                pair[1] <= pair[0],
                "{:?}: {:?}",
                settings.algorithm,
                fit.trace
            );
        }
        if !matches!(settings.algorithm, Algorithm::DifferentialEvolution(_)) {
            assert_eq!(
                fit.trace[0].to_bits(),
                at_start.to_bits(),
                "{:?}",
                settings.algorithm
            );
        }
    }
}

#[test]
fn the_trace_of_the_run_in_progress_grows_with_its_steps() {
    for settings in optimizers() {
        let opening = Opening::new(pair(1.0, 2.0, Scale::Log10), &["model".to_string()]).unwrap();
        let mut asking = Asking::open(opening, settings.clone(), Vec::new());
        let mut seen: Vec<Vec<f64>> = Vec::new();
        let fit = loop {
            match asking.ask().unwrap() {
                Ask::Simulate(simulations) => {
                    seen.push(asking.trace().to_vec());
                    asking.tell(simulate(&simulations)).unwrap();
                }
                Ask::Done(fit) => break fit,
                _ => unreachable!("the fit asks for simulations"),
            }
        };
        assert_traced(&fit);
        assert!(
            seen.iter().any(|trace| trace.len() > 1),
            "{:?}",
            settings.algorithm
        );
        for trace in &seen {
            assert!(trace.len() <= fit.trace.len());
            assert_eq!(
                bits(trace),
                bits(&fit.trace[..trace.len()]),
                "{:?}",
                settings.algorithm
            );
        }
        for pair in seen.windows(2) {
            assert!(pair[1].len() >= pair[0].len());
        }
    }
}

#[test]
fn the_trust_region_asked_for_its_evaluations_is_the_one_of_the_batch() {
    let settings = Settings::default();
    let (fit, asks) = asked(&settings);
    assert_same(&batch(&settings), &fit);
    assert!((fit.values[0] - K).abs() < 1e-6, "{:?}", fit.values);
    // the start, then one ask per evaluation the optimizer misses: the residuals and the
    // jacobian of a point are one ask
    assert!(
        asks > 2 && asks < 3 * (fit.iterations as usize + 2),
        "{asks}"
    );
}

#[test]
fn the_levenberg_marquardt_asked_for_its_evaluations_is_the_one_of_the_batch() {
    let settings = Settings {
        algorithm: Algorithm::LevenbergMarquardt(Default::default()),
        ..Settings::default()
    };
    let (fit, _) = asked(&settings);
    assert_same(&batch(&settings), &fit);
}

#[test]
fn the_evolution_and_its_polish_asked_for_their_evaluations_are_the_ones_of_the_batch() {
    let settings = Settings {
        algorithm: Algorithm::DifferentialEvolution(Evolution {
            seed: 7,
            population: Some(8),
            ..Evolution::default()
        }),
        max_iterations: 6,
        ..Settings::default()
    };
    let (fit, asks) = asked(&settings);
    assert_same(&batch(&settings), &fit);
    assert!(fit.polish_status.is_some(), "{}", fit.status);
    assert!(!fit.status.contains("polish"), "{}", fit.status);
    // a generation is one ask of all of its members
    assert!(asks >= 1 + 1 + 6, "{asks}");
}

/// Drives a fit to its end, and counts the asks and the simulations.
fn drive_counting(mut asking: Asking) -> (Fit, usize, u64) {
    let (mut asks, mut simulated) = (0, 0);
    loop {
        match asking.ask().unwrap() {
            Ask::Simulate(simulations) => {
                asks += 1;
                simulated += simulations.len() as u64;
                asking.tell(simulate(&simulations)).unwrap();
            }
            Ask::Observe(_) => unreachable!("the fit has no observable of the host"),
            Ask::Done(fit) => return (fit, asks, simulated),
            _ => unreachable!("an ask of a later release"),
        }
    }
}

#[test]
fn every_optimizer_of_basin_asked_for_its_evaluations_is_the_one_of_the_batch() {
    for name in [
        "lbfgsb",
        "tnc",
        "slsqp",
        "bobyqa",
        "cobyla",
        "nelder_mead",
        "mads",
        "cma_es",
        "particle_swarm",
        "direct",
        "gbnm",
    ] {
        let settings = Settings {
            algorithm: serde_json::from_str(&format!("\"{name}\"")).unwrap(),
            max_iterations: 40,
            ..Settings::default()
        };
        let problem = Problem::new(pair(1.0, 2.0, Scale::Log10), model(), 2).unwrap();
        let batch = problem.optimize(&settings).unwrap();
        let opening = Opening::new(pair(1.0, 2.0, Scale::Log10), &["model".to_string()]).unwrap();
        let (fit, asks, simulated) = drive_counting(Asking::open(opening, settings, Vec::new()));
        assert_same(&batch, &fit);
        // the host simulates no point the batch does not: a generation is one ask of all of
        // its members, and a population runs no step on the placeholders of its misses
        assert!(
            simulated <= problem.simulations(),
            "{name}: {simulated} simulations asked, {} on the batch",
            problem.simulations()
        );
        if matches!(name, "cma_es" | "particle_swarm") {
            assert!(
                (asks as u64) < fit.iterations + 4,
                "{name}: {asks} asks for {} generations",
                fit.iterations
            );
        }
    }
}

#[test]
fn a_stopped_fit_of_an_optimizer_of_basin_ends_at_the_step_it_reached() {
    for name in ["lbfgsb", "cma_es"] {
        let settings = Settings {
            algorithm: serde_json::from_str(&format!("\"{name}\"")).unwrap(),
            max_iterations: 200,
            ..Settings::default()
        };
        let opening = Opening::new(pair(1.0, 2.0, Scale::Log10), &["model".to_string()]).unwrap();
        let mut asking = Asking::open(opening, settings, Vec::new());
        let mut asks = 0;
        let fit = loop {
            match asking.ask().unwrap() {
                Ask::Simulate(simulations) => {
                    asks += 1;
                    asking.tell(simulate(&simulations)).unwrap();
                    if asks == 20 {
                        asking.stop();
                    }
                }
                Ask::Observe(_) => unreachable!("the fit has no observable of the host"),
                Ask::Done(fit) => break fit,
                _ => unreachable!("an ask of a later release"),
            }
        };
        assert_eq!(fit.status, "UserRequested", "{name}");
        assert!(fit.iterations > 0 && fit.evaluations > 0, "{name}: {fit:?}");
    }
}

#[test]
fn the_tolerances_of_a_run_are_the_ones_of_the_batch() {
    let settings = Settings {
        step_tolerance: Some(1e-8),
        cost_tolerance: Some(1e-10),
        gradient_tolerance: Some(1e-12),
        ..Settings::default()
    };
    let (fit, _) = asked(&settings);
    assert_same(&batch(&settings), &fit);
}

#[test]
fn a_fit_whose_simulations_a_host_runs_refuses_the_central_differences() {
    let mut definition = pair(1.0, 2.0, Scale::Log10);
    definition.jacobian = JacobianChoice::CentralDifferences;
    let opening = Opening::new(definition, &["model".to_string()]).unwrap();
    let tables: Vec<SimulationResult> = simulate(&opening.simulations())
        .into_iter()
        .map(Result::unwrap)
        .collect();
    let refused = opening.resolve(&tables).expect_err("a refusal");
    assert!(
        refused.to_string().contains("central differences"),
        "the refusal is {refused}"
    );
}

#[test]
fn a_fit_of_a_resolved_problem_starts_where_it_is_told() {
    let opening = Opening::new(pair(1.0, 2.0, Scale::Log10), &["model".to_string()]).unwrap();
    let tables: Vec<SimulationResult> = simulate(&opening.simulations())
        .into_iter()
        .map(Result::unwrap)
        .collect();
    let problem = opening.resolve(&tables).unwrap();
    let from = vec![0.5_f64.log10(), 1.5_f64.log10()];
    let settings = Settings::default();
    let (fit, _) = drive(Asking::new(problem, settings.clone(), &from).unwrap());
    let batch = Problem::new(pair(1.0, 2.0, Scale::Log10), model(), 1)
        .unwrap()
        .optimize_from(&settings, &from)
        .unwrap();
    assert_same(&batch, &fit);
}

#[test]
fn a_fit_which_is_stopped_answers_with_the_point_it_reached() {
    let opening = Opening::new(pair(1.0, 2.0, Scale::Log10), &["model".to_string()]).unwrap();
    let mut asking = Asking::open(opening, Settings::default(), Vec::new());
    let mut asks = 0;
    let fit = loop {
        match asking.ask().unwrap() {
            Ask::Simulate(simulations) => {
                asks += 1;
                if asks == 4 {
                    asking.stop();
                }
                asking.tell(simulate(&simulations)).unwrap();
            }
            Ask::Observe(_) => unreachable!("the fit has no observable of the host"),
            Ask::Done(fit) => break fit,
            _ => unreachable!("an ask of a later release"),
        }
    };
    assert_eq!(fit.status, "UserRequested");
    assert!(fit.iterations < 3, "{}", fit.iterations);
    assert_traced(&fit);
}

/// A fit whose start is told, up to its first evaluation.
fn at_the_first_evaluation() -> (Asking, Vec<Simulation>) {
    let opening = Opening::new(pair(1.0, 2.0, Scale::Log10), &["model".to_string()]).unwrap();
    let mut asking = Asking::open(opening, Settings::default(), Vec::new());
    let Ask::Simulate(start) = asking.ask().unwrap() else {
        panic!("the start is asked for first");
    };
    asking.tell(simulate(&start)).unwrap();
    let Ask::Simulate(first) = asking.ask().unwrap() else {
        panic!("the residuals and the jacobian of the start are asked for");
    };
    (asking, first)
}

#[test]
fn a_failed_integration_is_a_point_the_fit_does_not_take() {
    let (mut asking, first) = at_the_first_evaluation();
    let failed = first
        .iter()
        .map(|_| {
            Err(EngineError::Integration {
                flag: -1,
                message: "failed".to_string(),
                time: 0.0,
            })
        })
        .collect();
    asking.tell(failed).unwrap();
    // the residuals are `FAILED_RESIDUAL`, which the optimizer reads as any other
    let fit = drive(asking).0;
    assert!(
        fit.residuals
            .iter()
            .all(|r| *r == sbmlsim_fit::FAILED_RESIDUAL)
    );
}

#[test]
fn another_failure_of_the_engine_fails_its_run() {
    // a failure of the engine which is no failed integration fails the run alone, as on the
    // batch: the fit of one start answers with that run, failed with the error of the engine
    let (mut asking, first) = at_the_first_evaluation();
    let refused = first
        .iter()
        .map(|_| Err(EngineError::Request("refused".to_string())))
        .collect();
    asking.tell(refused).unwrap();
    let Ask::Done(fit) = asking.ask().unwrap() else {
        panic!("the fit of its one run is done");
    };
    assert_eq!(fit.status, sbmlsim_fit::FAILED_RUN);
    assert!(fit.cost.is_infinite());
    assert!(fit.trace.is_empty(), "{:?}", fit.trace);
    let message = asking.messages()[0].as_deref().unwrap();
    assert!(message.contains("refused"), "{message}");
}

#[test]
fn a_tell_is_one_result_per_simulation_asked_for() {
    let (mut asking, first) = at_the_first_evaluation();
    assert!(asking.tell(Vec::new()).is_err());
    // the ask is the same until it is told
    let Ask::Simulate(again) = asking.ask().unwrap() else {
        panic!("the same simulations are asked for");
    };
    assert_eq!(first, again);
}

#[test]
fn a_stopped_fit_of_an_optimizer_which_runs_again_from_its_start_keeps_its_steps() {
    // the Levenberg-Marquardt runs every step again from its start, which a stop must not
    // take for the boundary it ends at
    let settings = Settings {
        algorithm: Algorithm::LevenbergMarquardt(Default::default()),
        ..Settings::default()
    };
    let (full, _) = asked(&settings);
    let opening = Opening::new(pair(1.0, 2.0, Scale::Log10), &["model".to_string()]).unwrap();
    let mut asking = Asking::open(opening, settings, Vec::new());
    let mut asks = 0;
    let fit = loop {
        match asking.ask().unwrap() {
            Ask::Simulate(simulations) => {
                asks += 1;
                asking.tell(simulate(&simulations)).unwrap();
                if asks == 6 {
                    asking.stop();
                }
            }
            Ask::Observe(_) => unreachable!("the fit has no observable of the host"),
            Ask::Done(fit) => break fit,
            _ => unreachable!("an ask of a later release"),
        }
    };
    assert_eq!(fit.status, "UserRequested");
    assert!(
        fit.iterations > 0 && fit.iterations < full.iterations,
        "{}",
        fit.iterations
    );
    assert_traced(&fit);
    assert_eq!(bits(&fit.trace), bits(&full.trace[..fit.trace.len()]));
}

#[test]
fn a_start_which_does_not_integrate_is_a_point_the_fit_does_not_take() {
    // the host tells a failed integration at the start of the fit: the fit is resolved against
    // the tables of its evaluations, and a run from another start is the one of the batch
    let from = vec![0.5_f64.log10(), 1.5_f64.log10()];
    let settings = Settings::default();
    let opening = Opening::new(pair(1.0, 2.0, Scale::Log10), &["model".to_string()]).unwrap();
    // the start of a run is on the linear scale, the point of an optimizer on its own
    let mut asking = Asking::open(opening, settings.clone(), vec![vec![0.5, 1.5]]);
    let Ask::Simulate(start) = asking.ask().unwrap() else {
        panic!("the start is asked for first");
    };
    let failed = start
        .iter()
        .map(|_| {
            Err(EngineError::Integration {
                flag: -3,
                message: "failed".to_string(),
                time: 0.0,
            })
        })
        .collect();
    asking.tell(failed).unwrap();

    let (fit, _) = drive(asking);

    let batch = Problem::new(pair(1.0, 2.0, Scale::Log10), model(), 1)
        .unwrap()
        .optimize_from(&settings, &from)
        .unwrap();
    assert_same(&batch, &fit);
    assert!((fit.values[0] - K).abs() < 1e-6, "{:?}", fit.values);
}

/// The runs of a fit driven to its end.
fn runs_of(mut asking: Asking) -> Vec<Fit> {
    loop {
        match asking.ask().unwrap() {
            Ask::Simulate(simulations) => asking.tell(simulate(&simulations)).unwrap(),
            Ask::Done(_) => return asking.runs().to_vec(),
            _ => unreachable!("the fit has no observable of the host"),
        }
    }
}

#[test]
fn a_fit_numbered_from_a_run_evolves_the_population_of_that_run() {
    let settings = Settings {
        algorithm: Algorithm::DifferentialEvolution(Evolution {
            seed: 7,
            population: Some(8),
            ..Evolution::default()
        }),
        max_iterations: 3,
        ..Settings::default()
    };
    let start = vec![1.0, 2.0];
    let open = || Opening::new(pair(1.0, 2.0, Scale::Log10), &["model".to_string()]).unwrap();
    // one fit of two runs from the same start, and each run as a fit of its own
    let both = runs_of(Asking::open(
        open(),
        settings.clone(),
        vec![start.clone(); 2],
    ));
    let first = runs_of(Asking::open(open(), settings.clone(), vec![start.clone()]));
    let second = runs_of(Asking::open(open(), settings, vec![start]).numbered_from(1));
    assert_same(&both[0], &first[0]);
    assert_same(&both[1], &second[0]);
    assert_ne!(bits(&both[0].trace), bits(&both[1].trace));
}
