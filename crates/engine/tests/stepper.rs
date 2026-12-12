//! The stepper: an instance of the engine advanced from a given state, against one simulation
//! of the same model by the WebAssembly engine through the host.
//!
//! The stepper advances the native model of the C target; the cell model with the 50 parameter
//! sets and the cases of the suite are the ones of the tests of the C target
//! (`crates/c/tests/common`). The tests over `testdata/cases` skip with a note when the
//! directory is absent, unless `SBMLSIM_CORE_REQUIRE_CASES` is set. They run natively only: the
//! C target and the host are no crates of `wasm32`.
#![cfg(not(target_arch = "wasm32"))]

#[path = "../../c/tests/common/mod.rs"]
mod common;

use std::sync::OnceLock;
use std::time::Instant;

use common::{ALGEBRAIC_CASES, Case, EVENT_CASES, cases, cell_model, cell_parameter_sets};
use sbmlsim_abi::{
    Entity, EntityKind, IntegratorSettings, ModelDescription, Output, SIMULATION_CONTRACT,
    SimulationRequest, Tolerance,
};
use sbmlsim_c::{CModel, Library, generate};
use sbmlsim_compiler::{CompileOptions, CompiledModel, compile};
use sbmlsim_engine::model::{EventModel, Fun, Target as TestTarget, TestEvent};
use sbmlsim_engine::{EngineError, Initializer, Stepper};
use sbmlsim_host::Runtime;

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::embedded().unwrap())
}

/// The native model of the C target and its description.
fn native(sbml: &str) -> (CModel, ModelDescription) {
    let source = generate(sbml).unwrap();
    let library = Library::build(&source.code).unwrap();
    let model = CModel::new(library, &source.description).unwrap();
    (model, source.description)
}

/// The WebAssembly model of the options which give the description of the C target.
fn wasm(sbml: &str) -> CompiledModel {
    let options = CompileOptions {
        parameter_jacobian: false,
        ..CompileOptions::default()
    };
    compile(sbml, &options).unwrap()
}

/// The tolerances of the advances and the simulations of the cell model: a hundred times those
/// of the tests of the C target. Every advance starts the integrator again, whose first steps
/// at the first order each add an error at the tolerance, so the 1440 advances of 1 min at the
/// tolerances of the C target (1e-10, 1e-12) move the toxic product by up to 1.1e-6 of itself
/// from the simulation, beyond the `1e-6 |y| + 1e-9` of the comparison.
fn settings() -> IntegratorSettings {
    IntegratorSettings {
        relative_tolerance: 1e-12,
        absolute_tolerance: Tolerance::Scalar(1e-14),
        ..IntegratorSettings::default()
    }
}

/// The selection of the value a state stores: the concentration `[S]` of a species which
/// stores it (the target of a rule), else the id (the amount of a species).
fn stored(state: &Entity) -> String {
    match state.kind {
        EntityKind::Species {
            stores_concentration: true,
            ..
        } => format!("[{}]", state.id),
        _ => state.id.clone(),
    }
}

/// The states of one simulation of the WebAssembly model from `times[0]` to the last of
/// `times`, at those times: one row per time.
fn simulate(
    compiled: &CompiledModel,
    preinit: Vec<(String, f64)>,
    times: &[f64],
    settings: IntegratorSettings,
) -> Vec<Vec<f64>> {
    let states: Vec<String> = compiled.description.states.iter().map(stored).collect();
    let req = SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start: times[0],
        end: *times.last().unwrap(),
        output: Output::Times(times.to_vec()),
        preinit,
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: std::iter::once("time".to_string())
            .chain(states.iter().cloned())
            .collect(),
        settings,
        seed: Some(1),
    };
    let mut instance = runtime()
        .instantiate(&compiled.wasm, &compiled.description)
        .unwrap();
    let result = instance.simulate(&req).unwrap();
    let k = result.columns.len();
    assert_eq!(result.n_rows, times.len());
    result
        .values
        .chunks(k)
        .map(|row| row[1..].to_vec())
        .collect()
}

/// Checks a state of the stepper against the state of the simulation, within
/// `1e-6 |y| + 1e-9`.
fn check(state: &[f64], expected: &[f64], what: &dyn Fn() -> String) {
    assert_eq!(state.len(), expected.len());
    for (k, (a, b)) in state.iter().zip(expected).enumerate() {
        assert!(
            (a - b).abs() <= 1e-6 * b.abs() + 1e-9,
            "{}: state {k}: stepper {a}, simulation {b}",
            what()
        );
    }
}

#[test]
fn advance_matches_simulate() {
    let sbml = cell_model();
    let (model, description) = native(&sbml);
    let compiled = wasm(&sbml);
    let times: Vec<f64> = (0..=1440).map(f64::from).collect();
    for (set, preinit) in cell_parameter_sets().into_iter().enumerate() {
        let expected = simulate(&compiled, preinit.clone(), &times, settings());
        for dt in [1, 10, 60] {
            let mut stepper = Stepper::new(
                Box::new(model.clone()),
                description.clone(),
                settings(),
                &preinit,
                None,
            )
            .unwrap();
            check(stepper.state(), &expected[0], &|| {
                format!("set {set}, start")
            });
            let mut steps = 0;
            for t0 in (0..1440).step_by(dt) {
                let t1 = t0 + dt;
                let y = stepper.state().to_vec();
                steps += stepper.advance(&y, t0 as f64, t1 as f64).unwrap().steps;
                check(stepper.state(), &expected[t1], &|| {
                    format!("set {set} {preinit:?}, steps of {dt}, at {t1}")
                });
            }
            assert!(steps > 0);
        }
    }
}

#[test]
fn advance_from_changed_state() {
    let sbml = cell_model();
    let (model, description) = native(&sbml);
    let compiled = wasm(&sbml);
    let s_ext = description
        .states
        .iter()
        .position(|s| s.id == "S_ext")
        .unwrap();
    for (set, preinit) in cell_parameter_sets().into_iter().enumerate() {
        let mut stepper = Stepper::new(
            Box::new(model.clone()),
            description.clone(),
            settings(),
            &preinit,
            None,
        )
        .unwrap();
        let y = stepper.state().to_vec();
        stepper.advance(&y, 0.0, 60.0).unwrap();
        let mut changed = stepper.state().to_vec();
        assert!(changed[s_ext] > 0.0, "set {set}: {changed:?}");
        changed[s_ext] = 0.0;
        stepper.advance(&changed, 60.0, 120.0).unwrap();

        // the simulation from the changed state: the parameters of the set and the states as
        // the initial values of the request
        let initial: Vec<(String, f64)> = preinit
            .iter()
            .filter(|(id, _)| {
                let id = id.trim_start_matches('[').trim_end_matches(']');
                !description.states.iter().any(|s| s.id == id)
            })
            .cloned()
            .chain(
                description
                    .states
                    .iter()
                    .zip(&changed)
                    .map(|(s, &value)| (stored(s), value)),
            )
            .collect();
        let expected = simulate(&compiled, initial, &[60.0, 120.0], settings());
        check(&changed, &expected[0], &|| format!("set {set}, at 60"));
        check(stepper.state(), &expected[1], &|| {
            format!("set {set}, at 120")
        });
    }
}

