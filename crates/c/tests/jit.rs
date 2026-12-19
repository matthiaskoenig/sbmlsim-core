//! The JIT target (`src/jit/`) against the C target: every function of `model/2` of a model
//! gives the bits of the C of the model at the same arguments, and a simulation gives the bits
//! and the counters of the C, the kernels of the sparse solver included, over the cases of the
//! SBML Test Suite (`testdata/cases`, which the tests skip with a note when it is absent) and
//! the models of `testdata/models`.

mod common;

use std::path::Path;
use std::sync::OnceLock;

use common::{Case, Random, cases, cell_model};
use sbmlsim_abi::{
    IntegratorSettings, LinearSolver, ModelDescription, ModelSizes, Output, SIMULATION_CONTRACT,
    SimulationRequest, Tolerance,
};
use sbmlsim_c::{BuildOptions, CError, CModel, Library, generate, jit};
use sbmlsim_engine::{Engine, ModelFns};

/// The options of the builds of the C of these tests: a cache of their own, kept between runs.
fn options() -> &'static BuildOptions {
    static OPTIONS: OnceLock<BuildOptions> = OnceLock::new();
    OPTIONS.get_or_init(|| {
        BuildOptions::with_cache_directory(
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("jit_c_cache"),
        )
    })
}

/// The C target and the JIT of `sbml`, `None` where the C target refuses the model or the JIT
/// refuses a model which reads its history.
fn both(sbml: &str) -> Option<(CModel, CModel, ModelDescription)> {
    let source = match generate(sbml) {
        Ok(source) => source,
        Err(CError::Unsupported { .. } | CError::Model(_)) => {
            assert!(
                jit(sbml).is_err(),
                "the JIT compiles a model the C target refuses"
            );
            return None;
        }
        Err(e) => panic!("{e}"),
    };
    let jitted = match jit(sbml) {
        Ok(j) => j,
        Err(CError::JitUnsupported { .. }) if source.description.n_delays != 0 => return None,
        Err(e) => panic!("the JIT refuses a model of the C target: {e}"),
    };
    // the descriptions hold NaN values, which `==` does not take as equal
    assert_eq!(
        format!("{:?}", jitted.description),
        format!("{:?}", source.description)
    );
    assert!(jitted.model.is_jit());
    let library = Library::build_with(&source.code, options()).unwrap();
    let c = CModel::new(library, &source.description).unwrap();
    assert_eq!(
        c.has_sparse_kernel(),
        jitted.model.has_sparse_kernel(),
        "the sparse kernels"
    );
    assert_eq!(
        c.sparse_kernel().map(|k| k.fingerprint),
        jitted.model.sparse_kernel().map(|k| k.fingerprint)
    );
    Some((c, jitted.model, source.description))
}

/// The same bits.
fn same(what: &str, c: &[f64], j: &[f64]) {
    for (k, (a, b)) in c.iter().zip(j).enumerate() {
        assert!(
            a.to_bits() == b.to_bits(),
            "{what}[{k}]: C {a:e} ({:#x}), JIT {b:e} ({:#x})",
            a.to_bits(),
            b.to_bits()
        );
    }
}

