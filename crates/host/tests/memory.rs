//! The memory of an instance: a result is recorded in place of its output (no second copy), the
//! output is aligned to 8, and a result which does not fit into the memory is an error of the
//! request and not an abort of the allocator of the engine. Execution deadlines are disabled
//! here so deliberately large runs exercise the memory policy independently.

use std::path::Path;

use sbmlsim_abi::EngineError;
use sbmlsim_abi::{
    IntegratorSettings, ModelDescription, Output, SIMULATION_CONTRACT, SimulationRequest,
};
use sbmlsim_host::{Instance, MAX_MEMORY_BYTES, Runtime};

/// The decay model `y' = -k y` (`crates/host/tests/decay-model`).
fn decay(runtime: &Runtime) -> Instance {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/decay-model");
    let wasm = std::fs::read(dir.join("model.wasm")).unwrap();
    let desc: ModelDescription =
        serde_json::from_slice(&std::fs::read(dir.join("model.json")).unwrap()).unwrap();
    runtime.instantiate(&wasm, &desc).unwrap()
}

fn request(end: f64, output: Output) -> SimulationRequest {
    SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end,
        output,
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: vec!["time".to_string(), "y".to_string()],
        settings: IntegratorSettings {
            stiff: false,
            ..IntegratorSettings::default()
        },
        seed: Some(0),
    }
}

/// The largest result is recorded in place of its output: after a result of 64 MiB the memory
/// has grown by the result and its output times (half of it, 2 columns), not by a second copy.
#[test]
fn a_result_is_its_output_without_a_copy() {
    let runtime = Runtime::embedded().unwrap().with_execution_timeout(None);
    let mut instance = decay(&runtime);
    instance
        .simulate(&request(1.0, Output::Uniform { steps: 10 }))
        .unwrap();
    let before = instance.memory_bytes();
    let rows = 1 << 22;
    let result = instance
        .simulate(&request(1.0, Output::Uniform { steps: rows - 1 }))
        .unwrap();
    assert_eq!(result.n_rows, rows as usize);
    let bytes = 8 * result.values.len();
    let grown = instance.memory_bytes() - before;
    eprintln!(
        "a result of {} MiB grows the memory by {} MiB",
        bytes >> 20,
        grown >> 20
    );
    // the values and the output times (half of them); a copy of the values would be 2.5 times
    assert!(grown <= bytes * 8 / 5, "{grown} > 1.6 * {bytes}");
    assert_eq!(instance.output_address().unwrap() % 8, 0);
}

/// Every output starts at an address aligned to 8, so a JavaScript host reads its values
/// through a `Float64Array` without a copy.
#[test]
fn every_output_is_aligned_to_8() {
    let runtime = Runtime::embedded().unwrap().with_execution_timeout(None);
    let mut instance = decay(&runtime);
    for (steps, selections) in [
        (1, vec!["time"]),
        (3, vec!["time", "y"]),
        (7, vec!["y"]),
        (100, vec!["time", "y", "t_half"]),
    ] {
        let mut req = request(1.0, Output::Uniform { steps });
        req.selections = selections.iter().map(|s| s.to_string()).collect();
        instance.simulate(&req).unwrap();
        assert_eq!(instance.output_address().unwrap() % 8, 0);
    }
    // an error
    let mut req = request(1.0, Output::Uniform { steps: 1 });
    req.selections = vec!["unknown".to_string()];
    assert!(matches!(
        instance.simulate(&req),
        Err(EngineError::Request(_))
    ));
    assert_eq!(instance.output_address().unwrap() % 8, 0);
}

/// A result which does not fit into the memory (here of at most 32 MiB) is the error `request`:
/// the engine allocates it with `try_reserve` and calls nothing of WASI (its allocator would
/// write "memory allocation failed" to stderr and abort), and the instance simulates the next
/// request.
#[test]
fn a_result_without_memory_is_an_error_of_the_request() {
    let runtime = Runtime::embedded()
        .unwrap()
        .with_execution_timeout(None)
        .with_max_memory(32 << 20);
    let mut instance = decay(&runtime);
    let small = request(1.0, Output::Uniform { steps: 10 });
    let first = instance.simulate(&small).unwrap();
    let calls = instance.wasi_calls();
    // an output of times: 3 million rows of 2 columns, 48 MB
    let error = instance
        .simulate(&request(1.0, Output::Uniform { steps: 3_000_000 }))
        .unwrap_err();
    match &error {
        EngineError::Request(message) => {
            assert!(
                message.contains("does not fit into the memory"),
                "{message}"
            )
        }
        other => panic!("{other:?}"),
    }
    // the steps of the integrator, which grow the result by doubling
    let mut steps = request(1e7, Output::IntegratorSteps);
    steps.settings.maximum_time_step = 1.0;
    steps.settings.maximum_num_steps = 100_000_000;
    let error = instance.simulate(&steps).unwrap_err();
    assert!(
        matches!(&error, EngineError::Request(m) if m.contains("does not fit into the memory")),
        "{error:?}"
    );
    assert_eq!(instance.wasi_calls(), calls);
    assert!(instance.memory_bytes() <= 32 << 20);
    let again = instance.simulate(&small).unwrap();
    assert_eq!(again, first);
}

