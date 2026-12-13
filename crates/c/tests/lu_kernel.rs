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