/// Every function of the two models at the initial values and at `rounds` perturbations.
fn compare_functions(c: &CModel, j: &CModel, desc: &ModelDescription, rounds: usize) {
    let sizes = ModelSizes::of(desc);
    let n_p = sizes.parameters as usize;
    let n_memory = n_p + sizes.constants as usize;
    let n_y = sizes.states as usize;
    let (mut pc, mut yc) = (vec![0.0; n_memory], vec![0.0; n_y]);
    let (mut pj, mut yj) = (pc.clone(), yc.clone());
    c.defaults(&mut pc, &mut yc);
    j.defaults(&mut pj, &mut yj);
    same("defaults p", &pc, &pj);
    same("defaults y", &yc, &yj);
    let fixed = vec![0u8; n_p + n_y];
    c.init(0.0, &mut pc, &mut yc, &fixed);
    j.init(0.0, &mut pj, &mut yj, &fixed);
    same("init p", &pc, &pj);
    same("init y", &yc, &yj);
    // a fixed entity keeps its value
    let mut fixed_some = fixed.clone();
    for (k, f) in fixed_some.iter_mut().enumerate() {
        *f = (k % 2) as u8;
    }
    let (mut pc2, mut yc2, mut pj2, mut yj2) = (pc.clone(), yc.clone(), pj.clone(), yj.clone());
    c.init(0.0, &mut pc2, &mut yc2, &fixed_some);
    j.init(0.0, &mut pj2, &mut yj2, &fixed_some);
    same("init fixed p", &pc2, &pj2);
    same("init fixed y", &yc2, &yj2);
    c.assign(0.0, &mut yc, &mut pc);
    j.assign(0.0, &mut yj, &mut pj);
    same("assign p", &pc, &pj);
    same("assign y", &yc, &yj);

    let mut random = Random(0x5eed + n_y as u64);
    let roots = sizes.roots as usize;
    let entries = sizes.jacobian_entries as usize;
    let selections = sizes.selections as usize;
    for round in 0..=rounds {
        let t = 0.25 * round as f64;
        let y: Vec<f64> = yc
            .iter()
            .map(|v| {
                if round == 0 {
                    *v
                } else {
                    v * random.between(0.5, 1.5) + random.between(-0.1, 0.1)
                }
            })
            .collect();
        let p = pc.clone();
        let run = |name: &str, len: usize, f: &dyn Fn(&CModel, &mut [f64])| {
            let (mut a, mut b) = (vec![0.0; len], vec![0.0; len]);
            f(c, &mut a);
            f(j, &mut b);
            same(&format!("{name} round {round}"), &a, &b);
        };
        run("rhs", n_y, &|m, o| m.rhs(t, &y, &p, o));
        run("jac", entries, &|m, o| m.jac(t, &y, &p, o));
        run("roots", roots, &|m, o| m.roots(t, &y, &p, o));
        let mask = vec![1u8; selections];
        run("selections", selections, &|m, o| {
            m.selections(t, &y, &p, &mask, o)
        });
        let half: Vec<u8> = (0..selections).map(|k| (k % 2) as u8).collect();
        run("selections masked", selections, &|m, o| {
            o.fill(-1234.5);
            m.selections(t, &y, &p, &half, o)
        });
        for (i, &n) in sizes.assignments.iter().enumerate() {
            let i = i as u32;
            assert_eq!(
                c.trigger(i, t, &y, &p),
                j.trigger(i, t, &y, &p),
                "trigger {i}"
            );
            same(
                &format!("priority {i}"),
                &[c.priority(i, t, &y, &p)],
                &[j.priority(i, t, &y, &p)],
            );
            same(
                &format!("delay {i}"),
                &[c.delay(i, t, &y, &p)],
                &[j.delay(i, t, &y, &p)],
            );
            let n = n as usize;
            let mut values = vec![0.0; n];
            run(&format!("event_values {i}"), n, &|m, o| {
                m.event_values(i, t, &y, &p, o)
            });
            c.event_values(i, t, &y, &p, &mut values);
            let (mut y1, mut p1, mut y2, mut p2) = (y.clone(), p.clone(), y.clone(), p.clone());
            c.event_apply(i, t, &values, &mut y1, &mut p1);
            j.event_apply(i, t, &values, &mut y2, &mut p2);
            same(&format!("event_apply {i} y"), &y1, &y2);
            same(&format!("event_apply {i} p"), &p1, &p2);
        }
        if let Some(pattern) = &desc.jacobian_p {
            for column in 0..pattern.columns() {
                let rows = pattern.rows(column).len();
                for len in [rows, rows + 1] {
                    let (mut a, mut b) = (vec![0.0; len], vec![0.0; len]);
                    let ra = c.jac_p(column, t, &y, &p, &mut a);
                    let rb = j.jac_p(column, t, &y, &p, &mut b);
                    assert_eq!(ra, rb, "jac_p {column} of {len}");
                    same(&format!("jac_p {column}"), &a, &b);
                }
            }
        }
    }
}

