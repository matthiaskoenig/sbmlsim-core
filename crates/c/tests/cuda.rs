//! The CUDA target: the source of a model with the batched Rodas3 integrator, its `REAL`
//! literals, its per-point parameters, its refusals, and the source compiled on the host as
//! C++17, strictly, in double and in float, and run there (`<prefix>rodas3_host` through
//! `common::CudaPoints`): the cell model against the stepper of the engine in double and in
//! float, the order of the method on rates with and without the time (fixed steps of
//! `<prefix>rodas3_step_host`), a stage of a domain error rejected, a failing point which
//! leaves the others as they are, the per-point entry `<prefix>rodas3_point` called point by
//! point, and the conservation laws of a source, along an integration too.
//!
//! The cases of `testdata/cases` skip with a note when the directory is absent, see `common`.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use common::{
    ALGEBRAIC_CASES, CELL_INTERVALS, CELL_POINT_PARAMETERS, Case, CudaPoints, EVENT_CASES, MATH,
    Real, blow_up, cases, cell_bounds, cell_model, cell_parameter_sets, cell_points, cell_steppers,
    cubic, cuda_host_library, cuda_host_library_of, cuda_step, cxx, linear, uptake, with_event,
};
use sbmlsim_c::{CError, ConservationLaw, CudaSource, Library, generate_cuda, symbol_prefix};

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
    assert_eq!(
        source.step_host_function,
        format!("{prefix}rodas3_step_host")
    );
    assert_eq!(source.jacobian_nnz, 1);
    assert_eq!(source.lu_nnz, 1);
    assert!(source.description.n_constants > 0);

    let library = cuda_host_library::<f64>(&source);
    let volumes = [1.0, 2.0, 0.5];
    let mut points = CudaPoints::<f64>::new(&source, &[1.0; 3], &volumes);
    points.advance(&library, &source, (0.0, 2.0), (1e-8, 1e-12), 100_000);
    assert_eq!(points.status, [0, 0, 0]);
    for (i, v) in volumes.iter().enumerate() {
        let exact = (-0.7 * 2.0 / (v * v)).exp();
        let error = (points.y[i] - exact).abs() / exact;
        assert!(error < 1e-6, "V = {v}: {} against {exact}", points.y[i]);
        assert!(points.steps[2 * i] > 0 && points.h[i] > 0.0, "V = {v}");
    }

    // one step attempt of one point at a given step: the candidate and its scaled error
    let (y_new, error) = cuda_step(&library, &source, (0.0, 0.01), &[1.0], &[2.0], (1e-6, 1e-9));
    assert!(
        (y_new[0] - (-0.7 * 0.01 / 4.0f64).exp()).abs() < 1e-9,
        "{y_new:?}"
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

/// A constant species listed as a point parameter is refused as a species: the CUDA target
/// takes parameters and compartments per point.
#[test]
fn a_constant_species_is_no_point_parameter() {
    let sbml = decay().replace(
        "</listOfSpecies>",
        r#"<species id="C" compartment="V" initialConcentration="3" hasOnlySubstanceUnits="false" boundaryCondition="true" constant="true"/></listOfSpecies>"#,
    );
    assert_eq!(generate_cuda(&sbml, &[]).unwrap().state_ids, ["S"]);
    match generate_cuda(&sbml, &["C".to_string()]) {
        Err(CError::Invalid(message)) => assert_eq!(
            message,
            "the point parameter `C` is a species; the CUDA target takes parameters and \
             compartments per point"
        ),
        other => panic!("{:?}", other.map(|s| s.parameter_ids)),
    }
}

/// The floating literals of `code` after its comments, each checked to be cast to `REAL`
/// (`((REAL)1e0)`, `((REAL)(-2e0))`), and every line which names `double` checked to be the
/// default of `REAL`: their number, or the first which is not.
fn check_real_literals(name: &str, code: &str) -> Result<usize, String> {
    static PATTERNS: OnceLock<[regex::Regex; 3]> = OnceLock::new();
    let [comments, literal, double] = PATTERNS.get_or_init(|| {
        [
            regex::Regex::new(r"(?s)/\*.*?\*/").unwrap(),
            regex::Regex::new(r"\b[0-9]+(\.[0-9]*)?([eE][-+]?[0-9]+)?[fFlL]?\b|\.[0-9]+").unwrap(),
            regex::Regex::new(r"\bdouble\b").unwrap(),
        ]
    });
    let code = comments.replace_all(code, "");
    let mut checked = 0;
    for m in literal.find_iter(&code) {
        let text = m.as_str();
        if !text.contains(['.', 'e', 'E']) {
            continue;
        }
        let before = &code[..m.start()];
        if !(before.ends_with("((REAL)") || before.ends_with("((REAL)(-")) {
            return Err(format!(
                "{name}: the literal {text} is not cast to REAL: {}",
                &code[m.start().saturating_sub(60)..m.end()]
            ));
        }
        checked += 1;
    }
    if let Some(line) = code
        .lines()
        .find(|l| double.is_match(l) && l.trim() != "#define REAL double")
    {
        return Err(format!("{name}: a line names double: {line}"));
    }
    Ok(checked)
}

/// Every floating literal of the source is cast to `REAL` (`((REAL)1e0)`, `((REAL)(-2e0))`), and
/// no code but the default of `REAL` names `double`.
#[test]
fn float_build_has_no_double_literals() {
    for (name, source) in [
        ("cell", generate_cuda(&cell_model(), &[]).unwrap()),
        ("linear", generate_cuda(&linear(), &[]).unwrap()),
        (
            "decay",
            generate_cuda(&decay(), &["V".to_string()]).unwrap(),
        ),
    ] {
        let checked = check_real_literals(name, &source.code).unwrap_or_else(|e| panic!("{e}"));
        assert!(checked > 0, "{name}: no literal");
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

/// `x' = <rate>` from `x(0) = 1`.
fn rate_of_x(rate: &str) -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m"><listOfParameters><parameter id="x" value="1" constant="false"/></listOfParameters><listOfRules><rateRule variable="x"><math {MATH}>{rate}</math></rateRule></listOfRules></model></sbml>"#
    )
}

/// A rate of an operator without a derivative (`factorial`) of a state has no analytic
/// Jacobian; of the time, no derivative in the time: both refused, naming the operator.
#[test]
fn refuses_a_model_without_derivatives() {
    let feature = refused(&rate_of_x("<apply><factorial/><ci>x</ci></apply>"));
    assert!(
        feature.contains("without an analytic Jacobian") && feature.contains("factorial"),
        "{feature}"
    );
    let time = r#"<csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol>"#;
    let feature = refused(&rate_of_x(&format!(
        "<apply><minus/><apply><factorial/>{time}</apply><ci>x</ci></apply>"
    )));
    assert!(
        feature.contains("depend on the time") && feature.contains("Factorial"),
        "{feature}"
    );
}

/// Compiles `code` with the C++ compiler as C++17 into an object, optimized (so the warnings of
/// the backend show too), without a warning, `REAL` defined as `real`.
fn compile_strictly(name: &str, code: &str, real: &str, dir: &Path) {
    if let Err(error) = try_compile_strictly(name, code, real, dir, false) {
        panic!("{error}");
    }
}

/// [`compile_strictly`], only the syntax where `syntax_only` (no object, no optimization), the
/// failure as an error: the name and the diagnostics.
fn try_compile_strictly(
    name: &str,
    code: &str,
    real: &str,
    dir: &Path,
    syntax_only: bool,
) -> Result<(), String> {
    let file = dir.join(format!("{name}_{real}.cpp"));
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
        &format!("-DREAL={real}"),
    ]);
    if syntax_only {
        command.arg("-fsyntax-only");
    } else {
        command
            .args(["-c", "-O2", "-o"])
            .arg(dir.join(format!("{name}_{real}.o")));
    }
    if real == "float" {
        // an implicit promotion of a float to a double would be f64 arithmetic
        command.arg("-Wdouble-promotion");
    }
    let output = command.arg(&file).output().unwrap();
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{name} with REAL {real}: {}",
            String::from_utf8_lossy(&output.stderr)
        ))
    }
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

