//! The CUDA target: the source of a model with the batched Rodas3 integrator, its `REAL`
//! literals, its per-point parameters, its refusals, and the source compiled on the host as
//! C++17, strictly, in double and in float, and run there (`<prefix>rodas3_host`).
//!
//! The cases of `testdata/cases` skip with a note when the directory is absent, see `common`.

mod common;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use common::{
    ALGEBRAIC_CASES, Case, EVENT_CASES, MATH, blow_up, cases, cell_model, linear, uptake,
    with_event,
};
use sbmlsim_c::{BuildOptions, CError, CudaSource, Library, generate_cuda, symbol_prefix};

/// `S -> ` of the rate `k / V * S` (`S` a concentration) in the compartment `V` of size 2: the
/// amount of `S` decays as `exp(-k t / V^2)`, so the size of `V` changes the right hand side, and
/// `k / V` is a constant of the optimizer, computed per point where `V` is per point and a
/// number of the source where it is not.
fn decay() -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="decay">
<listOfCompartments><compartment id="V" size="2" constant="true"/></listOfCompartments>
<listOfSpecies><species id="S" compartment="V" initialAmount="1" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/></listOfSpecies>
<listOfParameters><parameter id="k" value="0.7" constant="true"/></listOfParameters>
<listOfReactions><reaction id="R" reversible="false"><listOfReactants><speciesReference species="S" stoichiometry="1" constant="true"/></listOfReactants><kineticLaw><math {MATH}><apply><times/><apply><divide/><ci>k</ci><ci>V</ci></apply><ci>S</ci></apply></math></kineticLaw></reaction></listOfReactions>
</model></sbml>"#
    )
}

/// The C++ compiler of the tests: `$CXX`, else `c++`.
fn cxx() -> String {
    std::env::var("CXX").unwrap_or_else(|_| "c++".to_string())
}

/// The library of the source compiled on the host as C++17 (in double), with the flags and the
/// cache of the C target.
fn host_library(source: &CudaSource) -> Arc<Library> {
    let options = BuildOptions {
        compiler: format!("{} -x c++ -std=c++17", cxx()),
        ..BuildOptions::from_env().unwrap()
    };
    Library::build_with(&source.code, &options).unwrap()
}

/// `<prefix>rodas3_host`, as the source declares it with `REAL` double.
type Rodas3Host = unsafe extern "C" fn(
    i64,
    f64,
    f64,
    *mut f64,
    *const f64,
    *mut f64,
    *mut i32,
    *mut i32,
    f64,
    f64,
    i32,
) -> ();
/// `<prefix>rodas3_step_host`: one attempt of one point at a given step, the scaled error.
type StepHost = unsafe extern "C" fn(f64, f64, *const f64, *const f64, *mut f64, f64, f64) -> f64;

/// The points after `rodas3_host` from `t0` to `t1`: states and parameters point by point in
/// the structure of arrays of the kernel (`y[k * n + i]`), the step of every point, its status
/// and its counts.
struct Run {
    y: Vec<f64>,
    h: Vec<f64>,
    status: Vec<i32>,
    steps: Vec<i32>,
}

fn run_host(
    library: &Library,
    source: &CudaSource,
    (t0, t1): (f64, f64),
    mut y: Vec<f64>,
    p: &[f64],
    (rtol, atol): (f64, f64),
) -> Run {
    let n = y.len() / source.state_ids.len();
    assert_eq!(p.len(), n * source.parameter_ids.len());
    let mut h = vec![0.0; n];
    let mut status = vec![-1; n];
    let mut steps = vec![0; 2 * n];
    // SAFETY: the signature the source writes for the host function, every array of its size
    unsafe {
        let host: Rodas3Host = library.symbol(&source.host_function).unwrap();
        host(
            n as i64,
            t0,
            t1,
            y.as_mut_ptr(),
            p.as_ptr(),
            h.as_mut_ptr(),
            status.as_mut_ptr(),
            steps.as_mut_ptr(),
            rtol,
            atol,
            100_000,
        );
    }
    Run {
        y,
        h,
        status,
        steps,
    }
}

