//! The forward sensitivities of a simulation: the states, the selections which are no state
//! and the initial values, against the closed form of the decay model.
//!
//! `y' = -k y` with `y(0) = y0` is `y(t) = y0 exp(-k t)`, so
//!
//! - `dy/dk = -t y0 exp(-k t)`, the sensitivity of a state of a parameter of the right hand
//!   side,
//! - `dy/dy0 = exp(-k t)`, which is carried by the initial values of the sensitivities and not
//!   by their right hand side,
//! - `d t_half/dk = -ln(2) / k^2`, the sensitivity of a selection which is no state at all
//!   (`t_half = ln(2) / k` is a constant of the model behind its parameters), and
//!   `d t_half/dy0 = 0`.

use sbmlsim_abi::{
    IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest, SimulationResult,
};
use sbmlsim_engine::model::{Decay, Derived, EventModel, Fun, Target, TestEvent};
use sbmlsim_engine::{Engine, EngineError, simulate};

/// The rate of the data and the initial value of `y`.
const K: f64 = 0.3;

/// A request of the decay model with the sensitivities of the given targets.
fn request(sensitivities: &[&str], stiff: bool) -> SimulationRequest {
    SimulationRequest {
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 10.0,
        output: Output::Uniform { steps: 10 },
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: vec!["time".to_string(), "y".to_string(), "t_half".to_string()],
        settings: IntegratorSettings {
            relative_tolerance: 1e-10,
            stiff,
            ..IntegratorSettings::default()
        },
        seed: Some(0),
        sensitivities: sensitivities.iter().map(|s| (*s).to_string()).collect(),
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
    }
}

/// Simulates the decay model with the rate `K`.
fn decay(request: &SimulationRequest) -> Result<SimulationResult, EngineError> {
    let model = Decay { k: K };
    simulate(&model, &model.description(), request)
}

/// The sensitivity of the column `column` of the row `row` to the parameter `parameter`.
fn sensitivity(result: &SimulationResult, row: usize, column: &str, parameter: usize) -> f64 {
    let sensitivities = result
        .sensitivities
        .as_ref()
        .expect("the result has no sensitivities");
    let at = result
        .columns
        .iter()
        .position(|name| name == column)
        .unwrap_or_else(|| panic!("no column {column}"));
    let k = sensitivities.parameters.len();
    sensitivities.values[(row * result.columns.len() + at) * k + parameter]
}

/// The time of a row.
fn time(result: &SimulationResult, row: usize) -> f64 {
    result.values[row * result.columns.len()]
}

#[test]
fn the_sensitivities_of_a_state_are_the_ones_of_the_solution() {
    let result = decay(&request(&["k", "y"], true)).unwrap();

    let sensitivities = result.sensitivities.as_ref().unwrap();
    assert_eq!(sensitivities.parameters, ["k", "y"]);
    assert_eq!(
        sensitivities.values.len(),
        result.n_rows * result.columns.len() * 2
    );
    for row in 0..result.n_rows {
        let t = time(&result, row);
        let decay = (-K * t).exp();
        let (of_k, of_y0) = (
            sensitivity(&result, row, "y", 0),
            sensitivity(&result, row, "y", 1),
        );
        assert!(
            (of_k - (-t * decay)).abs() < 1e-6 * (t * decay).max(1e-3),
            "t = {t}: dy/dk is {of_k} and not {}",
            -t * decay
        );
        assert!(
            (of_y0 - decay).abs() < 1e-6 * decay.max(1e-3),
            "t = {t}: dy/dy0 is {of_y0} and not {decay}"
        );
    }
    // the time of a row is no function of a parameter
    for row in 0..result.n_rows {
        assert_eq!(sensitivity(&result, row, "time", 0), 0.0);
        assert_eq!(sensitivity(&result, row, "time", 1), 0.0);
    }
}

#[test]
fn the_sensitivity_of_a_selection_which_is_no_state_is_the_one_of_its_value() {
    let result = decay(&request(&["k", "y"], true)).unwrap();

    // `t_half = ln(2) / k` is a constant of the model, so its sensitivity is the same in
    // every row and the one of the initial value of `y` is nothing
    let wanted = -2f64.ln() / (K * K);
    for row in 0..result.n_rows {
        let of_k = sensitivity(&result, row, "t_half", 0);
        assert!(
            (of_k / wanted - 1.0).abs() < 1e-5,
            "row {row}: d t_half/dk is {of_k} and not {wanted}"
        );
        assert_eq!(sensitivity(&result, row, "t_half", 1), 0.0);
    }
}

