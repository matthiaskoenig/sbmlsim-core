//! The CUDA target with nvcc and NVRTC on a GPU: the sources of the cell model and of the
//! largest models of `testdata` (the most states and the most slots of the sparse LU, the cases
//! of the suite included where they are prepared) compile with nvcc to PTX within 120 s, in
//! double and in float, the PTX of float without an f64 instruction; on the GPU the kernel of
//! the cell model, 1e4 points of its 50 parameter sets over the hour of the host tests, matches
//! the host build of the same source (`common::CudaPoints`) to 1e-12 relative in double and to
//! 1e-5 in float, and a failing point leaves the others bit for bit as they are; NVRTC (`nvrtc.h`
//! and `libnvrtc` next to nvcc, or under `SBMLSIM_NVRTC_DIR`) compiles the sources in float and
//! in double without a warning, and its PTX of the cell model in float runs as the one of nvcc
//! does. A measurement
//! (`time_per_interval_at_a_million_points`) gives the time per interval of 5 s of the cell
//! model at 1e6 points in float.
//!
//! The PTX runs through `tests/cuda/run_points.cu` (built with nvcc against the driver API) and
//! NVRTC compiles through `tests/cuda/nvrtc_compile.c` (built with the host C compiler, `$CC`
//! else `cc`, against `libnvrtc`), every file of the tests in `CARGO_TARGET_TMPDIR`. Every test
//! is ignored: they need nvcc (`SBMLSIM_NVCC`, its path) and a GPU of compute capability 8.9
//! (the PTX is of `sm_89`, the RTX 4090):
//!
//! ```text
//! SBMLSIM_NVCC=/usr/local/cuda/bin/nvcc cargo test -p sbmlsim-c --test cuda_nvcc -- --ignored
//! ```
//!
//! `SBMLSIM_CUDA_SBML` adds SBML files (separated by `:`) to the compiled models and to the
//! measurement, which runs them in intervals of 5 time units of the model, their states
//! perturbed by up to 10 % per point. The tests run on the GPU one at a time.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use common::{
    CELL_INTERVAL, CELL_INTERVALS, CELL_POINT_PARAMETERS, CudaPoints, Random, Real, cases,
    cell_bounds, cell_model, cell_parameter_sets, cell_points, cell_steppers, cubic,
    cuda_host_library, steppers, testdata,
};
use sbmlsim_c::{CudaSource, generate_cuda};

/// The compute capability of the PTX, the one of the RTX 4090.
const ARCH: &str = "89";
/// The step attempts of a point per interval, as in the host tests.
const MAX_STEPS: i32 = 100_000;
/// The longest a compilation of a source to PTX may take (Review Focus 3 of the plan).
const COMPILE_SECONDS: f64 = 120.0;

/// nvcc, `$SBMLSIM_NVCC`.
fn nvcc() -> PathBuf {
    std::env::var_os("SBMLSIM_NVCC")
        .expect("SBMLSIM_NVCC names nvcc: the tests of cuda_nvcc.rs need nvcc and a GPU")
        .into()
}

/// The directory of the files of the tests.
fn work_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cuda_nvcc");
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A file of the directory of the tests in `tests/cuda`.
fn driver_source(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/cuda")
        .join(name)
}

/// Runs `command`, which must succeed: its standard output and its standard error.
fn run(command: &mut Command) -> (String, String) {
    let output = command
        .output()
        .unwrap_or_else(|e| panic!("{command:?}: {e}"));
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        output.status.success(),
        "{command:?}: {}\n{stderr}\n{stdout}",
        output.status
    );
    (stdout, stderr)
}

/// One run of the GPU at a time, so a measurement sees the GPU alone.
fn gpu() -> std::sync::MutexGuard<'static, ()> {
    static GPU: Mutex<()> = Mutex::new(());
    GPU.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The PTX of a source and the seconds its compilation took.
struct Ptx {
    path: PathBuf,
    seconds: f64,
}

/// A model of the tests: its name, its SBML, its CUDA source, the source as a file and its PTX
/// from nvcc in double and in float, and for a model of the measurement its interval.
struct Model {
    name: String,
    sbml: String,
    source: CudaSource,
    file: PathBuf,
    double: Ptx,
    float: Ptx,
    interval: Option<f64>,
}