/// The ends of the 7 uneven steps of a case, as fractions of its duration.
const UNEVEN: [f64; 7] = [0.1, 0.25, 0.43, 0.52, 0.64, 0.81, 1.0];

/// Advances a case of the suite in the 7 uneven steps and compares every step end with one
/// simulation, at the tolerances of the runner of the suite.
fn check_case_in_steps(name: &str) {
    let Some(cases) = cases() else { return };
    let case = Case::read(&cases.join(name));
    let (model, description) = native(&case.sbml);
    let compiled = wasm(&case.sbml);
    let settings = IntegratorSettings {
        relative_tolerance: 1e-12,
        absolute_tolerance: Tolerance::Scalar(1e-12),
        ..IntegratorSettings::default()
    };
    let times: Vec<f64> = std::iter::once(case.start)
        .chain(UNEVEN.iter().map(|f| case.start + f * case.duration))
        .collect();
    let expected = simulate(&compiled, vec![], &times, settings.clone());
    let mut stepper = Stepper::new(Box::new(model), description, settings, &[], None).unwrap();
    check(stepper.state(), &expected[0], &|| {
        format!("{name} at the start")
    });
    for (k, pair) in times.windows(2).enumerate() {
        let y = stepper.state().to_vec();
        stepper.advance(&y, pair[0], pair[1]).unwrap();
        check(stepper.state(), &expected[k + 1], &|| {
            format!("{name} at {}", pair[1])
        });
    }
}

#[test]
fn events_inside_interval() {
    for case in EVENT_CASES {
        check_case_in_steps(case);
    }
}

#[test]
fn dae_model_advances() {
    for case in ALGEBRAIC_CASES {
        check_case_in_steps(case);
    }
}

#[test]
fn refusals_leave_the_stepper_usable() {
    let (model, description) = native(&cell_model());
    let n = description.states.len();
    let mut stepper = Stepper::new(
        Box::new(model.clone()),
        description.clone(),
        settings(),
        &[],
        None,
    )
    .unwrap();
    let y = stepper.state().to_vec();
    for (y, t0, t1) in [
        (&y[1..], 0.0, 1.0),
        (&y[..], 1.0, 0.0),
        (&y[..], 0.0, f64::NAN),
        (&y[..], f64::INFINITY, f64::INFINITY),
    ] {
        match stepper.advance(y, t0, t1) {
            Err(EngineError::Request(message)) => assert!(!message.is_empty()),
            other => panic!("{} states from {t0} to {t1}: {other:?}", y.len()),
        }
    }
    let mut nan = y.clone();
    nan[0] = f64::NAN;
    assert!(matches!(
        stepper.advance(&nan, 0.0, 1.0),
        Err(EngineError::Request(_))
    ));
    // the refused calls changed nothing
    assert_eq!(stepper.state(), &y[..]);
    stepper.advance(&y, 0.0, 1.0).unwrap();
    assert_eq!(stepper.state().len(), n);

    // an unknown id of the changes and settings which are no settings are refused
    assert!(matches!(
        Stepper::new(
            Box::new(model.clone()),
            description.clone(),
            settings(),
            &[("no such id".to_string(), 1.0)],
            None,
        ),
        Err(EngineError::Request(_))
    ));
    let invalid = IntegratorSettings {
        relative_tolerance: -1.0,
        ..settings()
    };
    assert!(matches!(
        Stepper::new(Box::new(model), description, invalid, &[], None),
        Err(EngineError::Request(_))
    ));
}

/// The parameters of a stepper are those after the initialization: a change of one, and the
/// initial assignment of another which reads it.
#[test]
fn parameters_after_initialization() {
    let math = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;
    let sbml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="initialized"><listOfParameters><parameter id="k" value="1" constant="true"/><parameter id="k2" constant="true"/><parameter id="x" value="1" constant="false"/></listOfParameters><listOfInitialAssignments><initialAssignment symbol="k2"><math {math}><apply><times/><cn>2</cn><ci>k</ci></apply></math></initialAssignment></listOfInitialAssignments><listOfRules><rateRule variable="x"><math {math}><apply><minus/><ci>k2</ci></apply></math></rateRule></listOfRules></model></sbml>"#
    );
    let (model, description) = native(&sbml);
    let index = |id: &str| {
        description
            .parameters
            .iter()
            .position(|p| p.id == id)
            .unwrap()
    };
    let (k, k2) = (index("k"), index("k2"));
    let n = description.parameters.len();
    let stepper = Stepper::new(
        Box::new(model),
        description,
        settings(),
        &[("k".into(), 3.0)],
        None,
    )
    .unwrap();
    assert_eq!(stepper.parameters().len(), n);
    assert_eq!(stepper.parameters()[k], 3.0);
    assert_eq!(stepper.parameters()[k2], 6.0);
}

#[test]
fn initializer_reuses_buffers_across_distinct_cells() {
    // Vb sets the blood volume by initial assignment. X's initial amount sets its
    // driven path concentration, and the optimizer hoists the k * blood product.
    let source = sbmlsim_c::generate_with(&common::uptake(), &["X".to_string()]).unwrap();
    let model = CModel::new(Library::build(&source.code).unwrap(), &source.description).unwrap();
    let desc = std::sync::Arc::new(source.description);
    assert!(desc.n_constants > 0);
    let path = desc
        .parameters
        .iter()
        .position(|p| p.id == "X__value")
        .unwrap();
    let state_c = desc.states.iter().position(|s| s.id == "C").unwrap();
    let mut initializer =
        Initializer::new(Box::new(model.clone()), desc.clone(), settings()).unwrap();
    // Changing the volume of C checks that its concentration override uses the initialized volume.
    let changes = |vb, volume, concentration| {
        vec![
            ("[C]".to_string(), concentration),
            ("Vb".to_string(), vb),
            ("cell".to_string(), volume),
        ]
    };
    let a = changes(0.5, 2.0, 0.75);
    let b = changes(2.0, 0.25, 3.0);
    for values in [&a, &b, &a] {
        let fresh = Stepper::new(
            Box::new(model.clone()),
            desc.clone(),
            settings(),
            values,
            None,
        )
        .unwrap();
        let (states, parameters) = initializer.initialize(values, None).unwrap();
        assert_eq!(bits(states), bits(fresh.state()));
        assert_eq!(bits(parameters), bits(fresh.parameters()));
        assert_eq!(parameters.len(), desc.parameters.len());
        assert_eq!(parameters[path], 0.3 / values[1].1);
        assert_eq!(states[state_c], values[0].1 * values[2].1);
    }
    let invalid = [("missing".to_string(), 1.0)];
    let error = initializer.initialize(&invalid, None).unwrap_err();
    let fresh_error = Stepper::new(
        Box::new(model.clone()),
        desc.clone(),
        settings(),
        &invalid,
        None,
    )
    .err()
    .unwrap();
    assert_eq!(error.to_string(), fresh_error.to_string());
    let defaults = Stepper::new(Box::new(model), desc, settings(), &[], None).unwrap();
    let (states, parameters) = initializer.initialize(&[], None).unwrap();
    assert_eq!(bits(states), bits(defaults.state()));
    assert_eq!(bits(parameters), bits(defaults.parameters()));
}