#[test]
fn the_sensitivities_of_a_run_which_is_not_stiff_are_the_same_ones() {
    let stiff = decay(&request(&["k"], true)).unwrap();
    let adams = decay(&request(&["k"], false)).unwrap();

    for row in 0..stiff.n_rows {
        let (one, two) = (
            sensitivity(&stiff, row, "y", 0),
            sensitivity(&adams, row, "y", 0),
        );
        assert!(
            (one - two).abs() < 1e-6 * one.abs().max(1e-3),
            "row {row}: the stiff run says {one} and the non-stiff one {two}"
        );
    }
}

#[test]
fn a_run_without_sensitivities_has_no_table_of_them() {
    let result = decay(&request(&[], true)).unwrap();

    assert!(result.sensitivities.is_none());
}

#[test]
fn a_sensitivity_of_a_target_the_model_has_not_is_refused() {
    let refusal = decay(&request(&["clearance"], true)).unwrap_err();

    let message = refusal.to_string();
    assert!(message.contains("clearance"), "{message}");
}

#[test]
fn a_sensitivity_of_a_value_which_cannot_be_set_is_refused() {
    // `t_half` is a constant behind the parameters of the model, which a request cannot set,
    // so a sensitivity of it is no sensitivity of the model
    let refusal = decay(&request(&["t_half"], true)).unwrap_err();

    let message = refusal.to_string();
    assert!(message.contains("t_half"), "{message}");
}

#[test]
fn a_sensitivity_of_the_same_target_twice_is_refused() {
    let refusal = decay(&request(&["k", "k"], true)).unwrap_err();

    let message = refusal.to_string();
    assert!(message.contains("k"), "{message}");
}

#[test]
fn a_sensitivity_of_a_concentration_is_refused() {
    let refusal = decay(&request(&["[y]"], true)).unwrap_err();

    let message = refusal.to_string();
    assert!(message.contains("[y]"), "{message}");
}

/// The time of the change of the tests of the changes, an output time of the request.
const AT: f64 = 5.0;

/// The decay model with a change at `AT`, with the sensitivities of `k` and of `y0`.
fn changed(change: sbmlsim_abi::Change, stiff: bool) -> SimulationResult {
    let mut request = request(&["k", "y"], stiff);
    request.changes = vec![change];
    decay(&request).unwrap()
}

/// A change at `AT` of the decay model.
fn change(
    values: &[(&str, f64)],
    increments: &[(&str, f64)],
    forms: Vec<sbmlsim_abi::Form>,
) -> sbmlsim_abi::Change {
    sbmlsim_abi::Change {
        time: AT,
        values: values
            .iter()
            .map(|(id, v)| ((*id).to_string(), *v))
            .collect(),
        increments: increments
            .iter()
            .map(|(id, v)| ((*id).to_string(), *v))
            .collect(),
        forms,
    }
}

/// Checks `dy/dk` and `dy/dy0` of every row against the closed form `expected(t, after)`,
/// `after` for a row after the change: the time of the change has two rows, the state before
/// the change and the one after it.
fn check(result: &SimulationResult, expected: impl Fn(f64, bool) -> (f64, f64)) {
    for row in 0..result.n_rows {
        let t = time(result, row);
        let after = t > AT || (t == AT && row > 0 && time(result, row - 1) == AT);
        let (of_k, of_y0) = expected(t, after);
        let (k, y0) = (
            sensitivity(result, row, "y", 0),
            sensitivity(result, row, "y", 1),
        );
        assert!(
            (k - of_k).abs() < 1e-6 * of_k.abs().max(1e-3),
            "t = {t}: dy/dk is {k} and not {of_k}"
        );
        assert!(
            (y0 - of_y0).abs() < 1e-6 * of_y0.abs().max(1e-3),
            "t = {t}: dy/dy0 is {y0} and not {of_y0}"
        );
    }
}

/// `dy/dk` and `dy/dy0` before the change, of `y = exp(-k t)`.
fn before(t: f64) -> (f64, f64) {
    let decay = (-K * t).exp();
    (-t * decay, decay)
}