/// The request of a simulation of `desc` from 0 to `end` over `steps` steps.
fn request(
    selections: Vec<String>,
    start: f64,
    end: f64,
    steps: u32,
    solver: LinearSolver,
) -> SimulationRequest {
    SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start,
        end,
        output: Output::Uniform { steps },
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

/// A simulation of either model gives the same bits and counters (or the same error).
fn compare_simulations(c: &CModel, j: &CModel, desc: &ModelDescription, req: &SimulationRequest) {
    let mut ec = Engine::new(Box::new(c.clone()), desc.clone()).unwrap();
    let mut ej = Engine::new(Box::new(j.clone()), desc.clone()).unwrap();
    match (ec.simulate(req), ej.simulate(req)) {
        (Ok(a), Ok(b)) => {
            assert_eq!(a.n_rows, b.n_rows);
            same("simulation", &a.values, &b.values);
            assert_eq!(ec.stats(), ej.stats(), "the counters");
        }
        (Err(a), Err(b)) => assert_eq!(a.to_string(), b.to_string()),
        (a, b) => panic!("C {:?}, JIT {:?}", a.map(|r| r.n_rows), b.map(|r| r.n_rows)),
    }
}

#[test]
fn activations_across_batches_and_dependencies_match_the_c_target() {
    let mut parameters = String::new();
    let mut rules = String::new();
    // Cross a batch boundary, then consume a just-written output in the next layer.
    for i in 0..40 {
        let input = if i < 36 { "x" } else { "a35" };
        parameters.push_str(&format!(r#"<parameter id="a{i}" constant="false"/>"#));
        rules.push_str(&format!(
            r#"<assignmentRule variable="a{i}"><math {}><apply><tanh/><apply><times/><ci>{input}</ci><cn>{i}</cn></apply></apply></math></assignmentRule>"#,
            common::MATH
        ));
    }
    let sbml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
        <model><listOfParameters><parameter id="x" value="0.03" constant="false"/>{parameters}</listOfParameters>
        <listOfRules>{rules}<rateRule variable="x"><math {}><ci>a39</ci></math></rateRule></listOfRules></model></sbml>"#,
        common::MATH
    );
    let (c, j, desc) = both(&sbml).unwrap();
    compare_functions(&c, &j, &desc, 8);
}

#[test]
fn the_cell_model_gives_the_bits_of_the_c_target() {
    let (c, j, desc) = both(&cell_model()).unwrap();
    compare_functions(&c, &j, &desc, 8);
    let selections: Vec<String> = std::iter::once("time".to_string())
        .chain(desc.states.iter().map(|s| s.id.clone()))
        .collect();
    for solver in [LinearSolver::Dense, LinearSolver::Sparse] {
        compare_simulations(
            &c,
            &j,
            &desc,
            &request(selections.clone(), 0.0, 100.0, 50, solver),
        );
    }
}

#[test]
fn the_sparse_kernels_give_the_bits_of_the_c_target() {
    // a stiff chain of a feedback, which the sparse solver integrates through the kernels
    for n in [12, 150] {
        let sbml = chain(n);
        let (c, j, desc) = both(&sbml).unwrap();
        assert!(j.has_sparse_kernel(), "n {n}: no kernel");
        compare_functions(&c, &j, &desc, 2);
        let selections: Vec<String> = std::iter::once("time".to_string())
            .chain(desc.states.iter().map(|s| s.id.clone()))
            .collect();
        compare_simulations(
            &c,
            &j,
            &desc,
            &request(selections, 0.0, 100.0, 50, LinearSolver::Sparse),
        );
    }
}

#[test]
fn a_model_which_reads_its_history_is_refused() {
    const M: &str = common::MATH;
    let sbml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="d"><listOfParameters><parameter id="x" value="1" constant="false"/></listOfParameters><listOfRules><rateRule variable="x"><math {M}><apply><minus/><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/delay">delay</csymbol><ci>x</ci><cn>1</cn></apply></apply></math></rateRule></listOfRules></model></sbml>"#
    );
    generate(&sbml).expect("the C target compiles it");
    let refused = jit(&sbml).map(|_| ());
    assert!(
        matches!(refused, Err(CError::JitUnsupported { .. })),
        "{refused:?}"
    );
}

#[test]
fn every_case_of_the_suite_gives_the_bits_of_the_c_target() {
    let Some(dir) = cases() else { return };
    let mut dirs: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("case.json").is_file() && p.join("model.xml").is_file())
        .collect();
    dirs.sort();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let failures = std::sync::Mutex::new(Vec::new());
    let compared = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for chunk in dirs.chunks(dirs.len().div_ceil(threads)) {
            let (failures, compared) = (&failures, &compared);
            scope.spawn(move || {
                for case_dir in chunk {
                    let result = std::panic::catch_unwind(|| {
                        let case = Case::read(case_dir);
                        let Some((c, j, desc)) = both(&case.sbml) else {
                            return;
                        };
                        compared.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        compare_functions(&c, &j, &desc, 2);
                        compare_simulations(
                            &c,
                            &j,
                            &desc,
                            &request(
                                case.selections.clone(),
                                case.start,
                                case.start + case.duration,
                                case.steps,
                                LinearSolver::Auto,
                            ),
                        );
                    });
                    if let Err(panic) = result {
                        let message = panic
                            .downcast_ref::<String>()
                            .cloned()
                            .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                            .unwrap_or_default();
                        failures
                            .lock()
                            .unwrap()
                            .push(format!("{}: {message}", case_dir.display()));
                    }
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    let compared = compared.into_inner();
    eprintln!("{compared} of {} cases compared", dirs.len());
    // the C target refuses some cases and the JIT those which read their history; the others
    // are most of the suite
    assert!(
        compared * 10 > dirs.len() * 8,
        "only {compared} of {} cases compared",
        dirs.len()
    );
    assert!(
        failures.is_empty(),
        "{} of {} cases differ:\n{}",
        failures.len(),
        dirs.len(),
        failures.join("\n")
    );
}

/// A chain of `n` species of Hill kinetics with a feedback of the last on the first, as in
/// `lu_kernel.rs`.
fn chain(n: usize) -> String {
    const M: &str = common::MATH;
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
