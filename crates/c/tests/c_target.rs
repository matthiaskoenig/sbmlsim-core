//! The C target against the WebAssembly model: the same description, the same right hand side
//! and Jacobian up to the math library, the same simulations within the tolerances of the
//! integration, and the cache of the compiled libraries.
//!
//! The tests over `testdata/cases` skip with a note when the directory is absent, see
//! `common`.

mod common;

use std::fs;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use common::{
    ALGEBRAIC_CASES, Case, EVENT_CASES, Random, cases, cell_model, cell_parameter_sets, uptake,
};
use sbmlsim_abi::{
    IntegratorSettings, ModelDescription, Output, SIMULATION_CONTRACT, SimulationRequest,
    SimulationResult, Tolerance,
};
use sbmlsim_c::{
    BuildOptions, CError, CModel, CSource, Library, generate, generate_model, generate_with,
};
use sbmlsim_compiler::{CompileOptions, CompiledModel, compile};
use sbmlsim_engine::{Engine, ModelFns};
use sbmlsim_host::Runtime;

const MATH: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::embedded().unwrap())
}

/// The C source, its library and the model of it.
fn native(sbml: &str) -> (CSource, CModel) {
    native_driven(sbml, &[])
}

/// [`native`] with the species `driven` driven.
fn native_driven(sbml: &str, driven: &[String]) -> (CSource, CModel) {
    let source = generate_with(sbml, driven).unwrap();
    let library = Library::build(&source.code).unwrap();
    let model = CModel::new(library, &source.description).unwrap();
    (source, model)
}

/// The WebAssembly model of the options which give the description of the C target (no
/// `model_jac_p`).
fn wasm(sbml: &str) -> CompiledModel {
    wasm_driven(sbml, &[])
}

/// [`wasm`] with the species `driven` driven.
fn wasm_driven(sbml: &str, driven: &[String]) -> CompiledModel {
    let options = CompileOptions {
        parameter_jacobian: false,
        driven: driven.to_vec(),
        ..CompileOptions::default()
    };
    compile(sbml, &options).unwrap()
}

fn request(
    start: f64,
    end: f64,
    steps: u32,
    selections: &[String],
    preinit: Vec<(String, f64)>,
    tolerance: (f64, f64),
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
        preinit,
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: selections.to_vec(),
        settings: IntegratorSettings {
            relative_tolerance: tolerance.0,
            absolute_tolerance: Tolerance::Scalar(tolerance.1),
            ..IntegratorSettings::default()
        },
        seed: Some(1),
    }
}

#[test]
fn spt_matches_wasm_model() {
    let sbml = cell_model();
    let (source, model) = native(&sbml);
    let compiled = wasm(&sbml);
    // the description is the one of the WebAssembly target, built by the same builder
    assert_eq!(source.description, compiled.description);
    let description = &source.description;
    let mut engine = Engine::new(Box::new(model), description.clone()).unwrap();
    let mut instance = runtime()
        .instantiate(&compiled.wasm, &compiled.description)
        .unwrap();
    let states: Vec<String> = description.states.iter().map(|s| s.id.clone()).collect();
    assert_eq!(states.len(), 7);

    for (set, preinit) in cell_parameter_sets().into_iter().enumerate() {
        let req = request(0.0, 1440.0, 99, &states, preinit.clone(), (1e-10, 1e-12));
        let c = engine.simulate(&req).unwrap();
        let w = instance.simulate(&req).unwrap();
        assert_eq!(c.columns, w.columns);
        assert_eq!(c.n_rows, 100);
        for (k, (a, b)) in c.values.iter().zip(&w.values).enumerate() {
            assert!(
                (a - b).abs() <= 1e-6 * b.abs() + 1e-9,
                "set {set} {preinit:?}: {} at row {}: C {a}, wasm {b}",
                c.columns[k % c.columns.len()],
                k / c.columns.len()
            );
        }
    }
}

#[test]
fn the_library_carries_the_algebraic_root_certificate() {
    let independent =
        include_str!("../../../bench/performance-review/solver/models/independent_root.xml");
    let dependent =
        include_str!("../../../bench/performance-review/solver/models/dependent_root.xml");
    let (source, model) = native(independent);
    assert!(model.roots_independent_of_algebraic());
    let json = serde_json::to_value(&source.description).unwrap();
    assert!(json.get("roots_independent_of_algebraic").is_none());
    assert_eq!(source.description, wasm(independent).description);

    // State and root vector sizes alone do not identify the algebraic suffix.
    let mut changed = source.description.clone();
    changed.n_algebraic += 1;
    let library = Library::build(&source.code).unwrap();
    assert!(
        !CModel::new(library, &changed)
            .unwrap()
            .roots_independent_of_algebraic()
    );

    // An older library of the very same model and description has no certificate symbol.
    let old = source
        .code
        .replace("roots_independent_of_algebraic", "unrecognized_certificate");
    let library = Library::build(&old).unwrap();
    let legacy = CModel::new(library, &source.description).unwrap();
    assert!(!legacy.roots_independent_of_algebraic());
    let (_, dependent) = native(dependent);
    assert!(!dependent.roots_independent_of_algebraic());
}