/// The sources of two models of other sizes, one with rates of the time (`linear`, 2 states)
/// and one without (`decay`, 1 state and a point parameter), are one translation unit in either
/// order: it compiles strictly in double and in float, and the loop of each model integrates
/// that model to its closed form, with its own integrator.
#[test]
fn two_models_share_a_translation_unit() {
    let linear = generate_cuda(&linear(), &[]).unwrap();
    let decay = generate_cuda(&decay(), &["V".to_string()]).unwrap();
    let dir = tempfile::tempdir().unwrap();
    for (name, first, second) in [
        ("linear_decay", &linear, &decay),
        ("decay_linear", &decay, &linear),
    ] {
        let code = format!("{}{}", first.code, second.code);
        for real in ["double", "float"] {
            compile_strictly(name, &code, real, dir.path());
        }
        let library = cuda_host_library_of::<f64>(&code);

        let mut points = CudaPoints::<f64>::new(&linear, &[1.0, 2.0], &[]);
        points.advance(&library, &linear, (0.0, 1.0), (1e-8, 1e-12), 100_000);
        assert_eq!(points.status, [0], "{name}");
        let exact = [
            (-1.0f64).exp(),
            (1.0f64.cos() + 1.0f64.sin()) / 2.0 + 1.5 * (-1.0f64).exp(),
        ];
        for (a, b) in points.state(0).iter().zip(&exact) {
            assert!(
                (a - b).abs() < 1e-6 * b.abs(),
                "{name}: linear {a} against {b}"
            );
        }

        let volumes = [1.0, 0.5];
        let mut points = CudaPoints::<f64>::new(&decay, &[1.0; 2], &volumes);
        points.advance(&library, &decay, (0.0, 2.0), (1e-8, 1e-12), 100_000);
        assert_eq!(points.status, [0, 0], "{name}");
        for (i, v) in volumes.iter().enumerate() {
            let exact = (-0.7 * 2.0 / (v * v)).exp();
            let error = (points.y[i] - exact).abs() / exact;
            assert!(
                error < 1e-6,
                "{name}: decay at V = {v}: {} against {exact}",
                points.y[i]
            );
        }
    }
}

/// The CUDA source of every model of the SBML Test Suite the target accepts (refused only as
/// `Unsupported`), without point parameters: every literal cast to `REAL`, and the syntax
/// strictly without a warning ([`try_compile_strictly`]) in double and in float. The 3600
/// compilations take a minute and a half on the four cores of a runner of CI, so the checks of a
/// pull request run every sixth model ([`every_sixth_suite_cuda_source_compiles_without_warnings`])
/// and `.github/workflows/slow.yml` all of them.
#[test]
#[ignore = "slow, every model of the suite: see .github/workflows/slow.yml"]
fn suite_cuda_sources_compile_without_warnings() {
    suite_cuda_sources_compile_strictly(1);
}

/// Every sixth model of the SBML Test Suite of
/// [`suite_cuda_sources_compile_without_warnings`], which covers every group of features of the
/// suite (its cases are numbered by them) at a sixth of the time.
#[test]
fn every_sixth_suite_cuda_source_compiles_without_warnings() {
    suite_cuda_sources_compile_strictly(6);
}

/// The test of the CUDA sources of every `step`th model of the SBML Test Suite, in the order of
/// the cases. The compilations run on up to 8 threads.
fn suite_cuda_sources_compile_strictly(step: usize) {
    let Some(cases) = cases() else { return };
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&cases)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|d| d.join("model.xml").is_file())
        .collect();
    dirs.sort();
    let mut sources = Vec::new();
    for dir in dirs.into_iter().step_by(step) {
        let case = dir.file_name().unwrap().to_string_lossy().into_owned();
        match generate_cuda(&Case::read(&dir).sbml, &[]) {
            Ok(source) => sources.push((case, source)),
            Err(CError::Unsupported { .. }) => {}
            Err(e) => panic!("{case}: {e}"),
        }
    }
    assert!(!sources.is_empty());
    let work = tempfile::tempdir().unwrap();
    let next = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some((case, source)) = sources.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let checked = check_real_literals(case, &source.code).and_then(|_| {
                        ["double", "float"].iter().try_for_each(|real| {
                            try_compile_strictly(case, &source.code, real, work.path(), true)
                        })
                    });
                    if let Err(error) = checked {
                        failures.lock().unwrap().push(error);
                    }
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    eprintln!("{} sources of the suite", sources.len());
    assert!(
        failures.is_empty(),
        "{} of {} sources fail:\n{}",
        failures.len(),
        sources.len(),
        failures.join("\n")
    );
}

/// The stepper of the engine on the cell model, its 50 parameter sets at 1e-12 and 1e-14, each
/// started again at every interval from its state at its end: the states and the parameters of
/// the points (point by point, the parameters of [`CELL_POINT_PARAMETERS`]) and the states at
/// the end of every interval, and the ids of the states.
struct CellReference {
    state_ids: Vec<String>,
    states: Vec<f64>,
    parameters: Vec<f64>,
    ends: Vec<Vec<f64>>,
}

/// The reference of the cell model, computed once per process.
fn cell_reference() -> &'static CellReference {
    static REFERENCE: OnceLock<CellReference> = OnceLock::new();
    REFERENCE.get_or_init(|| {
        let mut steppers = cell_steppers(&cell_parameter_sets());
        let description = steppers[0].description().clone();
        let (states, parameters) = cell_points(&steppers);
        let ends = (0..CELL_INTERVALS)
            .map(|k| {
                let (t0, t1) = cell_bounds(k);
                steppers
                    .iter_mut()
                    .flat_map(|stepper| {
                        let y = stepper.state().to_vec();
                        stepper.advance(&y, t0, t1).unwrap();
                        stepper.state().to_vec()
                    })
                    .collect()
            })
            .collect();
        CellReference {
            state_ids: description.states.iter().map(|s| s.id.clone()).collect(),
            states,
            parameters,
            ends,
        }
    })
}