/// A name of a file of `name`.
fn file_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// The PTX of the source `file` compiled with nvcc as C++17 for `sm_89` with `REAL` defined as
/// `real`, every warning an error.
fn nvcc_ptx(file: &Path, real: &str) -> Ptx {
    let path = file.with_extension(format!("{real}.ptx"));
    let start = Instant::now();
    run(Command::new(nvcc())
        .args(["-std=c++17", &format!("-arch=sm_{ARCH}"), "-ptx"])
        .args(["-Werror", "all-warnings", &format!("-DREAL={real}")])
        .arg(file)
        .arg("-o")
        .arg(&path));
    Ptx {
        path,
        seconds: start.elapsed().as_secs_f64(),
    }
}

/// Writes the source of the model `name` and compiles it with nvcc in double and in float.
fn model(name: &str, sbml: String, source: CudaSource, interval: Option<f64>) -> Model {
    let file = work_dir().join(format!("{}.cu", file_name(name)));
    fs::write(&file, &source.code).unwrap();
    Model {
        name: name.to_string(),
        sbml,
        double: nvcc_ptx(&file, "double"),
        float: nvcc_ptx(&file, "float"),
        source,
        file,
        interval,
    }
}

/// Every SBML file under `dir`, sorted.
fn sbml_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            sbml_files(&path, files);
        } else if path.extension().is_some_and(|e| e == "xml") {
            files.push(path);
        }
    }
}

/// The models of the tests, compiled once per process: the cell model with the parameters of
/// a point [`CELL_POINT_PARAMETERS`], the models of `testdata` the CUDA target accepts with the
/// most states and with the most slots of the LU (the first of the sorted paths where several
/// have as many), and the files of `SBMLSIM_CUDA_SBML`.
fn models() -> &'static [Model] {
    static MODELS: OnceLock<Vec<Model>> = OnceLock::new();
    MODELS.get_or_init(|| {
        let point_parameters = CELL_POINT_PARAMETERS.map(String::from);
        let cell = generate_cuda(&cell_model(), &point_parameters).unwrap();
        let mut models = vec![model("cell", cell_model(), cell, Some(CELL_INTERVAL))];

        // a note where the cases are not prepared
        let _ = cases();
        let mut files = Vec::new();
        sbml_files(&testdata(), &mut files);
        let mut most_states: Option<(PathBuf, String, CudaSource)> = None;
        let mut most_lu: Option<(PathBuf, String, CudaSource)> = None;
        for path in files {
            let Ok(sbml) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(source) = generate_cuda(&sbml, &[]) else {
                continue;
            };
            if most_states
                .as_ref()
                .is_none_or(|(_, _, s)| source.state_ids.len() > s.state_ids.len())
            {
                most_states = Some((path.clone(), sbml.clone(), source.clone()));
            }
            if most_lu
                .as_ref()
                .is_none_or(|(_, _, s)| source.lu_nnz > s.lu_nnz)
            {
                most_lu = Some((path, sbml, source));
            }
        }
        for (path, sbml, source) in [most_states.unwrap(), most_lu.unwrap()] {
            let name = path.strip_prefix(testdata()).unwrap().display().to_string();
            if models.iter().all(|m| m.name != name) {
                models.push(model(&name, sbml, source, None));
            }
        }

        if let Some(extra) = std::env::var_os("SBMLSIM_CUDA_SBML") {
            for path in std::env::split_paths(&extra) {
                let sbml = fs::read_to_string(&path).unwrap();
                let source = generate_cuda(&sbml, &[]).unwrap();
                models.push(model(&path.display().to_string(), sbml, source, Some(5.0)));
            }
        }
        models
    })
}

/// The lines of PTX which name `.f64`, comments aside: its f64 instructions and registers.
fn f64_lines(ptx: &Path) -> usize {
    fs::read_to_string(ptx)
        .unwrap()
        .lines()
        .filter(|line| !line.trim_start().starts_with("//") && line.contains(".f64"))
        .count()
}

