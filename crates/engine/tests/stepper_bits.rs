//! A chain of advances gives the same bits on every target: the states of steppers of the test
//! models after every advance against the hash of their bits, which this test checks natively
//! and, in the continuous integration, in wasm (`cargo test -p sbmlsim-engine --target
//! wasm32-wasip1`). The models are the Robertson problem, stiff, whose steps the step size
//! control of CVODE chooses through `pow` of the C library, and a model of an event, set
//! parameters, a set state and a copy between the advances. The hashes are checked in wasm and
//! natively where the C library is glibc; the `pow` of another C library may choose other steps.

use sbmlsim_abi::{IntegratorSettings, Tolerance};
use sbmlsim_engine::Stepper;
use sbmlsim_engine::model::{EventModel, Robertson, Target, TestEvent};

/// The FNV-1a hash of the bits of the values.
fn hash(values: &[f64]) -> u64 {
    values.iter().fold(0xcbf2_9ce4_8422_2325, |state, value| {
        value
            .to_bits()
            .to_le_bytes()
            .iter()
            .fold(state, |s, &byte| {
                (s ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            })
    })
}

fn settings() -> IntegratorSettings {
    IntegratorSettings {
        relative_tolerance: 1e-8,
        absolute_tolerance: Tolerance::Scalar(1e-14),
        ..IntegratorSettings::default()
    }
}

/// Advances from its own state over `times` and collects the state after every advance.
fn chain(stepper: &mut Stepper, times: &[f64], out: &mut Vec<f64>) {
    for pair in times.windows(2) {
        let y = stepper.state().to_vec();
        let stats = stepper.advance(&y, pair[0], pair[1]).unwrap();
        out.extend_from_slice(stepper.state());
        out.push(stats.steps as f64);
        out.push(stats.rejected as f64);
    }
}

/// `x' = -k x + 1`, a counter `n` which the event `x >= 0.5` increments and which sets `x` back
/// to 0.
fn relaxation() -> EventModel {
    let mut event = TestEvent::new("reset", |_, y, _| y[0] >= 0.5, vec![|_, y, _| y[0] - 0.5]);
    event.initial_value = true;
    event.assignments = vec![
        (Target::State(0), |_, _, _| 0.0),
        (Target::State(1), |_, y, _| y[1] + 1.0),
    ];
    EventModel {
        states: vec![("x", 0.0), ("n", 0.0)],
        parameters: vec![("k", 0.3)],
        rhs: |_, y, p, ydot| {
            ydot[0] = -p[0] * y[0] + 1.0;
            ydot[1] = 0.0;
        },
        events: vec![event],
        discontinuities: vec![],
    }
}

#[test]
fn a_chain_of_advances_gives_the_same_bits_everywhere() {
    let mut values = Vec::new();

    let robertson = Robertson;
    let mut stepper = Stepper::new(
        Box::new(robertson),
        robertson.description(),
        settings(),
        &[],
        None,
    )
    .unwrap();
    let times: Vec<f64> = (0..=40).map(|k| 0.4 * 1.5f64.powi(k) - 0.4).collect();
    chain(&mut stepper, &times, &mut values);
    let robertson_hash = hash(&values);

    values.clear();
    let model = relaxation();
    let mut stepper = Stepper::new(
        Box::new(model.clone()),
        model.description(),
        settings(),
        &[],
        None,
    )
    .unwrap();
    let times: Vec<f64> = (0..=30).map(|k| 0.25 * f64::from(k)).collect();
    chain(&mut stepper, &times, &mut values);
    stepper.set_parameters(&[(0, 0.7)]).unwrap();
    let mut y = stepper.state().to_vec();
    y[0] = 0.25;
    stepper.set_state(&y, 7.5).unwrap();
    let mut copy = stepper.copy(Box::new(model)).unwrap();
    let times: Vec<f64> = (30..=60).map(|k| 0.25 * f64::from(k)).collect();
    chain(&mut stepper, &times, &mut values);
    let mut copied = Vec::new();
    chain(&mut copy, &times, &mut copied);
    assert_eq!(
        copied.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
        values[values.len() - copied.len()..]
            .iter()
            .map(|x| x.to_bits())
            .collect::<Vec<_>>()
    );
    // the event fired in the advances before the copy and in those after it
    assert!(copy.state()[1] > 4.0, "{:?}", copy.state());
    let events_hash = hash(&values);

    // the bits of the native tests where the C library is glibc, whose `pow` the step size
    // control of CVODE takes, as wasi-libc's in wasm32-wasip1; another C library may choose
    // other steps
    #[cfg(any(target_arch = "wasm32", target_env = "gnu"))]
    assert_eq!(
        [robertson_hash, events_hash],
        [0xe9dd_333d_eb1c_dd79, 0xc0cf_0a34_5834_7b3c],
        "{robertson_hash:#018x} {events_hash:#018x}"
    );
    #[cfg(not(any(target_arch = "wasm32", target_env = "gnu")))]
    let _ = (robertson_hash, events_hash);
}