/// The cell model of the CUDA target in `R`, its 50 points run over the intervals of the
/// reference at `rtol` and `atol`, each starting with its step of the interval before: every
/// point at status 0 after every interval. Gives the largest relative difference of a state
/// to the reference over all intervals, `|a - b| / max(|b|, atol / rtol)` (below `atol / rtol`
/// the absolute tolerance rules).
fn cell_against_stepper<R: Real>(rtol: f64, atol: f64) -> f64 {
    let reference = cell_reference();
    let point_parameters = CELL_POINT_PARAMETERS.map(String::from);
    let source = generate_cuda(&cell_model(), &point_parameters).unwrap();
    let ids = &reference.state_ids;
    assert_eq!(&source.state_ids, ids);
    let n = ids.len();
    let library = cuda_host_library::<R>(&source);
    let mut points = CudaPoints::<R>::new(&source, &reference.states, &reference.parameters);
    let mut worst = (0.0f64, String::new());
    for (k, ends) in reference.ends.iter().enumerate() {
        points.advance(&library, &source, cell_bounds(k), (rtol, atol), 100_000);
        for i in 0..points.n {
            assert_eq!(points.status[i], 0, "point {i}, interval {k}");
            for (s, (a, b)) in points.state(i).iter().zip(&ends[i * n..]).enumerate() {
                let error = (a - b).abs() / b.abs().max(atol / rtol);
                if error.is_nan() || error > worst.0 {
                    worst = (
                        error,
                        format!(
                            "point {i}, {} at {}: {a} against {b}",
                            ids[s],
                            cell_bounds(k).1
                        ),
                    );
                }
            }
        }
    }
    let per_point =
        |j: usize| points.steps.chunks(2).map(|c| c[j] as f64).sum::<f64>() / points.n as f64;
    let (accepted, rejected) = (per_point(0), per_point(1));
    eprintln!(
        "REAL {}: the worst relative difference {:.3e} ({}); {accepted:.1} accepted and \
         {rejected:.1} rejected step attempts per point in {CELL_INTERVALS} intervals",
        R::C,
        worst.0,
        worst.1
    );
    worst.0
}

/// The cell model in double at 1e-6 and 1e-9 against the stepper of the engine at 1e-12 and
/// 1e-14: within 2e-5 relative.
#[test]
fn rodas3_matches_stepper_in_double() {
    let worst = cell_against_stepper::<f64>(1e-6, 1e-9);
    assert!(worst < 2e-5, "{worst:e}");
}

/// The cell model in float at 1e-4 and 1e-7 against the stepper: within 1e-3 relative, the
/// accuracy of a float run at these tolerances.
#[test]
fn rodas3_in_float_stays_within_1e_3() {
    let worst = cell_against_stepper::<f32>(1e-4, 1e-7);
    assert!(worst < 1e-3, "{worst:e}");
}

/// The largest error of the states after `steps` fixed steps of Rodas3 (`step_host_function` of
/// `library`, the host build of `source`, the step accepted whatever its error) from `y0` at 0
/// to `t1` against `exact`.
fn fixed_steps_error(
    library: &Library,
    source: &CudaSource,
    p: &[f64],
    y0: &[f64],
    t1: f64,
    exact: &[f64],
    steps: u32,
) -> f64 {
    let h = t1 / steps as f64;
    let mut y = y0.to_vec();
    for j in 0..steps {
        let (y_new, error) = cuda_step(library, source, (j as f64 * h, h), &y, p, (1e-6, 1e-9));
        assert!(error < 1e30, "step {j} of {steps}: {y:?}");
        y = y_new;
    }
    y.iter()
        .zip(exact)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max)
}

/// The ratios of the errors of 10, 20, 40, 80 and 160 fixed steps, each between 6.5 and 9.5:
/// order 3, a ratio of 8 for a halved step.
fn assert_order_three(name: &str, error: impl Fn(u32) -> f64) {
    let errors: Vec<f64> = [10, 20, 40, 80, 160].map(error).to_vec();
    let ratios: Vec<f64> = errors.windows(2).map(|e| e[0] / e[1]).collect();
    eprintln!("{name}: errors {errors:?}, ratios {ratios:.3?}");
    for ratio in &ratios {
        assert!(
            (6.5..=9.5).contains(ratio),
            "{name}: ratios {ratios:?} of the errors {errors:?}"
        );
    }
}

/// `cubic` with `a = -1` from `y(0) = 1` to 1, `y = 1 / sqrt(3)`: an autonomous problem,
/// order 3.
#[test]
fn order_three_on_an_autonomous_problem() {
    let source = generate_cuda(&cubic(), &["a".to_string()]).unwrap();
    let prefix = symbol_prefix(&source.description.id);
    assert!(
        !source
            .code
            .contains(&format!("#define {prefix}RODAS3_DFDT"))
    );
    let library = cuda_host_library::<f64>(&source);
    let exact = 1.0 / 3.0f64.sqrt();
    assert_order_three("cubic", |steps| {
        fixed_steps_error(&library, &source, &[-1.0], &[1.0], 1.0, &[exact], steps)
    });
}

/// `linear` with `cos t` through the assignment rule `g = cos(time)`, `y' = k (g - y)`: the same
/// solution, the derivative of its rate in the time through the one of the rule.
fn linear_through_a_rule() -> String {
    let time = r#"<csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol>"#;
    let cos = format!("<apply><cos/>{time}</apply>");
    let sbml = linear();
    assert!(sbml.contains(&cos));
    sbml.replace(&cos, "<ci>g</ci>")
        .replace(
            "</listOfParameters>",
            r#"<parameter id="g" constant="false"/></listOfParameters>"#,
        )
        .replace(
            "<listOfRules>",
            &format!(r#"<listOfRules><assignmentRule variable="g"><math {MATH}>{cos}</math></assignmentRule>"#),
        )
}

/// `linear` from `(1, 2)` to 1, `x = exp(-t)` and `y = (cos t + sin t) / 2 + 3/2 exp(-t)`, with
/// `cos t` in the rate and through an assignment rule: rates of the time, with the terms of the
/// derivative in the time, order 3.
#[test]
fn order_three_on_a_non_autonomous_problem() {
    let exact = [
        (-1.0f64).exp(),
        (1.0f64.cos() + 1.0f64.sin()) / 2.0 + 1.5 * (-1.0f64).exp(),
    ];
    for (name, sbml) in [
        ("linear", linear()),
        ("linear through a rule", linear_through_a_rule()),
    ] {
        let source = generate_cuda(&sbml, &[]).unwrap();
        assert_eq!(source.state_ids, ["x", "y"], "{name}");
        let prefix = symbol_prefix(&source.description.id);
        assert!(
            source
                .code
                .contains(&format!("#define {prefix}RODAS3_DFDT")),
            "{name}"
        );
        let library = cuda_host_library::<f64>(&source);
        assert_order_three(name, |steps| {
            fixed_steps_error(&library, &source, &[], &[1.0, 2.0], 1.0, &exact, steps)
        });
    }
}

/// `x' = -k x` from `x(0) = 1` (`x = exp(-k t)`, towards 0) and `z' = <rate>` of `x`, `z(0) =
/// 0`, `k` per point.
fn towards_zero(rate: &str) -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="towards_zero"><listOfParameters><parameter id="k" value="100" constant="true"/><parameter id="x" value="1" constant="false"/><parameter id="z" value="0" constant="false"/></listOfParameters><listOfRules><rateRule variable="x"><math {MATH}><apply><times/><apply><minus/><ci>k</ci></apply><ci>x</ci></apply></math></rateRule><rateRule variable="z"><math {MATH}>{rate}</math></rateRule></listOfRules></model></sbml>"#
    )
}