/// A model of three states whose rates apply every operator of the math to them, each in a
/// domain where it is defined at states in `(0, 1)`.
fn operators() -> String {
    let ci = |id: &str| format!("<ci>{id}</ci>");
    let cn = |x: f64| format!("<cn>{x}</cn>");
    let ap = |op: &str, args: &[String]| format!("<apply><{op}/>{}</apply>", args.concat());
    let ap1 = |op: &str, arg: &str| format!("<apply><{op}/>{arg}</apply>");
    let (x, y, z) = (ci("x"), ci("y"), ci("z"));
    let one_plus = |a: &String| ap("plus", &[cn(1.0), a.clone()]);
    let terms_x = [
        ap1("exp", &x),
        ap1("ln", &y),
        ap1("log", &x),
        format!("<apply><log/><logbase>{}</logbase>{}</apply>", cn(2.0), z),
        ap("power", &[x.clone(), y.clone()]),
        ap1("root", &z),
        format!("<apply><root/><degree>{}</degree>{}</apply>", cn(3.0), y),
        ap("abs", &[ap("minus", &[x.clone(), y.clone()])]),
        ap1("sin", &x),
        ap1("cos", &y),
        ap1("tan", &z),
        ap1("sec", &x),
        ap1("csc", &y),
        ap1("cot", &z),
    ];
    let terms_y = [
        ap1("sinh", &x),
        ap1("cosh", &y),
        ap1("tanh", &z),
        ap1("sech", &x),
        ap1("csch", &y),
        ap1("coth", &z),
        ap1("arcsin", &x),
        ap1("arccos", &y),
        ap1("arctan", &z),
        ap("arcsec", &[one_plus(&x)]),
        ap("arccsc", &[one_plus(&y)]),
        ap1("arccot", &z),
    ];
    let terms_z = [
        ap1("arcsinh", &x),
        ap("arccosh", &[one_plus(&y)]),
        ap("arctanh", &[ap("times", &[cn(0.5), z.clone()])]),
        ap1("arcsech", &x),
        ap1("arccsch", &y),
        ap("arccoth", &[one_plus(&z)]),
        ap("max", &[x.clone(), y.clone(), z.clone()]),
        ap("min", &[x.clone(), y.clone()]),
        ap("rem", &[ap("times", &[cn(7.0), x.clone()]), y.clone()]),
        ap("times", &[ap("quotient", &[cn(7.0), y.clone()]), x.clone()]),
        ap(
            "times",
            &[
                ap("floor", &[ap("times", &[cn(3.0), x.clone()])]),
                y.clone(),
            ],
        ),
        ap(
            "times",
            &[
                ap("ceiling", &[ap("times", &[cn(3.0), y.clone()])]),
                z.clone(),
            ],
        ),
        ap("divide", &[x.clone(), y.clone()]),
        format!(
            "<piecewise><piece>{}{}</piece><piece>{}{}</piece><otherwise>{}</otherwise></piecewise>",
            ap("times", &[x.clone(), y.clone()]),
            ap(
                "and",
                &[
                    ap("lt", &[x.clone(), y.clone()]),
                    ap("gt", &[z.clone(), cn(0.5)])
                ]
            ),
            ap("times", &[x.clone(), z.clone()]),
            ap(
                "or",
                &[
                    ap("eq", &[x.clone(), z.clone()]),
                    ap(
                        "xor",
                        &[
                            ap("geq", &[y.clone(), z.clone()]),
                            ap("leq", &[x.clone(), cn(0.25)])
                        ]
                    ),
                    ap(
                        "implies",
                        &[
                            ap("neq", &[x.clone(), y.clone()]),
                            ap("not", &[ap("lt", &[x.clone(), y.clone(), z.clone()])])
                        ]
                    ),
                ]
            ),
            ap1("minus", &y),
        ),
    ];
    let rate = |id: &str, terms: &[String]| {
        format!(
            r#"<rateRule variable="{id}"><math {MATH}>{}</math></rateRule>"#,
            ap("plus", terms)
        )
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="operators">
    <listOfParameters>
      <parameter id="x" value="0.3" constant="false"/>
      <parameter id="y" value="0.6" constant="false"/>
      <parameter id="z" value="0.8" constant="false"/>
    </listOfParameters>
    <listOfRules>{}{}{}</listOfRules>
  </model>
</sbml>"#,
        rate("x", &terms_x),
        rate("y", &terms_y),
        rate("z", &terms_z)
    )
}

