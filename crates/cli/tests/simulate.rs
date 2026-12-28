//! `sbmlsim-core simulate` on the decay model of `crates/host/tests/decay-model`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use sbmlsim_abi::{ModelDescription, SimulationRequest};
use sbmlsim_host::{ModuleCache, NativeRuntime};

/// The model directory of the decay model.
fn model_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../host/tests/decay-model")
}

/// Runs the command line with `args`.
fn run(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sbmlsim-core"))
        .args(args)
        .output()
        .expect("the command runs")
}

/// The CSV of the result of the request of the model directory, through the host.
fn expected_rows() -> (Vec<String>, Vec<Vec<f64>>) {
    let dir = model_dir();
    let req: SimulationRequest =
        serde_json::from_slice(&std::fs::read(dir.join("request.json")).unwrap()).unwrap();
    let result = NativeRuntime::new(None, ModuleCache::Default)
        .unwrap()
        .load_sbml(
            &std::fs::read_to_string(dir.with_file_name("decay.xml")).unwrap(),
            &[],
        )
        .unwrap()
        .instantiate_native()
        .unwrap()
        .simulate(&req)
        .unwrap();
    let k = result.columns.len();
    let rows = result.values.chunks(k).map(<[f64]>::to_vec).collect();
    (result.columns, rows)
}

/// Asserts that a CSV is the expected result, every number read back bitwise.
fn assert_csv(csv: &str) {
    let (columns, rows) = expected_rows();
    let mut lines = csv.lines();
    assert_eq!(lines.next().unwrap(), columns.join(","));
    let read: Vec<Vec<f64>> = lines
        .map(|line| line.split(',').map(|v| v.parse().unwrap()).collect())
        .collect();
    assert_eq!(read.len(), 11);
    for (r, e) in read.iter().zip(&rows) {
        let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(r), bits(e));
    }
}

#[test]
fn simulate_writes_the_csv() {
    let dir = model_dir();
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("decay.csv");
    let _ = std::fs::remove_file(&out);
    let output = run(&[
        "simulate".as_ref(),
        dir.with_file_name("decay.xml").as_os_str(),
        dir.join("request.json").as_os_str(),
        "-o".as_ref(),
        out.as_os_str(),
    ]);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    let csv = std::fs::read_to_string(&out).unwrap();
    assert!(csv.starts_with("time,y\n0,1\n1,"), "{csv}");
    assert_csv(&csv);
    // without -o the CSV goes to stdout
    let output = run(&[
        "simulate".as_ref(),
        dir.with_file_name("decay.xml").as_os_str(),
        dir.join("request.json").as_os_str(),
    ]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), csv);
}