/// A step whose stage overshoots `x` below 0, where the rate of `z` (`log x`, `x^1.5`) is NaN, is
/// rejected (its error is 1e30) and retried smaller, never accepted: from a first step of the
/// whole interval, `k h = 100`, every point ends at status 0, finite, with at least one rejected
/// attempt, `x` within 1e-9 and `z` within 1e-3 relative of their closed forms (`z = -k t^2 / 2`
/// for `log x`, `2/3 (1 - exp(-1.5 k t)) / k` for `x^1.5`).
#[test]
fn a_nan_stage_is_rejected_not_accepted() {
    let k = 100.0;
    let log = "<apply><ln/><ci>x</ci></apply>";
    let pow = "<apply><power/><ci>x</ci><cn>1.5</cn></apply>";
    let z_log = |t: f64| -k * t * t / 2.0;
    let z_pow = |t: f64| 2.0 / 3.0 * (1.0 - (-1.5 * k * t).exp()) / k;
    for (name, rate, z) in [
        ("log", log, &z_log as &dyn Fn(f64) -> f64),
        ("pow", pow, &z_pow),
    ] {
        let source = generate_cuda(&towards_zero(rate), &["k".to_string()]).unwrap();
        assert_eq!(source.state_ids, ["x", "z"]);
        let library = cuda_host_library::<f64>(&source);
        // a stage of the whole interval: 2 K_1 = -4 x / (1 + 2 / (k h)) overshoots x below 0
        let (_, error) = cuda_step(
            &library,
            &source,
            (0.0, 1.0),
            &[1.0, 0.0],
            &[k],
            (1e-6, 1e-9),
        );
        assert_eq!(error, 1e30, "{name}");

        let t1 = 1.0;
        let mut points = CudaPoints::<f64>::new(&source, &[1.0, 0.0], &[k]);
        points.h[0] = t1;
        points.advance(&library, &source, (0.0, t1), (1e-6, 1e-9), 100_000);
        let state = points.state(0);
        eprintln!("{name}: {state:?}, steps {:?}", points.steps);
        assert_eq!(points.status, [0], "{name}");
        assert!(state.iter().all(|v| v.is_finite()), "{name}: {state:?}");
        assert!(points.steps[1] > 0, "{name}: no rejected attempt");
        let x = (-k * t1).exp();
        assert!(
            state[0] >= 0.0 && (state[0] - x).abs() <= 1e-4 * x + 1e-9,
            "{name}: {state:?}"
        );
        assert!(
            (state[1] - z(t1)).abs() <= 1e-3 * z(t1).abs(),
            "{name}: {state:?}"
        );
    }
}

/// The rate constant `k` of [`forced`].
const FORCED_K: f64 = 1000.0;
/// The frequency `w` of the forcing of [`forced`].
const FORCED_W: f64 = 0.01;

/// `x' = k (cos(w t) - x)` with `k = 1000` and `w = 0.01`, `x(0) = 2`: a stiff transient towards
/// a slow forcing of the time.
fn forced() -> String {
    let time = r#"<csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol>"#;
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="forced"><listOfParameters><parameter id="k" value="{FORCED_K}" constant="true"/><parameter id="w" value="{FORCED_W}" constant="true"/><parameter id="x" value="2" constant="false"/></listOfParameters><listOfRules><rateRule variable="x"><math {MATH}><apply><times/><ci>k</ci><apply><minus/><apply><cos/><apply><times/><ci>w</ci>{time}</apply></apply><ci>x</ci></apply></apply></math></rateRule></listOfRules></model></sbml>"#
    )
}

/// `x` of [`forced`] at `t` from `x0` at `t0`: the forced solution
/// `(k^2 cos(w t) + k w sin(w t)) / (k^2 + w^2)` and the transient from `x0` to it.
fn forced_exact(x0: f64, t0: f64, t: f64) -> f64 {
    let (k, w) = (FORCED_K, FORCED_W);
    let forced = |t: f64| (k * k * (w * t).cos() + k * w * (w * t).sin()) / (k * k + w * w);
    forced(t) + (x0 - forced(t0)) * (-k * (t - t0)).exp()
}

/// The points of `source` of the states `y0` and the parameters `p`, one point, integrated
/// from `t0` to `t1` in `R` (the host build) from the estimate of the first step.
fn one_point<R: Real>(
    source: &CudaSource,
    y0: &[f64],
    p: &[f64],
    bounds: (f64, f64),
    tolerances: (f64, f64),
) -> CudaPoints<R> {
    let library = cuda_host_library::<R>(source);
    let mut points = CudaPoints::<R>::new(source, y0, p);
    points.advance(&library, source, bounds, tolerances, 100_000);
    points
}

/// A day into a run (`t0` = 86400 s, where one ulp of a float is 7.8e-3 s), an interval of 5 s
/// whose stiff transient needs steps of 1e-5 s: the integrator runs in the time from `t0`, so in
/// float every point ends at status 0 within 1e-3 (relative to `max(|y|, atol / rtol)`) of the
/// run in double, which is within 1e-6 of the closed form. `towards_zero` of `z' = x` is
/// autonomous (`x = exp(-k (t - t0))`, `z = (1 - x) / k`), `forced` reads the time, at `t0` plus
/// the time from it.
#[test]
fn float_integrates_a_day_into_a_run() {
    let (t0, t1) = (86400.0f64, 86405.0);
    let k = 1000.0;
    let decayed = (-k * (t1 - t0)).exp();
    let cases = [
        (
            "towards_zero",
            generate_cuda(&towards_zero("<ci>x</ci>"), &["k".to_string()]).unwrap(),
            vec![1.0, 0.0],
            vec![k],
            vec![decayed, (1.0 - decayed) / k],
        ),
        (
            "forced",
            generate_cuda(&forced(), &[]).unwrap(),
            vec![2.0],
            vec![],
            vec![forced_exact(2.0, t0, t1)],
        ),
    ];
    for (name, source, y0, p, exact) in &cases {
        let double = one_point::<f64>(source, y0, p, (t0, t1), (1e-8, 1e-12));
        assert_eq!(double.status, [0], "{name} in double");
        for (a, b) in double.state(0).iter().zip(exact) {
            assert!(
                (a - b).abs() <= 1e-6 * b.abs().max(1e-4),
                "{name} in double: {a} against {b}"
            );
        }
        let (rtol, atol) = (1e-4, 1e-7);
        let float = one_point::<f32>(source, y0, p, (t0, t1), (rtol, atol));
        eprintln!(
            "{name}: float {:?}, double {:?}, steps {:?} and {:?}",
            float.state(0),
            double.state(0),
            float.steps,
            double.steps
        );
        assert_eq!(float.status, [0], "{name} in float");
        for (a, b) in float.state(0).iter().zip(double.state(0)) {
            let error = (a - b).abs() / b.abs().max(atol / rtol);
            assert!(error < 1e-3, "{name} in float: {a} against {b}");
        }
    }
}

/// A point whose integration fails (`cubic` with `a = 5` grows without bound at 0.1) ends at
/// status 1 where its step falls below the smallest (a budget of 10000 attempts) and at status 2
/// where it runs out of attempts first (a budget of 100, which the other points stay within),
/// with a finite state, and the other points are bit for bit those of a run without it.
#[test]
fn a_failing_point_does_not_touch_the_others() {
    let source = generate_cuda(&cubic(), &["a".to_string()]).unwrap();
    let library = cuda_host_library::<f64>(&source);
    for (max_steps, failure) in [(10_000, 1), (100, 2)] {
        let run = |a: &[f64]| {
            let mut points = CudaPoints::<f64>::new(&source, &vec![1.0; a.len()], a);
            points.advance(&library, &source, (0.0, 1.0), (1e-6, 1e-9), max_steps);
            points
        };
        let with = run(&[-1.0, 0.2, 5.0, 0.4]);
        let without = run(&[-1.0, 0.2, 0.4]);
        eprintln!(
            "{max_steps} attempts: status {:?}, steps {:?}, y {:?}",
            with.status, with.steps, with.y
        );
        assert_eq!(with.status[2], failure, "{max_steps}");
        assert!(
            with.y[2].is_finite() && with.h[2].is_finite(),
            "{:?}",
            with.y
        );
        assert_eq!(without.status, [0, 0, 0], "{max_steps}");
        for (i, j) in [(0, 0), (1, 1), (3, 2)] {
            assert_eq!(with.status[i], 0, "{max_steps}");
            assert_eq!(with.y[i].to_bits(), without.y[j].to_bits(), "point {i}");
            assert_eq!(with.h[i].to_bits(), without.h[j].to_bits(), "point {i}");
            assert_eq!(
                with.steps[2 * i..2 * i + 2],
                without.steps[2 * j..2 * j + 2]
            );
        }
    }
}