#[test]
fn the_sensitivities_carry_a_dose_which_adds_to_a_state() {
    // a dose of 2 at `AT`: `y = (exp(-k AT) + 2) exp(-k (t - AT))` after it
    for stiff in [true, false] {
        let result = changed(change(&[], &[("y", 2.0)], Vec::new()), stiff);
        check(&result, |t, after| {
            if !after {
                return before(t);
            }
            let (at, after) = ((-K * AT).exp(), (-K * (t - AT)).exp());
            (-AT * at * after - (t - AT) * (at + 2.0) * after, at * after)
        });
    }
}

#[test]
fn a_state_a_change_sets_to_a_number_has_no_sensitivity_after_it() {
    // `y = 2 exp(-k (t - AT))` after the change, whatever `y0` was
    let result = changed(change(&[("y", 2.0)], &[], Vec::new()), true);
    check(&result, |t, after| {
        if !after {
            return before(t);
        }
        let after = (-K * (t - AT)).exp();
        (-(t - AT) * 2.0 * after, 0.0)
    });
}

#[test]
fn a_parameter_a_change_sets_is_no_longer_the_target_after_it() {
    // `k` is 0.6 after the change, so `y = exp(-k AT) exp(-0.6 (t - AT))` depends on the
    // start value of `k` through the state at the change alone
    let result = changed(change(&[("k", 0.6)], &[], Vec::new()), true);
    check(&result, |t, after| {
        if !after {
            return before(t);
        }
        let (at, after) = ((-K * AT).exp(), (-0.6 * (t - AT)).exp());
        (-AT * at * after, at * after)
    });
}

#[test]
fn the_sensitivities_carry_a_form_over_the_state() {
    // `y = 0.5 y + 1` at the change: `y = (0.5 exp(-k AT) + 1) exp(-k (t - AT))` after it
    let form = sbmlsim_abi::Form {
        target: "y".to_string(),
        constant: 1.0,
        terms: vec![("y".to_string(), 0.5)],
    };
    let result = changed(change(&[], &[], vec![form]), true);
    check(&result, |t, after| {
        if !after {
            return before(t);
        }
        let (at, after) = ((-K * AT).exp(), (-K * (t - AT)).exp());
        (
            -0.5 * AT * at * after - (t - AT) * (0.5 * at + 1.0) * after,
            0.5 * at * after,
        )
    });
}

#[test]
fn the_sensitivities_carry_a_change_at_the_start() {
    // a dose of 2 at the start: `y = 3 exp(-k t)`, whose derivative in `y0` stays the one of
    // the dose added to it
    let mut request = request(&["k", "y"], true);
    request.changes = vec![sbmlsim_abi::Change {
        time: 0.0,
        values: vec![],
        increments: vec![("y".to_string(), 2.0)],
        forms: Vec::new(),
    }];
    let result = decay(&request).unwrap();
    check(&result, |t, _| {
        let decay = (-K * t).exp();
        (-t * 3.0 * decay, decay)
    });
}

#[test]
fn the_sensitivities_are_integrated_through_the_steady_state_before_the_start() {
    // a criterion which the first horizon (one time unit from 0) satisfies: the run starts at
    // `y = exp(-k)`, so `y = exp(-k (1 + t))` and its derivatives carry the time of the
    // steady state as well; a dose after it is carried as the change it is
    let mut request = request(&["k", "y"], true);
    request.steady_state = Some(sbmlsim_abi::SteadyState {
        absolute_tolerance: 1.0,
        relative_tolerance: 0.0,
        ..sbmlsim_abi::SteadyState::default()
    });
    request.changes = vec![change(&[], &[("y", 2.0)], Vec::new())];
    let result = decay(&request).unwrap();
    check(&result, |t, after| {
        let s = 1.0 + t;
        if !after {
            let decay = (-K * s).exp();
            return (-s * decay, decay);
        }
        let (at, rest) = ((-K * (1.0 + AT)).exp(), (-K * (t - AT)).exp());
        (
            -(1.0 + AT) * at * rest - (t - AT) * (at + 2.0) * rest,
            at * rest,
        )
    });
}

/// A request of an [`EventModel`] from 0 to `end` in `steps` steps with the sensitivities of
/// `targets`, at tight tolerances.
fn event_request(targets: &[&str], end: f64, steps: u32) -> SimulationRequest {
    let mut request = request(targets, true);
    request.end = end;
    request.output = Output::Uniform { steps };
    request.selections = vec!["time".to_string(), "y".to_string()];
    request.settings.relative_tolerance = 1e-10;
    request.settings.absolute_tolerance = sbmlsim_abi::Tolerance::Scalar(1e-12);
    request
}

