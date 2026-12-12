//! The events: the times of their triggers, persistence, priorities, the values at the trigger
//! or at the execution, the event at the end, the order of ties and the limit of executions.

use sbmlsim_abi::{
    IntegratorSettings, LinearSolver, Output, SIMULATION_CONTRACT, SimulationRequest,
    SimulationResult,
};
use sbmlsim_engine::model::{EventModel, Fun, Target, TestEvent};
use sbmlsim_engine::{DELAY_FLAG, EVENT_LIMIT_FLAG, Engine, EngineError, simulate};

/// A request from `start` to `end` of the output, tight tolerances.
fn request(start: f64, end: f64, output: Output, seed: u64) -> SimulationRequest {
    SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start,
        end,
        output,
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: vec![],
        settings: IntegratorSettings {
            relative_tolerance: 1e-10,
            absolute_tolerance: sbmlsim_abi::Tolerance::Scalar(1e-12),
            ..IntegratorSettings::default()
        },
        seed: Some(seed),
    }
}

/// The values of column `name` of a result.
fn column(result: &SimulationResult, name: &str) -> Vec<f64> {
    let k = result.columns.len();
    let j = result
        .columns
        .iter()
        .position(|c| c == name)
        .unwrap_or_else(|| panic!("no column {name}"));
    (0..result.n_rows)
        .map(|i| result.values[i * k + j])
        .collect()
}

fn run(model: &EventModel, req: &SimulationRequest) -> SimulationResult {
    simulate(model, &model.description(), req).unwrap()
}

/// `y' = 1`, `y(0) = 0`; `x` and `n` are parameters, 0.
fn ramp(events: Vec<TestEvent>) -> EventModel {
    EventModel {
        states: vec![("y", 0.0)],
        parameters: vec![("x", 0.0), ("n", 0.0)],
        rhs: |_, _, _, ydot| ydot[0] = 1.0,
        events,
        discontinuities: vec![],
    }
}

/// `time > 1`, its root function `time - 1`.
fn after_one() -> TestEvent {
    TestEvent::new("after_one", |t, _, _| t > 1.0, vec![|t, _, _| t - 1.0])
}

#[test]
fn delayed_events_obey_storage_limits_and_release_cancelled_snapshots() {
    use sbmlsim_engine::{EventLimits, PENDING_EVENT_LIMIT_FLAG};
    let recurring = |persistent| {
        let wave: Fun = |t, _, _| (std::f64::consts::TAU * t).sin();
        let mut event = TestEvent::new(
            "recurring",
            |t, _, _| (std::f64::consts::TAU * t).sin() > 0.0,
            vec![wave],
        );
        event.delay = Some(|_, _, _| 100.0);
        event.persistent = persistent;
        event.assignments = vec![(X, |t, _, _| t)];
        ramp(vec![event])
    };
    let mut req = request(0.0, 5.0, Output::Times(vec![5.0]), 1);
    req.settings.maximum_time_step = 0.1;
    let model = recurring(true);
    let desc = model.description();
    let mut engine = Engine::new(Box::new(model), desc)
        .unwrap()
        .with_event_limits(EventLimits {
            pending_events: 2,
            assignment_values: 2,
        });
    assert!(
        matches!(engine.simulate(&req), Err(EngineError::Integration { flag: PENDING_EVENT_LIMIT_FLAG, time, .. }) if time < 3.0)
    );
    // A storage failure belongs to this request; a fresh run has an empty queue.
    let short = request(0.0, 0.1, Output::Times(vec![0.1]), 1);
    assert!(engine.simulate(&short).is_ok());

    let model = recurring(false);
    let desc = model.description();
    let mut engine = Engine::new(Box::new(model), desc)
        .unwrap()
        .with_event_limits(EventLimits {
            pending_events: 1,
            assignment_values: 1,
        });
    let result = engine.simulate(&req).unwrap();
    assert_eq!(column(&result, "x"), [0.0]);
    assert_eq!(result, engine.simulate(&req).unwrap());
}

#[test]
fn an_assignment_snapshot_is_checked_before_it_is_allocated() {
    use sbmlsim_engine::{EventLimits, PENDING_EVENT_LIMIT_FLAG};
    let mut event = after_one();
    event.delay = Some(|_, _, _| 100.0);
    event.assignments = vec![(X, |_, _, _| 1.0), (N, |_, _, _| 2.0)];
    let model = ramp(vec![event]);
    let desc = model.description();
    let mut engine = Engine::new(Box::new(model), desc)
        .unwrap()
        .with_event_limits(EventLimits {
            pending_events: 10,
            assignment_values: 1,
        });
    assert!(matches!(
        engine.simulate(&request(0.0, 2.0, Output::Times(vec![2.0]), 1)),
        Err(EngineError::Integration {
            flag: PENDING_EVENT_LIMIT_FLAG,
            ..
        })
    ));
}

const Y: Target = Target::State(0);
const X: Target = Target::Param(0);
const N: Target = Target::Param(1);