/// `<prefix>rodas3_point` of a host build in double, as the source declares it.
type Rodas3Point = unsafe extern "C" fn(
    i64,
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
);

/// The per-point entry is `<prefix>rodas3_point`, which a host build exports: 8 points of the
/// cell model over 12 intervals, each point called with `i = 0, n = 1` on arrays of its own,
/// are bit for bit the points of `<prefix>rodas3_host` over all of them (states, steps, status
/// and step attempts).
#[test]
fn the_point_function_is_the_per_point_entry() {
    let point_parameters = CELL_POINT_PARAMETERS.map(String::from);
    let source = generate_cuda(&cell_model(), &point_parameters).unwrap();
    assert_eq!(source.point_function, format!("{}_point", source.kernel));
    let steppers = cell_steppers(&cell_parameter_sets()[..8]);
    let (states, parameters) = cell_points(&steppers);
    let (n_states, n_parameters) = (source.state_ids.len(), source.parameter_ids.len());
    let library = cuda_host_library::<f64>(&source);
    // SAFETY: the signature the source writes for the per-point entry with `REAL` double
    let point: Rodas3Point = unsafe { library.symbol(&source.point_function).unwrap() };
    let mut all = CudaPoints::<f64>::new(&source, &states, &parameters);
    let mut each: Vec<CudaPoints<f64>> = (0..all.n)
        .map(|i| {
            CudaPoints::new(
                &source,
                &states[i * n_states..(i + 1) * n_states],
                &parameters[i * n_parameters..(i + 1) * n_parameters],
            )
        })
        .collect();
    let (rtol, atol) = (1e-6, 1e-9);
    for k in 0..12 {
        let (t0, t1) = cell_bounds(k);
        all.advance(&library, &source, (t0, t1), (rtol, atol), 100_000);
        for one in &mut each {
            // SAFETY: the arrays of one point, of the sizes of the source
            unsafe {
                point(
                    0,
                    1,
                    t0,
                    t1,
                    one.y.as_mut_ptr(),
                    one.p.as_ptr(),
                    one.h.as_mut_ptr(),
                    one.status.as_mut_ptr(),
                    one.steps.as_mut_ptr(),
                    rtol,
                    atol,
                    100_000,
                );
            }
        }
    }
    for (i, one) in each.iter().enumerate() {
        assert_eq!(one.status, [all.status[i]], "point {i}");
        assert_eq!(all.status[i], 0, "point {i}");
        let bits = |v: Vec<f64>| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(one.state(0)), bits(all.state(i)), "point {i}");
        assert_eq!(one.h[0].to_bits(), all.h[i].to_bits(), "point {i}");
        assert_eq!(one.steps, all.steps[2 * i..2 * i + 2], "point {i}");
    }
}

/// The amounts of gadoxetate of the shape of a liver: in the plasma (`Vpl`), the liver (`Vli`),
/// the bile (`Vbi`) and the lumen of the gut (`Vlu`), each a species of a concentration; uptake
/// into the liver (Michaelis-Menten, `Vmax_up * Vli`), back export into the plasma, biliary
/// excretion into the bile and the flow of the bile into the lumen, and the rate rule
/// `tsim' = 1`. The liver `Vli` and the rate `Vmax_up` are parameters of a point where the
/// tests give them.
fn gadoxetate() -> String {
    let reaction = |id: &str, from: &str, to: &str, law: &str| {
        format!(
            r#"<reaction id="{id}" reversible="false"><listOfReactants><speciesReference species="{from}" stoichiometry="1" constant="true"/></listOfReactants><listOfProducts><speciesReference species="{to}" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math {MATH}>{law}</math></kineticLaw></reaction>"#
        )
    };
    let first_order = |k: &str, s: &str, v: &str| {
        format!("<apply><times/><ci>{k}</ci><ci>{v}</ci><ci>{s}</ci></apply>")
    };
    let uptake = "<apply><divide/><apply><times/><ci>Vmax_up</ci><ci>Vli</ci><ci>gad_pl</ci></apply><apply><plus/><ci>Km_up</ci><ci>gad_pl</ci></apply></apply>";
    let reactions = [
        reaction("uptake", "gad_pl", "gad_li", uptake),
        reaction(
            "export",
            "gad_li",
            "gad_pl",
            &first_order("k_ex", "gad_li", "Vli"),
        ),
        reaction(
            "excretion",
            "gad_li",
            "gad_bi",
            &first_order("k_bi", "gad_li", "Vli"),
        ),
        reaction(
            "bile_flow",
            "gad_bi",
            "gad_lu",
            &first_order("k_lu", "gad_bi", "Vbi"),
        ),
    ]
    .concat();
    let species = |id: &str, compartment: &str, c: f64| {
        format!(
            r#"<species id="{id}" compartment="{compartment}" initialConcentration="{c}" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>"#
        )
    };
    let species = [
        species("gad_pl", "Vpl", 1.0),
        species("gad_li", "Vli", 0.2),
        species("gad_bi", "Vbi", 0.0),
        species("gad_lu", "Vlu", 0.0),
    ]
    .concat();
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="gadoxetate">
<listOfCompartments><compartment id="Vpl" size="0.4" constant="true"/><compartment id="Vli" size="1.5" constant="true"/><compartment id="Vbi" size="0.02" constant="true"/><compartment id="Vlu" size="1" constant="true"/></listOfCompartments>
<listOfSpecies>{species}</listOfSpecies>
<listOfParameters><parameter id="Vmax_up" value="0.5" constant="true"/><parameter id="Km_up" value="0.3" constant="true"/><parameter id="k_ex" value="0.05" constant="true"/><parameter id="k_bi" value="0.2" constant="true"/><parameter id="k_lu" value="1" constant="true"/><parameter id="tsim" value="0" constant="false"/></listOfParameters>
<listOfRules><rateRule variable="tsim"><math {MATH}><cn>1</cn></math></rateRule></listOfRules>
<listOfReactions>{reactions}</listOfReactions>
</model></sbml>"#
    )
}

/// The laws of `source` with the ids of their states, each `(id, coefficient)`.
fn laws_by_id(source: &CudaSource) -> Vec<Vec<(String, f64)>> {
    source
        .conservation
        .iter()
        .map(|law| {
            assert!(
                law.terms.windows(2).all(|w| w[0].0 < w[1].0),
                "the states of a law ascend: {law:?}"
            );
            assert!(law.terms.iter().all(|&(_, c)| c != 0.0), "{law:?}");
            law.terms
                .iter()
                .map(|&(k, c)| (source.state_ids[k].clone(), c))
                .collect()
        })
        .collect()
}