/// Whether two values agree within `relative` of the larger one, NaN with NaN.
fn agrees(a: f64, b: f64, relative: f64) -> bool {
    a == b || (a.is_nan() && b.is_nan()) || (a - b).abs() <= relative * a.abs().max(b.abs())
}

/// The right hand side and the Jacobian of the C model and of the WebAssembly model at 100
/// random states and times: the same expressions in the same order, the math functions of
/// `<math.h>` (but `exp`, `log` and `pow`, which are those of mathlib) against those of mathlib.
fn compare_functions(sbml: &str, state: impl Fn(&mut Random, f64) -> f64) {
    compare_driven_functions(sbml, &[], state);
}

/// [`compare_functions`] with the species `driven` driven, each sample with a random path of
/// every species: the C model computes its constants from the parameters of every call.
fn compare_driven_functions(
    sbml: &str,
    driven: &[String],
    state: impl Fn(&mut Random, f64) -> f64,
) {
    let (source, model) = native_driven(sbml, driven);
    let compiled = wasm_driven(sbml, driven);
    assert_eq!(source.description, compiled.description);
    let description: &ModelDescription = &source.description;
    assert_eq!(description.driven.len(), driven.len());
    let mut functions = runtime()
        .model_functions(&compiled.wasm, &compiled.description)
        .unwrap();
    let mut parameters: Vec<f64> = description.parameters.iter().map(|e| e.initial).collect();
    let n_constants = description.n_constants as usize;
    let nnz = description.jacobian.pattern().row_idx.len();
    let mut random = Random(13);
    for _ in 0..100 {
        let t = random.between(0.0, 100.0);
        // positive paths: at most 10 time units from their reference
        for d in &description.driven {
            parameters[d.value as usize] = random.between(1.0, 5.0);
            parameters[d.slope as usize] = random.between(-0.05, 0.05);
        }
        if let Some(t_ref) = description.t_ref {
            parameters[t_ref as usize] = random.between(t - 10.0, t);
        }
        let y: Vec<f64> = description
            .states
            .iter()
            .map(|e| state(&mut random, e.initial))
            .collect();
        let rhs = functions.rhs(t, &y, &parameters).unwrap();
        let jac = functions.jac(t, &y, &parameters).unwrap();

        let mut cy = y.clone();
        let mut cp = parameters.clone();
        cp.resize(parameters.len() + n_constants, 0.0);
        model.assign(t, &mut cy, &mut cp);
        let mut c_rhs = vec![0.0; y.len()];
        model.rhs(t, &cy, &cp, &mut c_rhs);
        let mut c_jac = vec![0.0; nnz];
        model.jac(t, &cy, &cp, &mut c_jac);

        for (k, (a, b)) in c_rhs.iter().zip(&rhs).enumerate() {
            assert!(
                agrees(*a, *b, 1e-13),
                "rhs {k} at t {t}, y {y:?}: {a} != {b}"
            );
        }
        for (k, (a, b)) in c_jac.iter().zip(&jac).enumerate() {
            assert!(
                agrees(*a, *b, 1e-13),
                "jac {k} at t {t}, y {y:?}: {a} != {b}"
            );
        }
    }
}

/// The native model of a driven model ([`generate_with`]) against the module of the compiler
/// with the same species driven: the description, the right hand side and the Jacobian along
/// random paths, and the refusal of a species the transform refuses.
#[test]
fn driven_rhs_and_jacobian_match_wasm() {
    let ids = |ids: &[&str]| -> Vec<String> { ids.iter().map(|id| id.to_string()).collect() };
    compare_driven_functions(
        &cell_model(),
        &ids(&["S_ext", "P_ext"]),
        |random, initial| initial.abs().max(1e-3) * random.between(0.0, 2.0),
    );
    compare_driven_functions(&uptake(), &ids(&["X"]), |random, _| {
        random.between(0.0, 1.0)
    });
    // the native model of the driven model representation
    let doc = sbmlsim_sbml::read(&uptake()).unwrap();
    let model = sbmlsim_ir::driven::apply(sbmlsim_ir::build(&doc).unwrap(), &ids(&["X"])).unwrap();
    assert_eq!(
        generate_with(&uptake(), &ids(&["X"])).unwrap(),
        generate_model(&model).unwrap()
    );
    assert_eq!(
        generate_with(&uptake(), &[]).unwrap(),
        generate(&uptake()).unwrap()
    );
    for id in ["k", "Q"] {
        let error = generate_with(&uptake(), &ids(&[id])).unwrap_err();
        assert!(matches!(error, CError::Model(_)), "{error:?}");
        assert!(error.to_string().contains(id), "{error}");
    }
}

#[test]
fn rhs_and_jacobian_match_wasm() {
    compare_functions(&cell_model(), |random, initial| {
        initial.abs().max(1e-3) * random.between(0.0, 2.0)
    });
    compare_functions(&operators(), |random, _| random.between(0.05, 0.95));
}

