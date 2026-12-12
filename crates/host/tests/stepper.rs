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
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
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
        seed: Some(1),
    };
    let result = model
        .instantiate_native()
        .unwrap()
        .simulate(&request)
        .unwrap();
    let k = result.columns.len();
    let mut stepper = model.stepper(settings(), &changes(2.0), None).unwrap();
    let readout = stepper.readout(&names).unwrap();
    for (row, &t) in result.values.chunks(k).zip(&times) {
        if t > 0.0 {
            let y = stepper.state().to_vec();
            stepper.advance(&y, stepper.time(), t).unwrap();
        }
        let values = stepper.values(&readout).unwrap();
        // within 3000 times the tolerances of the integration: the chain is within 783 times of
        // the simulation at the worst, the rate PEX
        for (j, (a, b)) in values.iter().zip(row).enumerate() {
            assert!(
                (a - b).abs() <= 3000.0 * (1e-12 * b.abs() + 1e-14),
                "{} at {t}: stepper {a}, simulation {b}",
                names[j]
            );
        }
    }
}

#[test]
fn a_copy_advances_with_the_bits_of_its_source() {
    let mut source = cell().stepper(settings(), &changes(3.0), None).unwrap();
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
    let new = |k: usize| {
        model
            .stepper(settings(), &changes(0.5 * k as f64), None)
            .unwrap()
    };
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

/// The address space, the resident memory (kB) and the memory maps of the process.
#[cfg(target_os = "linux")]
fn process_memory() -> (u64, u64, usize) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let field = |name: &str| -> u64 {
        let line = status.lines().find(|l| l.starts_with(name)).unwrap();
        line.split_whitespace().nth(1).unwrap().parse().unwrap()
    };
    let maps = std::fs::read_to_string("/proc/self/maps")
        .unwrap()
        .lines()
        .count();
    (field("VmSize:"), field("VmRSS:"), maps)
}

/// Tens of thousands of steppers of one model fit into a process: a store of a stepper reserves
/// the size of its linear memories and no more (wasmtime's default reserves 4 GiB and a guard
/// per memory, and a process reached its address space at about 16000 steppers) and takes no
/// memory map of its own (the default limit of linux is 65530 maps).
#[test]
fn twenty_thousand_steppers_fit_into_a_process() {
    const STEPPERS: usize = 20_000;
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/decay-model");
    let wasm = std::fs::read(format!("{dir}/model.wasm")).unwrap();
    let description =
        serde_json::from_str(&std::fs::read_to_string(format!("{dir}/model.json")).unwrap())
            .unwrap();
    let model = Arc::new(runtime().load(&wasm, &description).unwrap());
    let settings = IntegratorSettings::default();
    #[cfg(target_os = "linux")]
    let before = process_memory();
    let mut steppers: Vec<NativeStepper> = (0..STEPPERS)
        .map(|_| model.stepper(settings.clone(), &[], None).unwrap())
        .collect();
    for stepper in &mut steppers {
        let y = stepper.state().to_vec();
        stepper.advance(&y, 0.0, 1.0).unwrap();
    }
    #[cfg(target_os = "linux")]
    {
        let after = process_memory();
        let per = |a: u64, b: u64| (b - a) as f64 / STEPPERS as f64;
        let (address_space, resident) = (per(before.0, after.0), per(before.1, after.1));
        let maps = (after.2 - before.2) as f64 / STEPPERS as f64;
        println!(
            "per stepper: {address_space:.0} kB of address space, {resident:.1} kB resident, {maps:.3} maps"
        );
        // the linear memories of mathlib and the model, about 1.2 MB, and the stepper
        assert!(address_space < 2048.0, "{address_space} kB per stepper");
        assert!(maps < 0.5, "{maps} maps per stepper");
    }
    let bytes = steppers[0].memory_bytes();
    assert!((1_000_000..2_000_000).contains(&bytes), "{bytes}");
}
