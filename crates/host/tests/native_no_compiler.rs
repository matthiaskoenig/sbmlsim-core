//! The native runtime on a machine without a C compiler (`CC` names none): the JIT, the default,
//! loads and simulates a model, and a tiered model whose library fails keeps the JIT. One test
//! in a binary of its own, so the change of `CC` reaches no other test.

use sbmlsim_abi::{IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest, Tolerance};
use sbmlsim_host::{ModuleCache, NativeBackend, NativeRuntime};

const SBML: &str = r#"<?xml version="1.0" encoding="UTF-8"?><sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="decay"><listOfParameters><parameter id="x" value="1" constant="false"/><parameter id="k" value="0.5" constant="true"/></listOfParameters><listOfRules><rateRule variable="x"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><apply><minus/><ci>k</ci></apply><ci>x</ci></apply></math></rateRule></listOfRules></model></sbml>"#;

fn request() -> SimulationRequest {
    SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 2.0,
        output: Output::Uniform { steps: 10 },
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: vec!["time".into(), "x".into()],
        settings: IntegratorSettings {
            relative_tolerance: 1e-8,
            absolute_tolerance: Tolerance::Scalar(1e-12),
            ..IntegratorSettings::default()
        },
        seed: Some(1),
    }
}

#[test]
fn without_a_c_compiler_the_jit_simulates_and_a_tiered_model_keeps_it() {
    // SAFETY: the only test of this binary, before any thread of it reads the environment
    unsafe { std::env::set_var("CC", "/nonexistent/cc") };

    let runtime = NativeRuntime::new(None, ModuleCache::Disabled).unwrap();
    assert_eq!(runtime.backend(), NativeBackend::Jit);
    let model = runtime.load_sbml(SBML, &[]).unwrap();
    assert_eq!(model.backend(), "native-jit");
    assert_eq!(model.native_code(), Some("jit"));
    assert!(model.native_c_provenance().is_none());
    assert!(model.native_fallback().is_none());
    let result = model
        .instantiate_native()
        .unwrap()
        .simulate(&request())
        .unwrap();
    let x = *result.values.last().unwrap();
    assert!((x - (-1.0f64).exp()).abs() < 1e-6, "{x}");

    let tiered = runtime
        .with_backend(NativeBackend::Tiered)
        .load_sbml(SBML, &[])
        .unwrap();
    let error = tiered.wait_for_native_c().unwrap_err();
    assert!(error.contains("/nonexistent/cc"), "{error}");
    assert_eq!(tiered.native_code(), Some("jit"));
    let again = tiered
        .instantiate_native()
        .unwrap()
        .simulate(&request())
        .unwrap();
    assert_eq!(
        again.values.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        result
            .values
            .iter()
            .map(|v| v.to_bits())
            .collect::<Vec<_>>()
    );

    // the C target names the missing compiler
    let c = NativeRuntime::new(None, ModuleCache::Disabled)
        .unwrap()
        .with_backend(NativeBackend::C)
        .load_sbml(SBML, &[]);
    let message = format!("{:#}", c.err().expect("no C compiler"));
    assert!(message.contains("/nonexistent/cc"), "{message}");
}