/// The sources compile with nvcc to PTX for `sm_89` within 120 s, in double and in float.
#[test]
#[ignore = "needs nvcc (SBMLSIM_NVCC) and a GPU, see the module"]
fn sources_compile_with_nvcc() {
    for model in models() {
        let source = &model.source;
        eprintln!(
            "{}: {} states, {} parameters of a point, Jacobian {} entries, LU {} slots, {} KiB of \
             source; nvcc -ptx {:.2} s in double, {:.2} s in float",
            model.name,
            source.state_ids.len(),
            source.parameter_ids.len(),
            source.jacobian_nnz,
            source.lu_nnz,
            source.code.len() / 1024,
            model.double.seconds,
            model.float.seconds
        );
        for ptx in [&model.double, &model.float] {
            assert!(
                ptx.seconds < COMPILE_SECONDS,
                "{}: {} s",
                model.name,
                ptx.seconds
            );
        }
    }
}

/// The PTX of a float build does no f64 arithmetic: no line of it names `.f64`, where the one of
/// a double build has many.
#[test]
#[ignore = "needs nvcc (SBMLSIM_NVCC) and a GPU, see the module"]
fn float_ptx_has_no_f64() {
    for model in models() {
        let (double, float) = (f64_lines(&model.double.path), f64_lines(&model.float.path));
        eprintln!(
            "{}: {double} lines of f64 in the PTX of double, {float} in float",
            model.name
        );
        assert_eq!(float, 0, "{}: {}", model.name, model.float.path.display());
        assert!(double > 0, "{}", model.name);
    }
}

/// The byte view of `values`, numbers of the arrays of the points.
fn bytes_of<T: Copy>(values: &[T]) -> &[u8] {
    // SAFETY: T is an integer or a floating type here: every byte of it is initialized
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), std::mem::size_of_val(values)) }
}

/// Fills `values` from `bytes`, numbers of the arrays of the points, from the front of `bytes`;
/// gives the rest of `bytes`.
fn fill<'a, T: Copy>(values: &mut [T], bytes: &'a [u8]) -> &'a [u8] {
    let size = std::mem::size_of_val(values);
    assert!(bytes.len() >= size, "the points written back are too short");
    // SAFETY: T is an integer or a floating type here, of which every pattern of bits is a
    // value; `values` holds `size` bytes, `bytes` at least as many
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), values.as_mut_ptr().cast::<u8>(), size);
    }
    &bytes[size..]
}

/// A file of the tests removed when this is dropped, also where a test fails before.
struct Removed(PathBuf);

impl Drop for Removed {
    fn drop(&mut self) {
        // the file may not exist: the driver failed before it wrote it
        let _ = fs::remove_file(&self.0);
    }
}

/// The seconds of a run of the kernel: the JIT compilation of its PTX, and per interval the
/// wall time of the kernel and the points at a status other than 0 after it.
struct GpuRun {
    load: f64,
    seconds: Vec<f64>,
    failed: Vec<usize>,
}

impl GpuRun {
    /// The mean seconds of the intervals `range`.
    fn mean(&self, range: std::ops::Range<usize>) -> f64 {
        let n = range.len() as f64;
        self.seconds[range].iter().sum::<f64>() / n
    }
}

/// The driver `run_points` with `REAL` `R`, built once per process.
fn run_points_driver<R: Real>() -> &'static Path {
    static DRIVERS: [OnceLock<PathBuf>; 2] = [const { OnceLock::new() }; 2];
    DRIVERS[usize::from(R::C == "float")].get_or_init(|| {
        let driver = work_dir().join(format!("run_points_{}", R::C));
        run(Command::new(nvcc())
            .args(["-std=c++17", "-O2", &format!("-DREAL={}", R::C)])
            .arg(driver_source("run_points.cu"))
            .arg("-o")
            .arg(&driver)
            .arg("-lcuda"));
        driver
    })
}