#[test]
fn errors_are_reported() {
    let dir = model_dir();
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let request = std::fs::read_to_string(dir.join("request.json")).unwrap();
    let bad = tmp.join("no-steps.json");
    std::fs::write(&bad, request.replace("\"steps\": 10", "\"steps\": 0")).unwrap();
    let output = run(&[
        "simulate".as_ref(),
        dir.with_file_name("decay.xml").as_os_str(),
        bad.as_os_str(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("invalid request"), "{stderr}");
    // a directory without a model
    let output = run(&[
        "simulate".as_ref(),
        tmp.as_os_str(),
        dir.join("request.json").as_os_str(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("model.c"), "{stderr}");
    // a usage error
    let output = run(&["simulate".as_ref()]);
    assert_eq!(output.status.code(), Some(2));
}

/// The request of the decay model for `X` as a file. The tests run at once, each in a
/// process of its own (`cargo nextest`) or in a thread of one process (`cargo test`), and all
/// read this one file: it is written beside, under a name of its own, and moved into its
/// place, so that no test reads a file another one has emptied to write it again.
fn immigration_death_request() -> PathBuf {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let request = tmp.join("immigration-death.json");
    static WRITTEN: AtomicUsize = AtomicUsize::new(0);
    let written = tmp.join(format!(
        "immigration-death.{}.{}.json",
        std::process::id(),
        WRITTEN.fetch_add(1, Ordering::Relaxed)
    ));
    let text = std::fs::read_to_string(model_dir().join("request.json")).unwrap();
    std::fs::write(&written, text.replace("\"y\"", "\"X\"")).unwrap();
    std::fs::rename(&written, &request).unwrap();
    request
}

/// Runs `simulate` on the immigration and death of `X` (`testdata/models`) with the request of
/// the decay model for `X` and the arguments `args`.
fn simulate_immigration_death(args: &[&str]) -> Output {
    let sbml =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/models/immigration_death.xml");
    let request = immigration_death_request();
    let mut all = vec!["simulate".as_ref(), sbml.as_os_str(), request.as_os_str()];
    all.extend(args.iter().map(std::ffi::OsStr::new));
    run(&all)
}

/// The values of `X` of a CSV of the columns `time` and `X`.
fn particles(output: &Output) -> Vec<f64> {
    assert!(output.status.success(), "{output:?}");
    let csv = std::str::from_utf8(&output.stdout).unwrap();
    let mut lines = csv.lines();
    assert_eq!(lines.next().unwrap(), "time,X");
    lines
        .map(|line| line.split_once(',').unwrap().1.parse().unwrap())
        .collect()
}

#[test]
fn simulate_runs_the_method_of_gillespie() {
    let deterministic = particles(&simulate_immigration_death(&[]));
    assert_eq!(deterministic.len(), 11);
    assert!((deterministic[10] - 100.0 * (1.0 - (-1.0f64).exp())).abs() < 1e-6);
    let named = simulate_immigration_death(&["--method", "deterministic"]);
    assert_eq!(particles(&named), deterministic);
    // the particles of a seed, the ones of the seed of the request without `--seed`
    let seeded = particles(&simulate_immigration_death(&[
        "--method",
        "gillespie",
        "--seed",
        "7",
    ]));
    assert_eq!(seeded.len(), 11);
    assert_eq!(seeded[0], 0.0);
    assert!(seeded.iter().all(|x| x.fract() == 0.0 && *x >= 0.0));
    assert!(seeded[10] > 20.0 && seeded[10] < 110.0, "{seeded:?}");
    let again = simulate_immigration_death(&["--method", "gillespie", "--seed", "7"]);
    assert_eq!(particles(&again), seeded);
    let other = simulate_immigration_death(&["--method", "gillespie", "--seed", "8"]);
    assert_ne!(particles(&other), seeded);
    let unseeded = particles(&simulate_immigration_death(&["--method", "gillespie"]));
    let zero = simulate_immigration_death(&["--method", "gillespie", "--seed", "0"]);
    assert_eq!(particles(&zero), unseeded);
    // the limit of the firings
    let limited =
        simulate_immigration_death(&["--method", "gillespie", "--maximum-num-firings", "5"]);
    assert_eq!(limited.status.code(), Some(1));
    let stderr = String::from_utf8(limited.stderr).unwrap();
    assert!(stderr.contains("maximum_num_firings"), "{stderr}");
    let unknown = simulate_immigration_death(&["--method", "tau-leap"]);
    assert_eq!(unknown.status.code(), Some(2));
}

#[test]
fn compile_writes_a_model_which_simulates() {
    let sbml = Path::new(env!("CARGO_MANIFEST_DIR")).join("../host/tests/decay.xml");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("compiled-decay");
    let _ = std::fs::remove_dir_all(&out);
    let output = run(&[
        "compile".as_ref(),
        sbml.as_os_str(),
        "-o".as_ref(),
        out.as_os_str(),
    ]);
    assert!(output.status.success(), "{output:?}");
    let desc: ModelDescription =
        serde_json::from_slice(&std::fs::read(out.join("model.json")).unwrap()).unwrap();
    assert_eq!(desc.id, "decay");
    // the SBML of decay.wat computes its bits: the same CSV as the hand-written model
    let output = run(&[
        "simulate".as_ref(),
        out.as_os_str(),
        model_dir().join("request.json").as_os_str(),
    ]);
    assert!(output.status.success(), "{output:?}");
    assert_csv(&String::from_utf8(output.stdout).unwrap());
}

#[test]
#[cfg(feature = "browser")]
fn compile_writes_a_kernel() {
    let sbml = Path::new(env!("CARGO_MANIFEST_DIR")).join("../host/tests/decay.xml");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("compiled-decay-kernel");
    let _ = std::fs::remove_dir_all(&out);
    let output = run(&[
        "compile".as_ref(),
        sbml.as_os_str(),
        "--kernel".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ]);
    assert!(output.status.success(), "{output:?}");
    let compiled = sbmlsim_compiler::compile_kernel(
        &std::fs::read_to_string(&sbml).unwrap(),
        &sbmlsim_compiler::KernelOptions::default(),
    )
    .unwrap();
    assert_eq!(
        std::fs::read(out.join("kernel.wasm")).unwrap(),
        compiled.wasm
    );
    let description: sbmlsim_abi::KernelDescription =
        serde_json::from_slice(&std::fs::read(out.join("kernel.json")).unwrap()).unwrap();
    assert_eq!(description, compiled.description);
    assert!(!out.join("model.wasm").exists());
    // a kernel is always optimized
    let output = run(&[
        "compile".as_ref(),
        sbml.as_os_str(),
        "--kernel".as_ref(),
        "--no-optimize".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ]);
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn compile_drives_species() {
    let sbml =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/models/spt_liver_cell.xml");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("compiled-spt-driven");
    let _ = std::fs::remove_dir_all(&out);
    let output = run(&[
        "compile".as_ref(),
        sbml.as_os_str(),
        "--driven".as_ref(),
        "S_ext,P_ext".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ]);
    assert!(output.status.success(), "{output:?}");
    let description: ModelDescription =
        serde_json::from_slice(&std::fs::read(out.join("model.json")).unwrap()).unwrap();
    let options = sbmlsim_compiler::CompileOptions {
        driven: vec!["S_ext".into(), "P_ext".into()],
        ..sbmlsim_compiler::CompileOptions::default()
    };
    let document = sbmlsim_sbml::read(&std::fs::read_to_string(&sbml).unwrap()).unwrap();
    let compiled = sbmlsim_c::generate_document_with_options(
        &document,
        &options.driven,
        options.optimize,
        options.jacobian,
        options.parameter_jacobian,
    )
    .unwrap();
    assert_eq!(description, compiled.description);
    assert_eq!(
        std::fs::read_to_string(out.join("model.c")).unwrap(),
        compiled.code
    );
    let driven: Vec<&str> = description.driven.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(driven, ["S_ext", "P_ext"]);
    // the same species separated by a comma, or each with its own flag, and the model after the
    // flag
    for args in [
        vec!["--driven", "S_ext,P_ext"],
        vec!["--driven", "S_ext", "--driven", "P_ext"],
    ] {
        let _ = std::fs::remove_dir_all(&out);
        let mut command: Vec<&std::ffi::OsStr> = vec![std::ffi::OsStr::new("compile")];
        command.extend(args.iter().map(std::ffi::OsStr::new));
        command.extend([
            sbml.as_os_str(),
            std::ffi::OsStr::new("-o"),
            out.as_os_str(),
        ]);
        let output = run(&command);
        assert!(output.status.success(), "{args:?}: {output:?}");
        let again: ModelDescription =
            serde_json::from_slice(&std::fs::read(out.join("model.json")).unwrap()).unwrap();
        assert_eq!(again, description, "{args:?}");
    }
    // an unknown species is the error of the compiler, not of the command line
    let output = run(&[
        "compile".as_ref(),
        sbml.as_os_str(),
        "--driven".as_ref(),
        "Q".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let refused = sbmlsim_compiler::compile(
        &std::fs::read_to_string(&sbml).unwrap(),
        &sbmlsim_compiler::CompileOptions {
            driven: vec!["Q".into()],
            ..sbmlsim_compiler::CompileOptions::default()
        },
    )
    .unwrap_err()
    .to_string();
    assert!(refused.contains('Q'), "{refused}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(&refused),
        "{output:?}"
    );
    #[cfg(feature = "browser")]
    {
        // the kernel drives the same species: the kernel of the compiler, whose description names
        // them
        let _ = std::fs::remove_dir_all(&out);
        let output = run(&[
            "compile".as_ref(),
            sbml.as_os_str(),
            "--kernel".as_ref(),
            "--driven".as_ref(),
            "S_ext,P_ext".as_ref(),
            "-o".as_ref(),
            out.as_os_str(),
        ]);
        assert!(output.status.success(), "{output:?}");
        let kernel = sbmlsim_compiler::compile_kernel(
            &std::fs::read_to_string(&sbml).unwrap(),
            &sbmlsim_compiler::KernelOptions {
                driven: vec!["S_ext".into(), "P_ext".into()],
            },
        )
        .unwrap();
        assert_eq!(std::fs::read(out.join("kernel.wasm")).unwrap(), kernel.wasm);
        let description: sbmlsim_abi::KernelDescription =
            serde_json::from_slice(&std::fs::read(out.join("kernel.json")).unwrap()).unwrap();
        assert_eq!(description, kernel.description);
        assert_eq!(description.model.driven, compiled.description.driven);
        assert!(!out.join("model.wasm").exists());
        // an unknown species of a kernel is the error of the compiler
        let output = run(&[
            "compile".as_ref(),
            sbml.as_os_str(),
            "--kernel".as_ref(),
            "--driven".as_ref(),
            "Q".as_ref(),
            "-o".as_ref(),
            out.as_os_str(),
        ]);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let refused = sbmlsim_compiler::compile_kernel(
            &std::fs::read_to_string(&sbml).unwrap(),
            &sbmlsim_compiler::KernelOptions {
                driven: vec!["Q".into()],
            },
        )
        .unwrap_err()
        .to_string();
        assert!(refused.contains('Q'), "{refused}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(&refused),
            "{output:?}"
        );
    }
}

#[test]
fn compile_can_omit_parameter_derivatives_without_changing_simulation() {
    let sbml = Path::new(env!("CARGO_MANIFEST_DIR")).join("../host/tests/decay.xml");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("compiled-decay-ordinary");
    let output = run(&[
        "compile".as_ref(),
        sbml.as_os_str(),
        "--no-parameter-jacobian".as_ref(),
        "-o".as_ref(),
        out.as_os_str(),
    ]);
    assert!(output.status.success(), "{output:?}");
    let description: ModelDescription =
        serde_json::from_slice(&std::fs::read(out.join("model.json")).unwrap()).unwrap();
    assert!(description.jacobian_p.is_none());
    let output = run(&[
        "simulate".as_ref(),
        out.as_os_str(),
        model_dir().join("request.json").as_os_str(),
    ]);
    assert!(output.status.success(), "{output:?}");
    assert_csv(&String::from_utf8(output.stdout).unwrap());
}

#[test]
fn compile_separates_an_unsolvable_from_an_overdetermined_algebraic_system() {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let model = |parameters: &str, rules: &str| {
        format!(
            r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model><listOfParameters>{parameters}</listOfParameters><listOfRules>{rules}</listOfRules></model></sbml>"#
        )
    };
    let rule = |math: &str| {
        format!(
            r#"<algebraicRule><math xmlns="http://www.w3.org/1998/Math/MathML">{math}</math></algebraicRule>"#
        )
    };
    let minus =
        |id: &str, value: &str| format!("<apply><minus/><ci>{id}</ci><cn>{value}</cn></apply>");
    // the rule reads nothing it could determine, which is not an overdetermined system
    let unsolvable = model(
        r#"<parameter id="x" value="1" constant="true"/>"#,
        &rule("<ci>x</ci>"),
    );
    // two rules compete for the one variable they both read
    let overdetermined = model(
        r#"<parameter id="x" value="1" constant="false"/>"#,
        &format!("{}{}", rule(&minus("x", "1")), rule(&minus("x", "2"))),
    );
    for (case, body, expected) in [
        (
            "unsolvable",
            unsolvable,
            "algebraicRule #0 determines no variable: every entity it reads is already \
             determined (x is constant)",
        ),
        (
            "overdetermined",
            overdetermined,
            "overdetermined algebraic system: no independent variable for algebraicRule #1, \
             whose candidates x are taken by the other algebraic rules",
        ),
    ] {
        let sbml = tmp.join(format!("{case}.xml"));
        std::fs::write(&sbml, body).unwrap();
        let out = tmp.join(case);
        let output = run(&[
            "compile".as_ref(),
            sbml.as_os_str(),
            "-o".as_ref(),
            out.as_os_str(),
        ]);
        assert_eq!(output.status.code(), Some(1), "{case}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(expected), "{case}: {stderr}");
        assert!(!out.join("model.wasm").exists(), "{case}");
    }
}

#[test]
#[cfg(feature = "browser")]
fn runtime_writes_the_modules_and_the_notices_of_the_engine() {
    let dir = std::env::temp_dir().join(format!("sbmlsim-core-runtime-{}", std::process::id()));
    let output = run(&["runtime".as_ref(), "-o".as_ref(), dir.as_os_str()]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read(dir.join("engine.wasm")).unwrap(),
        sbmlsim_host::ENGINE_WASM
    );
    assert_eq!(
        std::fs::read(dir.join("mathlib.wasm")).unwrap(),
        sbmlsim_host::MATHLIB_WASM
    );
    assert_eq!(
        std::fs::read(dir.join("compiler.wasm")).unwrap(),
        sbmlsim_host::COMPILER_WASM
    );
    assert_eq!(
        std::fs::read(dir.join("plot.wasm")).unwrap(),
        sbmlsim_host::PLOT_WASM
    );
    assert!(sbmlsim_host::PLOT_WASM.starts_with(b"\0asm"));
    let notices = std::fs::read_to_string(dir.join("THIRD_PARTY.md")).unwrap();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../THIRD_PARTY.md");
    assert_eq!(notices, std::fs::read_to_string(repository).unwrap());
    assert!(notices.contains("SUNDIALS") && notices.contains("AMD"));
    // the engine contains only permissive third-party code
    assert!(!notices.contains("LGPL") && !notices.contains("Lesser General Public"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Runs `simulate` on the reversible exchange of `X` and `Y` with a dose at the time 5
/// (`testdata/models/reversible_dose.xml`) with the method of Gillespie and `args`.
fn simulate_reversible_dose(args: &[&str]) -> Output {
    let sbml =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/models/reversible_dose.xml");
    let request = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reversible-dose.json");
    let text = std::fs::read_to_string(model_dir().join("request.json")).unwrap();
    std::fs::write(&request, text.replace("\"y\"", "\"X\", \"Y\"")).unwrap();
    let mut all = vec![
        "simulate".as_ref(),
        sbml.as_os_str(),
        request.as_os_str(),
        "--method".as_ref(),
        "gillespie".as_ref(),
        "--seed".as_ref(),
        "3".as_ref(),
    ];
    all.extend(args.iter().map(std::ffi::OsStr::new));
    run(&all)
}

#[test]
fn simulate_fires_a_negative_net_rate_in_reverse_on_request() {
    // the net rate of the exchange becomes negative, which fails the simulation
    let output = simulate_reversible_dose(&[]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("negative_propensity"), "{stderr}");
    let output = simulate_reversible_dose(&["--negative-propensity", "error"]);
    assert_eq!(output.status.code(), Some(1));
    // in reverse the particles are kept, and the event of the time 5 adds its 50
    let output = simulate_reversible_dose(&["--negative-propensity", "reverse"]);
    assert!(output.status.success(), "{output:?}");
    let csv = String::from_utf8(output.stdout).unwrap();
    let mut lines = csv.lines();
    assert_eq!(lines.next().unwrap(), "time,X,Y");
    let rows: Vec<Vec<f64>> = lines
        .map(|line| line.split(',').map(|v| v.parse().unwrap()).collect())
        .collect();
    assert_eq!(rows.len(), 11);
    for row in &rows {
        let expected = if row[0] >= 5.0 { 100.0 } else { 50.0 };
        assert_eq!(row[1] + row[2], expected, "{row:?}");
    }
    assert!(rows[4][2] > 0.0 && rows[10][1] > 50.0, "{rows:?}");
}

#[test]
fn simulate_counts_the_particles_of_a_system_size() {
    // without a system size the amounts are the particles
    let gillespie = |args: &[&str]| {
        let mut all = vec!["--method", "gillespie", "--seed", "3"];
        all.extend(args);
        simulate_immigration_death(&all)
    };
    let plain = gillespie(&[]);
    assert!(plain.status.success(), "{plain:?}");
    let one = gillespie(&["--system-size", "1"]);
    assert_eq!(plain.stdout, one.stdout);
    // with the system size 4 an amount is a number of quarters, near the same mean
    let output = gillespie(&["--system-size", "4"]);
    assert!(output.status.success(), "{output:?}");
    let csv = String::from_utf8(output.stdout.clone()).unwrap();
    let mut lines = csv.lines();
    assert_eq!(lines.next().unwrap(), "time,X");
    let rows: Vec<Vec<f64>> = lines
        .map(|line| line.split(',').map(|v| v.parse().unwrap()).collect())
        .collect();
    assert_eq!(rows.len(), 11);
    assert!(rows.iter().all(|row| (row[1] * 4.0).fract() == 0.0));
    assert!(rows.iter().any(|row| row[1].fract() != 0.0), "{rows:?}");
    // the mean 63.2 with the standard deviation 4 of 253 particles
    assert!((rows[10][1] - 63.2).abs() < 24.0, "{rows:?}");
    // the same bits in the wasm engine
    #[cfg(feature = "browser")]
    {
        let sbml = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/models/immigration_death.xml");
        let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let dir = tmp.join("immigration-death-system-size");
        let compiled = run(&[
            "compile".as_ref(),
            sbml.as_os_str(),
            "--browser".as_ref(),
            "-o".as_ref(),
            dir.as_os_str(),
        ]);
        assert!(compiled.status.success(), "{compiled:?}");
        let request = immigration_death_request();
        let mut args = vec!["simulate".as_ref(), "--browser".as_ref(), dir.as_os_str()];
        args.push(request.as_os_str());
        args.extend(
            ["--method", "gillespie", "--seed", "3", "--system-size", "4"]
                .map(std::ffi::OsStr::new),
        );
        let browser = run(&args);
        assert!(browser.status.success(), "{browser:?}");
        assert_eq!(output.stdout, browser.stdout);
        std::fs::remove_dir_all(dir).unwrap();
    }
    // a system size which is not positive is refused
    for omega in ["0", "-2", "inf", "NaN"] {
        let output = gillespie(&[&format!("--system-size={omega}")]);
        assert_eq!(output.status.code(), Some(1), "{omega}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("settings.system_size"), "{stderr}");
    }
}

#[test]
fn replicates_run_with_a_system_size() {
    let sbml =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/models/immigration_death.xml");
    let measure = |engine: &str, omega: &str| -> serde_json::Value {
        let args = [
            "replicates",
            sbml.to_str().unwrap(),
            "-n",
            "200",
            "--rounds",
            "1",
            "--threads",
            "2",
            "--engine",
            engine,
            "--system-size",
            omega,
        ];
        let args: Vec<&std::ffi::OsStr> = args.iter().map(std::ffi::OsStr::new).collect();
        let output = run(&args);
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let one = measure("native", "1");
    let four = measure("native", "4");
    assert_eq!(four["failed"], 0);
    // the mean of the amounts stays, 63.2 with the standard error 0.28, and the firings come
    // four times as fast
    let mean = four["mean_end"].as_f64().unwrap();
    assert!((mean - 63.2).abs() < 1.5, "{four}");
    let ratio = four["firings"].as_f64().unwrap() / one["firings"].as_f64().unwrap();
    assert!((ratio - 4.0).abs() < 0.2, "{ratio}");
    // the replicates of the wasm engine are the same ones
    #[cfg(feature = "browser")]
    {
        let wasm = measure("wasm", "4");
        assert_eq!(wasm["firings"], four["firings"]);
        assert_eq!(wasm["mean_end"], four["mean_end"]);
    }
}