/// A model of expressions nested deeper than [`sbmlsim_c::MAX_NESTING`]: a chain of 97
/// operations on a `piecewise` (in the rate, which adds a level, the `piecewise` is at twice
/// the nesting, where it goes into a local as a lazy chain of `if`s), a `piecewise` of 60
/// pieces and a `max` of 60 arguments (of the time, so its derivative is no piecewise of 60
/// levels).
fn deep() -> String {
    let mut chain = "<piecewise><piece><ci>x</ci><apply><lt/><ci>x</ci><cn>0.5</cn></apply></piece><otherwise><apply><times/><cn>2</cn><ci>x</ci></apply></otherwise></piecewise>".to_string();
    for k in 0..97 {
        let op = if k % 2 == 0 { "times" } else { "plus" };
        chain = format!("<apply><{op}/>{chain}<cn>1.001</cn></apply>");
    }
    let pieces: String = (0..60)
        .map(|k| {
            format!(
                "<piece><cn>{k}</cn><apply><lt/><ci>x</ci><cn>{}</cn></apply></piece>",
                f64::from(k) / 60.0
            )
        })
        .collect();
    let arguments: String = (0..60)
        .map(|k| {
            format!(
                r#"<apply><times/><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol><cn>{}</cn></apply>"#,
                f64::from(k % 7)
            )
        })
        .collect();
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="deep"><listOfParameters><parameter id="x" value="0.5" constant="false"/></listOfParameters><listOfRules><rateRule variable="x"><math {MATH}><apply><plus/>{chain}<piecewise>{pieces}<otherwise><cn>-1</cn></otherwise></piecewise><apply><max/>{arguments}</apply></apply></math></rateRule></listOfRules></model></sbml>"#
    )
}

#[test]
fn deep_expressions_stay_within_the_nesting_of_compilers() {
    let source = generate(&deep()).unwrap();
    let mut depth = 0usize;
    let mut deepest = 0;
    for c in source.code.chars() {
        match c {
            '(' | '[' | '{' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    // clang refuses 256 nested brackets
    assert!(deepest < 200, "{deepest}");
    assert!(source.code.contains("do {"), "{}", source.code);
    compare_functions(&deep(), |random, _| random.between(0.0, 1.0));
}

/// Simulates a case of the suite on the native engine with the C model, at the tolerance of
/// the runner (1e-12), and compares every value but the time with its expected results by the
/// rule of the suite.
fn check_case(dir: &Path) {
    let case = Case::read(dir);
    let (source, model) = native(&case.sbml);
    let mut engine = Engine::new(Box::new(model), source.description).unwrap();
    let req = request(
        case.start,
        case.start + case.duration,
        case.steps,
        &case.selections,
        vec![],
        (1e-12, 1e-12),
    );
    let observed: SimulationResult = engine.simulate(&req).unwrap();

    let expected = fs::read_to_string(dir.join("expected.csv")).unwrap();
    let rows: Vec<Vec<f64>> = expected
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split(',').map(|x| x.trim().parse().unwrap()).collect())
        .collect();
    let (abs_tol, rel_tol) = (case.absolute_tolerance, case.relative_tolerance);
    let n = case.selections.len();
    assert_eq!(observed.n_rows, rows.len(), "{}", dir.display());
    for (r, row) in rows.iter().enumerate() {
        for (c, expected) in row.iter().enumerate().skip(1) {
            let value = observed.values[r * n + c];
            assert!(
                (expected - value).abs() <= abs_tol + rel_tol * expected.abs(),
                "{}: {} at row {r}: {value}, expected {expected}",
                dir.display(),
                case.selections[c]
            );
        }
    }
}

#[test]
fn event_model_matches_wasm() {
    let Some(cases) = cases() else { return };
    for case in EVENT_CASES.iter().chain(&ALGEBRAIC_CASES) {
        check_case(&cases.join(case));
    }
}

/// A small model: `y' = -k y` with an assignment rule.
fn decay() -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="decay_cache"><listOfParameters><parameter id="k" value="0.5" constant="true"/><parameter id="y" value="1" constant="false"/><parameter id="h" constant="false"/></listOfParameters><listOfRules><assignmentRule variable="h"><math {MATH}><apply><divide/><cn>0.7</cn><ci>k</ci></apply></math></assignmentRule><rateRule variable="y"><math {MATH}><apply><times/><apply><minus/><ci>k</ci></apply><ci>y</ci></apply></math></rateRule></listOfRules></model></sbml>"#
    )
}