/// Runs the kernel `kernel` of the PTX `ptx` (of `REAL` `R`) on the GPU over `points` for
/// `intervals` intervals of `interval` from `t0` at `rtol` and `atol` with at most `max_steps`
/// step attempts per point and interval, as `CudaPoints::advance` per interval; `name` names
/// the files of the points.
fn run_on_gpu<R: Real>(
    ptx: &Path,
    kernel: &str,
    points: &mut CudaPoints<R>,
    name: &str,
    (t0, interval, intervals): (f64, f64, usize),
    (rtol, atol): (f64, f64),
    max_steps: i32,
) -> GpuRun {
    let driver = run_points_driver::<R>();
    let n = points.n;
    let header = |n_states: usize, n_parameters: usize| {
        let mut bytes = (n as i64).to_ne_bytes().to_vec();
        bytes.extend((n_states as i32).to_ne_bytes());
        bytes.extend((n_parameters as i32).to_ne_bytes());
        bytes
    };
    let (n_states, n_parameters) = (points.y.len() / n, points.p.len() / n);
    let mut bytes = header(n_states, n_parameters);
    bytes.extend_from_slice(bytes_of(&points.y));
    bytes.extend_from_slice(bytes_of(&points.p));
    bytes.extend_from_slice(bytes_of(&points.h));
    bytes.extend_from_slice(bytes_of(&points.status));
    bytes.extend_from_slice(bytes_of(&points.steps));
    let stem = work_dir().join(format!("{}_{}", file_name(name), R::C));
    let (input, output) = (stem.with_extension("in"), stem.with_extension("out"));
    let (input, output) = (Removed(input), Removed(output));
    fs::write(&input.0, &bytes).unwrap();
    drop(bytes);

    let (stdout, _) = {
        let _gpu = gpu();
        run(Command::new(driver)
            .arg(ptx)
            .arg(kernel)
            .arg(&input.0)
            .arg(&output.0)
            .args([
                format!("{t0:e}"),
                format!("{interval:e}"),
                intervals.to_string(),
                format!("{rtol:e}"),
                format!("{atol:e}"),
                max_steps.to_string(),
            ]))
    };
    drop(input);
    let written = fs::read(&output.0).unwrap();
    drop(output);
    let expected = header(n_states, n_parameters);
    assert_eq!(written[..expected.len()], expected[..], "{name}");
    let rest = &written[expected.len()..];
    let rest = fill(&mut points.y, rest);
    let mut p = points.p.clone();
    let rest = fill(&mut p, rest);
    assert!(
        bytes_of(&p) == bytes_of(&points.p),
        "{name}: the parameters changed"
    );
    let rest = fill(&mut points.h, rest);
    let rest = fill(&mut points.status, rest);
    let rest = fill(&mut points.steps, rest);
    assert!(
        rest.is_empty(),
        "{name}: the points written back are too long"
    );

    let mut run = GpuRun {
        load: 0.0,
        seconds: Vec::new(),
        failed: Vec::new(),
    };
    for line in stdout.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[..] {
            ["load", seconds] => run.load = seconds.parse().unwrap(),
            ["interval", k, seconds, failed] => {
                assert_eq!(k.parse::<usize>().unwrap(), run.seconds.len(), "{line}");
                run.seconds.push(seconds.parse().unwrap());
                run.failed.push(failed.parse().unwrap());
            }
            [] => {}
            _ => panic!("{name}: {line}"),
        }
    }
    assert_eq!(run.seconds.len(), intervals, "{name}: {stdout}");
    run
}