/// The four amounts of [`gadoxetate`] are one pool, with or without the liver and the uptake per
/// point (the states hold amounts, so the size of the liver does not enter the law): one law,
/// each species with the coefficient 1, and the rate rule `tsim` in none.
#[test]
fn an_uptake_and_export_network_conserves_its_four_species() {
    for point_parameters in [vec![], vec!["Vli".to_string(), "Vmax_up".to_string()]] {
        let source = generate_cuda(&gadoxetate(), &point_parameters).unwrap();
        assert!(source.state_ids.iter().any(|id| id == "tsim"));
        let mut laws = laws_by_id(&source);
        assert_eq!(laws.len(), 1, "{point_parameters:?}: {laws:?}");
        laws[0].sort_by(|a, b| a.0.cmp(&b.0));
        let expected: Vec<(String, f64)> = ["gad_bi", "gad_li", "gad_lu", "gad_pl"]
            .iter()
            .map(|id| (id.to_string(), 1.0))
            .collect();
        assert_eq!(laws[0], expected, "{point_parameters:?}");
    }
}

/// `S ->` of [`decay`] conserves nothing.
#[test]
fn a_decay_has_no_law() {
    for point_parameters in [vec![], vec!["V".to_string()]] {
        let source = generate_cuda(&decay(), &point_parameters).unwrap();
        assert_eq!(source.conservation, Vec::<ConservationLaw>::new());
    }
}

/// A reaction of [`network`]: its reactants and products, each `(species, stoichiometry)`, and
/// its kinetic law.
type Reaction<'a> = (&'a [(&'a str, f64)], &'a [(&'a str, f64)], &'a str);

/// A model of the reactions `reactions`, each `(reactants, products, kinetic law)` with the
/// species and stoichiometries `(id, s)`, over the species `species` (an initial amount of 1 in
/// the compartment `V` of size 1), and the parameters `k` and the rate rule `x' = -k x`.
fn network(species: &[&str], reactions: &[Reaction]) -> String {
    let references = |list: &[(&str, f64)]| {
        list.iter()
            .map(|(id, s)| {
                format!(r#"<speciesReference species="{id}" stoichiometry="{s}" constant="true"/>"#)
            })
            .collect::<String>()
    };
    let reactions: String = reactions
        .iter()
        .enumerate()
        .map(|(j, (reactants, products, law))| {
            let reactants = if reactants.is_empty() {
                String::new()
            } else {
                format!("<listOfReactants>{}</listOfReactants>", references(reactants))
            };
            let products = if products.is_empty() {
                String::new()
            } else {
                format!("<listOfProducts>{}</listOfProducts>", references(products))
            };
            format!(
                r#"<reaction id="R{j}" reversible="false">{reactants}{products}<kineticLaw><math {MATH}>{law}</math></kineticLaw></reaction>"#
            )
        })
        .collect();
    let species: String = species
        .iter()
        .map(|id| {
            format!(
                r#"<species id="{id}" compartment="V" initialAmount="1" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>"#
            )
        })
        .collect();
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="network">
<listOfCompartments><compartment id="V" size="1" constant="true"/></listOfCompartments>
<listOfSpecies>{species}</listOfSpecies>
<listOfParameters><parameter id="k" value="0.5" constant="true"/><parameter id="x" value="1" constant="false"/></listOfParameters>
<listOfRules><rateRule variable="x"><math {MATH}><apply><minus/><apply><times/><ci>k</ci><ci>x</ci></apply></apply></math></rateRule></listOfRules>
<listOfReactions>{reactions}</listOfReactions>
</model></sbml>"#
    )
}

/// The mass action `k` times the product of the species `ids`.
fn mass_action(ids: &[&str]) -> String {
    let factors: String = ids.iter().map(|id| format!("<ci>{id}</ci>")).collect();
    format!("<apply><times/><ci>k</ci>{factors}</apply>")
}

/// `A <-> B` and `C -> 2 D` are two pools: the laws `A + B` and `2 C + D`, both semipositive,
/// the smallest coefficient of each 1, and the rate rule `x` in neither.
#[test]
fn two_disjoint_pools_give_two_semipositive_laws() {
    let (a, b, c) = (
        mass_action(&["A"]),
        mass_action(&["B"]),
        mass_action(&["C"]),
    );
    let sbml = network(
        &["A", "B", "C", "D"],
        &[
            (&[("A", 1.0)], &[("B", 1.0)], &a),
            (&[("B", 1.0)], &[("A", 1.0)], &b),
            (&[("C", 1.0)], &[("D", 2.0)], &c),
        ],
    );
    let source = generate_cuda(&sbml, &["k".to_string()]).unwrap();
    let laws = laws_by_id(&source);
    let law = |terms: &[(&str, f64)]| -> Vec<(String, f64)> {
        terms.iter().map(|&(id, c)| (id.to_string(), c)).collect()
    };
    assert_eq!(
        laws,
        [
            law(&[("A", 1.0), ("B", 1.0)]),
            law(&[("C", 2.0), ("D", 1.0)])
        ]
    );
}

/// `-> A + B` (an influx of both) and `A + B -> C`: the one law `A - B` has coefficients of both
/// signs, so the laws are the reduced row echelon basis, the leading coefficient 1.
#[test]
fn a_law_of_both_signs_is_the_reduced_row_echelon_basis() {
    let influx = "<ci>k</ci>".to_string();
    let binding = mass_action(&["A", "B"]);
    let sbml = network(
        &["A", "B", "C"],
        &[
            (&[], &[("A", 1.0), ("B", 1.0)], &influx),
            (&[("A", 1.0), ("B", 1.0)], &[("C", 1.0)], &binding),
        ],
    );
    let source = generate_cuda(&sbml, &[]).unwrap();
    assert_eq!(
        laws_by_id(&source),
        [vec![("A".to_string(), 1.0), ("B".to_string(), -1.0)]]
    );
}

/// The law of [`gadoxetate`] along a host build in double at 1e-8 and 1e-12 over 100 time units
/// (the plasma is all but empty by then, most of it in the lumen), at 4 points of other livers
/// and uptakes: `sum c_k y_k` within 1e-12 relative of its start, every point at status 0.
#[test]
fn a_law_holds_along_a_host_integration() {
    let point_parameters = ["Vli".to_string(), "Vmax_up".to_string()];
    let source = generate_cuda(&gadoxetate(), &point_parameters).unwrap();
    let [law] = source.conservation.as_slice() else {
        panic!("one law: {:?}", source.conservation)
    };
    let n_states = source.state_ids.len();
    let start: Vec<f64> = source
        .state_ids
        .iter()
        .map(|id| match id.as_str() {
            "gad_pl" => 0.4,
            "gad_li" => 0.3,
            _ => 0.0,
        })
        .collect();
    let parameters = [1.5, 0.5, 0.8, 2.0, 2.5, 0.1, 1.0, 5.0];
    let n = parameters.len() / point_parameters.len();
    let states: Vec<f64> = (0..n).flat_map(|_| start.clone()).collect();
    let points = one_point_set(&source, &states, &parameters, (0.0, 100.0));
    let total = |y: &[f64]| law.terms.iter().map(|&(k, c)| c * y[k]).sum::<f64>();
    for i in 0..n {
        assert_eq!(points.status[i], 0, "point {i}");
        let end = points.state(i);
        assert_eq!(end.len(), n_states);
        let lumen = end[source
            .state_ids
            .iter()
            .position(|id| id == "gad_lu")
            .unwrap()];
        let (before, after) = (total(&start), total(&end));
        eprintln!(
            "point {i}: {before} -> {after} (lumen {lumen}), steps {:?}",
            &points.steps[2 * i..2 * i + 2]
        );
        assert!(
            lumen > 0.5 * before,
            "point {i}: the lumen holds {lumen} of {before}"
        );
        assert!(
            (after - before).abs() <= 1e-12 * before.abs(),
            "point {i}: {before} -> {after}"
        );
    }
}

/// The points of `source` of the states `y0` and the parameters `p` (point by point),
/// integrated in double at 1e-8 and 1e-12 from `t0` to `t1`.
fn one_point_set(
    source: &CudaSource,
    y0: &[f64],
    p: &[f64],
    bounds: (f64, f64),
) -> CudaPoints<f64> {
    let library = cuda_host_library::<f64>(source);
    let mut points = CudaPoints::<f64>::new(source, y0, p);
    points.advance(&library, source, bounds, (1e-8, 1e-12), 100_000);
    points
}

/// Every law of `source` along a host build in double at 1e-8 and 1e-22 (an `atol` far below
/// the states of `1e-12`) from the states `y0` (one point, no point parameters) over `(0, t1)`,
/// from the estimate of the first step: `sum c_k y_k` within 1e-12 of the larger sum of the
/// magnitudes `sum |c_k y_k|` at the start and the end.
fn assert_the_laws_hold(source: &CudaSource, y0: &[f64], t1: f64) {
    let library = cuda_host_library::<f64>(source);
    let mut points = CudaPoints::<f64>::new(source, y0, &[]);
    points.advance(&library, source, (0.0, t1), (1e-8, 1e-22), 1_000_000);
    assert_eq!(points.status, [0]);
    let end = points.state(0);
    for law in &source.conservation {
        let sum = |y: &[f64]| law.terms.iter().map(|&(k, c)| c * y[k]).sum::<f64>();
        let magnitude = |y: &[f64]| {
            law.terms
                .iter()
                .map(|&(k, c)| (c * y[k]).abs())
                .sum::<f64>()
        };
        let scale = magnitude(y0).max(magnitude(&end));
        let (before, after) = (sum(y0), sum(&end));
        assert!(
            (after - before).abs() <= 1e-12 * scale,
            "{law:?}: {before} -> {after} of {scale}, the states {y0:?} -> {end:?}"
        );
    }
}

/// `A -> B` at the rate `1e-12 A` next to `A -> C` at the rate `A`: the column of the term `A`
/// is `(-(1 + 1e-12), 1e-12, 1)`, whose `1e-12` is no zero, so the laws are `A + (1e12 + 1) B`
/// and `A + (1 + 1e-12) C` (no law `B` alone, no law `A + C`), each holding along an
/// integration in which `B` grows from 0.
#[test]
fn a_slow_branch_is_no_zero_of_the_stoichiometry() {
    let slow = "<apply><times/><cn>1e-12</cn><ci>A</ci></apply>".to_string();
    let fast = "<ci>A</ci>".to_string();
    let sbml = network(
        &["A", "B", "C"],
        &[
            (&[("A", 1.0)], &[("B", 1.0)], &slow),
            (&[("A", 1.0)], &[("C", 1.0)], &fast),
        ],
    );
    let source = generate_cuda(&sbml, &[]).unwrap();
    let laws = laws_by_id(&source);
    assert_eq!(laws.len(), 2, "{laws:?}");
    let ids = |law: &[(String, f64)]| law.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&laws[0]), ["A", "B"], "{laws:?}");
    assert_eq!(ids(&laws[1]), ["A", "C"], "{laws:?}");
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-15 * b.abs();
    assert!(laws.iter().all(|law| law[0].1 == 1.0), "{laws:?}");
    assert!(close(laws[0][1].1, 1e12 + 1.0), "{laws:?}");
    assert!(close(laws[1][1].1, 1.0 + 1e-12), "{laws:?}");
    let y0: Vec<f64> = source
        .state_ids
        .iter()
        .map(|id| if id == "A" { 1.0 } else { 0.0 })
        .collect();
    assert_the_laws_hold(&source, &y0, 10.0);
}

/// `A -> B` where `B` has the conversion factor `1e-10`: the rate of `B` is `1e-10` times the
/// rate of the reaction, no zero, so the law is `A + 1e10 B` (not `B` alone), holding along an
/// integration in which `B` grows from 0 to about `1e-10`.
#[test]
fn a_small_conversion_factor_is_no_zero_of_the_stoichiometry() {
    let sbml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="converted">
<listOfCompartments><compartment id="V" size="1" constant="true"/></listOfCompartments>
<listOfSpecies><species id="A" compartment="V" initialAmount="1" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/><species id="B" compartment="V" initialAmount="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false" conversionFactor="cf"/></listOfSpecies>
<listOfParameters><parameter id="k" value="0.5" constant="true"/><parameter id="cf" value="1e-10" constant="true"/></listOfParameters>
<listOfReactions><reaction id="R" reversible="false"><listOfReactants><speciesReference species="A" stoichiometry="1" constant="true"/></listOfReactants><listOfProducts><speciesReference species="B" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math {MATH}>{}</math></kineticLaw></reaction></listOfReactions>
</model></sbml>"#,
        mass_action(&["A"])
    );
    let source = generate_cuda(&sbml, &[]).unwrap();
    let laws = laws_by_id(&source);
    assert_eq!(laws.len(), 1, "{laws:?}");
    assert_eq!(laws[0][0], ("A".to_string(), 1.0), "{laws:?}");
    assert_eq!(laws[0][1].0, "B", "{laws:?}");
    assert!((laws[0][1].1 - 1e10).abs() <= 1e-15 * 1e10, "{laws:?}");
    assert_the_laws_hold(&source, &[1.0, 0.0], 20.0);
}

