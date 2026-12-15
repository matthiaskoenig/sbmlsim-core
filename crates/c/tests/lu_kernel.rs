//! The compiled kernels of the sparse solver in the library of a model (`lu_kernel.rs`): the
//! solver runs through them, with the bits and the counters of its generic code.

use sbmlsim_abi::{
    IntegratorSettings, LinearSolver, Output, SIMULATION_CONTRACT, SimulationRequest, Tolerance,
};
use sbmlsim_c::{CModel, Library, generate};
use sbmlsim_engine::Engine;

/// A chain of `n` species of Hill kinetics with a feedback of the last on the first: a stiff
/// sparse model of one strongly connected block and of singletons.
fn chain(n: usize) -> String {
    const M: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;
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
        // a fast and a slow step alternate, which makes the chain stiff
        let k = if i % 2 == 0 { 100.0 } else { 0.1 };
        reactions.push_str(&format!(
            r#"<reaction id="R{i}" reversible="false"><listOfReactants><speciesReference species="S{i}" stoichiometry="1" constant="true"/></listOfReactants><listOfProducts><speciesReference species="S{next}" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math {M}><apply><divide/><apply><times/><cn>{k}</cn><apply><power/><ci>S{i}</ci><cn>2</cn></apply></apply><apply><plus/><cn>1</cn><apply><power/><ci>S{i}</ci><cn>2</cn></apply><ci>S{n1}</ci></apply></apply></math></kineticLaw></reaction>"#,
            n1 = n - 1
        ));
    }
    reactions.push_str(&format!(
        r#"<reaction id="back" reversible="false"><listOfReactants><speciesReference species="S{l}" stoichiometry="1" constant="true"/></listOfReactants><listOfProducts><speciesReference species="S0" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math {M}><apply><times/><cn>0.05</cn><ci>S{l}</ci></apply></math></kineticLaw></reaction>"#,
        l = n - 1
    ));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="chain"><listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments><listOfSpecies>{species}</listOfSpecies><listOfReactions>{reactions}</listOfReactions></model></sbml>"#
    )
}

fn request(selections: Vec<String>, solver: LinearSolver) -> SimulationRequest {
    SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 100.0,
        output: Output::Uniform { steps: 50 },
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections,
        settings: IntegratorSettings {
            relative_tolerance: 1e-8,
            absolute_tolerance: Tolerance::Scalar(1e-12),
            linear_solver: solver,
            ..IntegratorSettings::default()
        },
        seed: Some(1),
    }
}

#[test]
fn the_compiled_kernel_gives_the_bits_and_counters_of_the_generic_solver() {
    for n in [12, 150] {
        let source = generate(&chain(n)).unwrap();
        assert!(
            source.code.contains("chain_lu_refactor"),
            "n {n}: no kernel"
        );
        let library = Library::build(&source.code).unwrap();
        let model = CModel::new(library, &source.description).unwrap();
        assert!(model.has_sparse_kernel());
        let selections: Vec<String> = std::iter::once("time".to_string())
            .chain(source.description.states.iter().map(|s| s.id.clone()))
            .collect();
        let req = request(selections, LinearSolver::Auto);
        let mut generic = Engine::new(
            Box::new(model.clone().without_sparse_kernel()),
            source.description.clone(),
        )
        .unwrap();
        let before = sbmlsim_csolvers::sparse::kernel_refactorizations();
        let mut compiled = Engine::new(Box::new(model), source.description.clone()).unwrap();
        // twice: the second simulation factorizes afresh and finds the kernel again
        for _ in 0..2 {
            let a = generic.simulate(&req).unwrap();
            let b = compiled.simulate(&req).unwrap();
            let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&a.values), bits(&b.values), "n {n}: the bits");
            assert_eq!(generic.stats(), compiled.stats(), "n {n}: the counters");
        }
        assert!(
            compiled.stats().linear_setups > 2,
            "n {n}: {:?}",
            compiled.stats()
        );
        assert!(
            sbmlsim_csolvers::sparse::kernel_refactorizations() > before,
            "n {n}: the kernel did not apply"
        );
    }
}