#[test]
fn initializer_recomputes_consistent_algebraic_states() {
    let (model, desc) = native(&dae_model());
    let desc = std::sync::Arc::new(desc);
    let z = desc.states.iter().position(|s| s.id == "z").unwrap();
    let mut initializer =
        Initializer::new(Box::new(model.clone()), desc.clone(), settings()).unwrap();
    for x in [2.0, 4.0, 2.0] {
        let changes = [("x".into(), x)];
        let fresh = Stepper::new(
            Box::new(model.clone()),
            desc.clone(),
            settings(),
            &changes,
            None,
        )
        .unwrap();
        let (states, parameters) = initializer.initialize(&changes, None).unwrap();
        assert_eq!(bits(states), bits(fresh.state()));
        assert_eq!(bits(parameters), bits(fresh.parameters()));
        assert!((states[z] - 0.5 * x * x).abs() < 1e-10);
    }
}

/// Serial startup of 216,000 SPT liver cells, with the two species driven and 50
/// zonation values. Set `SBMLSIM_SPT_MODEL` to benchmark another copy of this model.
#[test]
#[ignore = "a measurement, not a test"]
fn report_initializer_timing() {
    let sbml = std::env::var_os("SBMLSIM_SPT_MODEL")
        .map_or_else(cell_model, |path| std::fs::read_to_string(path).unwrap());
    let source = sbmlsim_c::generate_with(&sbml, &["S_ext".into(), "P_ext".into()]).unwrap();
    let model = CModel::new(Library::build(&source.code).unwrap(), &source.description).unwrap();
    let desc = std::sync::Arc::new(source.description);
    let sets: Vec<_> = (0..50)
        .map(|i| {
            let zone = f64::from(i) / 49.0;
            vec![
                ("pattern".to_string(), 7.0),
                ("position".into(), zone),
                ("protein_ext".into(), 0.1 + 0.9 * zone),
                ("Vext".into(), 0.15),
                ("Vli".into(), 0.85),
            ]
        })
        .collect();
    let expected: Vec<_> = sets
        .iter()
        .map(|changes| {
            let fresh = Stepper::new(
                Box::new(model.clone()),
                desc.clone(),
                settings(),
                changes,
                None,
            )
            .unwrap();
            (bits(fresh.state()), bits(fresh.parameters()))
        })
        .collect();
    let n = 216_000;
    let mut states = vec![0.0; n * desc.states.len()];
    let mut parameters = vec![0.0; n * desc.parameters.len()];
    // Touch both buffers before timing so both runs overwrite resident output storage.
    states.fill(f64::NAN);
    parameters.fill(f64::NAN);
    for reuse in [false, true] {
        let start = Instant::now();
        let mut initializer = reuse
            .then(|| Initializer::new(Box::new(model.clone()), desc.clone(), settings()).unwrap());
        for ((changes, dst_y), dst_p) in sets
            .iter()
            .cycle()
            .zip(states.chunks_exact_mut(desc.states.len()))
            .zip(parameters.chunks_exact_mut(desc.parameters.len()))
        {
            let fresh;
            let (y, p) = match &mut initializer {
                Some(initializer) => initializer.initialize(changes, None).unwrap(),
                None => {
                    fresh = Stepper::new(
                        Box::new(model.clone()),
                        desc.clone(),
                        settings(),
                        changes,
                        None,
                    )
                    .unwrap();
                    (fresh.state(), fresh.parameters())
                }
            };
            dst_y.copy_from_slice(y);
            dst_p.copy_from_slice(p);
        }
        let seconds = start.elapsed().as_secs_f64();
        // Check every output after timing, including the initialized drive paths.
        for ((y, p), (expected_y, expected_p)) in states
            .chunks_exact(desc.states.len())
            .zip(parameters.chunks_exact(desc.parameters.len()))
            .zip(expected.iter().cycle())
        {
            assert!(y.iter().map(|v| v.to_bits()).eq(expected_y.iter().copied()));
            assert!(p.iter().map(|v| v.to_bits()).eq(expected_p.iter().copied()));
        }
        let path = if reuse {
            "initializer"
        } else {
            "fresh steppers"
        };
        eprintln!("{n} cells, {path}: {seconds:.3} s");
    }
}

#[test]
fn memory_bytes_counts_the_solver() {
    let (model, description) = native(&cell_model());
    let mut stepper = Stepper::new(Box::new(model), description, settings(), &[], None).unwrap();
    let created = stepper.memory_bytes();
    let y = stepper.state().to_vec();
    stepper.advance(&y, 0.0, 1.0).unwrap();
    let advanced = stepper.memory_bytes();
    // CVODE allocates its vectors at the first start: the history of the BDF and seven more,
    // each with its own table of operations, which outweighs its 7 values
    assert!(advanced > created + 13 * 500, "{created} {advanced}");
    // the resident memory of an advanced stepper of the cell model is 19 kB
    assert!((10_000..40_000).contains(&advanced), "{advanced}");
    stepper.advance(&y, 1.0, 2.0).unwrap();
    assert_eq!(stepper.memory_bytes(), advanced);
}