/// Every law of every source of the SBML Test Suite the CUDA target takes (`testdata/cases`,
/// without point parameters) against the right hand side of the C target of the same model,
/// at its parameters after the initialization and 5 random states (each in `[0.1, 2)`):
/// `sum c_k f_k` within 1e-12 of `sum |c_k f_k|`. The cases run on up to 8 threads; prints the
/// number of models with laws, the worst relative sum and the slowest source.
#[test]
fn suite_laws_hold_for_the_right_hand_side_of_the_c_target() {
    use sbmlsim_engine::ModelFns;
    let Some(cases) = cases() else { return };
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&cases)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|d| d.join("model.xml").is_file())
        .collect();
    dirs.sort();
    let next = AtomicUsize::new(0);
    // the sources the target takes, those with laws, the worst relative sum, the slowest source
    #[derive(Default)]
    struct Tally {
        sources: usize,
        with_laws: usize,
        worst: (f64, String),
        slowest: (f64, String),
    }
    let tally = Mutex::new(Tally::default());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(dir) = dirs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let case = dir.file_name().unwrap().to_string_lossy().into_owned();
                    let sbml = Case::read(dir).sbml;
                    let start = std::time::Instant::now();
                    let source = match generate_cuda(&sbml, &[]) {
                        Ok(source) => source,
                        Err(CError::Unsupported { .. }) => continue,
                        Err(e) => panic!("{case}: {e}"),
                    };
                    let seconds = start.elapsed().as_secs_f64();
                    {
                        let mut t = tally.lock().unwrap();
                        t.sources += 1;
                        if seconds > t.slowest.0 {
                            t.slowest = (seconds, case.clone());
                        }
                    }
                    if source.conservation.is_empty() {
                        continue;
                    }
                    let c = sbmlsim_c::generate(&sbml).unwrap();
                    let ids: Vec<&str> =
                        c.description.states.iter().map(|s| s.id.as_str()).collect();
                    assert_eq!(ids, source.state_ids, "{case}");
                    let model =
                        sbmlsim_c::CModel::new(Library::build(&c.code).unwrap(), &c.description)
                            .unwrap();
                    let n = ids.len();
                    let mut p = vec![
                        0.0;
                        c.description.parameters.len()
                            + c.description.n_constants as usize
                    ];
                    let mut y = vec![0.0; n];
                    model.defaults(&mut p, &mut y);
                    let fixed = vec![0u8; p.len() + n];
                    model.init(0.0, &mut p, &mut y, &fixed);
                    model.assign(0.0, &mut y, &mut p);
                    let mut random = common::Random(case.parse().unwrap());
                    let mut worst = (0.0f64, String::new());
                    for _ in 0..5 {
                        let y: Vec<f64> = (0..n).map(|_| random.between(0.1, 2.0)).collect();
                        let mut f = vec![0.0; n];
                        model.rhs(0.3, &y, &p, &mut f);
                        for law in &source.conservation {
                            let sum: f64 = law.terms.iter().map(|&(k, c)| c * f[k]).sum();
                            let magnitude: f64 =
                                law.terms.iter().map(|&(k, c)| (c * f[k]).abs()).sum();
                            let relative = if magnitude == 0.0 {
                                sum.abs()
                            } else {
                                sum.abs() / magnitude
                            };
                            assert!(
                                relative <= 1e-12,
                                "{case}: {law:?} gives {sum} of {magnitude} at {y:?}"
                            );
                            if relative > worst.0 {
                                worst = (relative, format!("{case}: {law:?}"));
                            }
                        }
                    }
                    let mut t = tally.lock().unwrap();
                    t.with_laws += 1;
                    if worst.0 > t.worst.0 {
                        t.worst = worst;
                    }
                }
            });
        }
    });
    let t = tally.into_inner().unwrap();
    eprintln!(
        "{} of {} sources of the suite with laws; the worst relative sum {:.2e} ({}); the slowest \
         source {:.3} s ({})",
        t.with_laws, t.sources, t.worst.0, t.worst.1, t.slowest.0, t.slowest.1
    );
    assert!(t.with_laws > 0);
}