/// Checks the sensitivities of `y` of every row of a run against their closed form
/// `expected(t)`, one value per target, to `tolerance` of their magnitude.
fn check_events(result: &SimulationResult, expected: impl Fn(f64) -> Vec<f64>, tolerance: f64) {
    let rows = result.values.len() / result.columns.len();
    for row in 0..rows {
        let t = time(result, row);
        for (parameter, value) in expected(t).into_iter().enumerate() {
            let actual = sensitivity(result, row, "y", parameter);
            assert!(
                (actual - value).abs() <= tolerance * value.abs().max(1.0),
                "the sensitivity {parameter} at t = {t} is {actual}, not {value}"
            );
        }
    }
}

/// `y' = -a y` from `y = 1`, and an event at `time > T` which adds `d` to `y`:
/// `y = exp(-a t) + d exp(-a (t - T))` after `T`.
fn dose_at(delay: Option<Fun>) -> EventModel {
    let mut dose = TestEvent::new("dose", |t, _, p| t > p[1], vec![|t, _, p| t - p[1]]);
    dose.initial_value = false;
    dose.use_values_from_trigger_time = false;
    dose.delay = delay;
    dose.assignments = vec![(Target::State(0), |_, y, p| y[0] + p[2])];
    EventModel {
        states: vec![("y", 1.0)],
        parameters: vec![("a", 0.4), ("T", 2.3), ("d", 0.7), ("D", 1.3)],
        rhs: |_, y, p, ydot| ydot[0] = -p[0] * y[0],
        events: vec![dose],
        discontinuities: vec![],
    }
}

#[test]
fn the_sensitivities_carry_an_event_at_a_time_a_parameter_sets() {
    let model = dose_at(None);
    let result = simulate(
        &model,
        &model.description(),
        &event_request(&["a", "T", "d"], 6.0, 12),
    )
    .unwrap();
    let (a, big_t, d) = (0.4, 2.3, 0.7);
    check_events(
        &result,
        |t| {
            if t < big_t {
                vec![-t * (-a * t).exp(), 0.0, 0.0]
            } else {
                let after = (-a * (t - big_t)).exp();
                vec![
                    -t * (-a * t).exp() - d * (t - big_t) * after,
                    a * d * after,
                    after,
                ]
            }
        },
        1e-5,
    );
}

#[test]
fn the_sensitivities_carry_an_event_with_a_delay() {
    let model = dose_at(Some(|_, _, p| p[3]));
    let result = simulate(
        &model,
        &model.description(),
        &event_request(&["T", "D", "d"], 8.0, 16),
    )
    .unwrap();
    let (a, at, d) = (0.4, 2.3 + 1.3, 0.7);
    check_events(
        &result,
        |t| {
            if t < at {
                vec![0.0, 0.0, 0.0]
            } else {
                let after = (-a * (t - at)).exp();
                vec![a * d * after, a * d * after, after]
            }
        },
        1e-5,
    );
}

#[test]
fn the_sensitivities_carry_the_values_of_the_time_of_a_trigger() {
    // at `T` the value of `y` is taken, at `T + D` it is assigned: `y = exp(-a (t - D))`
    let mut hold = TestEvent::new("hold", |t, _, p| t > p[1], vec![|t, _, p| t - p[1]]);
    hold.initial_value = false;
    hold.delay = Some(|_, _, p| p[3]);
    hold.assignments = vec![(Target::State(0), |_, y, _| y[0])];
    let model = EventModel {
        events: vec![hold],
        ..dose_at(None)
    };
    let result = simulate(
        &model,
        &model.description(),
        &event_request(&["a", "T", "D"], 8.0, 16),
    )
    .unwrap();
    let (a, big_d, at) = (0.4, 1.3, 2.3 + 1.3);
    check_events(
        &result,
        |t| {
            if t < at {
                vec![-t * (-a * t).exp(), 0.0, 0.0]
            } else {
                let y = (-a * (t - big_d)).exp();
                vec![-(t - big_d) * y, 0.0, a * y]
            }
        },
        1e-5,
    );
}