/// The memory and the time of an advance of the cell model at the tolerances of the tests of
/// the C target (1e-10, 1e-12), for the performance report:
/// `cargo test --release -p sbmlsim-engine --test stepper -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a test"]
fn report_memory_and_timing() {
    let settings = || IntegratorSettings {
        relative_tolerance: 1e-10,
        absolute_tolerance: Tolerance::Scalar(1e-12),
        ..IntegratorSettings::default()
    };
    let (model, description) = native(&cell_model());
    // the steppers of one model share its description
    let description = std::sync::Arc::new(description);
    let sets = cell_parameter_sets();
    let new = |set: usize| {
        Stepper::new(
            Box::new(model.clone()),
            description.clone(),
            settings(),
            &sets[set % sets.len()],
            None,
        )
        .unwrap()
    };
    let resident = || -> usize {
        let status = std::fs::read_to_string("/proc/self/statm").unwrap();
        let pages: usize = status.split_whitespace().nth(1).unwrap().parse().unwrap();
        pages * 4096
    };
    let mut stepper = new(0);
    let before_advance = stepper.memory_bytes();
    let y = stepper.state().to_vec();
    stepper.advance(&y, 0.0, 1.0).unwrap();
    println!(
        "memory_bytes: {before_advance} after new, {} after the first advance",
        stepper.memory_bytes()
    );
    drop(stepper);

    // the resident memory of 10000 steppers, each advanced once (CVODE allocates the rest of
    // its memory at the first start)
    let count = 10_000;
    let before = resident();
    let started = Instant::now();
    let mut steppers: Vec<Stepper> = (0..count).map(new).collect();
    let construction = started.elapsed();
    for stepper in &mut steppers {
        let y = stepper.state().to_vec();
        stepper.advance(&y, 0.0, 1.0).unwrap();
    }
    let after = resident();
    println!(
        "resident memory per stepper: {} bytes; construction {:.2} us per stepper",
        (after - before) / count,
        construction.as_secs_f64() * 1e6 / count as f64
    );
    drop(steppers);

    for dt in [1usize, 10, 60] {
        let mut advances = 0;
        let (mut steps, mut rejected) = (0, 0);
        let started = Instant::now();
        for set in 0..sets.len() {
            let mut stepper = new(set);
            for t0 in (0..1440).step_by(dt) {
                let y = stepper.state().to_vec();
                let stats = stepper.advance(&y, t0 as f64, (t0 + dt) as f64).unwrap();
                steps += stats.steps;
                rejected += stats.rejected;
                advances += 1;
            }
        }
        let elapsed = started.elapsed();
        println!(
            "steps of {dt} min: {:.2} us per advance, {:.2} steps and {:.3} rejected per \
             advance ({advances} advances)",
            elapsed.as_secs_f64() * 1e6 / advances as f64,
            steps as f64 / advances as f64,
            rejected as f64 / advances as f64,
        );
    }
}

/// `y' = 1` from 0 and a counter `n` of rate 0, which every event of the model increments.
fn counter(events: Vec<TestEvent>) -> EventModel {
    EventModel {
        states: vec![("y", 0.0), ("n", 0.0)],
        parameters: vec![],
        rhs: |_, _, _, ydot| {
            ydot[0] = 1.0;
            ydot[1] = 0.0;
        },
        events,
        discontinuities: vec![],
    }
}

/// An event of the trigger and its root function which increments the counter, with the
/// initial value of its trigger.
fn count(trigger: fn(f64, &[f64], &[f64]) -> bool, root: Fun, initial_value: bool) -> TestEvent {
    let mut event = TestEvent::new("count", trigger, vec![root]);
    event.initial_value = initial_value;
    event.assignments = vec![(TestTarget::State(1), |_, y, _| y[1] + 1.0)];
    event
}

/// The stepper of a model of the test models, at tight tolerances.
fn stepper_of(model: &EventModel) -> Stepper {
    let settings = IntegratorSettings {
        relative_tolerance: 1e-10,
        absolute_tolerance: Tolerance::Scalar(1e-12),
        ..IntegratorSettings::default()
    };
    Stepper::new(
        Box::new(model.clone()),
        model.description(),
        settings,
        &[],
        None,
    )
    .unwrap()
}

/// Advances the stepper from its own state over the step ends `times` (from the first) and
/// returns its state at each of them.
fn advance_over(stepper: &mut Stepper, times: &[f64]) -> Vec<Vec<f64>> {
    let mut states = vec![stepper.state().to_vec()];
    for pair in times.windows(2) {
        let y = stepper.state().to_vec();
        stepper.advance(&y, pair[0], pair[1]).unwrap();
        states.push(stepper.state().to_vec());
    }
    states
}

#[test]
fn a_trigger_true_across_advances_fires_once() {
    // true from the start, where its initial value false makes it fire once; a stepper whose
    // triggers started from their initial values again would fire it at every advance
    let model = counter(vec![count(|_, _, _| true, |_, _, _| 1.0, false)]);
    let mut stepper = stepper_of(&model);
    let times: Vec<f64> = (0..=10).map(f64::from).collect();
    let states = advance_over(&mut stepper, &times);
    // the event at the start executes in the first advance, the initial state is before it
    assert_eq!(states[0][1], 0.0);
    for (k, state) in states.iter().enumerate().skip(1) {
        assert_eq!(state[1], 1.0, "after advance {k}: {state:?}");
    }
}

#[test]
fn a_change_of_the_state_fires_and_rearms_a_trigger() {
    // `y >= 5`, initial value true: the trigger is false from the start up to 5
    let model = counter(vec![count(
        |_, y, _| y[0] >= 5.0,
        |_, y, _| y[0] - 5.0,
        true,
    )]);
    let mut stepper = stepper_of(&model);
    stepper.advance(&[0.0, 0.0], 0.0, 1.0).unwrap();
    assert!(
        (stepper.state()[0] - 1.0).abs() < 1e-9,
        "{:?}",
        stepper.state()
    );
    assert_eq!(stepper.state()[1], 0.0);
    // the caller's change makes the trigger true at the start of the advance: it fires there
    // (a stepper whose triggers started from their initial value true would not see it rise)
    stepper.advance(&[10.0, 0.0], 1.0, 2.0).unwrap();
    assert_eq!(stepper.state()[1], 1.0);
    // still true at the next start: no second execution
    let y = stepper.state().to_vec();
    stepper.advance(&y, 2.0, 3.0).unwrap();
    assert_eq!(stepper.state()[1], 1.0);
    // the change makes it false at the start, the integration true again at 4: it fires again
    stepper.advance(&[4.0, 1.0], 3.0, 5.0).unwrap();
    assert_eq!(stepper.state()[1], 2.0);
    assert!(
        (stepper.state()[0] - 6.0).abs() < 1e-9,
        "{:?}",
        stepper.state()
    );
    // the change makes it false and the next one true again at the start: it fires again
    stepper.advance(&[0.0, 2.0], 5.0, 6.0).unwrap();
    assert_eq!(stepper.state()[1], 2.0);
    stepper.advance(&[10.0, 2.0], 6.0, 7.0).unwrap();
    assert_eq!(stepper.state()[1], 3.0);
}

