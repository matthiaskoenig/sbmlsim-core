//! The backends of the native runtime (`native_c.rs`): the JIT, the default, which needs no C
//! compiler; the C target; and the tiered model, which starts on the JIT and takes the library
//! of the C target when it is compiled. Every backend simulates to the same bits and counters.
//! A machine without a C compiler is `native_no_compiler.rs`.

use sbmlsim_abi::{
    IntegratorSettings, LinearSolver, Output, SIMULATION_CONTRACT, SimulationRequest, Tolerance,
};
use sbmlsim_host::{LoadedModel, ModuleCache, NativeBackend, NativeRuntime};

const MATH: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;

/// A stiff chain of `n` species with a feedback, which the sparse solver integrates through
/// its compiled kernels when `n` is above the threshold of the sparse solver.
fn chain(n: usize) -> String {
    let mut species = String::new();
    let mut reactions = String::new();
    for i in 0..n {
        species.push_str(&format!(
            r#"<species id="S{i}" compartment="c" initialConcentration="{}" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>"#,
            1.0 + (i % 5) as f64 * 0.2
        ));
    }
    for i in 0..n - 1 {
        let next = i + 1;
        let k = if i % 2 == 0 { 100.0 } else { 0.1 };
        reactions.push_str(&format!(
            r#"<reaction id="R{i}" reversible="false"><listOfReactants><speciesReference species="S{i}" stoichiometry="1" constant="true"/></listOfReactants><listOfProducts><speciesReference species="S{next}" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math {MATH}><apply><divide/><apply><times/><cn>{k}</cn><apply><power/><ci>S{i}</ci><cn>2</cn></apply></apply><apply><plus/><cn>1</cn><apply><power/><ci>S{i}</ci><cn>2</cn></apply></apply></apply></math></kineticLaw></reaction>"#
        ));
    }
    reactions.push_str(&format!(
        r#"<reaction id="back" reversible="false"><listOfReactants><speciesReference species="S{l}" stoichiometry="1" constant="true"/></listOfReactants><listOfProducts><speciesReference species="S0" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math {MATH}><apply><times/><cn>0.05</cn><ci>S{l}</ci></apply></math></kineticLaw></reaction>"#,
        l = n - 1
    ));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="chain"><listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments><listOfSpecies>{species}</listOfSpecies><listOfReactions>{reactions}</listOfReactions></model></sbml>"#
    )
}

/// A model which reads its history, which the JIT does not compile.
fn delayed() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="d"><listOfParameters><parameter id="x" value="1" constant="false"/></listOfParameters><listOfRules><rateRule variable="x"><math {MATH}><apply><minus/><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/delay">delay</csymbol><ci>x</ci><cn>1</cn></apply></apply></math></rateRule></listOfRules></model></sbml>"#
    )
}

fn runtime(backend: NativeBackend) -> NativeRuntime {
    NativeRuntime::new(None, ModuleCache::Disabled)
        .unwrap()
        .with_backend(backend)
}

fn request(model: &LoadedModel, end: f64) -> SimulationRequest {
    SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end,
        output: Output::Uniform { steps: 40 },
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: model
            .description()
            .selections
            .iter()
            .map(|s| s.id.clone())
            .collect(),
        settings: IntegratorSettings {
            relative_tolerance: 1e-8,
            absolute_tolerance: Tolerance::Scalar(1e-12),
            linear_solver: LinearSolver::Auto,
            ..IntegratorSettings::default()
        },
        seed: Some(1),
    }
}

/// The bits of the values of a simulation of `model` and its counters.
fn simulate(model: &LoadedModel, end: f64) -> (Vec<u64>, sbmlsim_abi::SimulationStats) {
    let mut instance = model.instantiate_native().unwrap();
    let result = instance.simulate(&request(model, end)).unwrap();
    (
        result.values.iter().map(|v| v.to_bits()).collect(),
        instance.stats(),
    )
}

#[test]
fn every_backend_simulates_the_same_bits_and_counters() {
    for n in [4, 30] {
        let sbml = chain(n);
        let c = runtime(NativeBackend::C).load_sbml(&sbml, &[]).unwrap();
        assert_eq!(c.native_code(), Some("c"));
        assert!(c.native_c_provenance().is_some());
        let expected = simulate(&c, 50.0);
        let jit = runtime(NativeBackend::Jit).load_sbml(&sbml, &[]).unwrap();
        assert_eq!(simulate(&jit, 50.0), expected, "the JIT, {n} species");
        let tiered = runtime(NativeBackend::Tiered)
            .load_sbml(&sbml, &[])
            .unwrap();
        assert_eq!(tiered.backend(), "native-tiered");
        // whichever code runs while the library is compiled, the bits are those of the C
        assert_eq!(simulate(&tiered, 50.0), expected, "tiered, {n} species");
        tiered.wait_for_native_c().unwrap();
        assert_eq!(tiered.native_code(), Some("c"));
        assert!(tiered.native_c_provenance().is_some());
        assert_eq!(
            simulate(&tiered, 50.0),
            expected,
            "tiered on C, {n} species"
        );
    }
}