#[test]
fn time_trigger_fires_once() {
    // time > 1: y = 0, n = n + 1
    let mut event = after_one();
    event.assignments = vec![(Y, |_, _, _| 0.0), (N, |_, _, p| p[1] + 1.0)];
    let model = ramp(vec![event]);
    // an output at the time of a strict trigger at its threshold sees the state before it
    let r = run(&model, &request(0.0, 3.0, Output::Uniform { steps: 3 }, 1));
    let (y, n) = (column(&r, "y"), column(&r, "n"));
    assert_eq!(n, [0.0, 0.0, 1.0, 1.0]);
    assert!(
        (y[1] - 1.0).abs() < 1e-9 && (y[2] - 1.0).abs() < 1e-9,
        "{y:?}"
    );
    assert!((y[3] - 2.0).abs() < 1e-9, "{y:?}");
    // the steps of the integrator: two rows at the time 1, before and after, once
    let r = run(&model, &request(0.0, 3.0, Output::IntegratorSteps, 1));
    let (t, y, n) = (column(&r, "time"), column(&r, "y"), column(&r, "n"));
    let pairs: Vec<usize> = (1..t.len()).filter(|&i| t[i] == t[i - 1]).collect();
    assert_eq!(pairs.len(), 1, "{t:?}");
    let i = pairs[0];
    assert!((t[i] - 1.0).abs() < 1e-12, "{}", t[i]);
    assert!(
        (y[i - 1] - 1.0).abs() < 1e-9 && y[i] == 0.0,
        "{} {}",
        y[i - 1],
        y[i]
    );
    assert_eq!((n[i - 1], n[i], *n.last().unwrap()), (0.0, 1.0, 1.0));
    assert!(t.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(*t.last().unwrap(), 3.0);
}

#[test]
fn persistent_and_not() {
    // 1 < time < 1.5, the delay 1: the trigger is false again before the execution at 2
    let window = |persistent: bool, target: Target| {
        let mut e = TestEvent::new(
            "window",
            |t, _, _| t > 1.0 && t < 1.5,
            vec![|t, _, _| t - 1.0, |t, _, _| 1.5 - t],
        );
        e.delay = Some(|_, _, _| 1.0);
        e.persistent = persistent;
        e.assignments = vec![(target, |_, _, _| 1.0)];
        e
    };
    let model = ramp(vec![window(true, X), window(false, N)]);
    let r = run(&model, &request(0.0, 3.0, Output::Uniform { steps: 6 }, 1));
    // the persistent one executes at 2, the other is cancelled at 1.5
    assert_eq!(column(&r, "x"), [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    assert_eq!(column(&r, "n"), [0.0; 7]);
}

/// `x = 10 x + digit` at execution time, so `x` records the order of the executions.
fn recorder_event(id: &'static str, priority: Option<Fun>, digit: u8) -> TestEvent {
    let mut e = after_one();
    e.id = id;
    e.priority = priority;
    e.use_values_from_trigger_time = false;
    e.assignments = vec![(
        X,
        match digit {
            1 => |_, _, p: &[f64]| 10.0 * p[0] + 1.0,
            _ => |_, _, p: &[f64]| 10.0 * p[0] + 2.0,
        },
    )];
    e
}

#[test]
fn priorities_order() {
    let req = request(0.0, 2.0, Output::Uniform { steps: 2 }, 1);
    // the priority 2 before the priority 1, whatever the order of the document
    let model = ramp(vec![
        recorder_event("one", Some(|_, _, _| 1.0), 1),
        recorder_event("two", Some(|_, _, _| 2.0), 2),
    ]);
    assert_eq!(*column(&run(&model, &req), "x").last().unwrap(), 21.0);
    let model = ramp(vec![
        recorder_event("one", Some(|_, _, _| 2.0), 1),
        recorder_event("two", Some(|_, _, _| 1.0), 2),
    ]);
    assert_eq!(*column(&run(&model, &req), "x").last().unwrap(), 12.0);
    // a priority is evaluated when the events execute: here 2 - x, so after the first
    // execution (x = 2) the other one (priority 1) is above it (priority 0)
    let model = ramp(vec![
        recorder_event("one", Some(|_, _, _| 1.0), 1),
        recorder_event("two", Some(|_, _, p| 2.0 - p[0]), 2),
    ]);
    assert_eq!(*column(&run(&model, &req), "x").last().unwrap(), 21.0);
}

#[test]
fn values_at_trigger_time() {
    // time > 1 with the delay 1: x = y, at the trigger (y = 1) or at the execution (y = 2)
    let event = |at_trigger: bool| {
        let mut e = after_one();
        e.delay = Some(|_, _, _| 1.0);
        e.use_values_from_trigger_time = at_trigger;
        e.assignments = vec![(X, |_, y, _| y[0])];
        e
    };
    let req = request(0.0, 3.0, Output::Uniform { steps: 3 }, 1);
    for (at_trigger, expected) in [(true, 1.0), (false, 2.0)] {
        let x = column(&run(&ramp(vec![event(at_trigger)]), &req), "x");
        assert_eq!(x[1], 0.0);
        // executed at 2: the output at 2 sees it
        assert!((x[2] - expected).abs() < 1e-9, "{at_trigger}: {x:?}");
        assert!((x[3] - expected).abs() < 1e-9, "{at_trigger}: {x:?}");
    }
}

#[test]
fn event_at_end_two_rows() {
    // time >= 1: y = 0, at the end 1
    let mut event = TestEvent::new("at_one", |t, _, _| t >= 1.0, vec![|t, _, _| t - 1.0]);
    event.assignments = vec![(Y, |_, _, _| 0.0)];
    let model = ramp(vec![event]);
    let r = run(&model, &request(0.0, 1.0, Output::IntegratorSteps, 1));
    let (t, y) = (column(&r, "time"), column(&r, "y"));
    let k = t.len();
    assert_eq!((t[k - 2], t[k - 1]), (1.0, 1.0), "{t:?}");
    assert!((y[k - 2] - 1.0).abs() < 1e-9 && y[k - 1] == 0.0, "{y:?}");
    // an output of times at the end sees the state after it, also for a strict trigger whose
    // event comes right after the end
    let r = run(&model, &request(0.0, 1.0, Output::Uniform { steps: 2 }, 1));
    assert_eq!(*column(&r, "y").last().unwrap(), 0.0);
    let mut strict = after_one();
    strict.assignments = vec![(Y, |_, _, _| 0.0)];
    let model = ramp(vec![strict]);
    let r = run(&model, &request(0.0, 1.0, Output::Uniform { steps: 2 }, 1));
    assert_eq!(*column(&r, "y").last().unwrap(), 0.0);
    let r = run(&model, &request(0.0, 1.0, Output::IntegratorSteps, 1));
    let (t, y) = (column(&r, "time"), column(&r, "y"));
    let k = t.len();
    assert_eq!((t[k - 2], t[k - 1]), (1.0, 1.0), "{t:?}");
    assert_eq!(y[k - 1], 0.0);
}

#[test]
fn equal_priority_seeded() {
    // two events of equal priority at the same time: the order is the generator's
    let model = ramp(vec![
        recorder_event("one", None, 1),
        recorder_event("two", None, 2),
    ]);
    let x = |seed: u64| {
        let r = run(
            &model,
            &request(0.0, 2.0, Output::Uniform { steps: 2 }, seed),
        );
        *column(&r, "x").last().unwrap()
    };
    let orders: Vec<f64> = (0..32).map(x).collect();
    // the same seed gives the same order, run after run and on an engine which is reused
    assert_eq!(orders, (0..32).map(x).collect::<Vec<_>>());
    let mut engine = Engine::new(Box::new(model.clone()), model.description()).unwrap();
    for (seed, order) in orders.iter().enumerate() {
        let r = engine
            .simulate(&request(
                0.0,
                2.0,
                Output::Uniform { steps: 2 },
                seed as u64,
            ))
            .unwrap();
        assert_eq!(column(&r, "x").last(), Some(order));
    }
    // both orders occur over the seeds (the probability of one order only is 2^-31)
    assert!(
        orders.iter().all(|x| *x == 12.0 || *x == 21.0),
        "{orders:?}"
    );
    assert!(
        orders.contains(&12.0) && orders.contains(&21.0),
        "{orders:?}"
    );
}

#[test]
fn events_at_the_start() {
    // a trigger which is true at the start fires there when its initial value is false
    let event = |initial_value: bool, trigger: fn(f64, &[f64], &[f64]) -> bool| {
        let mut e = TestEvent::new("start", trigger, vec![|t, _, _| t]);
        e.initial_value = initial_value;
        e.assignments = vec![(N, |_, _, p| p[1] + 1.0)];
        e
    };
    let req = request(0.0, 1.0, Output::Uniform { steps: 1 }, 1);
    let n = |e: TestEvent| column(&run(&ramp(vec![e]), &req), "n");
    assert_eq!(n(event(false, |t, _, _| t >= 0.0)), [1.0, 1.0]);
    assert_eq!(n(event(true, |t, _, _| t >= 0.0)), [0.0, 0.0]);
    // time > 0 becomes true right after the start: the output at the start is before it
    assert_eq!(n(event(false, |t, _, _| t > 0.0)), [0.0, 1.0]);
    assert_eq!(n(event(true, |t, _, _| t > 0.0)), [0.0, 1.0]);
}

#[test]
fn a_model_without_states_locates_its_triggers() {
    let mut event = after_one();
    event.assignments = vec![(X, |t, _, _| t)];
    let model = EventModel {
        states: vec![],
        parameters: vec![("x", 0.0)],
        rhs: |_, _, _, _| {},
        events: vec![event],
        discontinuities: vec![],
    };
    let mut req = request(0.0, 2.0, Output::Uniform { steps: 4 }, 1);
    for solver in [LinearSolver::Auto, LinearSolver::Gmres] {
        req.settings.linear_solver = solver;
        let r = run(&model, &req);
        let x = column(&r, "x");
        assert_eq!(&x[..3], [0.0, 0.0, 0.0]);
        assert!((x[3] - 1.0).abs() < 1e-9 && x[3] == x[4], "{x:?}");
    }
}

#[test]
fn events_in_a_cycle_stop_at_the_limit() {
    // x < 0.5: x = 1 and x > 0.5: x = 0 trigger each other forever at the time 1
    let mut up = TestEvent::new(
        "up",
        |t, _, p| t >= 1.0 && p[0] < 0.5,
        vec![|t, _, _| t - 1.0],
    );
    up.assignments = vec![(X, |_, _, _| 1.0)];
    let mut down = TestEvent::new(
        "down",
        |t, _, p| t >= 1.0 && p[0] > 0.5,
        vec![|t, _, _| t - 1.0],
    );
    down.assignments = vec![(X, |_, _, _| 0.0)];
    let model = ramp(vec![up, down]);
    match simulate(
        &model,
        &model.description(),
        &request(0.0, 2.0, Output::Uniform { steps: 2 }, 1),
    ) {
        Err(EngineError::Integration {
            flag,
            time,
            message,
        }) => {
            assert_eq!(flag, EVENT_LIMIT_FLAG);
            assert!((time - 1.0).abs() < 1e-12, "{time}");
            assert!(message.contains("1000"), "{message}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn events_in_a_cycle_which_a_change_triggers_are_refused() {
    // sbmlsim-core#221: the executor of roadrunner of sbmlsim 0.59 stopped such a cycle after
    // 100 executions of one event, warned and went on in the state the cap left (which of the
    // two assignments came last, a count of 200), while roadrunner itself refused the same cycle
    // when the integration triggered it (`MAX_EVENT_CASCADE`): the engine refuses both, with
    // the flag of the limit at the time of the change
    let mut up = TestEvent::new("up", |_, _, p| p[1] > 0.5 && p[0] < 0.5, vec![]);
    up.initial_value = false;
    up.assignments = vec![(X, |_, _, _| 1.0)];
    let mut down = TestEvent::new("down", |_, _, p| p[1] > 0.5 && p[0] > 0.5, vec![]);
    down.initial_value = false;
    down.assignments = vec![(X, |_, _, _| 0.0)];
    let model = ramp(vec![up, down]);
    for output in [Output::Times(vec![0.0, 5.0, 10.0]), Output::IntegratorSteps] {
        let mut req = request(0.0, 10.0, output, 1);
        req.changes = vec![sbmlsim_abi::Change {
            time: 5.0,
            values: vec![("n".to_string(), 1.0)],
            increments: vec![],
            forms: vec![],
        }];
        match simulate(&model, &model.description(), &req) {
            Err(EngineError::Integration { flag, time, .. }) => {
                assert_eq!((flag, time), (EVENT_LIMIT_FLAG, 5.0));
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_description_of_other_sizes_is_refused() {
    let model = ramp(vec![after_one()]);
    let mut desc = model.description();
    desc.n_roots = 2;
    match Engine::new(Box::new(model), desc) {
        Err(EngineError::Request(message)) => {
            assert!(
                message.contains("1 root functions") && message.contains("2 root functions"),
                "{message}"
            );
        }
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("accepted"),
    }
}

#[test]
fn a_delayed_event_executes_between_outputs_and_inside_a_step() {
    // time > 1 with the delay 0.3: x = y at the execution, 1.3
    let mut event = after_one();
    event.delay = Some(|_, _, _| 0.3);
    event.use_values_from_trigger_time = false;
    event.assignments = vec![(X, |_, y, _| y[0])];
    let model = ramp(vec![event]);
    // between the outputs 1 and 1.5
    let x = column(
        &run(&model, &request(0.0, 2.0, Output::Uniform { steps: 4 }, 1)),
        "x",
    );
    assert_eq!(&x[..3], [0.0, 0.0, 0.0]);
    assert!((x[3] - 1.3).abs() < 1e-9 && x[3] == x[4], "{x:?}");
    // the steps: two rows at 1 + 0.3, the stop time of CVODE, inside what would be a step
    let r = run(&model, &request(0.0, 2.0, Output::IntegratorSteps, 1));
    let (t, x) = (column(&r, "time"), column(&r, "x"));
    let pairs: Vec<usize> = (1..t.len()).filter(|&i| t[i] == t[i - 1]).collect();
    assert_eq!(pairs.len(), 1, "{t:?}");
    let i = pairs[0];
    assert_eq!(t[i], 1.0 + 0.3);
    assert_eq!(x[i - 1], 0.0);
    assert!((x[i] - 1.3).abs() < 1e-9, "{}", x[i]);
    // the steps around it are steps of their own: some step lies before 1.3 and after 1
    assert!(t.iter().any(|s| *s > 1.0 && *s < 1.3), "{t:?}");
}

#[test]
fn a_delayed_event_reuses_the_segment_until_its_boundary_has_been_crossed() {
    // At the trigger t=1, the solver has stepped to 1.2 in increments of 0.4.
    // Keeping its history is valid for an execution at 1.5, but not at 1.1.
    for (lag, expected_integrations) in [(0.5, 2), (0.1, 3)] {
        let mut event = after_one();
        event.delay = Some(|_, _, p| p[1]);
        event.use_values_from_trigger_time = false;
        event.assignments = vec![(X, |t, _, _| t)];
        let mut model = ramp(vec![event]);
        model.parameters[1].1 = lag;
        let desc = model.description();
        let mut engine = Engine::new(Box::new(model), desc).unwrap();
        let mut req = request(0.0, 2.0, Output::Times(vec![0.9, 1.0, 1.75, 2.0]), 1);
        req.settings.initial_time_step = 0.4;
        req.settings.maximum_time_step = 0.4;
        let result = engine.simulate(&req).unwrap();
        assert_eq!(column(&result, "x"), [0.0, 0.0, 1.0 + lag, 1.0 + lag]);
        assert_eq!(engine.stats().integrations, expected_integrations);
    }
}

#[test]
fn a_negative_or_nan_delay_is_an_error() {
    for delay in [(|_, _, _| -0.5) as Fun, |_, _, _| f64::NAN] {
        let mut event = after_one();
        event.delay = Some(delay);
        event.assignments = vec![(X, |_, _, _| 1.0)];
        let model = ramp(vec![event]);
        match simulate(
            &model,
            &model.description(),
            &request(0.0, 2.0, Output::Uniform { steps: 2 }, 1),
        ) {
            Err(EngineError::Integration {
                flag,
                time,
                message,
            }) => {
                assert_eq!(flag, DELAY_FLAG);
                assert!((time - 1.0).abs() < 1e-12, "{time}");
                assert!(
                    message.contains("delay") && message.contains("after_one"),
                    "{message}"
                );
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn the_order_of_ties_does_not_depend_on_the_output() {
    let model = ramp(vec![
        recorder_event("one", None, 1),
        recorder_event("two", None, 2),
    ]);
    for seed in 0..16 {
        let uniform = run(
            &model,
            &request(0.0, 2.0, Output::Uniform { steps: 2 }, seed),
        );
        let steps = run(&model, &request(0.0, 2.0, Output::IntegratorSteps, seed));
        assert_eq!(
            column(&uniform, "x").last(),
            column(&steps, "x").last(),
            "seed {seed}"
        );
    }
}

#[test]
fn a_description_of_another_jacobian_is_refused() {
    // two states: the model's pattern is dense (4 entries), the description's diagonal (2)
    let model = EventModel {
        states: vec![("a", 0.0), ("b", 0.0)],
        parameters: vec![],
        rhs: |_, _, _, ydot| ydot.fill(0.0),
        events: vec![],
        discontinuities: vec![],
    };
    let mut desc = model.description();
    desc.jacobian = sbmlsim_abi::JacobianKind::Analytic(sbmlsim_abi::SparsityPattern {
        n: 2,
        col_ptr: vec![0, 1, 2],
        row_idx: vec![0, 1],
    });
    match Engine::new(Box::new(model), desc) {
        Err(EngineError::Request(message)) => assert!(
            message.contains("4 entries of the Jacobian")
                && message.contains("2 entries of the Jacobian"),
            "{message}"
        ),
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("accepted"),
    }
}

/// The event `y >= 5: x = x + 10` of the ramp `y' = 1`, which executes at the time 5.
fn jump_at_five() -> EventModel {
    let mut event = TestEvent::new("jump", |_, y, _| y[0] >= 5.0, vec![|_, y, _| y[0] - 5.0]);
    event.initial_value = false;
    event.assignments = vec![(X, |_, _, p| p[0] + 10.0)];
    ramp(vec![event])
}

#[test]
fn before_events_gives_the_state_at_the_end_without_the_events_of_that_time() {
    // the ramp reaches 5 at the time 5, where the event sets `x` from 0 to 10: a caller which
    // folds the value of a change at 5 needs `x` before it, which libroadrunner reads there
    let model = jump_at_five();
    let at_five = |before_events: bool| {
        let mut req = request(0.0, 5.0, Output::Times(vec![0.0, 5.0]), 1);
        req.selections = vec!["time".into(), "y".into(), "x".into()];
        req.before_events = before_events;
        let result = run(&model, &req);
        (
            *column(&result, "x").last().unwrap(),
            *column(&result, "y").last().unwrap(),
            result.values.len() / result.columns.len(),
        )
    };
    let (x_after, y_after, rows_after) = at_five(false);
    let (x_before, y_before, rows_before) = at_five(true);
    // the state after the event of the end, which is what a request answers by default
    assert_eq!(x_after, 10.0);
    // the state before it, which is what the flag asks for
    assert_eq!(x_before, 0.0);
    // the event assigns a parameter only, so the row is the same otherwise
    assert!((y_before - 5.0).abs() < 1e-7, "{y_before}");
    assert!((y_after - 5.0).abs() < 1e-7, "{y_after}");
    assert_eq!(rows_before, rows_after);
}

#[test]
fn before_events_leaves_the_events_inside_the_interval_alone() {
    // only the end is affected: the event at 5 executes for a simulation which runs past it,
    // and every row of such a run is the one of a request without the flag
    let model = jump_at_five();
    let rows = |before_events: bool| {
        let mut req = request(0.0, 8.0, Output::Times(vec![0.0, 5.0, 8.0]), 1);
        req.selections = vec!["time".into(), "x".into()];
        req.before_events = before_events;
        column(&run(&model, &req), "x")
    };
    let after = rows(false);
    // the event executed inside the interval, whatever the flag says about its end
    assert_eq!(*after.last().unwrap(), 10.0);
    assert_eq!(rows(true), after);
}

#[test]
fn before_events_holds_for_the_steps_of_the_integrator() {
    let model = jump_at_five();
    let steps = |before_events: bool| {
        let mut req = request(0.0, 5.0, Output::IntegratorSteps, 1);
        req.selections = vec!["time".into(), "x".into()];
        req.before_events = before_events;
        let result = run(&model, &req);
        column(&result, "x")
    };
    // the steps have the event of the end as two rows, the state before and after it
    let after = steps(false);
    assert_eq!(*after.last().unwrap(), 10.0);
    // with the flag the event does not execute, so no row of the steps is 10
    let before = steps(true);
    assert!(before.iter().all(|x| *x == 0.0), "{before:?}");
}

#[test]
fn before_events_holds_for_an_event_of_the_time_of_the_end_in_the_steps() {
    // sbmlsim-core#216: the trigger `time >= 5` is true at the end 5 exactly, where CVODE stops,
    // and the steps executed its event although the caller asked for the state before the
    // events of the end (sbmlsim folds a change at 5 with that state, so the change read the
    // state after the event and the event did not fire after the change); as the output of
    // times, for both initial values of the trigger
    for initial_value in [false, true] {
        let mut event = TestEvent::new("at_five", |t, _, _| t >= 5.0, vec![|t, _, _| t - 5.0]);
        event.initial_value = initial_value;
        event.assignments = vec![(X, |_, _, p| p[0] + 10.0)];
        let model = ramp(vec![event]);
        for output in [Output::IntegratorSteps, Output::Times(vec![0.0, 2.5, 5.0])] {
            let last = |before_events: bool| {
                let mut req = request(0.0, 5.0, output.clone(), 1);
                req.selections = vec!["time".into(), "y".into(), "x".into()];
                req.before_events = before_events;
                let result = run(&model, &req);
                let x = column(&result, "x");
                assert!(x[..x.len() - 1].iter().all(|x| *x == 0.0), "{x:?}");
                (
                    *column(&result, "time").last().unwrap(),
                    *x.last().unwrap(),
                    *column(&result, "y").last().unwrap(),
                )
            };
            let (time, x, y) = last(true);
            assert_eq!((time, x), (5.0, 0.0), "{output:?} {initial_value}");
            assert!((y - 5.0).abs() < 1e-7, "{y}");
            assert_eq!(last(false).1, 10.0, "{output:?} {initial_value}");
        }
    }
}

/// `x' = k (target - x)`, which relaxes to `target`, with the event
/// `x >= 3: target = target + 10`, which executes once on the way there.
fn relaxation() -> EventModel {
    let mut event = TestEvent::new("raise", |_, y, _| y[0] >= 3.0, vec![|_, y, _| y[0] - 3.0]);
    event.initial_value = false;
    event.assignments = vec![(Target::Param(1), |_, _, p| p[1] + 10.0)];
    EventModel {
        states: vec![("x", 0.0)],
        parameters: vec![("k", 0.5), ("target", 7.0)],
        rhs: |_, y, p, ydot| ydot[0] = p[0] * (p[1] - y[0]),
        events: vec![event],
        discontinuities: vec![],
    }
}

/// The settings of a steady state after the end.
fn after_the_end() -> sbmlsim_abi::SteadyStateAfter {
    sbmlsim_abi::SteadyStateAfter {
        from: 0.0,
        absolute_tolerance: 1e-10,
        relative_tolerance: 1e-8,
        sensitivity_relative_tolerance: None,
        max_time: 1e6,
    }
}

#[test]
fn a_steady_state_after_the_end_is_the_last_row_of_the_output_at_the_time_inf() {
    let model = relaxation();
    let mut req = request(0.0, 2.0, Output::Times(vec![0.0, 1.0, 2.0]), 1);
    req.selections = vec!["time".into(), "x".into(), "target".into()];
    req.steady_state_after = Some(after_the_end());
    let result = run(&model, &req);
    let time = column(&result, "time");
    let x = column(&result, "x");
    // the three rows of the timecourse and the row of the steady state after them
    assert_eq!(time.len(), 4);
    assert_eq!(time[..3], [0.0, 1.0, 2.0]);
    assert_eq!(time[3], f64::INFINITY);
    // the event executed on the way to the steady state, which is `target` there
    assert!((x[3] - 17.0).abs() < 1e-6, "{x:?}");
    assert_eq!(*column(&result, "target").last().unwrap(), 17.0);
}

#[test]
fn a_steady_state_after_the_end_does_not_execute_the_events_of_the_timecourse_again() {
    // the event raises `target` by 10 once; the state carried into the steady state has its
    // trigger true, so an engine which started from the initial state would raise it twice
    let model = relaxation();
    let steady_state_of = |end: f64| {
        let mut req = request(0.0, end, Output::Times(vec![0.0, end]), 1);
        req.selections = vec!["time".into(), "target".into()];
        req.steady_state_after = Some(after_the_end());
        *column(&run(&model, &req), "target").last().unwrap()
    };
    // a timecourse which is over before the event, and one which is over after it
    assert_eq!(steady_state_of(0.5), 17.0);
    assert_eq!(steady_state_of(20.0), 17.0);
}

#[test]
fn a_steady_state_after_the_end_of_a_model_without_events_continues_from_the_end() {
    let model = EventModel {
        states: vec![("x", 0.0)],
        parameters: vec![("k", 0.5), ("target", 7.0)],
        rhs: |_, y, p, ydot| ydot[0] = p[0] * (p[1] - y[0]),
        events: vec![],
        discontinuities: vec![],
    };
    let mut req = request(0.0, 1.0, Output::Times(vec![0.0, 1.0]), 1);
    req.selections = vec!["time".into(), "x".into()];
    req.steady_state_after = Some(after_the_end());
    let result = run(&model, &req);
    let x = column(&result, "x");
    assert_eq!(x.len(), 3);
    assert!((x[2] - 7.0).abs() < 1e-6, "{x:?}");
    assert_eq!(*column(&result, "time").last().unwrap(), f64::INFINITY);
}

#[test]
fn a_steady_state_after_an_end_at_the_start_is_reached_from_the_initial_state() {
    // a request of a single time and a steady state after it, a measurement of PEtab at `inf`
    // without an experiment: the single time reads the initial state and the steady state
    // follows it, of a model without events and with them
    let relaxing = EventModel {
        states: vec![("x", 0.0)],
        parameters: vec![("k", 0.5), ("target", 7.0)],
        rhs: |_, y, p, ydot| ydot[0] = p[0] * (p[1] - y[0]),
        events: vec![],
        discontinuities: vec![],
    };
    for (model, steady) in [(relaxing, 7.0), (relaxation(), 17.0)] {
        let mut req = request(0.0, 0.0, Output::Times(vec![0.0]), 1);
        req.selections = vec!["time".into(), "x".into()];
        req.steady_state_after = Some(after_the_end());
        let result = run(&model, &req);
        assert_eq!(column(&result, "time"), [0.0, f64::INFINITY]);
        let x = column(&result, "x");
        assert_eq!(x[0], 0.0);
        assert!((x[1] - steady).abs() < 1e-6, "{x:?}");
    }
}

#[test]
fn a_steady_state_after_the_end_of_a_model_without_events_starts_from_the_state_of_the_end() {
    // `x' = exp(-t)`: the steady state integrates from its `from` 0 again, so it is the state
    // of the end plus 1, `(1 - exp(-1)) + 1`; one which started from the initial state would
    // be 1
    let model = EventModel {
        states: vec![("x", 0.0)],
        parameters: vec![],
        rhs: |t, _, _, ydot| ydot[0] = (-t).exp(),
        events: vec![],
        discontinuities: vec![],
    };
    let mut req = request(0.0, 1.0, Output::Times(vec![0.0, 1.0]), 1);
    req.selections = vec!["time".into(), "x".into()];
    req.steady_state_after = Some(after_the_end());
    let x = column(&run(&model, &req), "x");
    let end = 1.0 - (-1.0f64).exp();
    assert!((x[1] - end).abs() < 1e-9, "{x:?}");
    assert!((x[2] - (end + 1.0)).abs() < 1e-6, "{x:?}");
}

#[test]
fn a_steady_state_after_the_end_which_is_not_reached_is_an_error() {
    let model = EventModel {
        states: vec![("x", 0.0)],
        parameters: vec![("k", 1.0)],
        rhs: |_, _, p, ydot| ydot[0] = p[0],
        events: vec![],
        discontinuities: vec![],
    };
    let mut req = request(0.0, 1.0, Output::Times(vec![0.0, 1.0]), 1);
    req.steady_state_after = Some(sbmlsim_abi::SteadyStateAfter {
        max_time: 10.0,
        ..after_the_end()
    });
    match simulate(&model, &model.description(), &req) {
        Err(EngineError::Integration { flag, message, .. }) => {
            assert_eq!(flag, sbmlsim_engine::STEADY_STATE_FLAG);
            assert!(
                message.contains("did not reach a steady state"),
                "{message}"
            );
        }
        other => panic!("{other:?}"),
    }
}

/// Runs `run` on a thread and gives its result, or panics when it does not answer within
/// `seconds`: a run which never ends fails the test instead of hanging the suite. wasm32-wasip1
/// has no threads: there `run` runs in place, bounded by the guards of the engine.
fn bounded<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static, seconds: u64) -> T {
    if cfg!(target_arch = "wasm32") {
        return run();
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(run());
    });
    receiver
        .recv_timeout(std::time::Duration::from_secs(seconds))
        .unwrap_or_else(|_| panic!("the simulation did not end within {seconds} s"))
}

thread_local! {
    /// The earliest time at which [`subnormal_roots`] evaluated its root function.
    static EARLIEST: std::cell::Cell<f64> = const { std::cell::Cell::new(f64::INFINITY) };
}

/// `y' = -1` from `1e-15` and the root function `1e-307 y` of a discontinuity, whose values in
/// the first step are below the smallest normal double; [`EARLIEST`] records where it is
/// evaluated.
fn subnormal_roots() -> EventModel {
    EventModel {
        states: vec![("y", 1e-15)],
        parameters: vec![],
        rhs: |_, _, _, ydot| ydot[0] = -1.0,
        events: vec![],
        discontinuities: vec![|t, y, _| {
            EARLIEST.with(|earliest| earliest.set(earliest.get().min(t)));
            1e-307 * y[0]
        }],
    }
}

#[test]
fn a_root_function_of_subnormal_values_is_located_within_the_step() {
    // the secant of the root finding of SUNDIALS, `(thi - tlo) * ghi / (ghi - alph * glo)`,
    // multiplied the width of its bracket by a value of the root function first: the product
    // underflowed into the subnormal doubles, lost its precision and put the next guess before
    // the start of the step, where the interpolation of the state failed and the root function
    // saw a stale state. Here the zero was located before the start of the simulation, 10, and
    // the steps of the integrator went back in time; in the machine perfusion model of
    // pkdb_models at a pump flow of 0 (the oxygen of the perfusate held at zero, the root
    // function `0 - x / V` in its rounding noise) CVODE returned that root again at every
    // call, without a step, and the simulation never ended
    for output in [
        Output::Times((0..=10).map(|k| 10.0 + f64::from(k)).collect()),
        Output::IntegratorSteps,
    ] {
        let mut req = request(10.0, 20.0, output.clone(), 1);
        req.settings.initial_time_step = 4e-5;
        let (result, earliest) = bounded(
            move || {
                EARLIEST.with(|earliest| earliest.set(f64::INFINITY));
                let model = subnormal_roots();
                let result = simulate(&model, &model.description(), &req);
                (result, EARLIEST.with(std::cell::Cell::get))
            },
            20,
        );
        let result = result.unwrap();
        assert!(earliest >= 10.0, "{output:?}: evaluated at {earliest}");
        let time = column(&result, "time");
        assert!(
            time.windows(2).all(|w| w[0] <= w[1]),
            "{output:?}: {time:?}"
        );
        assert!(time[0] == 10.0 && time[time.len() - 1] == 20.0, "{time:?}");
        let y = column(&result, "y");
        assert!(
            (y[y.len() - 1] - (1e-15 - 10.0)).abs() < 1e-8,
            "{output:?}: {y:?}"
        );
    }
}

#[test]
fn an_output_of_many_times_inside_one_step_is_no_stall() {
    // `y' = 0` with a root function of a discontinuity: the steps grow without bound, and every
    // call of CVODE for an output time inside the last step evaluates the root functions once
    // without a step; the bound of the evaluations without a step counts those of one call, so
    // 200001 output times are no stall
    let model = EventModel {
        states: vec![("y", 0.0)],
        parameters: vec![],
        rhs: |_, _, _, ydot| ydot[0] = 0.0,
        events: vec![],
        discontinuities: vec![|_, y, _| y[0] - 1.0],
    };
    let n = 200_001;
    let times = (0..n)
        .map(|k| 1000.0 * f64::from(k) / f64::from(n - 1))
        .collect();
    let mut req = request(0.0, 1000.0, Output::Times(times), 1);
    req.settings = IntegratorSettings::default();
    let result = bounded(move || simulate(&model, &model.description(), &req), 60).unwrap();
    assert_eq!(result.n_rows, n as usize);
    assert!(column(&result, "y").iter().all(|y| *y == 0.0));
}

/// `y' = -1` from 1 and root functions of discontinuities: `y - 1/2`, which CVODE starts again
/// at, and four `max(y - c, 0)`, which reach zero `1e-10` apart after it, each within the first
/// step after a restart (of the initial time step `1e-10`), and stay at zero, as the state of a
/// guard `x <= 0` which underflows to zero.
fn zeros_which_stay() -> EventModel {
    EventModel {
        states: vec![("y", 1.0)],
        parameters: vec![],
        rhs: |_, _, _, ydot| ydot[0] = -1.0,
        events: vec![],
        discontinuities: vec![
            |_, y, _| y[0] - 0.5,
            |_, y, _| (y[0] - (0.5 - 0.5e-10)).max(0.0),
            |_, y, _| (y[0] - (0.5 - 1.5e-10)).max(0.0),
            |_, y, _| (y[0] - (0.5 - 2.5e-10)).max(0.0),
            |_, y, _| (y[0] - (0.5 - 3.5e-10)).max(0.0),
        ],
    }
}

#[test]
fn a_root_function_which_stays_at_zero_after_a_root_without_a_restart_is_no_error() {
    // libroadrunner's guard does not start CVODE again at the third root close (within the
    // relative tolerance as a distance in time) to the last applied one: CVODE goes on from that
    // root, and a root function which is zero there and just after it (`cvRcheck2`) made it
    // refuse to go on, "Root found at and very near t" (`CV_ILL_INPUT`). In the machine
    // perfusion model of pkdb_models at a pump flow of 0 the oxygen of the cells of the zones
    // underflows to zero in rounding noise, and the root functions of their guards `o2 <= 0`
    // reach zero again and again close together. Started again at such a root, CVODE sets a
    // root function which stays at zero inactive (`cvRcheck1`) and goes on.
    for output in [
        Output::Times((0..=4).map(|k| f64::from(k) / 4.0).collect()),
        Output::IntegratorSteps,
    ] {
        let mut req = request(0.0, 1.0, output.clone(), 1);
        req.settings.relative_tolerance = 1e-6;
        req.settings.initial_time_step = 1e-10;
        let result = bounded(
            move || {
                let model = zeros_which_stay();
                simulate(&model, &model.description(), &req)
            },
            20,
        )
        .unwrap_or_else(|error| panic!("{output:?}: {error}"));
        let time = column(&result, "time");
        assert!(time[time.len() - 1] == 1.0, "{output:?}: {time:?}");
        let y = column(&result, "y");
        assert!(y[y.len() - 1].abs() < 1e-8, "{output:?}: {y:?}");
    }
}