/// One simulation of a test model with the states at `times`.
fn simulate_states(model: &EventModel, times: &[f64]) -> Vec<Vec<f64>> {
    let req = SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start: times[0],
        end: *times.last().unwrap(),
        output: Output::Times(times.to_vec()),
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: vec!["time".into(), "y".into(), "n".into()],
        settings: IntegratorSettings {
            relative_tolerance: 1e-10,
            absolute_tolerance: Tolerance::Scalar(1e-12),
            ..IntegratorSettings::default()
        },
        seed: Some(1),
    };
    let result = sbmlsim_engine::simulate(model, &model.description(), &req).unwrap();
    result
        .values
        .chunks(3)
        .map(|row| row[1..].to_vec())
        .collect()
}

#[test]
fn an_event_at_the_end_of_an_advance() {
    let times = [0.0, 1.0, 2.0, 3.0, 4.0];
    // `y >= 2` at the end 2 of the second advance, initial value false (so a stepper which
    // reset its triggers would fire it again at every advance after it): as the simulation
    let at_least = counter(vec![count(
        |_, y, _| y[0] >= 2.0,
        |_, y, _| y[0] - 2.0,
        false,
    )]);
    let states = advance_over(&mut stepper_of(&at_least), &times);
    let expected = simulate_states(&at_least, &times);
    for (k, (state, row)) in states.iter().zip(&expected).enumerate() {
        assert!((state[0] - row[0]).abs() < 1e-9, "{k}: {state:?} {row:?}");
        assert_eq!(state[1], row[1], "{k}: {state:?} {row:?}");
    }
    assert_eq!(states[2][1], 1.0);
    assert_eq!(states[4][1], 1.0);

    // `y > 2` is false at 2 and true right after it: the stepper executes it at the end of the
    // advance, before it returns, where the row of the simulation at 2 is the state before it
    // (the event executes after the row); before and after 2 the two agree, and it executes
    // once, also though the next advance starts where the trigger is false
    let above = counter(vec![count(
        |_, y, _| y[0] > 2.0,
        |_, y, _| y[0] - 2.0,
        false,
    )]);
    let states = advance_over(&mut stepper_of(&above), &times);
    let expected = simulate_states(&above, &times);
    assert_eq!(expected[2][1], 0.0);
    assert_eq!(states[2][1], 1.0);
    for k in [0, 1, 3, 4] {
        assert_eq!(states[k][1], expected[k][1], "{k}: {states:?} {expected:?}");
    }
    assert_eq!(states[4][1], 1.0);
}

/// What a caller holds to advance steppers on several threads moves between threads: the
/// stepper, the native model of the C target it is made of, a test model and the shared
/// description.
#[test]
fn steppers_are_send() {
    fn assert_send<T: Send>() {}
    assert_send::<Stepper>();
    assert_send::<CModel>();
    assert_send::<Box<dyn sbmlsim_engine::ModelFns + Send>>();
    assert_send::<EventModel>();
    assert_send::<std::sync::Arc<ModelDescription>>();
    assert_send::<IntegratorSettings>();
}

/// The states after every advance of `stepper` over `intervals` intervals of `dt` from `t0`,
/// each from the state the advance before left.
fn advance_series(stepper: &mut Stepper, t0: f64, dt: f64, intervals: usize) -> Vec<Vec<f64>> {
    (0..intervals)
        .map(|k| {
            let start = t0 + dt * k as f64;
            let y = stepper.state().to_vec();
            stepper.advance(&y, start, start + dt).unwrap();
            stepper.state().to_vec()
        })
        .collect()
}

/// Several steppers of one compiled model advanced on 4 threads, half of the intervals on one
/// thread and the other half on another one (each stepper moves between threads, as the tasks
/// of a pool of threads move it), give the states of the same steppers advanced on one thread
/// to the bit: a stepper shares nothing with the other steppers of its model.
#[test]
fn steppers_on_threads_match_one_thread() {
    const THREADS: usize = 4;
    const INTERVALS: usize = 60;
    let (model, description) = native(&cell_model());
    let description = std::sync::Arc::new(description);
    let sets: Vec<Vec<(String, f64)>> = cell_parameter_sets().into_iter().take(12).collect();
    let steppers = || -> Vec<Stepper> {
        sets.iter()
            .map(|preinit| {
                Stepper::new(
                    Box::new(model.clone()),
                    std::sync::Arc::clone(&description),
                    settings(),
                    preinit,
                    None,
                )
                .unwrap()
            })
            .collect()
    };
    let half = INTERVALS / 2;

    let mut sequential = steppers();
    let expected: Vec<Vec<Vec<f64>>> = sequential
        .iter_mut()
        .map(|stepper| {
            let mut states = advance_series(stepper, 0.0, 1.0, half);
            states.extend(advance_series(stepper, half as f64, 1.0, INTERVALS - half));
            states
        })
        .collect();

    // the steppers in 4 groups, each group advanced over the first half on one thread and over
    // the second half on the next one, every group with the states it gave so far
    type Group = Vec<(usize, Stepper, Vec<Vec<f64>>)>;
    let mut groups: Vec<Group> = (0..THREADS).map(|_| Vec::new()).collect();
    for (i, stepper) in steppers().into_iter().enumerate() {
        groups[i % THREADS].push((i, stepper, Vec::new()));
    }
    for (t0, intervals) in [(0.0, half), (half as f64, INTERVALS - half)] {
        let handles: Vec<std::thread::JoinHandle<Group>> = groups
            .into_iter()
            .map(|mut group| {
                std::thread::spawn(move || {
                    for (_, stepper, states) in &mut group {
                        states.extend(advance_series(stepper, t0, 1.0, intervals));
                    }
                    group
                })
            })
            .collect();
        let mut done: Vec<Group> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        done.rotate_left(1);
        groups = done;
    }

    let mut threaded: Vec<(usize, Stepper, Vec<Vec<f64>>)> = groups.into_iter().flatten().collect();
    threaded.sort_by_key(|(i, _, _)| *i);
    assert_eq!(threaded.len(), sets.len());
    let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<u64>>();
    for ((i, stepper, states), expected) in threaded.iter().zip(&expected) {
        assert_eq!(states.len(), INTERVALS);
        for (k, (state, row)) in states.iter().zip(expected).enumerate() {
            assert_eq!(bits(state), bits(row), "stepper {i}, interval {k}");
        }
        assert_eq!(
            bits(stepper.parameters()),
            bits(sequential[*i].parameters()),
            "stepper {i}"
        );
    }
}