#[test]
fn an_instance_of_a_tiered_model_takes_the_library_between_two_calls() {
    let sbml = chain(30);
    let expected = simulate(
        &runtime(NativeBackend::C).load_sbml(&sbml, &[]).unwrap(),
        50.0,
    );
    let tiered = runtime(NativeBackend::Tiered)
        .load_sbml(&sbml, &[])
        .unwrap();
    // an instance made before the library arrives simulates on it afterwards
    let mut instance = tiered.instantiate_native().unwrap();
    tiered.wait_for_native_c().unwrap();
    let result = instance.simulate(&request(&tiered, 50.0)).unwrap();
    let bits: Vec<u64> = result.values.iter().map(|v| v.to_bits()).collect();
    assert_eq!((bits, instance.stats()), expected);
}

#[test]
fn a_model_the_jit_does_not_compile_takes_the_c_target() {
    for backend in [NativeBackend::Jit, NativeBackend::Tiered] {
        let model = runtime(backend).load_sbml(&delayed(), &[]).unwrap();
        assert_eq!(model.backend(), backend.name());
        assert_eq!(model.native_code(), Some("c"));
        let reason = model.native_fallback().unwrap();
        assert!(reason.contains("history"), "{reason}");
        model.wait_for_native_c().unwrap();
        simulate(&model, 3.0);
    }
}

#[test]
fn the_names_of_the_backends() {
    for backend in NativeBackend::ALL {
        assert_eq!(NativeBackend::from_name(backend.name()), Some(backend));
    }
    assert_eq!(NativeBackend::from_name("auto"), None);
    assert_eq!(NativeBackend::default(), NativeBackend::Jit);
}

/// A model compiled ahead (the `compile_sbml` and `load_compiled` of python) loads with the
/// backend of the runtime and the options it was compiled with, and its C is the library of
/// the C target.
#[test]
fn a_compiled_model_loads_with_the_backend_of_the_runtime() {
    use sbmlsim_abi::JacobianChoice;
    use sbmlsim_compiler::CompileOptions;

    let sbml = chain(30);
    let document = sbmlsim_sbml::read(&sbml).unwrap();
    for (optimize, jacobian, parameter_jacobian) in [
        (true, JacobianChoice::Auto, true),
        (false, JacobianChoice::Analytic, false),
        (true, JacobianChoice::DifferenceQuotient, false),
    ] {
        let options = CompileOptions {
            optimize,
            jacobian,
            parameter_jacobian,
            driven: Vec::new(),
        };
        let source = sbmlsim_c::generate_document_with_options(
            &document,
            &options.driven,
            optimize,
            jacobian,
            parameter_jacobian,
        )
        .unwrap();
        let load = |backend| {
            runtime(backend)
                .load_compiled(&document, &options, &source)
                .unwrap()
        };
        let c = load(NativeBackend::C);
        assert_eq!(c.native_code(), Some("c"));
        let expected = simulate(&c, 50.0);
        let jit = load(NativeBackend::Jit);
        assert_eq!(
            (jit.backend(), jit.native_code()),
            ("native-jit", Some("jit"))
        );
        assert_eq!(
            format!("{:?}", jit.description()),
            format!("{:?}", source.description)
        );
        assert_eq!(simulate(&jit, 50.0), expected, "the JIT, {options:?}");
        let tiered = load(NativeBackend::Tiered);
        tiered.wait_for_native_c().unwrap();
        assert_eq!(tiered.native_code(), Some("c"));
        assert_eq!(simulate(&tiered, 50.0), expected, "tiered, {options:?}");
    }
    let delayed = sbmlsim_sbml::read(&delayed()).unwrap();
    let options = CompileOptions::default();
    let source = sbmlsim_c::generate_document_with_options(
        &delayed,
        &[],
        options.optimize,
        options.jacobian,
        options.parameter_jacobian,
    )
    .unwrap();
    let model = runtime(NativeBackend::Jit)
        .load_compiled(&delayed, &options, &source)
        .unwrap();
    assert_eq!(model.native_code(), Some("c"));
    assert!(model.native_fallback().is_some());
}
