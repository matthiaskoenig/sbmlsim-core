//! The segments between the changes which are too short for CVODE, and the rows of the steps of
//! the integrator within the resolution of the time before the end of a segment.

use sbmlsim_abi::{
    Change, IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest, SimulationResult,
    Tolerance,
};
use sbmlsim_engine::model::{EventModel, Target, TestEvent};
use sbmlsim_engine::simulate;

/// A request from `start` to `end` of the output, every selection, tight tolerances.
fn request(start: f64, end: f64, output: Output) -> SimulationRequest {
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
            absolute_tolerance: Tolerance::Scalar(1e-12),
            ..IntegratorSettings::default()
        },
        seed: Some(0),
    }
}

fn change(time: f64, values: &[(&str, f64)]) -> Change {
    Change {
        time,
        values: values.iter().map(|(id, v)| (id.to_string(), *v)).collect(),
        increments: Vec::new(),
        forms: Vec::new(),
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

/// `t` moved by `ulps` units in the last place, up for a positive count.
fn ulps(t: f64, ulps: i32) -> f64 {
    (0..ulps.abs()).fold(t, |t, _| if ulps > 0 { t.next_up() } else { t.next_down() })
}

/// The dose model of sbmlsim's tests of the executor: `A' = -k A`, `A(0) = 1`, and the dose
/// `time >= te: A = A + 10, Y = Y + 1`.
fn dose() -> EventModel {
    let mut event = TestEvent::new("dose", |t, _, p| t >= p[0], vec![|t, _, p| t - p[0]]);
    event.assignments = vec![
        (Target::State(0), |_, y, _| y[0] + 10.0),
        (Target::Param(2), |_, _, p| p[2] + 1.0),
    ];
    EventModel {
        states: vec![("A", 1.0)],
        parameters: vec![("te", 0.0), ("k", 0.5), ("Y", 0.0)],
        rhs: |_, y, p, ydot| ydot[0] = -p[1] * y[0],
        events: vec![event],
        discontinuities: vec![],
    }
}

fn run(model: &EventModel, req: &SimulationRequest) -> SimulationResult {
    simulate(model, &model.description(), req)
        .unwrap_or_else(|err| panic!("{err} for {:?}", req.changes))
}

/// The two outputs of a simulation from `start` to `end`: the steps of the integrator and the
/// times `times`.
fn outputs(times: Vec<f64>) -> [Output; 2] {
    [Output::IntegratorSteps, Output::Times(times)]
}

#[test]
fn a_dose_at_two_changes_a_few_units_in_the_last_place_apart_at_0() {
    // sbmlsim-core#217: the segment between the changes at 0 and a few units in the last place
    // after it is a subnormal time long, which CVODE does not integrate (`tstop = 4.9e-324 is
    // behind current t = 0`); it is not integrated, its state is the one at its start, and the
    // dose at 0, between the changes or at the second one fires once
    let model = dose();
    for n in [1, 3, 9] {
        let c2 = ulps(0.0, n);
        for te in [0.0, ulps(0.0, 1), c2] {
            for output in outputs(vec![-1.0, 0.0, 1.0]) {
                let mut req = request(-1.0, 1.0, output);
                req.preinit = vec![("te".to_string(), te)];
                req.changes = vec![change(0.0, &[("A", 2.0)]), change(c2, &[("k", 0.2)])];
                let result = run(&model, &req);
                let (time, a, y) = (
                    column(&result, "time"),
                    column(&result, "A"),
                    column(&result, "Y"),
                );
                assert!(time.windows(2).all(|w| w[0] <= w[1]), "{time:?}");
                assert_eq!(*time.last().unwrap(), 1.0);
                assert_eq!(*y.last().unwrap(), 1.0, "te {te} ulps {n}");
                let expected = 12.0 * (-0.2f64 * (1.0 - c2)).exp();
                let a = *a.last().unwrap();
                assert!((a - expected).abs() < 1e-7 * expected, "{a} {expected}");
            }
        }
    }
}

#[test]
fn a_change_a_few_units_in_the_last_place_before_the_end() {
    // sbmlsim-core#217: a change a few units in the last place before the end 0 left a segment
    // of a subnormal length, which CVODE failed on (`tstop = 0 is behind current t = -4.4e-323`),
    // and before the end 2 the steps of the integrator ended at the change without a row at the
    // end; the segment is not integrated, the last row is at the end, a dose before the change
    // fires before it, a dose at the change or at the end after it
    let model = dose();
    for end in [0.0, 2.0] {
        let start = end - 2.0;
        for n in [1, 2, 4, 9] {
            let c = ulps(end, -n);
            for (te, dosed) in [(start + 1.0, false), (c, true), (end, true)] {
                for output in outputs(vec![start, start + 1.0, end]) {
                    let mut req = request(start, end, output.clone());
                    req.preinit = vec![("te".to_string(), te)];
                    req.changes = vec![change(c, &[("A", 0.0)])];
                    let result = run(&model, &req);
                    let (time, a, y) = (
                        column(&result, "time"),
                        column(&result, "A"),
                        column(&result, "Y"),
                    );
                    let case = format!("end {end} ulps {n} te {te} {output:?}: {time:?} {a:?}");
                    assert_eq!(*time.last().unwrap(), end, "{case}");
                    assert!(time.windows(2).all(|w| w[0] <= w[1]), "{case}");
                    assert_eq!(*y.last().unwrap(), 1.0, "{case}");
                    let expected = if dosed { 10.0 } else { 0.0 };
                    assert!((a.last().unwrap() - expected).abs() < 1e-12, "{case}");
                }
            }
        }
    }
}

/// `X' = k`, `X(0) = 0`, with the event `time >= te: X = 0, Y = Y + 1`.
fn late(te: f64) -> EventModel {
    let mut event = TestEvent::new("late", |t, _, p| t >= p[2], vec![|t, _, p| t - p[2]]);
    event.assignments = vec![
        (Target::State(0), |_, _, _| 0.0),
        (Target::Param(1), |_, _, p| p[1] + 1.0),
    ];
    EventModel {
        states: vec![("X", 0.0)],
        parameters: vec![("k", 1.0), ("Y", 0.0), ("te", te)],
        rhs: |_, _, p, ydot| ydot[0] = p[0],
        events: vec![event],
        discontinuities: vec![],
    }
}

#[test]
fn an_event_within_the_resolution_before_the_end_is_in_the_chain_at_it() {
    // sbmlsim-core#218: an event closer to the end than the resolution of the time (1e-9 of the
    // magnitude of the times) is in the chain at the end: the steps of the integrator have no
    // row of it before the end, the rows at the end (also the one before a change at the end)
    // are the state after it, as sbmlsim's `grid_weights` sees the end
    for delta in [1e-9, 2e-9] {
        let model = late(2.5 - delta);
        for at_end in [false, true] {
            let mut req = request(0.0, 2.5, Output::IntegratorSteps);
            if at_end {
                req.changes = vec![change(2.5, &[("k", 2.0)])];
            }
            let result = run(&model, &req);
            let (time, x, y) = (
                column(&result, "time"),
                column(&result, "X"),
                column(&result, "Y"),
            );
            let near: Vec<usize> = (0..time.len()).filter(|i| time[*i] > 2.5 - 1e-6).collect();
            let expected = if at_end { vec![2.5, 2.5] } else { vec![2.5] };
            let rows: Vec<f64> = near.iter().map(|i| time[*i]).collect();
            assert_eq!(rows, expected, "delta {delta} change {at_end}: {time:?}");
            for i in near {
                assert!((x[i] - delta).abs() < 1e-3 * delta, "{} {delta}", x[i]);
                assert_eq!(y[i], 1.0);
            }
        }
    }
}

#[test]
fn an_event_more_than_the_resolution_before_the_end_has_its_rows() {
    // the rows of an event before the resolution of the end stay: the state before and after
    // it at its time
    let model = late(2.5 - 1e-7);
    let result = run(&model, &request(0.0, 2.5, Output::IntegratorSteps));
    let time = column(&result, "time");
    let at: Vec<usize> = (0..time.len()).filter(|i| time[*i] == 2.5 - 1e-7).collect();
    assert_eq!(at.len(), 2, "{time:?}");
    let y = column(&result, "Y");
    assert_eq!((y[at[0]], y[at[1]]), (0.0, 1.0));
    assert_eq!(*time.last().unwrap(), 2.5);
}

#[test]
fn a_segment_near_0_is_integrated_from_the_shortest_distance_cvode_integrates() {
    // CVODE integrates a distance from 0 down to about 1e-161 and fails below, where the
    // product of the distance and its first step underflows; the engine integrates from 1e-145
    // on and holds the state of a shorter segment, so the dose between the two changes fires
    // once and the decay after the second one starts at it
    let model = dose();
    for d in [
        1e-20,
        1e-100,
        1e-140,
        1e-145,
        1e-150,
        1e-200,
        4.0 * f64::MIN_POSITIVE,
    ] {
        for output in outputs(vec![-1.0, 0.0, d, 1.0]) {
            let mut req = request(-1.0, 1.0, output.clone());
            req.preinit = vec![("te".to_string(), d)];
            req.changes = vec![change(0.0, &[("A", 2.0)]), change(d, &[("k", 0.2)])];
            let result = run(&model, &req);
            let (a, y) = (column(&result, "A"), column(&result, "Y"));
            assert_eq!(*y.last().unwrap(), 1.0, "{d} {output:?}");
            let expected = 12.0 * (-0.2f64 * (1.0 - d)).exp();
            let a = *a.last().unwrap();
            assert!((a - expected).abs() < 1e-7 * expected, "{d} {a} {expected}");
        }
    }
}

#[test]
fn the_last_row_of_the_steps_is_at_the_end_after_a_root_just_before_it() {
    // a root CVODE locates one or two units in the last place before the end is at the end: the
    // rows of the end, the state before and after its event, carry the time of the end
    for end in [2.5, 1e6, -3.0] {
        for n in [1, 2] {
            let te = ulps(end, -n);
            let model = late(te);
            let result = run(&model, &request(end - 2.5, end, Output::IntegratorSteps));
            let (time, y) = (column(&result, "time"), column(&result, "Y"));
            assert_eq!(*time.last().unwrap(), end, "{end} {n}: {time:?}");
            assert_eq!(*y.last().unwrap(), 1.0, "{end} {n}");
            assert!(time.windows(2).all(|w| w[0] <= w[1]), "{time:?}");
        }
    }
}

#[test]
fn an_event_within_the_resolution_before_a_change_is_in_the_chain_at_it() {
    // the chain at a change in the middle of a simulation, from 0, from a negative start and at
    // an offset of the times, where the resolution is 1e-9 of the magnitude of the times (1e-3
    // from 1e6): the steps have no row of the event before the change, the row before the
    // change is the state after the event
    for (start, change_at, end) in [
        (0.0f64, 1.5, 2.5f64),
        (-4.0, -1.0, 0.5),
        (1e6, 1e6 + 1.5, 1e6 + 2.5),
    ] {
        let resolution = 1e-9 * f64::max(start.abs().max(end.abs()), end - start);
        let te = change_at - 0.5 * resolution;
        let mut model = late(te);
        model.states[0].1 = start;
        let mut req = request(start, end, Output::IntegratorSteps);
        req.changes = vec![change(change_at, &[("k", 2.0)])];
        let result = run(&model, &req);
        let (time, y) = (column(&result, "time"), column(&result, "Y"));
        let near: Vec<usize> = (0..time.len())
            .filter(|i| time[*i] > change_at - resolution && time[*i] <= change_at)
            .collect();
        let rows: Vec<f64> = near.iter().map(|i| time[*i]).collect();
        assert_eq!(rows, [change_at, change_at], "{start}: {time:?}");
        assert!(near.iter().all(|i| y[*i] == 1.0), "{start}: {y:?}");
        assert_eq!(*time.last().unwrap(), end);
    }
}

#[test]
fn the_rows_left_out_of_the_chain_leave_out_their_local_errors() {
    // the local errors are one row per row of the result also where rows of the chain at the
    // end were left out
    let model = late(2.5 - 1e-9);
    let mut req = request(0.0, 2.5, Output::IntegratorSteps);
    req.local_errors = true;
    let result = run(&model, &req);
    let errors = result.local_errors.as_ref().expect("local errors");
    let n = errors.states.len();
    assert_eq!(errors.errors.len(), result.n_rows * n);
    assert_eq!(errors.weights.len(), result.n_rows * n);
    let time = column(&result, "time");
    assert!(
        time.iter().all(|t| *t <= 2.5 - 2.5e-9 || *t == 2.5),
        "{time:?}"
    );
}

#[test]
fn before_events_after_a_change_too_close_to_the_end_executes_no_event_of_the_end() {
    // a change one or two units in the last place before the end is at the end for the events
    // of the end: with `before_events` the state at the end is the one before them in both
    // outputs (the steps executed the events right after such a change, the times did not)
    let model = dose();
    let strict = {
        let mut event = TestEvent::new("dose", |t, _, p| t > p[0], vec![|t, _, p| t - p[0]]);
        event.assignments = model.events[0].assignments.clone();
        EventModel {
            events: vec![event],
            ..dose()
        }
    };
    for end in [2.0, 0.0] {
        for n in [1, 2] {
            let c = ulps(end, -n);
            for (model, te) in [(&model, end), (&strict, c)] {
                let mut last = Vec::new();
                for output in outputs(vec![end - 2.0, end - 1.0, end]) {
                    let mut req = request(end - 2.0, end, output.clone());
                    req.before_events = true;
                    req.preinit = vec![("te".to_string(), te)];
                    req.changes = vec![change(c, &[("A", 0.0)])];
                    let result = run(model, &req);
                    let (time, a, y) = (
                        column(&result, "time"),
                        column(&result, "A"),
                        column(&result, "Y"),
                    );
                    let case = format!("end {end} ulps {n} te {te} {output:?}: {time:?}");
                    assert_eq!(*time.last().unwrap(), end, "{case}");
                    assert_eq!(
                        (*a.last().unwrap(), *y.last().unwrap()),
                        (0.0, 0.0),
                        "{case}"
                    );
                    last.push(*a.last().unwrap());
                }
                assert_eq!(last[0], last[1]);
            }
        }
    }
}