#[test]
fn a_small_model_has_no_kernel() {
    let source = generate(&chain(sbmlsim_engine::SPARSE_THRESHOLD)).unwrap();
    assert!(!source.code.contains("_lu_refactor"));
}

/// Whether a module carries the kernels of the sparse LU (the names of their exports).
fn has_lu_exports(wasm: &[u8]) -> bool {
    let has = |name: &str| wasm.windows(name.len()).any(|w| w == name.as_bytes());
    let present = [
        sbmlsim_abi::LU_FINGERPRINT,
        sbmlsim_abi::LU_REFACTOR,
        sbmlsim_abi::LU_SOLVE,
    ]
    .map(has);
    assert!(present == [true; 3] || present == [false; 3], "{present:?}");
    present[0]
}

/// The kernels of the sparse LU in `model.wasm` (`lu_kernel.rs` of `sbmlsim-codegen`): the
/// engine in wasm gives with them the bits and the counters of its generic code, of a module
/// without them and of the native model, also where the refactorization is split into helper
/// functions above the limits of a function or above `Limits::lu_refactor_bytes`.
#[test]
fn the_kernels_of_model_wasm_give_the_bits_and_counters_of_the_generic_solver() {
    use sbmlsim_compiler::{CompileOptions, Limits, compile_with_limits};
    let runtime = sbmlsim_host::Runtime::embedded().unwrap();
    let options = CompileOptions {
        parameter_jacobian: false,
        ..CompileOptions::default()
    };
    for n in [12, 150] {
        let sbml = chain(n);
        let compile = |limits| compile_with_limits(&sbml, &options, limits).unwrap();
        let kernel = compile(Limits::default());
        let plain = compile(Limits {
            lu_kernel: 0,
            ..Limits::default()
        });
        // small functions: the refactorization of the larger chain in several helpers
        let split = compile(Limits {
            bytes: 12_000,
            ..Limits::default()
        });
        // the refactorization cut into helpers of a few columns, within the limits
        let cut = compile(Limits {
            lu_refactor_bytes: 300,
            ..Limits::default()
        });
        assert!(has_lu_exports(&kernel.wasm), "n {n}: no kernel");
        assert!(has_lu_exports(&split.wasm), "n {n}: no split kernel");
        assert!(has_lu_exports(&cut.wasm), "n {n}: no cut kernel");
        // the helpers and their calls
        assert!(cut.wasm.len() > kernel.wasm.len(), "n {n}: not cut");
        assert!(!has_lu_exports(&plain.wasm), "n {n}: a kernel");
        let desc = &kernel.description;
        let selections: Vec<String> = std::iter::once("time".to_string())
            .chain(desc.states.iter().map(|s| s.id.clone()))
            .collect();
        let req = request(selections, LinearSolver::Auto);
        let source = generate(&sbml).unwrap();
        let native =
            CModel::new(Library::build(&source.code).unwrap(), &source.description).unwrap();
        let mut reference = Engine::new(Box::new(native), source.description.clone()).unwrap();
        let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let mut instances: Vec<_> = [&kernel, &split, &cut, &plain]
            .iter()
            .map(|m| runtime.instantiate(&m.wasm, &m.description).unwrap())
            .collect();
        // twice: the second simulation factorizes afresh and finds the kernel again
        for _ in 0..2 {
            let r = reference.simulate(&req).unwrap();
            for (k, instance) in instances.iter_mut().enumerate() {
                let w = instance.simulate(&req).unwrap();
                assert_eq!(
                    bits(&r.values),
                    bits(&w.values),
                    "n {n}, module {k}: the bits"
                );
                assert_eq!(
                    reference.stats(),
                    instance.stats().unwrap(),
                    "n {n}, module {k}"
                );
            }
        }
        assert!(reference.stats().linear_setups > 2, "n {n}");
    }
}

#[test]
fn a_small_model_wasm_has_no_kernel() {
    let compiled = sbmlsim_compiler::compile(
        &chain(sbmlsim_engine::SPARSE_THRESHOLD),
        &sbmlsim_compiler::CompileOptions::default(),
    )
    .unwrap();
    assert!(!has_lu_exports(&compiled.wasm));
}