#[test]
fn the_sensitivities_carry_events_whose_time_the_state_sets() {
    // `y` decays from 1 and is set to 1 again where it falls below `c`, at the multiples of
    // `τ = ln(1/c) / a`: `y = exp(-a (t - n τ))` after the `n`th event, so `dy/da = -t y` and
    // `dy/dc = -n y / c`
    let mut reset = TestEvent::new("reset", |_, y, p| y[0] < p[1], vec![|_, y, p| p[1] - y[0]]);
    reset.initial_value = false;
    reset.assignments = vec![(Target::State(0), |_, _, _| 1.0)];
    let model = EventModel {
        states: vec![("y", 1.0)],
        parameters: vec![("a", 0.5), ("c", 0.4)],
        rhs: |_, y, p, ydot| ydot[0] = -p[0] * y[0],
        events: vec![reset],
        discontinuities: vec![],
    };
    let result = simulate(
        &model,
        &model.description(),
        &event_request(&["a", "c"], 4.5, 9),
    )
    .unwrap();
    let (a, c) = (0.5_f64, 0.4_f64);
    let tau = (1.0 / c).ln() / a;
    check_events(
        &result,
        |t| {
            let n = (t / tau).floor();
            let y = (-a * (t - n * tau)).exp();
            vec![-t * y, -n * y / c]
        },
        1e-5,
    );
}

#[test]
fn the_sensitivities_carry_a_discontinuity_at_a_time_a_parameter_sets() {
    // `y' = k1` before `T` and `k2` after it: `y = k1 T + k2 (t - T)` after `T`
    let model = EventModel {
        states: vec![("y", 0.0)],
        parameters: vec![("k1", 2.0), ("k2", 0.5), ("T", 1.3)],
        rhs: |t, _, p, ydot| ydot[0] = if t < p[2] { p[0] } else { p[1] },
        events: vec![],
        discontinuities: vec![|t, _, p| p[2] - t],
    };
    let result = simulate(
        &model,
        &model.description(),
        &event_request(&["k1", "k2", "T"], 4.0, 8),
    )
    .unwrap();
    let (k1, k2, big_t) = (2.0, 0.5, 1.3);
    check_events(
        &result,
        |t| {
            if t < big_t {
                vec![t, 0.0, 0.0]
            } else {
                vec![big_t, t - big_t, k1 - k2]
            }
        },
        1e-5,
    );
}

#[test]
fn the_sensitivities_carry_a_discontinuity_whose_time_the_state_sets() {
    // `y' = k1` below `c` and `k2` above it from 0: at `τ = c / k1` the rate changes, and
    // `y = c + k2 (t - τ)` after it
    let model = EventModel {
        states: vec![("y", 0.0)],
        parameters: vec![("k1", 2.0), ("k2", 0.5), ("c", 1.1)],
        rhs: |_, y, p, ydot| ydot[0] = if y[0] < p[2] { p[0] } else { p[1] },
        events: vec![],
        discontinuities: vec![|_, y, p| p[2] - y[0]],
    };
    let result = simulate(
        &model,
        &model.description(),
        &event_request(&["k1", "k2", "c"], 3.0, 6),
    )
    .unwrap();
    let (k1, k2, c) = (2.0, 0.5, 1.1);
    let tau = c / k1;
    check_events(
        &result,
        |t| {
            if t <= tau {
                vec![t, 0.0, 0.0]
            } else {
                vec![k2 * c / (k1 * k1), t - tau, 1.0 - k2 / k1]
            }
        },
        1e-5,
    );
}

#[test]
fn the_steady_state_waits_for_its_sensitivities() {
    // `y' = k - a y` starts in its steady state `k / a`, which the criterion of the states
    // accepts at the end of the first horizon, where `dy/da = -k (1 - exp(-a t)) / a^2` is far
    // from its steady value `-k / a^2`
    let model = EventModel {
        states: vec![("y", 2.0)],
        parameters: vec![("k", 1.0), ("a", 0.5)],
        rhs: |_, y, p, ydot| ydot[0] = p[0] - p[1] * y[0],
        events: vec![],
        discontinuities: vec![],
    };
    let mut request = event_request(&["k", "a"], 1.0, 1);
    request.steady_state = Some(sbmlsim_abi::SteadyState {
        absolute_tolerance: 1e-8,
        relative_tolerance: 1e-6,
        ..sbmlsim_abi::SteadyState::default()
    });

    let result = simulate(&model, &model.description(), &request).unwrap();

    let (k, a) = (1.0_f64, 0.5_f64);
    for (parameter, expected) in [(0, 1.0 / a), (1, -k / (a * a))] {
        let actual = sensitivity(&result, 0, "y", parameter);
        assert!(
            (actual - expected).abs() <= 1e-5 * expected.abs(),
            "the sensitivity in {parameter} is {actual}, not {expected}"
        );
    }
}