/// The cell model of `source` in `R` from the PTX `ptx`: 1e4 points of its 50 parameter sets on
/// the GPU and the 50 on the host (`<prefix>rodas3_host` of the same source), over the hour of
/// the host tests at `rtol` and `atol`. Every point is at status 0 after every interval, the
/// copies of a parameter set on the GPU end bit for bit equal, and every state of the GPU is
/// within `bound` of the host relative to the state of the host, both as `|a - b| / |b|` (where
/// `b` is not 0, `a = b` where it is) and as `|a - b| / max(|b|, atol)`.
fn gpu_against_host<R: Real>(
    source: &CudaSource,
    ptx: &Path,
    name: &str,
    (rtol, atol): (f64, f64),
    bound: f64,
) {
    let (states, parameters) = cell_points(&cell_steppers(&cell_parameter_sets()));
    let sets = states.len() / source.state_ids.len();
    let library = cuda_host_library::<R>(source);
    let mut host = CudaPoints::<R>::new(source, &states, &parameters);
    for k in 0..CELL_INTERVALS {
        host.advance(&library, source, cell_bounds(k), (rtol, atol), MAX_STEPS);
        assert!(host.status.iter().all(|&s| s == 0), "{name}, interval {k}");
    }

    let copies = 10_000 / sets;
    let mut gpu = CudaPoints::<R>::new(source, &states.repeat(copies), &parameters.repeat(copies));
    let run = run_on_gpu(
        ptx,
        &source.kernel,
        &mut gpu,
        name,
        (0.0, CELL_INTERVAL, CELL_INTERVALS),
        (rtol, atol),
        MAX_STEPS,
    );
    assert!(
        run.failed.iter().all(|&f| f == 0),
        "{name}: {:?}",
        run.failed
    );

    let ids = &source.state_ids;
    let (mut worst, mut worst_relative) = ((0.0f64, String::new()), 0.0f64);
    let mut other_steps = 0;
    for i in 0..gpu.n {
        let j = i % sets;
        let state = gpu.state(i);
        if i >= sets {
            let first = gpu.state(j);
            let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert_eq!(bits(&state), bits(&first), "{name}: point {i} and {j}");
            continue;
        }
        for (s, (a, b)) in state.iter().zip(host.state(j)).enumerate() {
            let error = (a - b).abs() / b.abs().max(atol);
            if error.is_nan() || error > worst.0 {
                worst = (error, format!("point {i}, {}: {a:e} against {b:e}", ids[s]));
            }
            if b != 0.0 {
                worst_relative = worst_relative.max((a - b).abs() / b.abs());
            } else {
                assert_eq!(*a, 0.0, "{name}: point {i}, {}", ids[s]);
            }
        }
        if gpu.steps[2 * i..2 * i + 2] != host.steps[2 * j..2 * j + 2] {
            other_steps += 1;
        }
    }
    let per_point = |steps: &[i32], j: usize| {
        steps.chunks(2).map(|c| c[j] as f64).sum::<f64>() / (steps.len() / 2) as f64
    };
    eprintln!(
        "{name}: GPU against host, the worst difference {:.3e} relative to max(|b|, atol) ({}), \
         {worst_relative:.3e} relative to |b|; {other_steps} of {sets} points with other step \
         counts; {:.1} accepted and {:.1} rejected step attempts per point on the GPU, {:.1} and \
         {:.1} on the host, in {CELL_INTERVALS} intervals; {:.3e} s per interval",
        worst.0,
        worst.1,
        per_point(&gpu.steps, 0),
        per_point(&gpu.steps, 1),
        per_point(&host.steps, 0),
        per_point(&host.steps, 1),
        run.mean(0..CELL_INTERVALS)
    );
    assert!(
        worst.0 <= bound && worst_relative <= bound,
        "{name}: {:e} ({}) and {worst_relative:e} relative to |b|, above {bound:e}",
        worst.0,
        worst.1
    );
}

/// The kernel of the cell model on the GPU matches the host build of the same source over the
/// hour of the host tests: within 1e-12 relative in double at 1e-6 and 1e-9, within 1e-5 in
/// float at 1e-4 and 1e-7, each bound both relative to the state of the host, `|a - b| / |b|`,
/// and relative to it floored at the absolute tolerance, `|a - b| / max(|b|, atol)` (nvcc
/// contracts into fused multiply adds and has its own math functions, so they are not bit for
/// bit equal).
#[test]
#[ignore = "needs nvcc (SBMLSIM_NVCC) and a GPU, see the module"]
fn gpu_matches_the_host_build() {
    let cell = &models()[0];
    let (source, double, float) = (&cell.source, &cell.double.path, &cell.float.path);
    gpu_against_host::<f64>(source, double, "nvcc double", (1e-6, 1e-9), 1e-12);
    gpu_against_host::<f32>(source, float, "nvcc float", (1e-4, 1e-7), 1e-5);
}