#[test]
fn cache_reuses_library() {
    let cache = tempfile::tempdir().unwrap();
    let options = BuildOptions {
        cache_dir: cache.path().to_path_buf(),
        ..BuildOptions::from_env().unwrap()
    };
    let source = generate(&decay()).unwrap();
    let first = Library::build_with(&source.code, &options).unwrap();
    let path = first.path().to_path_buf();
    assert!(path.starts_with(cache.path()), "{}", path.display());
    // unloaded, so the second build finds the library in the cache directory
    drop(first);
    // the library is dated a day after the epoch, which a compilation of it again would
    // replace with the time it wrote the file at, however fast or slow it is
    let modified = std::time::UNIX_EPOCH + Duration::from_secs(86_400);
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();

    let second = Library::build_with(&source.code, &options).unwrap();
    assert_eq!(second.path(), path);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    let libraries = fs::read_dir(cache.path())
        .unwrap()
        .filter(|e| {
            let name = e.as_ref().unwrap().file_name();
            name.to_string_lossy()
                .ends_with(std::env::consts::DLL_SUFFIX)
        })
        .count();
    assert_eq!(libraries, 1);

    // a library which is loaded is the one of the process
    let third = Library::build_with(&source.code, &options).unwrap();
    assert!(Arc::ptr_eq(&second, &third));
    let model = CModel::new(third, &source.description).unwrap();
    let mut engine = Engine::new(Box::new(model), source.description.clone()).unwrap();
    let ids = vec!["y".to_string(), "h".to_string()];
    let result = engine
        .simulate(&request(0.0, 2.0, 2, &ids, vec![], (1e-10, 1e-12)))
        .unwrap();
    // the columns are the time, y and h; the row of t = 2
    assert_eq!(result.columns, ["time", "y", "h"]);
    assert!(
        (result.values[7] - (-1.0f64).exp()).abs() < 1e-8,
        "{result:?}"
    );
    assert_eq!(result.values[8], 0.7 / 0.5);
}

#[test]
fn an_unloadable_cache_entry_is_repaired() {
    let cache = tempfile::tempdir().unwrap();
    let options = BuildOptions::with_cache_directory(cache.path().into());
    let source = generate(&decay()).unwrap();
    let path = Library::build_with(&source.code, &options)
        .unwrap()
        .path()
        .to_owned();
    fs::write(&path, b"incomplete library").unwrap();
    let rebuilt = Library::build_with(&source.code, &options).unwrap();
    assert_eq!(rebuilt.path(), path);
    CModel::new(rebuilt, &source.description).unwrap();
}

#[test]
fn missing_compiler_is_an_error() {
    let cache = tempfile::tempdir().unwrap();
    let options = BuildOptions {
        compiler: "/nonexistent/cc".to_string(),
        cache_dir: cache.path().to_path_buf(),
    };
    let source = generate(&decay()).unwrap();
    match Library::build_with(&source.code, &options) {
        Err(error @ CError::NoCompiler { .. }) => {
            assert_eq!(
                error,
                CError::NoCompiler {
                    command: "/nonexistent/cc".to_string()
                }
            );
            assert!(error.to_string().contains("/nonexistent/cc"), "{error}");
        }
        other => panic!("{other:?}"),
    }
}

fn rate_model(math: &str) -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m"><listOfParameters><parameter id="x" value="1" constant="false"/></listOfParameters><listOfRules><rateRule variable="x"><math {MATH}>{math}</math></rateRule></listOfRules></model></sbml>"#
    )
}

#[test]
fn native_history_callback_checks_bounds_and_integrates_delayed_feedback() {
    let delay = rate_model(
        r#"<apply><minus/><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/delay">delay</csymbol><ci>x</ci><cn>1</cn></apply></apply>"#,
    );
    let (source, delayed) = native(&delay);
    let mut engine = Engine::new(Box::new(delayed), source.description).unwrap();
    let result = engine
        .simulate(&request(0., 2., 4, &["x".into()], vec![], (1e-10, 1e-12)))
        .unwrap();
    // x'=-x(t-1), with constant prehistory 1: x(1)=0, x(2)=-1/2.
    assert!(result.values[5].abs() < 1e-7, "{result:?}");
    assert!((result.values[9] + 0.5).abs() < 1e-7);
    // A forged table pointer is rejected inside the actual compiled callback,
    // before dereferencing outside the history view.
    let source = generate(&delay).unwrap();
    // Force the portable implementation as well on little-endian CI hosts.
    let portable = source
        .code
        .replace("#define HIST_LE 1", "#define HIST_LE 0");
    assert_ne!(portable, source.code);
    for code in [&source.code, &portable] {
        let model = CModel::new(Library::build(code).unwrap(), &source.description).unwrap();
        let mut arena = vec![0u8; 256];
        use sbmlsim_abi::history as h;
        for (field, word) in [
            (h::SCRATCH, 112u32),
            (h::CAPACITY, 1),
            (h::FIXED, 104),
            (h::N_RECORDS, 1),
            (h::RECORDS, u32::MAX),
        ] {
            let at = field as usize;
            arena[at..at + 4].copy_from_slice(&word.to_le_bytes());
        }
        let params =
            vec![0.; source.description.parameters.len() + source.description.n_constants as usize];
        model.set_history(&arena, &[(0, arena.len())], 0).unwrap();
        let mut derivative = [0.0];
        model.rhs(2., &[1.], &params, &mut derivative);
        assert!(model.check_error().is_err());
        assert!(
            model
                .read_history_status(&mut arena[..h::HEADER_BYTES as usize])
                .is_err()
        );
        assert!(derivative[0].is_nan());

        // Reinstall a valid serialized prehistory in the same instance. Read a
        // nontrivial IEEE pattern into native scratch and write MIN_LAG back as LE.
        let prior = f64::from_bits(0x40123456789abcde);
        let at = h::DEFAULT_Y as usize;
        arena[at..at + 4].copy_from_slice(&160u32.to_le_bytes());
        arena[160..168].copy_from_slice(&prior.to_le_bytes());
        let at = h::MIN_LAG as usize;
        arena[at..at + 8].copy_from_slice(&f64::INFINITY.to_le_bytes());
        model.set_history(&arena, &[(0, arena.len())], 0).unwrap();
        model.rhs(0., &[1.], &params, &mut derivative);
        model.check_error().unwrap();
        assert_eq!(derivative[0].to_bits(), (-prior).to_bits());
        let mut header = [0u8; h::HEADER_BYTES as usize];
        assert!(model.read_history_status(&mut header).unwrap());
        assert_eq!(header[at..at + 8], 1.0_f64.to_le_bytes());
    }
}

