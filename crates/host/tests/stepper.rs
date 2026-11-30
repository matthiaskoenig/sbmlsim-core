//! The stepper of the native engine on a compiled model: a chain of advances against one
//! simulation of the native engine, its readout, a copy by its state and steppers of one model
//! on several threads.

use std::sync::{Arc, OnceLock};

use sbmlsim_abi::{IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest, Tolerance};
use sbmlsim_compiler::{CompileOptions, compile};
use sbmlsim_host::{LoadedModel, NativeStepper, Runtime};

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::embedded().unwrap())
}

/// The cell model of the tests of the stepper of the engine, loaded.
fn cell() -> Arc<LoadedModel> {
    static MODEL: OnceLock<Arc<LoadedModel>> = OnceLock::new();
    MODEL
        .get_or_init(|| {
            let path = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../testdata/models/spt_liver_cell.xml"
            );
            let sbml = std::fs::read_to_string(path).unwrap();
            let compiled = compile(&sbml, &CompileOptions::default()).unwrap();
            Arc::new(
                runtime()
                    .load(&compiled.wasm, &compiled.description)
                    .unwrap(),
            )
        })
        .clone()
}

fn settings() -> IntegratorSettings {
    IntegratorSettings {
        relative_tolerance: 1e-12,
        absolute_tolerance: Tolerance::Scalar(1e-14),
        ..IntegratorSettings::default()
    }
}

/// The changes of a cell of the tests of the engine.
fn changes(s_ext: f64) -> Vec<(String, f64)> {
    vec![
        ("pattern".into(), 7.0),
        ("protein_ext".into(), 0.4),
        ("position".into(), 0.3),
        ("[S_ext]".into(), s_ext),
    ]
}

/// Advances from its own state over `n` intervals of `dt` from its time and collects the state
/// after every advance.
fn advance_series(stepper: &mut NativeStepper, dt: f64, n: usize) -> Vec<Vec<f64>> {
    (0..n)
        .map(|_| {
            let (y, t) = (stepper.state().to_vec(), stepper.time());
            stepper.advance(&y, t, t + dt).unwrap();
            stepper.state().to_vec()
        })
        .collect()
}

fn bits(values: &[f64]) -> Vec<u64> {
    values.iter().map(|x| x.to_bits()).collect()
}

#[test]
fn a_chain_of_advances_is_the_simulation() {
    let model = cell();
    let names: Vec<String> = std::iter::once("time".to_string())
        .chain(model.description().selections.iter().map(|s| s.id.clone()))
        .collect();
    let times: Vec<f64> = (0..=60).map(|k| 5.0 * f64::from(k)).collect();
    let request = SimulationRequest {
        sensitivities: vec![],
        local_errors: false,
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 300.0,
        output: Output::Times(times.clone()),
        preinit: changes(2.0),
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: names.clone(),
        settings: settings(),
        seed: 1,
    };
    let result = model
        .instantiate_native()
        .unwrap()
        .simulate(&request)
        .unwrap();
    let k = result.columns.len();
    let mut stepper = model.stepper(settings(), &changes(2.0)).unwrap();
    let readout = stepper.readout(&names).unwrap();
    for (row, &t) in result.values.chunks(k).zip(&times) {
        if t > 0.0 {
            let y = stepper.state().to_vec();
            stepper.advance(&y, stepper.time(), t).unwrap();
        }
        let values = stepper.values(&readout).unwrap();
        for (j, (a, b)) in values.iter().zip(row).enumerate() {
            assert!(
                (a - b).abs() <= 1e-6 * b.abs() + 1e-9,
                "{} at {t}: stepper {a}, simulation {b}",
                names[j]
            );
        }
    }
}

#[test]
fn a_copy_advances_with_the_bits_of_its_source() {
    let mut source = cell().stepper(settings(), &changes(3.0)).unwrap();
    advance_series(&mut source, 1.0, 10);
    let mut copy = source.copy().unwrap();
    assert_eq!(bits(copy.state()), bits(source.state()));
    assert_eq!(copy.time(), source.time());
    assert_eq!(
        advance_series(&mut source, 1.0, 10),
        advance_series(&mut copy, 1.0, 10)
    );
    assert_eq!(bits(copy.parameters()), bits(source.parameters()));
}

#[test]
fn steppers_on_threads_match_one_thread() {
    let model = cell();
    let new = |k: usize| model.stepper(settings(), &changes(0.5 * k as f64)).unwrap();
    let expected: Vec<Vec<Vec<f64>>> = (0..8)
        .map(|k| advance_series(&mut new(k), 2.0, 30))
        .collect();
    let threaded: Vec<Vec<Vec<f64>>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|k| {
                let mut stepper = new(k);
                scope.spawn(move || advance_series(&mut stepper, 2.0, 30))
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (k, (a, b)) in expected.iter().zip(&threaded).enumerate() {
        for (state, other) in a.iter().zip(b) {
            assert_eq!(bits(state), bits(other), "stepper {k}");
        }
    }
}

#[test]
fn a_stepper_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<NativeStepper>();
}