#[test]
fn the_sensitivities_have_a_relative_tolerance_of_their_own() {
    // the model of `the_steady_state_waits_for_its_sensitivities`: with the relative tolerance
    // `1e-1` for the sensitivities the steady state stops while `dy/da` is still 6 % from its
    // steady value `-k / a^2`; without one the sensitivities take the relative tolerance of the
    // states, and reach it; a tolerance which is not a number is refused
    let model = EventModel {
        states: vec![("y", 2.0)],
        parameters: vec![("k", 1.0), ("a", 0.5)],
        rhs: |_, y, p, ydot| ydot[0] = p[0] - p[1] * y[0],
        events: vec![],
        discontinuities: vec![],
    };
    let (k, a) = (1.0_f64, 0.5_f64);
    let steady = -k / (a * a);
    let error = |tolerance: Option<f64>| {
        let mut request = event_request(&["k", "a"], 1.0, 1);
        request.steady_state = Some(sbmlsim_abi::SteadyState {
            sensitivity_relative_tolerance: tolerance,
            ..sbmlsim_abi::SteadyState::default()
        });
        simulate(&model, &model.description(), &request)
            .map(|result| (sensitivity(&result, 0, "y", 1) - steady).abs() / steady.abs())
    };
    let loose = error(Some(1e-1)).unwrap();
    assert!(loose > 1e-2, "{loose}");
    for tolerance in [None, Some(1e-6), Some(1e-10)] {
        let error = error(tolerance).unwrap();
        assert!(error < 1e-9, "{tolerance:?}: {error}");
    }
    assert!(matches!(
        error(Some(f64::NAN)),
        Err(EngineError::Request(_))
    ));
}

#[test]
fn the_sensitivities_carry_the_events_of_the_steady_state_before_the_start() {
    // `y' = k - a y` from 0 to its steady state `k / a`, and an event where `y` rises above
    // `c`, which adds its time `τ = -ln(1 - c a / k) / a` to `z`: the steady state keeps the
    // derivatives of the time of the event in `z`
    let mut crossing = TestEvent::new(
        "crossing",
        |_, y, p| y[0] > p[2],
        vec![|_, y, p| y[0] - p[2]],
    );
    crossing.initial_value = false;
    crossing.assignments = vec![(Target::State(1), |t, y, _| y[1] + t)];
    let model = EventModel {
        states: vec![("y", 0.0), ("z", 0.0)],
        parameters: vec![("k", 1.0), ("a", 0.5), ("c", 1.0)],
        rhs: |_, y, p, ydot| {
            ydot[0] = p[0] - p[1] * y[0];
            ydot[1] = 0.0;
        },
        events: vec![crossing],
        discontinuities: vec![],
    };
    let mut request = event_request(&["k", "a", "c"], 2.0, 2);
    request.selections.push("z".to_string());
    request.steady_state = Some(sbmlsim_abi::SteadyState {
        absolute_tolerance: 1e-12,
        relative_tolerance: 1e-10,
        ..sbmlsim_abi::SteadyState::default()
    });

    let result = simulate(&model, &model.description(), &request).unwrap();

    let (k, a, c) = (1.0_f64, 0.5_f64, 1.0_f64);
    let (y, z) = (
        [1.0 / a, -k / (a * a), 0.0],
        [
            -c / (k * (k - c * a)),
            (1.0 - c * a / k).ln() / (a * a) + c / (k * a * (1.0 - c * a / k)),
            1.0 / (k - c * a),
        ],
    );
    let rows = result.values.len() / result.columns.len();
    for row in 0..rows {
        for parameter in 0..3 {
            for (id, expected) in [("y", y[parameter]), ("z", z[parameter])] {
                let actual = sensitivity(&result, row, id, parameter);
                assert!(
                    (actual - expected).abs() <= 1e-5 * expected.abs().max(1.0),
                    "the sensitivity of {id} in {parameter} is {actual}, not {expected}"
                );
            }
        }
    }
}