#[test]
fn state_dependent_factorial_uses_colored_rhs_differences() {
    let factorial = rate_model("<apply><factorial/><ci>x</ci></apply>");
    let (source, model) = native(&factorial);
    let reference = wasm(&factorial);
    assert_eq!(source.description.jacobian, reference.description.jacobian);
    assert!(matches!(
        source.description.jacobian,
        sbmlsim_abi::JacobianKind::ColoredDifference { .. }
    ));
    let mut engine = Engine::new(Box::new(model), source.description).unwrap();
    let req = request(0.0, 0.1, 8, &["x".into()], vec![], (1e-10, 1e-12));
    let native = engine.simulate(&req).unwrap();
    let expected = runtime()
        .instantiate(&reference.wasm, &reference.description)
        .unwrap()
        .simulate(&req)
        .unwrap();
    assert!(engine.stats().jacobian_rhs_evals > 0);
    assert_eq!(native.columns, expected.columns);
    for (a, b) in native.values.iter().zip(expected.values) {
        assert!((a - b).abs() < 1e-8);
    }
}

#[test]
fn invalid_sbml_is_a_model_error() {
    assert!(matches!(generate("<sbml"), Err(CError::Model(_))));
}

#[test]
fn assigned_constants_follow_each_call_but_initial_fixed_values_stay_fixed() {
    // h = 0.7 / k. Reading h in the RHS makes its derived slot observable.
    let xml = decay().replace("<minus/><ci>k</ci>", "<minus/><ci>h</ci>");
    let doc = sbmlsim_sbml::read(&xml).unwrap();
    let source = sbmlsim_c::generate_document_with_parameter_jacobian(&doc, &[], true).unwrap();
    let desc = &source.description;
    let model = CModel::new(Library::build(&source.code).unwrap(), desc).unwrap();
    let slot = |id| desc.parameters.iter().position(|p| p.id == id).unwrap();
    let (k, h) = (slot("k"), slot("h"));
    let mut p = vec![0.0; desc.parameters.len() + desc.n_constants as usize];
    let mut y = vec![0.0; desc.states.len()];
    let mut fixed = vec![0; desc.parameters.len() + desc.states.len()];
    model.defaults(&mut p, &mut y);
    p[h] = 123.0;
    fixed[h] = 1;
    model.init(0.0, &mut p, &mut y, &fixed);
    assert_eq!(p[h], 123.0);
    let mut rate = [0.0];
    model.rhs(0.0, &y, &p, &mut rate);
    assert_eq!(rate, [-1.4]);

    for value in [2.0, 0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        p[k] = value;
        model.assign(0.0, &mut y, &mut p);
        let expected = 0.7 / value;
        assert_eq!(p[h].to_bits(), expected.to_bits());
        model.rhs(0.0, &y, &p, &mut rate);
        // SBML unary minus is compiled as a subtraction from positive zero.
        let expected_rate = (0.0 - expected) * y[0];
        if expected_rate.is_nan() {
            assert!(rate[0].is_nan());
        } else {
            assert_eq!(rate[0].to_bits(), expected_rate.to_bits());
        }
    }
    p[k] = 2.0;
    model.assign(0.0, &mut y, &mut p);
    let mut derivative = [0.0];
    assert!(model.jac_p(k, 0.0, &y, &p, &mut derivative));
    assert_eq!(derivative, [0.175]);
}