/// A compartment listed as a point parameter is an input of every point, not a number of the
/// source: points of other sizes decay at other rates, each as its closed form, with the
/// constant `k / V` computed per point; without it, the constant is a number of the source.
#[test]
fn point_parameters_stay_inputs() {
    let source = generate_cuda(&decay(), &["V".to_string()]).unwrap();
    assert_eq!(source.parameter_ids, ["V"]);
    assert_eq!(source.state_ids, ["S"]);
    let prefix = symbol_prefix(&source.description.id);
    assert_eq!(source.kernel, format!("{prefix}rodas3"));
    assert_eq!(source.host_function, format!("{prefix}rodas3_host"));
    assert_eq!(source.jacobian_nnz, 1);
    assert_eq!(source.lu_nnz, 1);
    assert!(source.description.n_constants > 0);

    let library = host_library(&source);
    let volumes = [1.0, 2.0, 0.5];
    let run = run_host(
        &library,
        &source,
        (0.0, 2.0),
        vec![1.0; volumes.len()],
        &volumes,
        (1e-8, 1e-12),
    );
    assert_eq!(run.status, [0, 0, 0]);
    for (i, v) in volumes.iter().enumerate() {
        let exact = (-0.7 * 2.0 / (v * v)).exp();
        let error = (run.y[i] - exact).abs() / exact;
        assert!(error < 1e-6, "V = {v}: {} against {exact}", run.y[i]);
        assert!(run.steps[2 * i] > 0 && run.h[i] > 0.0, "V = {v}");
    }

    // one step attempt of one point at a given step: the candidate and its scaled error
    // SAFETY: the signature the source writes, one point of one state and one parameter
    let (y_new, error) = unsafe {
        let step: StepHost = library
            .symbol(&format!("{prefix}rodas3_step_host"))
            .unwrap();
        let mut y_new = [0.0];
        let error = step(
            0.0,
            0.01,
            [1.0].as_ptr(),
            [2.0].as_ptr(),
            y_new.as_mut_ptr(),
            1e-6,
            1e-9,
        );
        (y_new[0], error)
    };
    assert!(
        (y_new - (-0.7 * 0.01 / 4.0f64).exp()).abs() < 1e-9,
        "{y_new}"
    );
    assert!(error.is_finite() && error >= 0.0, "{error}");

    // without point parameters, V is folded into the code: no inputs
    let folded = generate_cuda(&decay(), &[]).unwrap();
    assert!(folded.parameter_ids.is_empty());
    assert_eq!(folded.description.n_constants, 0);
}

#[test]
fn unknown_point_parameter_is_invalid() {
    for id in ["nope", "S", "R"] {
        match generate_cuda(&decay(), &[id.to_string()]) {
            Err(CError::Invalid(message)) => assert!(message.contains(id), "{message}"),
            other => panic!("{id}: {:?}", other.map(|s| s.parameter_ids)),
        }
    }
    let twice = ["V".to_string(), "V".to_string()];
    assert!(matches!(
        generate_cuda(&decay(), &twice),
        Err(CError::Invalid(_))
    ));
}

/// Every floating literal of the source is cast to `REAL` (`((REAL)1e0)`, `((REAL)(-2e0))`), and
/// no code but the default of `REAL` names `double`.
#[test]
fn float_build_has_no_double_literals() {
    let comments = regex::Regex::new(r"(?s)/\*.*?\*/").unwrap();
    let literal =
        regex::Regex::new(r"\b[0-9]+(\.[0-9]*)?([eE][-+]?[0-9]+)?[fFlL]?\b|\.[0-9]+").unwrap();
    let double = regex::Regex::new(r"\bdouble\b").unwrap();
    for (name, source) in [
        ("cell", generate_cuda(&cell_model(), &[]).unwrap()),
        ("linear", generate_cuda(&linear(), &[]).unwrap()),
        (
            "decay",
            generate_cuda(&decay(), &["V".to_string()]).unwrap(),
        ),
    ] {
        let code = comments.replace_all(&source.code, "");
        let mut checked = 0;
        for m in literal.find_iter(&code) {
            let text = m.as_str();
            if !text.contains(['.', 'e', 'E']) {
                continue;
            }
            let before = &code[..m.start()];
            assert!(
                before.ends_with("((REAL)") || before.ends_with("((REAL)(-"),
                "{name}: the literal {text} is not cast to REAL: {}",
                &code[m.start().saturating_sub(60)..m.end()]
            );
            checked += 1;
        }
        assert!(checked > 0, "{name}: no literal");
        for line in code.lines().filter(|l| double.is_match(l)) {
            assert_eq!(line.trim(), "#define REAL double", "{name}");
        }
    }
}

/// `decay` with the parameter `k2` (and `k`), fixed at its initial value `init`, of the rate
/// `k2 * S`, and the assignment rule `r = 2 V`.
fn decay_reading(init: &str) -> String {
    decay()
        .replace(
            r#"<parameter id="k" value="0.7" constant="true"/>"#,
            r#"<parameter id="k" value="0.7" constant="true"/><parameter id="k2" constant="true"/><parameter id="r" constant="false"/>"#,
        )
        .replace(
            "</listOfParameters>",
            &format!(
                r#"</listOfParameters><listOfInitialAssignments><initialAssignment symbol="k2"><math {MATH}>{init}</math></initialAssignment></listOfInitialAssignments><listOfRules><assignmentRule variable="r"><math {MATH}><apply><times/><cn>2</cn><ci>V</ci></apply></math></assignmentRule></listOfRules>"#
            ),
        )
        .replace(
            "<apply><times/><apply><divide/><ci>k</ci><ci>V</ci></apply><ci>S</ci></apply>",
            "<apply><times/><ci>k2</ci><ci>S</ci></apply>",
        )
}