#[test]
fn an_engine_runs_one_sensitivity_after_another() {
    // the memory of the integrator is kept across the simulations of an engine, and CVODES
    // keeps the user data of the sensitivities as it is when they are initialized: the
    // problem of the first simulation must not be the one of the second
    let model = Decay { k: K };
    let mut engine = Engine::new(Box::new(model), model.description()).unwrap();
    let request = request(&["k"], true);

    let first = engine.simulate(&request).unwrap();
    // the second one from a deeper stack, where the problem of the simulation is at another
    // address than the one of the first: a user data which is the problem of the simulation
    // which initialized the sensitivities points at nothing here
    let second = deeper(24, &mut || engine.simulate(&request).unwrap());

    let (first, second) = (first.sensitivities.unwrap(), second.sensitivities.unwrap());
    assert_eq!(
        first.values, second.values,
        "the second run of sensitivities on the engine"
    );
}

/// Runs `what` behind `frames` frames of the stack, each of them a page of its own, so that
/// what it calls does not reuse the stack of the call before it.
fn deeper<T>(frames: usize, what: &mut impl FnMut() -> T) -> T {
    let mut page = [0u64; 512];
    page[frames % page.len()] = frames as u64;
    let out = if frames == 0 {
        what()
    } else {
        deeper(frames - 1, what)
    };
    std::hint::black_box(&page);
    out
}

#[test]
fn an_engine_which_ran_a_sensitivity_runs_a_simulation_after_it() {
    let model = Decay { k: K };
    let mut engine = Engine::new(Box::new(model), model.description()).unwrap();

    let with = engine.simulate(&request(&["k"], true)).unwrap();
    let without = engine.simulate(&request(&[], true)).unwrap();

    assert!(with.sensitivities.is_some() && without.sensitivities.is_none());
    // and the states of the run of sensitivities are the states of the run without them to
    // the tolerance of the integrator: the staggered corrector solves them by themselves, and
    // what is left is the bookkeeping of CVODES around the solves of the sensitivities
    assert_eq!(with.values.len(), without.values.len());
    for (at, (one, other)) in with.values.iter().zip(&without.values).enumerate() {
        let scale = one.abs().max(other.abs()).max(1e-12);
        assert!(
            (one - other).abs() / scale < 1e-8,
            "the value {at} of the run of sensitivities is {one} and of the run without it {other}"
        );
    }
}

#[test]
fn the_sensitivity_of_a_parameter_an_initial_assignment_reads_is_the_one_of_the_chain() {
    // `y' = -a y` with the initial assignment `a = 2 k`: the right hand side does not read `k`
    // at all, so `df/dk` is nothing and the whole sensitivity of `k` is the one `a` carries,
    // `dy/dk = da/dk * dy/da = 2 * (-t y)`. The initialization of the run is what knows
    // `da/dk`, the same difference the initial values of the sensitivities are taken from.
    let model = Derived { k: K };
    let mut engine = Engine::new(Box::new(model), model.description()).unwrap();
    let mut request = request(&["k"], true);
    request.selections = vec!["time".to_string(), "y".to_string()];

    let result = engine.simulate(&request).unwrap();

    for row in 0..result.n_rows {
        let t = time(&result, row);
        let wanted = -2.0 * t * (-2.0 * K * t).exp();
        let found = sensitivity(&result, row, "y", 0);
        assert!(
            (found - wanted).abs() < 1e-6 * wanted.abs().max(1e-3),
            "dy/dk at {t} is {found} and not {wanted}"
        );
    }
}

#[test]
fn the_sensitivity_of_a_selection_an_initial_assignment_derives_is_the_one_of_the_chain() {
    // the selection `a` of the same model is no state, so its sensitivity is a difference of
    // `model_selections` along what the step of `k` moves the parameters by, `da/dk = 2`; the
    // step of `k` alone would move nothing of `a`, which no assignment rule recomputes
    let model = Derived { k: K };
    let mut engine = Engine::new(Box::new(model), model.description()).unwrap();
    let mut request = request(&["k"], true);
    request.selections = vec!["time".to_string(), "y".to_string(), "a".to_string()];

    let result = engine.simulate(&request).unwrap();

    for row in 0..result.n_rows {
        let found = sensitivity(&result, row, "a", 0);
        assert!(
            (found - 2.0).abs() < 1e-6,
            "da/dk of the row {row} is {found} and not 2"
        );
    }
}