#[test]
fn optional_parameter_column_checks_the_compiled_length_before_writing() {
    let xml = decay();
    let doc = sbmlsim_sbml::read(&xml).unwrap();
    let source = sbmlsim_c::generate_document_with_parameter_jacobian(&doc, &[], true).unwrap();
    let without = sbmlsim_c::generate_document_with_parameter_jacobian(&doc, &[], false).unwrap();
    assert_eq!(generate(&xml).unwrap(), without);
    let old = Library::build(&without.code).unwrap();
    assert!(CModel::new(old, &source.description).is_err());
    let mut desc = source.description.clone();
    let k = desc.parameters.iter().position(|p| p.id == "k").unwrap();
    // A caller can supply a description independently of a compiled library.
    let pattern = desc.jacobian_p.as_mut().unwrap();
    pattern.col_ptr.fill(0);
    pattern.row_idx.clear();
    let model = CModel::new(Library::build(&source.code).unwrap(), &desc).unwrap();
    let mut p = vec![0.0; desc.parameters.len() + desc.n_constants as usize];
    let mut y = vec![0.0; desc.states.len()];
    model.defaults(&mut p, &mut y);
    let mut sentinel = [123.0, 456.0];
    assert!(!model.jac_p(k, 0.0, &y, &p, &mut sentinel[..0]));
    assert!(!model.jac_p(k, 0.0, &y, &p, &mut sentinel));
    assert!(!model.jac_p(usize::MAX, 0.0, &y, &p, &mut sentinel[..0]));
    assert_eq!(sentinel, [123.0, 456.0]);
    assert!(model.jac_p(k, 0.0, &y, &p, &mut sentinel[..1]));
    assert_eq!(sentinel, [-1.0, 456.0]);
}

#[test]
fn optional_parameter_derivative_refusals_preserve_the_native_model() {
    // The state Jacobian is analytic. The parameter derivative is either
    // unsupported or exceeds the symbolic product-rule construction budget.
    for rate in [
        "<apply><factorial/><ci>k</ci></apply>".to_owned(),
        format!("<apply><times/>{}</apply>", "<ci>k</ci>".repeat(400)),
    ] {
        let xml = decay().replace(
            "<apply><times/><apply><minus/><ci>k</ci></apply><ci>y</ci></apply>",
            &rate,
        );
        let doc = sbmlsim_sbml::read(&xml).unwrap();
        let source = sbmlsim_c::generate_document_with_parameter_jacobian(&doc, &[], true).unwrap();
        assert!(
            source.description.jacobian_p.is_none(),
            "rate length {}",
            rate.len()
        );
        assert_eq!(source, generate(&xml).unwrap());
    }
}

#[test]
fn explicit_native_compile_options_retain_unoptimized_expressions_and_jacobian_choice() {
    use sbmlsim_abi::{JacobianChoice, JacobianKind};
    let xml = decay();
    let doc = sbmlsim_sbml::read(&xml).unwrap();
    let options = |optimize, jacobian| {
        sbmlsim_c::generate_document_with_options(&doc, &[], optimize, jacobian, true).unwrap()
    };
    let analytic = options(true, JacobianChoice::Analytic);
    let req = request(
        0.0,
        2.0,
        4,
        &["y".into(), "h".into()],
        vec![],
        (1e-10, 1e-12),
    );
    let simulate = |s: CSource| {
        let model = CModel::new(Library::build(&s.code).unwrap(), &s.description).unwrap();
        Engine::new(Box::new(model), s.description)
            .unwrap()
            .simulate(&req)
            .unwrap()
            .values
    };
    let expected = simulate(analytic);
    for optimized in [false, true] {
        let source = options(optimized, JacobianChoice::DifferenceQuotient);
        if !optimized {
            assert_eq!(source.description.n_constants, 0);
        }
        assert!(source.description.jacobian_p.is_some());
        assert!(matches!(
            source.description.jacobian,
            JacobianKind::ColoredDifference { .. }
        ));
        for (a, b) in simulate(source).iter().zip(&expected) {
            assert!((a - b).abs() < 1e-9);
        }
    }
}