/// A state at 0 whose rate is tiny against an `atol` far below it: `A -> B` at `1e-12 A`
/// (`B` from 0), at 1e-8 and 1e-30, so the estimate of the first step (the rate of `B` scaled by
/// `atol` is 1e18) is about 1e-10, below `h_min = 1e-10 (t1 - t0)`, 1e-9. A point started from the
/// estimate (`h = 0`, as a caller starts its first interval) starts at `h_min` instead of
/// failing before its first step: status 0 at `t1` with accepted steps, in double and in float
/// (at 1e-4 and the same `atol`), and `B` at `t1` within 1e-6 relative (double) and 1e-3 (float) of the
/// closed form `1 - exp(-1e-12 t1)`.
#[test]
fn a_first_step_estimate_below_h_min_starts_at_h_min() {
    let slow = "<apply><times/><cn>1e-12</cn><ci>A</ci></apply>".to_string();
    let sbml = network(&["A", "B"], &[(&[("A", 1.0)], &[("B", 1.0)], &slow)]);
    let source = generate_cuda(&sbml, &[]).unwrap();
    // the rate rule `x' = -k x` of `network` too
    assert_eq!(source.state_ids, ["x", "A", "B"]);
    let t1 = 10.0;
    // `B' = 1e-12 A` with `A = exp(-1e-12 t)`: `B = 1 - exp(-1e-12 t)`, about `1e-12 t`
    let exact = -(-1e-12f64 * t1).exp_m1();
    fn run<R: Real>(source: &CudaSource, t1: f64, (rtol, atol): (f64, f64)) -> CudaPoints<R> {
        let library = cuda_host_library::<R>(source);
        let mut points = CudaPoints::<R>::new(source, &[1.0, 1.0, 0.0], &[]);
        // the estimate of the first step
        assert_eq!(points.h[0].into(), 0.0);
        points.advance(&library, source, (0.0, t1), (rtol, atol), 100_000);
        points
    }
    let double = run::<f64>(&source, t1, (1e-8, 1e-30));
    eprintln!(
        "double: status {:?}, steps {:?}, y {:?}",
        double.status, double.steps, double.y
    );
    assert_eq!(double.status, [0]);
    assert!(double.steps[0] > 0, "{:?}", double.steps);
    let b = double.state(0)[2];
    assert!((b - exact).abs() <= 1e-6 * exact, "{b} against {exact}");
    let float = run::<f32>(&source, t1, (1e-4, 1e-30));
    eprintln!(
        "float: status {:?}, steps {:?}, y {:?}",
        float.status, float.steps, float.y
    );
    assert_eq!(float.status, [0]);
    assert!(float.steps[0] > 0, "{:?}", float.steps);
    let b = float.state(0)[2];
    assert!((b - exact).abs() <= 1e-3 * exact, "{b} against {exact}");
}

/// A step the caller passes (`h > 0`, kept from an interval before, as a coupling which splits
/// its intervals keeps the step of every point) below the `h_min = 1e-10 (t1 - t0)` of the
/// interval starts at `h_min` instead of failing before its first step: [`decay`] over
/// `(0, 1)` from `h = 1e-12` ends at status 0, bit for bit as from `h = h_min`, in double and in
/// float. A step above the span is the last step of the interval, shortened to it: from
/// `h = 1e6` the point ends at status 0 within 1e-6 (double) of the closed form `exp(-k t / V^2)`.
#[test]
fn a_step_of_the_caller_below_h_min_starts_at_h_min() {
    let source = generate_cuda(&decay(), &[]).unwrap();
    let (t0, t1) = (0.0f64, 1.0);
    fn run<R: Real>(
        source: &CudaSource,
        h: f64,
        (t0, t1): (f64, f64),
        tol: (f64, f64),
    ) -> CudaPoints<R> {
        let library = cuda_host_library::<R>(source);
        let mut points = CudaPoints::<R>::new(source, &[1.0], &[]);
        points.h[0] = R::of(h);
        points.advance(&library, source, (t0, t1), tol, 100_000);
        points
    }
    let h_min = 1e-10 * (t1 - t0);
    let below = run::<f64>(&source, 1e-12, (t0, t1), (1e-8, 1e-12));
    eprintln!(
        "double from 1e-12: status {:?}, steps {:?}, y {:?}",
        below.status, below.steps, below.y
    );
    assert_eq!(below.status, [0]);
    assert!(below.steps[0] > 0, "{:?}", below.steps);
    let at = run::<f64>(&source, h_min, (t0, t1), (1e-8, 1e-12));
    assert_eq!(below.y[0].to_bits(), at.y[0].to_bits());
    assert_eq!(below.h[0].to_bits(), at.h[0].to_bits());
    assert_eq!(below.steps, at.steps);
    let below = run::<f32>(&source, 1e-12, (t0, t1), (1e-4, 1e-7));
    eprintln!(
        "float from 1e-12: status {:?}, steps {:?}, y {:?}",
        below.status, below.steps, below.y
    );
    assert_eq!(below.status, [0]);
    let at = run::<f32>(
        &source,
        (1e-10f32 * (t1 - t0) as f32).into(),
        (t0, t1),
        (1e-4, 1e-7),
    );
    assert_eq!(below.y[0].to_bits(), at.y[0].to_bits());
    assert_eq!(below.steps, at.steps);
    // `S` of `decay` decays as `exp(-k t / V^2)`, `k = 0.7`, `V = 2`
    let above = run::<f64>(&source, 1e6, (t0, t1), (1e-8, 1e-12));
    let exact = (-0.7f64 * t1 / 4.0).exp();
    assert_eq!(above.status, [0]);
    assert!(
        (above.y[0] - exact).abs() <= 1e-6 * exact,
        "{} against {exact}",
        above.y[0]
    );
}