/// The steps of the integrator stop at the limit of the output with the flag -1000 whatever the
/// number of columns: with two columns the room of the header is 8 slots, a power of two, and a
/// growth by doubling of the result would ask for twice the limit while the old block is alive.
#[test]
fn the_steps_stop_at_the_limit_of_the_output() {
    let runtime = Runtime::embedded().unwrap().with_execution_timeout(None);
    for selections in [vec!["time", "y"], vec!["time", "y", "t_half"]] {
        let mut instance = decay(&runtime);
        let mut steps = request(1e9, Output::IntegratorSteps);
        steps.selections = selections.iter().map(|s| s.to_string()).collect();
        steps.settings.maximum_time_step = 1.0;
        steps.settings.maximum_num_steps = 1_000_000_000;
        match instance.simulate(&steps) {
            Err(EngineError::Integration { flag, .. }) => {
                assert_eq!(flag, -1000, "{selections:?}")
            }
            other => panic!("{selections:?}: {other:?}"),
        }
        eprintln!(
            "{selections:?}: the steps at the limit of the output grow the memory to {} MiB",
            instance.memory_bytes() >> 20
        );
        assert!(instance.memory_bytes() <= MAX_MEMORY_BYTES);
        assert_eq!(instance.wasi_calls(), 0);
    }
}

#[test]
fn the_memory_limit_is_4_gib() {
    assert_eq!(MAX_MEMORY_BYTES, 65536 * 65536);
}

/// `decay.wat` (the native test model `Decay`), whose `model_defaults` grows the memory of the
/// instance to `pages` the first time it runs where `pages` is given: every allocation of the
/// engine which does not fit below the old end of the memory lands above it.
fn wat_decay(runtime: &Runtime, pages: Option<u32>) -> Instance {
    let wat =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/decay.wat"))
            .unwrap();
    let defaults = r#"(func (export "model_defaults") (param $p i32) (param $y i32)"#;
    assert_eq!(wat.matches(defaults).count(), 1);
    let wat = match pages {
        Some(pages) => wat.replace(
            defaults,
            &format!(
                "{defaults}\n    (if (i32.lt_u (memory.size) (i32.const {pages})) (then (drop \
                 (memory.grow (i32.sub (i32.const {pages}) (memory.size))))))"
            ),
        ),
        None => wat,
    };
    let wasm = wat::parse_str(&wat).unwrap();
    let description = sbmlsim_engine::model::Decay { k: 0.5 }.description();
    runtime.instantiate(&wasm, &description).unwrap()
}

/// The memory of an instance grows past 2 GiB, and a result whose output lies above 2^31 (an
/// address which is a negative `i32` in the ABI of the engine) is read back with the bits of a
/// result below it, also by the next request.
#[test]
fn a_result_above_2_gib_is_read_back() {
    let runtime = Runtime::embedded().unwrap().with_execution_timeout(None);
    let mut low = wat_decay(&runtime, None);
    let mut high = wat_decay(&runtime, Some(32768 + 16));
    let req = request(1.0, Output::Uniform { steps: 200_000 });
    let expected = low.simulate(&req).unwrap();
    assert!(low.output_address().unwrap() < 1 << 31);
    for _ in 0..2 {
        let result = high.simulate(&req).unwrap();
        assert!(high.memory_bytes() > 1 << 31, "{}", high.memory_bytes());
        let address = high.output_address().unwrap();
        assert!(address >= 1 << 31, "the output at {address:#x}");
        assert_eq!(result, expected);
    }
    assert!(high.memory_bytes() <= MAX_MEMORY_BYTES);
    assert_eq!(high.wasi_calls(), 0);
}