#[test]
fn native_delay_semantic_suite_matches_reference_values() {
    let Some(dir) = cases() else { return };
    let baseline: serde_json::Value = serde_json::from_slice(
        &fs::read(common::testdata().join("testsuite_baseline.json")).unwrap(),
    )
    .unwrap();
    let mut count = 0;
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let settings: serde_json::Value =
            serde_json::from_slice(&fs::read(path.join("case.json")).unwrap()).unwrap();
        let cid = settings["cid"].as_str().unwrap();
        if !baseline["expected_failures"][cid].is_null()
            || !["test_tags", "component_tags"].iter().any(|k| {
                settings[k]
                    .as_array()
                    .is_some_and(|tags| tags.iter().any(|t| t == "CSymbolDelay"))
            })
        {
            continue;
        }
        let case = Case::read(&path);
        let source = generate(&case.sbml).unwrap_or_else(|e| panic!("{cid}: {e}"));
        let model = CModel::new(
            Library::build(&source.code).unwrap_or_else(|e| panic!("{cid}: {e}")),
            &source.description,
        )
        .unwrap();
        let mut engine = Engine::new(Box::new(model), source.description).unwrap();
        let req = request(
            case.start,
            case.start + case.duration,
            case.steps,
            &case.selections,
            vec![],
            (1e-12, 1e-12),
        );
        let result = engine
            .simulate(&req)
            .unwrap_or_else(|e| panic!("{cid}: {e}"));
        let csv = fs::read_to_string(path.join("expected.csv")).unwrap();
        let mut values = vec![];
        for line in csv.lines().skip(1).filter(|s| !s.trim().is_empty()) {
            values.extend(line.split(',').map(|s| s.trim().parse::<f64>().unwrap()));
        }
        assert_eq!(values.len(), result.values.len(), "{cid}");
        for (i, (a, b)) in result.values.into_iter().zip(values).enumerate() {
            assert!(
                a == b
                    || (a.is_nan() && b.is_nan())
                    || (a - b).abs() <= case.absolute_tolerance + case.relative_tolerance * b.abs(),
                "{cid} value {i}: observed {a}, expected {b}"
            );
        }
        count += 1;
    }
    assert_eq!(count, 53);
}

/// The distance of two doubles in units of the last place (0 for the same value or two NaN).
fn ulps(a: f64, b: f64) -> u64 {
    if a == b || (a.is_nan() && b.is_nan()) {
        return 0;
    }
    let key = |x: f64| {
        let i = x.to_bits() as i64;
        if i < 0 { i64::MIN - i } else { i }
    };
    key(a).abs_diff(key(b))
}

#[test]
fn the_functions_of_the_draws_agree_with_mathlib() {
    // the internal operators of the inverse distribution functions of the draws of distrib in
    // initial assignments: `<math.h>` and the helper of the quantile against mathlib, whose
    // bits the WebAssembly model has
    use sbmlsim_ir::{Expr, Op};
    use sbmlsim_mathlib::f;
    let parameters: String = ["a", "b", "c", "d"]
        .iter()
        .map(|id| format!(r#"<parameter id="{id}" constant="true"/>"#))
        .collect();
    let assignments: String = ["a", "b", "c", "d"]
        .iter()
        .map(|id| {
            format!(r#"<initialAssignment symbol="{id}"><math {MATH}><ci>k</ci></math></initialAssignment>"#)
        })
        .collect();
    let sbml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">
<listOfParameters><parameter id="k" value="0.3" constant="true"/>{parameters}</listOfParameters>
<listOfInitialAssignments>{assignments}</listOfInitialAssignments>
</model></sbml>"#
    );
    let mut model = sbmlsim_ir::build(&sbmlsim_sbml::read(&sbml).unwrap()).unwrap();
    let k = model.symbol("k").unwrap();
    let ops = [Op::NormalPpf, Op::NormalCdf, Op::Log1p, Op::Expm1];
    for (id, op) in ["a", "b", "c", "d"].into_iter().zip(ops) {
        let symbol = model.symbol(id).unwrap();
        let assignment = model
            .initial
            .iter_mut()
            .find(|a| a.target == symbol)
            .unwrap();
        assignment.expr = Expr::apply(op, vec![Expr::Symbol(k)]);
    }
    let source = generate_model(&model).unwrap();
    let native = CModel::new(Library::build(&source.code).unwrap(), &source.description).unwrap();
    let d = &source.description;
    let ids: Vec<&str> = d.parameters.iter().map(|p| p.id.as_str()).collect();
    let at = |id: &str| ids.iter().position(|p| *p == id).unwrap();
    let functions: [fn(f64) -> f64; 4] = [
        f::math_normal_ppf,
        f::math_normal_cdf,
        f::math_log1p,
        f::math_expm1,
    ];
    for x in [1e-300, 1e-10, 0.025, 0.3, 0.5, 0.975, 1.0 - 1e-10] {
        let mut p = vec![0.0; ids.len() + d.n_constants as usize];
        let mut y = vec![0.0; d.states.len()];
        native.defaults(&mut p, &mut y);
        p[at("k")] = x;
        let mut fixed = vec![0u8; ids.len() + d.states.len()];
        fixed[at("k")] = 1;
        native.init(0.0, &mut p, &mut y, &fixed);
        for (id, function) in ["a", "b", "c", "d"].into_iter().zip(functions) {
            let (found, expected) = (p[at(id)], function(x));
            assert!(
                ulps(found, expected) <= 4,
                "{id} of {x:e}: C {found:e}, mathlib {expected:e}"
            );
        }
    }
}