/// The selections of the cell model which a stepper reads: every selection of its description,
/// and the time.
fn readout_names(description: &ModelDescription) -> Vec<String> {
    std::iter::once("time".to_string())
        .chain(description.selections.iter().map(|s| s.id.clone()))
        .collect()
}

/// One simulation of the WebAssembly model with the given selections at `times`, one row per
/// time with the time first.
fn simulate_selections(
    compiled: &CompiledModel,
    preinit: Vec<(String, f64)>,
    times: &[f64],
    selections: &[String],
) -> Vec<Vec<f64>> {
    let req = SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start: times[0],
        end: *times.last().unwrap(),
        output: Output::Times(times.to_vec()),
        preinit,
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: selections.to_vec(),
        settings: settings(),
        seed: Some(1),
    };
    let mut instance = runtime()
        .instantiate(&compiled.wasm, &compiled.description)
        .unwrap();
    let result = instance.simulate(&req).unwrap();
    result
        .values
        .chunks(result.columns.len())
        .map(<[f64]>::to_vec)
        .collect()
}

#[test]
fn values_are_the_selections_of_a_simulation() {
    let sbml = cell_model();
    let (model, description) = native(&sbml);
    let compiled = wasm(&sbml);
    let names = readout_names(&description);
    let times: Vec<f64> = (0..=12).map(|k| 10.0 * f64::from(k)).collect();
    let preinit = cell_parameter_sets().remove(3);
    let expected = simulate_selections(&compiled, preinit.clone(), &times, &names);
    let mut stepper = Stepper::new(
        Box::new(model),
        description.clone(),
        settings(),
        &preinit,
        None,
    )
    .unwrap();
    let readout = stepper.readout(&names).unwrap();
    assert_eq!(readout.len(), names.len());
    assert_eq!(stepper.time(), 0.0);
    for (k, pair) in times.windows(2).enumerate() {
        let values = stepper.values(&readout).unwrap();
        assert_eq!(values[0], stepper.time());
        check(&values, &expected[k], &|| {
            format!("the selections at {}", pair[0])
        });
        let y = stepper.state().to_vec();
        stepper.advance(&y, pair[0], pair[1]).unwrap();
        assert_eq!(stepper.time(), pair[1]);
    }
    let values = stepper.values(&readout).unwrap();
    check(&values, expected.last().unwrap(), &|| {
        "the selections at the end".into()
    });
}

#[test]
fn a_readout_of_an_unknown_selection_is_refused() {
    let (model, description) = native(&cell_model());
    let mut stepper = Stepper::new(
        Box::new(model.clone()),
        description.clone(),
        settings(),
        &[],
        None,
    )
    .unwrap();
    match stepper.readout(&["time", "no such selection"]) {
        Err(EngineError::Request(message)) => {
            assert!(message.contains("no such selection"), "{message}")
        }
        other => panic!("{other:?}"),
    }
    // a readout of another model is refused, and the stepper stays usable
    let decay = sbmlsim_engine::model::Decay { k: 0.5 };
    let other = Stepper::new(Box::new(decay), decay.description(), settings(), &[], None).unwrap();
    let foreign = other.readout(&["y"]).unwrap();
    assert!(matches!(
        stepper.values(&foreign),
        Err(EngineError::Request(_))
    ));
    let names = readout_names(&description);
    let readout = stepper.readout(&names).unwrap();
    assert_eq!(stepper.values(&readout).unwrap().len(), names.len());
}

#[test]
fn set_state_is_an_advance_from_that_state() {
    let (model, description) = native(&cell_model());
    let preinit = cell_parameter_sets().remove(5);
    let new = || {
        Stepper::new(
            Box::new(model.clone()),
            description.clone(),
            settings(),
            &preinit,
            None,
        )
        .unwrap()
    };
    let (mut a, mut b) = (new(), new());
    for stepper in [&mut a, &mut b] {
        let y = stepper.state().to_vec();
        stepper.advance(&y, 0.0, 30.0).unwrap();
    }
    let mut changed = a.state().to_vec();
    changed[0] *= 0.5;
    a.set_state(&changed, 40.0).unwrap();
    assert_eq!(a.state(), &changed[..]);
    assert_eq!(a.time(), 40.0);
    let y = a.state().to_vec();
    a.advance(&y, a.time(), 70.0).unwrap();
    b.advance(&changed, 40.0, 70.0).unwrap();
    let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<u64>>();
    assert_eq!(bits(a.state()), bits(b.state()));
    assert_eq!(bits(a.parameters()), bits(b.parameters()));

    // a state of the wrong length, a value or a time which is not finite are refused and
    // change nothing
    let before = a.state().to_vec();
    let mut nan = before.clone();
    nan[1] = f64::NAN;
    for (y, t) in [
        (&before[1..], 1.0),
        (&nan[..], 1.0),
        (&before[..], f64::INFINITY),
    ] {
        assert!(matches!(a.set_state(y, t), Err(EngineError::Request(_))));
    }
    assert_eq!(a.state(), &before[..]);
    assert_eq!(a.time(), 70.0);
}

/// The bits of a vector.
fn bits(values: &[f64]) -> Vec<u64> {
    values.iter().map(|x| x.to_bits()).collect()
}

#[test]
fn a_copy_advances_with_the_bits_of_its_source() {
    let (model, description) = native(&cell_model());
    let description = std::sync::Arc::new(description);
    let preinit = cell_parameter_sets().remove(7);
    let mut source = Stepper::new(
        Box::new(model.clone()),
        std::sync::Arc::clone(&description),
        settings(),
        &preinit,
        None,
    )
    .unwrap();
    advance_series(&mut source, 0.0, 1.0, 20);
    // a parameter set between two advances is part of what a copy carries
    let k = description
        .parameters
        .iter()
        .position(|p| p.settable)
        .unwrap();
    let value = source.parameters()[k] * 1.5;
    source.set_parameters(&[(k as u32, value)]).unwrap();
    let mut copy = source.copy(Box::new(model.clone())).unwrap();
    assert_eq!(bits(copy.state()), bits(source.state()));
    assert_eq!(bits(copy.parameters()), bits(source.parameters()));
    assert_eq!(copy.time(), source.time());
    let from_source = advance_series(&mut source, 20.0, 1.0, 20);
    let from_copy = advance_series(&mut copy, 20.0, 1.0, 20);
    for (k, (a, b)) in from_source.iter().zip(&from_copy).enumerate() {
        assert_eq!(bits(a), bits(b), "interval {k}");
    }
}