/// A point whose integration fails on the GPU (`cubic` with `a = 5`, which grows without bound
/// at 0.1) ends at status 1 where its step falls below the smallest (a budget of 10000 step
/// attempts) and at status 2 where it runs out of attempts first (100), with a finite state, and
/// the other points are bit for bit those of a run without it.
#[test]
#[ignore = "needs nvcc (SBMLSIM_NVCC) and a GPU, see the module"]
fn a_failing_point_does_not_touch_the_others_on_the_gpu() {
    let source = generate_cuda(&cubic(), &["a".to_string()]).unwrap();
    let file = work_dir().join("cubic.cu");
    fs::write(&file, &source.code).unwrap();
    let ptx = nvcc_ptx(&file, "double");
    for (max_steps, failure) in [(10_000, 1), (100, 2)] {
        let run = |a: &[f64], name: &str| {
            let mut points = CudaPoints::<f64>::new(&source, &vec![1.0; a.len()], a);
            run_on_gpu(
                &ptx.path,
                &source.kernel,
                &mut points,
                name,
                (0.0, 1.0, 1),
                (1e-6, 1e-9),
                max_steps,
            );
            points
        };
        let with = run(&[-1.0, 0.2, 5.0, 0.4], "cubic_with");
        let without = run(&[-1.0, 0.2, 0.4], "cubic_without");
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

/// The directories of `nvrtc.h` and of `libnvrtc`: under `$SBMLSIM_NVRTC_DIR` where it is set,
/// else next to nvcc (the CUDA install of nvcc as named and as resolved), each install searched
/// in `include` and `targets/<arch>-linux/include` for the header, in `lib64`, `lib`,
/// `lib/<arch>-linux-gnu` and `targets/<arch>-linux/lib` for the library. A failure where they
/// are not found, naming the directories searched: NVRTC is part of every CUDA toolkit.
fn nvrtc_dirs() -> (PathBuf, PathBuf) {
    let roots: Vec<PathBuf> = match std::env::var_os("SBMLSIM_NVRTC_DIR") {
        Some(dir) => vec![dir.into()],
        None => {
            let nvcc = nvcc();
            let resolved = fs::canonicalize(&nvcc).unwrap_or_else(|_| nvcc.clone());
            [nvcc, resolved]
                .iter()
                .filter_map(|nvcc| Some(nvcc.parent()?.parent()?.to_path_buf()))
                .collect()
        }
    };
    let arch = std::env::consts::ARCH;
    let mut searched = Vec::new();
    for root in &roots {
        let includes = [
            root.join("include"),
            root.join(format!("targets/{arch}-linux/include")),
        ];
        let libs = [
            root.join("lib64"),
            root.join("lib"),
            root.join(format!("lib/{arch}-linux-gnu")),
            root.join(format!("targets/{arch}-linux/lib")),
        ];
        let include = includes.iter().find(|d| d.join("nvrtc.h").is_file());
        let lib = libs.iter().find(|d| d.join("libnvrtc.so").exists());
        if let (Some(include), Some(lib)) = (include, lib) {
            return (include.clone(), lib.clone());
        }
        searched.extend(
            includes
                .iter()
                .chain(&libs)
                .map(|d| d.display().to_string()),
        );
    }
    panic!(
        "no nvrtc.h with a libnvrtc.so in {}: set SBMLSIM_NVRTC_DIR to the CUDA install with \
         include/nvrtc.h and lib64/libnvrtc.so (or lib, lib/<arch>-linux-gnu, \
         targets/<arch>-linux)",
        searched.join(", ")
    );
}

/// The PTX of the source `file` compiled with NVRTC through the driver `driver` as C++17 for
/// `compute_89` with `REAL` defined as `real`, without a line of log (no warning).
fn nvrtc_ptx(driver: &Path, file: &Path, real: &str) -> Ptx {
    let path = file.with_extension(format!("nvrtc.{real}.ptx"));
    let start = Instant::now();
    let (_, log) = run(Command::new(driver).arg(file).arg(&path).args([
        "-std=c++17".to_string(),
        format!("--gpu-architecture=compute_{ARCH}"),
        format!("-DREAL={real}"),
    ]));
    let seconds = start.elapsed().as_secs_f64();
    assert!(log.trim().is_empty(), "{}: {log}", file.display());
    Ptx { path, seconds }
}

/// NVRTC (see [`nvrtc_dirs`]) compiles the sources in float and in double within 120 s without
/// a warning, its PTX in float names no `.f64`, and its kernel of the cell model in
/// float matches the host build as the one of nvcc does (within 1e-5).
#[test]
#[ignore = "needs nvcc (SBMLSIM_NVCC) and a GPU, see the module"]
fn nvrtc_compiles_the_source() {
    let (include, lib) = nvrtc_dirs();
    let driver = work_dir().join("nvrtc_compile");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    run(Command::new(cc)
        .args(["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror"])
        .arg(driver_source("nvrtc_compile.c"))
        .arg(format!("-I{}", include.display()))
        .arg(format!("-L{}", lib.display()))
        .arg(format!("-Wl,-rpath,{}", lib.display()))
        .arg("-lnvrtc")
        .arg("-o")
        .arg(&driver));
    for model in models() {
        let float = nvrtc_ptx(&driver, &model.file, "float");
        let double = nvrtc_ptx(&driver, &model.file, "double");
        let entry = format!(".entry {}(", model.source.kernel);
        eprintln!(
            "{}: NVRTC {:.2} s in double, {:.2} s in float; {} lines of f64 in the PTX of double, \
             {} in float",
            model.name,
            double.seconds,
            float.seconds,
            f64_lines(&double.path),
            f64_lines(&float.path)
        );
        for ptx in [&float, &double] {
            assert!(ptx.seconds < COMPILE_SECONDS, "{}", model.name);
            let text = fs::read_to_string(&ptx.path).unwrap();
            assert!(text.contains(&entry), "{}: no {entry}", model.name);
        }
        assert_eq!(f64_lines(&float.path), 0, "{}", model.name);
        if model.name == "cell" {
            let (source, ptx) = (&model.source, &float.path);
            gpu_against_host::<f32>(source, ptx, "nvrtc float", (1e-4, 1e-7), 1e-5);
        }
    }
}

/// The points of a measured model, `n` of them: the 50 parameter sets of the cell model
/// repeated, the states of another model perturbed by up to 10 % per point (seeded), at its
/// defaults otherwise.
fn measured_points(model: &Model, n: usize) -> CudaPoints<f32> {
    let source = &model.source;
    if model.name == "cell" {
        let (states, parameters) = cell_points(&cell_steppers(&cell_parameter_sets()));
        let sets = states.len() / source.state_ids.len();
        let copies = n.div_ceil(sets);
        let n_states = source.state_ids.len();
        let n_parameters = source.parameter_ids.len();
        let states = states.repeat(copies);
        let parameters = parameters.repeat(copies);
        return CudaPoints::new(
            source,
            &states[..n * n_states],
            &parameters[..n * n_parameters],
        );
    }
    assert!(source.parameter_ids.is_empty());
    let stepper = &steppers(&model.sbml, &[vec![]])[0];
    let ids: Vec<&String> = stepper.description().states.iter().map(|s| &s.id).collect();
    assert_eq!(ids, source.state_ids.iter().collect::<Vec<_>>());
    let mut random = Random(11);
    let states: Vec<f64> = (0..n)
        .flat_map(|_| stepper.state().to_vec())
        .map(|y| y * random.between(0.9, 1.1))
        .collect();
    CudaPoints::new(source, &states, &[])
}

/// A measurement, not a test: the wall time per interval of the cell model (and of the models
/// of `SBMLSIM_CUDA_SBML`) at 1e6 points in float at 1e-4 and 1e-7 over an hour of intervals of
/// 5 s, the first interval, the mean of the intervals 2 to 12 and of the intervals 2 to 720 (the
/// columns of the spike of slidesim, which measured 0.013 s and 0.0022 s for a model of 27
/// states on an RTX 4090), and the step attempts per point and interval.
#[test]
#[ignore = "a measurement on a GPU, see the module"]
fn time_per_interval_at_a_million_points() {
    let n = 1_000_000;
    for model in models() {
        let Some(interval) = model.interval else {
            continue;
        };
        let mut points = measured_points(model, n);
        let run = run_on_gpu(
            &model.float.path,
            &model.source.kernel,
            &mut points,
            &format!("{}_measured", model.name),
            (0.0, interval, CELL_INTERVALS),
            (1e-4, 1e-7),
            MAX_STEPS,
        );
        assert!(
            run.failed.iter().all(|&f| f == 0),
            "{}: {:?}",
            model.name,
            run.failed
        );
        let attempts = |j: usize| {
            points.steps.chunks(2).map(|c| c[j] as f64).sum::<f64>() / (n * CELL_INTERVALS) as f64
        };
        eprintln!(
            "{} ({} states, LU {} slots) at {n} points in float: JIT {:.3} s; per interval \
             {:.3e} s the first, {:.3e} s the mean of 2 to 12, {:.3e} s the mean of 2 to {}; \
             {:.2} accepted and {:.2} rejected step attempts per point and interval",
            model.name,
            model.source.state_ids.len(),
            model.source.lu_nnz,
            run.load,
            run.seconds[0],
            run.mean(1..12),
            run.mean(1..CELL_INTERVALS),
            CELL_INTERVALS,
            attempts(0),
            attempts(1)
        );
    }
}