/// A parameter fixed at its initial value which reads a point parameter, directly or through
/// an assignment rule, is refused, naming both: the source would fix it at the default of the
/// point parameter. Fixed at a value of other parameters, it is a number of the source.
#[test]
fn a_fixed_parameter_reading_a_point_parameter_is_invalid() {
    let point = ["V".to_string()];
    for init in [
        "<apply><times/><cn>2</cn><ci>V</ci></apply>",
        "<apply><plus/><ci>r</ci><cn>1</cn></apply>",
    ] {
        match generate_cuda(&decay_reading(init), &point) {
            Err(CError::Invalid(message)) => {
                assert!(
                    message.contains("`k2`") && message.contains("`V`"),
                    "{message}"
                )
            }
            other => panic!("{init}: {:?}", other.map(|s| s.parameter_ids)),
        }
    }
    let fixed = decay_reading("<apply><times/><cn>2</cn><ci>k</ci></apply>");
    assert_eq!(generate_cuda(&fixed, &point).unwrap().parameter_ids, ["V"]);
    // with k2 per point too, it is an input
    let both = ["V".to_string(), "k2".to_string()];
    let source = generate_cuda(&decay_reading("<ci>V</ci>"), &both).unwrap();
    assert_eq!(source.parameter_ids, both);
}

fn refused(sbml: &str) -> String {
    match generate_cuda(sbml, &[]) {
        Err(CError::Unsupported { feature }) => feature,
        other => panic!("{:?}", other.map(|s| s.kernel)),
    }
}

#[test]
fn refuses_events() {
    let feature = refused(&with_event());
    assert!(feature.contains("events"), "{feature}");
    let Some(cases) = cases() else { return };
    for case in EVENT_CASES {
        let feature = refused(&Case::read(&cases.join(case)).sbml);
        assert!(feature.contains("events"), "{case}: {feature}");
    }
}

#[test]
fn refuses_algebraic_rules_and_delays() {
    let delay = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m"><listOfParameters><parameter id="x" value="1" constant="false"/></listOfParameters><listOfRules><rateRule variable="x"><math {MATH}><apply><minus/><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/delay">delay</csymbol><ci>x</ci><cn>1</cn></apply></apply></math></rateRule></listOfRules></model></sbml>"#
    );
    let feature = refused(&delay);
    assert!(feature.contains("delay"), "{feature}");
    let Some(cases) = cases() else { return };
    for case in ALGEBRAIC_CASES {
        let feature = refused(&Case::read(&cases.join(case)).sbml);
        assert!(feature.contains("algebraic rules"), "{case}: {feature}");
    }
}

#[test]
fn refuses_a_model_without_states() {
    let constant = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m"><listOfParameters><parameter id="k" value="1" constant="true"/></listOfParameters></model></sbml>"#;
    let feature = refused(constant);
    assert!(feature.contains("without states"), "{feature}");
}

/// Compiles `code` with the C++ compiler as C++17 into an object, optimized (so the warnings of
/// the backend show too), without a warning, `REAL` defined as `real`.
fn compile_strictly(name: &str, code: &str, real: &str, dir: &Path) {
    let file = dir.join(format!("{name}_{real}.cpp"));
    let object = dir.join(format!("{name}_{real}.o"));
    std::fs::write(&file, code).unwrap();
    let compiler = cxx();
    let mut words = compiler.split_whitespace();
    let mut command = Command::new(words.next().unwrap());
    command.args(words).args([
        "-std=c++17",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-Wshadow",
        "-c",
        "-O2",
        &format!("-DREAL={real}"),
    ]);
    command.arg("-o").arg(&object);
    if real == "float" {
        // an implicit promotion of a float to a double would be f64 arithmetic
        command.arg("-Wdouble-promotion");
    }
    let output = command.arg(&file).output().unwrap();
    assert!(
        output.status.success(),
        "{name} with REAL {real}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The sources of models with and without rates of the time and point parameters compile on
/// the host as C++17 with `-Wall -Wextra -Werror -Wshadow -O2`, with `REAL` double and float
/// (the latter also without an implicit promotion to double).
#[test]
fn source_compiles_on_the_host_without_warnings() {
    let dir = tempfile::tempdir().unwrap();
    let sources = [
        ("cell", generate_cuda(&cell_model(), &[]).unwrap()),
        ("linear", generate_cuda(&linear(), &[]).unwrap()),
        (
            "blow_up",
            generate_cuda(&blow_up(), &["a".to_string()]).unwrap(),
        ),
        (
            "uptake",
            generate_cuda(&uptake(), &["blood".to_string()]).unwrap(),
        ),
        (
            "decay",
            generate_cuda(&decay(), &["V".to_string()]).unwrap(),
        ),
    ];
    for (name, source) in &sources {
        for real in ["double", "float"] {
            compile_strictly(name, &source.code, real, dir.path());
        }
    }
}