#[test]
fn a_copy_carries_the_state_of_the_events() {
    // `y >= 2`, initial value false: true from the end of the second advance on, so a copy
    // whose triggers started from their initial values would fire it again
    let model = counter(vec![count(
        |_, y, _| y[0] >= 2.0,
        |_, y, _| y[0] - 2.0,
        false,
    )]);
    let mut source = stepper_of(&model);
    advance_over(&mut source, &[0.0, 1.0, 2.5]);
    assert_eq!(source.state()[1], 1.0);
    let mut copy = source.copy(Box::new(model.clone())).unwrap();
    let times = [2.5, 3.0, 4.0];
    let (a, b) = (
        advance_over(&mut source, &times),
        advance_over(&mut copy, &times),
    );
    for (state, other) in a.iter().zip(&b) {
        assert_eq!(bits(state), bits(other));
        assert_eq!(state[1], 1.0);
    }
}

#[test]
fn a_failed_stepper_is_not_copied() {
    let model = sbmlsim_engine::model::NanRhs;
    let mut stepper =
        Stepper::new(Box::new(model), model.description(), settings(), &[], None).unwrap();
    let y = stepper.state().to_vec();
    assert!(stepper.advance(&y, 0.0, 3.0).is_err());
    assert!(matches!(
        stepper.copy(Box::new(model)),
        Err(EngineError::Internal(_))
    ));
}

#[test]
fn a_rate_of_change_is_the_right_hand_side() {
    let decay = sbmlsim_engine::model::Decay { k: 0.5 };
    let mut stepper =
        Stepper::new(Box::new(decay), decay.description(), settings(), &[], None).unwrap();
    let y = stepper.state().to_vec();
    stepper.advance(&y, 0.0, 1.5).unwrap();
    let readout = stepper.readout(&["y'", "y", "k'"]).unwrap();
    let values = stepper.values(&readout).unwrap();
    assert_eq!(values[0], -0.5 * values[1]);
    // a parameter is no state and does not change between two events
    assert_eq!(values[2], 0.0);

    // the rate of a species of the cell model against the difference quotient of two short
    // advances, extrapolated (Richardson) to an error of the second order in the step
    let (model, description) = native(&cell_model());
    let mut stepper = Stepper::new(
        Box::new(model.clone()),
        description.clone(),
        settings(),
        &cell_parameter_sets()[2],
        None,
    )
    .unwrap();
    let y = stepper.state().to_vec();
    stepper.advance(&y, 0.0, 30.0).unwrap();
    let ids = ["S_ext", "S", "P", "T"];
    let names: Vec<String> = ids.iter().map(|id| format!("{id}'")).collect();
    let rates = stepper.values(&stepper.readout(&names).unwrap()).unwrap();
    let state_of = |stepper: &mut Stepper, dt: f64| {
        let mut copy = stepper.copy(Box::new(model.clone())).unwrap();
        let y = copy.state().to_vec();
        copy.advance(&y, 30.0, 30.0 + dt).unwrap();
        copy.state().to_vec()
    };
    let (y0, y1, y2) = (
        stepper.state().to_vec(),
        state_of(&mut stepper, 1e-3),
        state_of(&mut stepper, 2e-3),
    );
    for (id, rate) in ids.iter().zip(&rates) {
        let k = description.states.iter().position(|s| s.id == *id).unwrap();
        let (d1, d2) = ((y1[k] - y0[k]) / 1e-3, (y2[k] - y0[k]) / 2e-3);
        let extrapolated = 2.0 * d1 - d2;
        assert!(
            (rate - extrapolated).abs() <= 1e-5 * rate.abs() + 1e-9,
            "{id}': {rate} against {extrapolated}"
        );
    }
}

#[test]
fn an_elasticity_is_the_derivative_of_a_rate_in_a_concentration() {
    let (model, description) = native(&cell_model());
    let mut stepper = Stepper::new(
        Box::new(model.clone()),
        description.clone(),
        settings(),
        &cell_parameter_sets()[4],
        None,
    )
    .unwrap();
    let y = stepper.state().to_vec();
    stepper.advance(&y, 0.0, 30.0).unwrap();
    let pairs = [
        ("SIM", "S_ext"),
        ("SIM", "S"),
        ("S2PT", "S"),
        ("TDETOX", "T"),
    ];
    let names: Vec<String> = pairs
        .iter()
        .map(|(r, s)| format!("uec({r}, {s})"))
        .collect();
    let before = (stepper.state().to_vec(), stepper.parameters().to_vec());
    let elasticities = stepper.values(&stepper.readout(&names).unwrap()).unwrap();
    // a read changes nothing
    assert_eq!(stepper.state(), &before.0[..]);
    assert_eq!(stepper.parameters(), &before.1[..]);
    for ((r, s), elasticity) in pairs.iter().zip(&elasticities) {
        // the independent difference: the concentration set by selection, a step of 1e-4
        let concentration = format!("[{s}]");
        let c = stepper
            .values(&stepper.readout(&[concentration.as_str()]).unwrap())
            .unwrap()[0];
        let h = 1e-4 * c;
        let rate_at = |c: f64| {
            let mut copy = stepper.copy(Box::new(model.clone())).unwrap();
            copy.set_values(&[(concentration.clone(), c)]).unwrap();
            copy.values(&copy.readout(&[*r]).unwrap()).unwrap()[0]
        };
        let expected = (rate_at(c + h) - rate_at(c - h)) / (2.0 * h);
        assert!(
            (elasticity - expected).abs() <= 1e-6 * expected.abs(),
            "uec({r}, {s}): {elasticity} against {expected}"
        );
        assert!(expected.abs() > 0.0, "uec({r}, {s})");
    }
    // a concentration of 0 takes the one-sided difference, which stays at concentrations of
    // at least 0
    let mut empty = stepper.copy(Box::new(model.clone())).unwrap();
    empty.set_values(&[("[S_ext]".into(), 0.0)]).unwrap();
    let at_zero = empty
        .values(&empty.readout(&["uec(SIM, S_ext)"]).unwrap())
        .unwrap()[0];
    assert!(at_zero.is_finite() && at_zero > 0.0, "{at_zero}");

    // what is no rate and no elasticity is refused
    for name in [
        "nothing'",
        "uec(SIM, nothing)",
        "uec(nothing, S)",
        "uec(SIM, tsim)",
        "protein'",
    ] {
        assert!(
            matches!(stepper.readout(&[name]), Err(EngineError::Request(_))),
            "{name}"
        );
    }
}

#[test]
fn set_values_sets_by_selection_one_after_the_other() {
    let (model, description) = native(&cell_model());
    let mut stepper = Stepper::new(
        Box::new(model.clone()),
        description.clone(),
        settings(),
        &cell_parameter_sets()[1],
        None,
    )
    .unwrap();
    let y = stepper.state().to_vec();
    stepper.advance(&y, 0.0, 20.0).unwrap();
    let read = |stepper: &mut Stepper, names: &[&str]| {
        let readout = stepper.readout(names).unwrap();
        stepper.values(&readout).unwrap()
    };
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-15 * b.abs();

    // a concentration converted with the size of its compartment
    stepper
        .set_values(&[("[S_ext]".into(), 3.0), ("P_ext".into(), 0.25)])
        .unwrap();
    let values = read(&mut stepper, &["[S_ext]", "P_ext"]);
    assert!(close(values[0], 3.0) && values[1] == 0.25, "{values:?}");
    // a compartment keeps the amounts of its species, the concentration set after it is one in
    // the new size
    let amount = read(&mut stepper, &["S_ext"])[0];
    stepper
        .set_values(&[("Vext".into(), 3.0), ("[P_ext]".into(), 1.0)])
        .unwrap();
    let values = read(&mut stepper, &["Vext", "S_ext", "[S_ext]", "P_ext"]);
    assert_eq!(values[..2], [3.0, amount]);
    assert!(
        close(values[2], amount / 3.0) && close(values[3], 3.0),
        "{values:?}"
    );

    // a parameter set by selection is the one of set_parameters, to the bit
    let k = description
        .parameters
        .iter()
        .position(|p| p.id == "SIM_Km_S")
        .unwrap();
    let mut a = stepper.copy(Box::new(model.clone())).unwrap();
    let mut b = stepper.copy(Box::new(model.clone())).unwrap();
    a.set_values(&[("SIM_Km_S".into(), 2.5)]).unwrap();
    b.set_parameters(&[(k as u32, 2.5)]).unwrap();
    assert_eq!(bits(a.parameters()), bits(b.parameters()));
    for stepper in [&mut a, &mut b] {
        let y = stepper.state().to_vec();
        stepper.advance(&y, 20.0, 40.0).unwrap();
    }
    assert_eq!(bits(a.state()), bits(b.state()));

    // refusals change nothing
    let (state, parameters) = (stepper.state().to_vec(), stepper.parameters().to_vec());
    for values in [
        vec![("nothing".to_string(), 1.0)],
        vec![("protein".to_string(), 1.0)],
        vec![("S".to_string(), f64::NAN)],
        vec![("S".to_string(), 1.0), ("[S]".to_string(), 2.0)],
    ] {
        assert!(
            matches!(stepper.set_values(&values), Err(EngineError::Request(_))),
            "{values:?}"
        );
    }
    assert_eq!(bits(stepper.state()), bits(&state));
    assert_eq!(bits(stepper.parameters()), bits(&parameters));
}

/// `x' = z - x` with the algebraic rule `0 = z - 0.5 x^2` (IDA), and a parameter `k` the rate
/// reads.
fn dae_model() -> String {
    let math = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="dae"><listOfParameters><parameter id="x" value="1" constant="false"/><parameter id="z" value="0.5" constant="false"/><parameter id="k" value="0.5" constant="true"/></listOfParameters><listOfRules><rateRule variable="x"><math {math}><apply><minus/><ci>z</ci><ci>x</ci></apply></math></rateRule><algebraicRule><math {math}><apply><minus/><ci>z</ci><apply><times/><ci>k</ci><ci>x</ci><ci>x</ci></apply></apply></math></algebraicRule></listOfRules></model></sbml>"#
    )
}

#[test]
fn a_copy_of_a_model_of_algebraic_rules_has_the_bits_of_its_source() {
    let (model, description) = native(&dae_model());
    assert_eq!(description.n_algebraic, 1);
    let description = std::sync::Arc::new(description);
    let mut source = Stepper::new(
        Box::new(model.clone()),
        std::sync::Arc::clone(&description),
        settings(),
        &[],
        None,
    )
    .unwrap();
    advance_series(&mut source, 0.0, 0.5, 10);
    let mut copy = source.copy(Box::new(model.clone())).unwrap();
    let from_source = advance_series(&mut source, 5.0, 0.5, 10);
    let from_copy = advance_series(&mut copy, 5.0, 0.5, 10);
    for (k, (a, b)) in from_source.iter().zip(&from_copy).enumerate() {
        assert_eq!(bits(a), bits(b), "interval {k}");
    }
    // x' = z - x = 0.5 x^2 - x decays from 1 towards 0
    let x = description.states.iter().position(|s| s.id == "x").unwrap();
    let last = from_source.last().unwrap();
    assert!(last[x] > 0.0 && last[x] < 0.1, "{last:?}");
    // the rates and the elasticities of a model of algebraic rules are refused
    assert!(matches!(
        source.readout(&["x'"]),
        Err(EngineError::Unsupported(_))
    ));
}

#[test]
fn an_elasticity_at_a_tiny_concentration_takes_a_step_of_the_tolerances() {
    let (model, description) = native(&cell_model());
    let mut stepper = Stepper::new(
        Box::new(model.clone()),
        description.clone(),
        settings(),
        &cell_parameter_sets()[4],
        None,
    )
    .unwrap();
    let y = stepper.state().to_vec();
    stepper.advance(&y, 0.0, 30.0).unwrap();
    // the slope of SIM where S_ext is far below its Michaelis constant, from a forward difference
    // of 1e-9 (its truncation 1e-9 / Km of the slope)
    let rate_at = |stepper: &Stepper, c: f64| {
        let mut copy = stepper.copy(Box::new(model.clone())).unwrap();
        copy.set_values(&[("[S_ext]".into(), c)]).unwrap();
        copy.values(&copy.readout(&["SIM"]).unwrap()).unwrap()[0]
    };
    // the tolerances of the tests are 1e-14 for the amount of S_ext, in a compartment of 1.5, and
    // 1e-12 relative: a step of 6.06e-6 times 6.7e-3 = 4e-8 in concentration, above 0, 1e-16,
    // 1e-12 and 1e-9 (the one-sided difference) and below 1e-4 (the central one)
    for c in [0.0, 1e-16, 1e-12, 1e-9, 1e-4] {
        let expected = (rate_at(&stepper, c + 1e-9) - rate_at(&stepper, c)) / 1e-9;
        let mut at = stepper.copy(Box::new(model.clone())).unwrap();
        at.set_values(&[("[S_ext]".into(), c)]).unwrap();
        let elasticity = at
            .values(&at.readout(&["uec(SIM, S_ext)"]).unwrap())
            .unwrap()[0];
        assert!(
            (elasticity - expected).abs() <= 1e-6 * expected.abs(),
            "at {c}: {elasticity} against {expected}"
        );
    }
}
