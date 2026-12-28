//! Native sbmlsim-core command line.
//!
//! `compile` writes trusted model.c and model.json artifacts. `simulate` and `fit`
//! load these artifacts or compile SBML directly. Solver requests use native Rust
//! integration and generated native C callbacks. PEtab reads SBML through the same
//! native backend. Browser builds additionally support portable compile/export and
//! explicit Wasmtime parity checks.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context;
use clap::{Args, Parser, Subcommand};
use sbmlsim_abi::SimulationRequest;
use sbmlsim_cli::bench::{self, BenchArgs};
use sbmlsim_cli::csv::to_csv;
use sbmlsim_cli::dsmts::{self, DsmtsArgs};
use sbmlsim_cli::scaling::{self, ScalingArgs};
use sbmlsim_cli::stochastic::{self, NegativePropensityArg, ReplicatesArgs};
use sbmlsim_cli::testsuite::{self, TestsuiteArgs};
use sbmlsim_cli::{MethodArg, NativeBackendArg};
use sbmlsim_compiler::{CompileOptions, KernelOptions};
use sbmlsim_host::{ModuleCache, NativeBackend, NativeRuntime};

/// The command line of sbmlsim-core.
#[derive(Parser)]
#[command(name = "sbmlsim-core", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// The commands.
#[derive(Subcommand)]
enum Command {
    /// Build a native C model and JSON description from SBML.
    Compile {
        /// Export a portable browser module instead of native C.
        #[arg(long)]
        browser: bool,
        /// The SBML file.
        model: PathBuf,
        /// The directory for generated artifacts.
        #[arg(short, long)]
        output: PathBuf,
        /// Without the optimizer (the same results, a larger and slower module).
        #[arg(long)]
        no_optimize: bool,
        /// Omit analytic parameter derivatives and their cached constants.
        #[arg(long)]
        no_parameter_jacobian: bool,
        /// Use this directory for compiler artifacts.
        #[arg(long)]
        cache_dir: Option<PathBuf>,
        /// Drive these species (separated by commas, or the flag repeated): each follows the
        /// path `ID__value + ID__slope * (time - driven__t_ref)` of three parameters instead of
        /// its rate, and the state `ID__exchange` accumulates the amount the model exchanged
        /// with it.
        #[arg(long, value_delimiter = ',', action = clap::ArgAction::Append, value_name = "ID")]
        driven: Vec<String>,
        /// Write the batched kernel instead: the model with its RODAS4 integrator in one
        /// module, `kernel.wasm` and `kernel.json` (`kernel/2`), with the species of `--driven`
        /// driven.
        #[arg(long, conflicts_with_all = ["no_optimize", "no_parameter_jacobian", "cache_dir"])]
        kernel: bool,
    },
    /// Export standalone Python, Diffrax, Julia, R, Markdown, LaTeX or Typst from SBML.
    Export {
        /// The trusted SBML file, with local comp companion documents.
        model: PathBuf,
        /// The source format.
        #[arg(long, value_parser=["python","diffrax","julia","r","markdown","latex","typst"], default_value="python")]
        format: String,
        /// The file to write (stdout without).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Emit equation functions without a simulation driver.
        #[arg(long)]
        no_simulator: bool,
        /// Emit a document fragment instead of a standalone document.
        #[arg(long)]
        fragment: bool,
        /// Mathematical symbols use source ids or unambiguous names.
        #[arg(long, value_parser=["id","name"], default_value="id")]
        symbols: String,
    },
    /// Simulates a compiled model with a request and writes the result as CSV.
    Simulate {
        /// Check a browser module using the Wasmtime parity host.
        #[cfg(feature = "browser")]
        #[arg(long)]
        browser: bool,
        /// The SBML file or trusted native compile directory containing model.c and model.json.
        model_dir: PathBuf,
        /// The request, a JSON file of the contract `simulation/1`.
        request: PathBuf,
        /// The CSV file to write (stdout without).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Execution deadline in milliseconds; 0 disables it for trusted long runs.
        #[arg(long, default_value_t = 30_000)]
        timeout_ms: u64,
        /// The code of the functions of an SBML model (a compile directory is the C target).
        #[arg(long, value_enum, default_value_t = NativeBackendArg::Jit)]
        native_backend: NativeBackendArg,
        /// The method of the simulation, instead of `settings.method` of the request.
        #[arg(long, value_enum)]
        method: Option<MethodArg>,
        /// The seed of the simulation, instead of `seed` of the request.
        #[arg(long)]
        seed: Option<u64>,
        /// The largest number of firings of a stochastic simulation, instead of
        /// `settings.maximum_num_firings` of the request.
        #[arg(long)]
        maximum_num_firings: Option<u64>,
        /// What a stochastic simulation does with a negative kinetic law, instead of
        /// `settings.negative_propensity` of the request: `error` fails the simulation,
        /// `reverse` fires the reaction in its reverse direction.
        #[arg(long, value_enum)]
        negative_propensity: Option<NegativePropensityArg>,
        /// The system size of a stochastic simulation, instead of `settings.system_size` of
        /// the request: the particles of one unit of the amounts of the model.
        #[arg(long)]
        system_size: Option<f64>,
    },
    /// Fits the parameters of a compiled model to data with a request of the contract `fit/1`.
    Fit {
        /// The SBML file or trusted native compile directory containing model.c and model.json.
        model_dir: PathBuf,
        /// The fit, a JSON file of the contract `fit/1`.
        request: PathBuf,
        /// The JSON file to write the answer into (stdout without).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// The threads of the batch of an evaluation; the ones of the request, else the CPUs
        /// of the machine.
        #[arg(short, long)]
        threads: Option<usize>,
        /// The code of the functions of an SBML model (a compile directory is the C target).
        #[arg(long, value_enum, default_value_t = NativeBackendArg::Jit)]
        native_backend: NativeBackendArg,
    },
    /// Evaluates a PEtab v2 problem at the nominal values of its parameters, fits it or samples
    /// its posterior.
    Petab(PetabArgs),
    /// Runs the prepared cases of the SBML Test Suite and compares them with the baseline.
    Testsuite(TestsuiteArgs),
    /// Measures the models of a benchmark file with the native engine.
    Bench(BenchArgs),
    /// Measures how a simulation scales with its output times and its selections.
    Scaling(ScalingArgs),
    /// Runs the stochastic cases of the SBML Test Suite (DSMTS) and compares the means and
    /// the standard deviations of their replicates with the expected ones.
    Dsmts(DsmtsArgs),
    /// Measures the replicates of a stochastic simulation of a model: the replicates and the
    /// firings per second.
    Replicates(ReplicatesArgs),
    /// Writes the `engine.wasm`, `mathlib.wasm`, `compiler.wasm` and `plot.wasm` of this build
    /// and the notices of the libraries of the engine (`THIRD_PARTY.md`) into a directory.
    #[cfg(feature = "browser")]
    Runtime {
        /// The directory (created when missing).
        #[arg(short, long)]
        output: PathBuf,
    },
}

/// The arguments of the command `petab`.
#[derive(Args)]
struct PetabArgs {
    /// The YAML file of the problem.
    problem: PathBuf,
    /// The TSV file to write the simulation table of PEtab into.
    #[arg(short, long)]
    simulations: Option<PathBuf>,
    /// Fits the estimated parameters from their nominal values (trust region reflective).
    #[arg(long)]
    fit: bool,
    /// The starts of the fit: the nominal values, then the ones drawn by `--sampling` from
    /// `--seed`; the best run is the fit.
    #[arg(long, default_value_t = 1, value_name = "N")]
    starts: usize,
    /// The seed of the drawn starts of the fit.
    #[arg(long, default_value_t = 0)]
    seed: u64,
    /// How the starts of the fit after the first one are drawn: `uniform` in the space of the
    /// fit, or `prior` from the priors of the parameters (uniform for a parameter without one).
    #[arg(long, default_value = "uniform", value_parser = sbmlsim_petab::starts::StartSampling::NAMES)]
    sampling: String,
    /// The JSON file of a store of results (`results/1`) to write the runs of the fit, the
    /// sampling, the ensemble and the selection into, which python and JavaScript read.
    #[arg(long, value_name = "FILE")]
    results: Option<PathBuf>,
    /// Fits hierarchically: the offsets, scalings and sigmas the problem marks are solved in
    /// closed form, and the optimizer searches the other parameters.
    #[arg(long, requires = "fit")]
    hierarchical: bool,
    /// Samples the posterior with a request of the contract `sample/1`, a JSON file (its
    /// starts the best fit with `--fit`, else the nominal values without), and writes the
    /// answer as JSON. The method `nuts` reads the gradient of the forward sensitivities of
    /// the engine, which `--parameter-jacobian` integrates with the analytic `df/dp`.
    #[arg(long, value_name = "REQUEST")]
    sample: Option<PathBuf>,
    /// Predicts the bands of an ensemble with a request, a JSON file `{"members": [[...]],
    /// "settings": {...}}` (its members the best fit with `--fit`, else the nominal values
    /// without), and writes the answer as JSON.
    #[arg(long, value_name = "REQUEST", conflicts_with = "sample")]
    ensemble: Option<PathBuf>,
    /// Selects a model among candidates which estimate different parameters with a request of
    /// the contract `select/1`, a JSON file, and writes the answer as JSON; the problems the
    /// subspaces of its space name (`model_subspace_petab_yaml`) are read relative to the
    /// problem.
    #[arg(long, value_name = "REQUEST", conflicts_with_all = ["sample", "ensemble"])]
    select: Option<PathBuf>,
    /// The JSON file to write the answer of a sampling, an ensemble or a selection into
    /// (stdout without).
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// The relative tolerance of the integrator; the one of the problem, else `1e-8`.
    #[arg(long)]
    relative_tolerance: Option<f64>,
    /// The absolute tolerance of the integrator; the one of the problem, else `1e-12`.
    #[arg(long)]
    absolute_tolerance: Option<f64>,
    /// Compiles the models with the analytic parameter Jacobian (`model_jac_p`), which the
    /// forward sensitivities of a sampling of the method `nuts` integrate instead of a
    /// difference quotient of `df/dp`.
    #[arg(long)]
    parameter_jacobian: bool,
    /// The threads of a fit and a selection; the CPUs of the machine without.
    #[arg(short, long)]
    threads: Option<usize>,
    /// Evaluates the nominal point, samples, predicts an ensemble or selects on `engine.wasm`, one
    /// after the other as a page does, instead of on the native engine, so the chains and the
    /// bands are the ones of a page to the bit, and the fits of a selection the ones of a page
    /// to the tolerance of the optimizer.
    #[cfg(feature = "browser")]
    #[arg(long)]
    browser: bool,
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Compile {
            model,
            output,
            driven,
            kernel: true,
            ..
        } => compile_kernel(&model, &output, &KernelOptions { driven }).map(|()| true),
        Command::Compile {
            model,
            output,
            no_optimize,
            no_parameter_jacobian,
            cache_dir,
            driven,
            kernel: false,
            browser,
        } => {
            let options = CompileOptions {
                optimize: !no_optimize,
                parameter_jacobian: !no_parameter_jacobian,
                driven,
                ..CompileOptions::default()
            };
            compile(&model, &output, &options, cache_dir, browser).map(|()| true)
        }
        Command::Export {
            model,
            format,
            output,
            no_simulator,
            fragment,
            symbols,
        } => export_ode(
            &model,
            &format,
            output.as_deref(),
            !no_simulator,
            !fragment,
            &symbols,
        )
        .map(|()| true),
        Command::Simulate {
            #[cfg(feature = "browser")]
            browser,
            model_dir,
            request,
            output,
            timeout_ms,
            native_backend,
            method,
            seed,
            maximum_num_firings,
            negative_propensity,
            system_size,
        } => (|| {
            let backend = native_backend.backend();
            let mut req: SimulationRequest = read_json(&request)?;
            if let Some(method) = method {
                req.settings.method = method.method();
            }
            if let Some(seed) = seed {
                req.seed = Some(seed);
            }
            if let Some(firings) = maximum_num_firings {
                req.settings.maximum_num_firings = Some(firings);
            }
            if let Some(negative) = negative_propensity {
                req.settings.negative_propensity = negative.setting();
            }
            if let Some(omega) = system_size {
                req.settings.system_size = Some(omega);
            }
            #[cfg(feature = "browser")]
            if browser {
                return simulate_browser(&model_dir, &req, output.as_deref(), timeout_ms);
            }
            simulate(&model_dir, &req, output.as_deref(), timeout_ms, backend)
        })()
        .map(|()| true),
        Command::Fit {
            model_dir,
            request,
            output,
            threads,
            native_backend,
        } => fit(
            &model_dir,
            &request,
            output.as_deref(),
            threads,
            native_backend.backend(),
        )
        .map(|()| true),
        Command::Petab(args) => petab(&args).map(|()| true),
        Command::Testsuite(args) => testsuite::run(&args),
        Command::Bench(args) => bench::run(&args),
        Command::Scaling(args) => scaling::run(&args),
        Command::Dsmts(args) => dsmts::run(&args),
        Command::Replicates(args) => stochastic::run(&args),
        #[cfg(feature = "browser")]
        Command::Runtime { output } => testsuite::write_runtime(&output).map(|()| true),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// Reads a JSON file.
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> anyhow::Result<T> {
    let bytes = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    serde_json::from_slice(&bytes).with_context(|| format!("cannot read {}", path.display()))
}

/// The command `compile`, with `options`.
fn compile(
    model: &Path,
    output: &Path,
    options: &CompileOptions,
    cache_dir: Option<PathBuf>,
    browser: bool,
) -> anyhow::Result<()> {
    let sbml =
        fs::read_to_string(model).with_context(|| format!("cannot read {}", model.display()))?;
    // a composed model reads the documents of its external model definitions beside it
    let directory = model.parent().unwrap_or(Path::new(""));
    let sources = |source: &str| {
        fs::read_to_string(directory.join(source)).map_err(|error| error.to_string())
    };
    let sbml = sbmlsim_sbml::flatten_comp(&sbml, &sources)
        .with_context(|| format!("cannot compile {}", model.display()))?;
    if !browser {
        let doc = sbmlsim_sbml::read(&sbml)?;
        let source = sbmlsim_c::generate_document_with_options(
            &doc,
            &options.driven,
            options.optimize,
            options.jacobian,
            options.parameter_jacobian,
        )?;
        let cache = cache_dir.map_or(ModuleCache::Default, ModuleCache::Directory);
        NativeRuntime::new(None, cache)?.load_generated(&source)?;
        fs::create_dir_all(output)?;
        fs::write(output.join("model.c"), source.code)?;
        fs::write(
            output.join("model.json"),
            testsuite::description_json(&source.description)?,
        )?;
        return Ok(());
    }
    anyhow::ensure!(
        cfg!(feature = "browser"),
        "--browser requires a build with the browser feature"
    );
    let compiled = match cache_dir {
        Some(directory) => sbmlsim_host::ArtifactCache::new(directory).compile(&sbml, options),
        None => sbmlsim_compiler::compile(&sbml, options),
    }
    .with_context(|| format!("cannot compile {}", model.display()))?;
    fs::create_dir_all(output).with_context(|| format!("cannot create {}", output.display()))?;
    let write = |name: &str, bytes: &[u8]| {
        let path = output.join(name);
        fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))
    };
    write("model.wasm", &compiled.wasm)?;
    write(
        "model.json",
        &testsuite::description_json(&compiled.description)?,
    )
}

/// The command `compile --kernel`: `kernel.wasm` and `kernel.json`.
fn compile_kernel(model: &Path, output: &Path, options: &KernelOptions) -> anyhow::Result<()> {
    anyhow::ensure!(
        cfg!(feature = "browser"),
        "--kernel requires a build with the browser feature"
    );
    let sbml =
        fs::read_to_string(model).with_context(|| format!("cannot read {}", model.display()))?;
    let compiled = sbmlsim_compiler::compile_kernel(&sbml, options)
        .with_context(|| format!("cannot compile the kernel of {}", model.display()))?;
    fs::create_dir_all(output).with_context(|| format!("cannot create {}", output.display()))?;
    let write = |name: &str, bytes: &[u8]| {
        let path = output.join(name);
        fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))
    };
    write("kernel.wasm", &compiled.wasm)?;
    let mut json = serde_json::to_vec_pretty(&compiled.description)?;
    json.push(b'\n');
    write("kernel.json", &json)
}

/// The command `fit`: the fit of the request against the model of the directory, and its
/// answer as JSON.
fn fit(
    model_dir: &Path,
    request: &Path,
    output: Option<&Path>,
    threads: Option<usize>,
    backend: NativeBackend,
) -> anyhow::Result<()> {
    let fit: sbmlsim_fit::FitRequest = read_json(request)?;
    let model = std::sync::Arc::new(load_native(model_dir, backend)?);
    let answer = sbmlsim_fit::fit(&fit, model, threads)?;
    let json = serde_json::to_string_pretty(&answer).context("cannot write the answer")?;
    match output {
        Some(path) => {
            fs::write(path, &json).with_context(|| format!("cannot write {}", path.display()))?;
            let found: Vec<String> = answer
                .parameters
                .iter()
                .map(|parameter| {
                    let said = format!("{} = {:.6}", parameter.id, parameter.value);
                    // the interval of the parameter, when the fit profiled it
                    match answer
                        .profiles
                        .iter()
                        .find(|profile| profile.id == parameter.id)
                    {
                        None => said,
                        Some(profile) => match (profile.lower, profile.upper) {
                            (Some(lower), Some(upper)) => {
                                format!("{said} [{lower:.6}, {upper:.6}]")
                            }
                            _ => format!("{said} (not identifiable)"),
                        },
                    }
                })
                .collect();
            println!(
                "{} after {} evaluations and {} simulations ({}) in {:.3} s, cost {:.6e} \
                 ({}): {}",
                found.join(", "),
                answer.evaluations,
                answer.simulations,
                match answer.jacobian {
                    sbmlsim_fit::JacobianChoice::DifferenceQuotient => "finite differences",
                    _ => "sensitivities",
                },
                answer.seconds,
                answer.cost,
                answer.status,
                path.display()
            );
        }
        None => std::io::stdout()
            .lock()
            .write_all(json.as_bytes())
            .context("cannot write to stdout")?,
    }
    Ok(())
}

/// Load trusted generated C or compile an SBML source directly with `backend`.
fn load_native(path: &Path, backend: NativeBackend) -> anyhow::Result<sbmlsim_host::LoadedModel> {
    let runtime = NativeRuntime::new(None, ModuleCache::Default)?.with_backend(backend);
    if path.is_file() {
        let text = fs::read_to_string(path)?;
        let base = path.parent().unwrap_or(Path::new("."));
        let flattened = sbmlsim_sbml::flatten_comp(&text, &|name: &str| {
            fs::read_to_string(base.join(name)).map_err(|e| e.to_string())
        })?;
        return runtime.load_sbml_with_parameter_jacobian(&flattened, &[], true);
    }
    let code = fs::read_to_string(path.join("model.c"))
        .context("expected a native compile directory containing model.c or an SBML source file")?;
    runtime.load_generated(&sbmlsim_c::CSource {
        code,
        description: read_json(&path.join("model.json"))?,
    })
}

/// The command `simulate`.
fn simulate(
    model_dir: &Path,
    req: &SimulationRequest,
    output: Option<&Path>,
    timeout_ms: u64,
    backend: NativeBackend,
) -> anyhow::Result<()> {
    let mut instance = load_native(model_dir, backend)?.instantiate_native()?;
    // A native model cannot be interrupted inside a C solver callback.
    // The CLI process owns the deadline and exits even if that callback stalls.
    let (done, wait) = std::sync::mpsc::channel::<()>();
    if timeout_ms != 0 {
        std::thread::spawn(move || {
            if wait.recv_timeout(std::time::Duration::from_millis(timeout_ms))
                == Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            {
                eprintln!("simulation exceeded its {timeout_ms} ms deadline");
                std::process::exit(1);
            }
        });
    }
    let result = instance.simulate(req)?;
    drop(done);
    write_result(&result, output)
}

#[cfg(feature = "browser")]
fn simulate_browser(
    dir: &Path,
    req: &SimulationRequest,
    output: Option<&Path>,
    timeout_ms: u64,
) -> anyhow::Result<()> {
    let runtime = sbmlsim_host::Runtime::embedded()?.with_execution_timeout(
        (timeout_ms != 0).then(|| std::time::Duration::from_millis(timeout_ms)),
    );
    let mut instance = runtime.instantiate(
        &fs::read(dir.join("model.wasm"))?,
        &read_json(&dir.join("model.json"))?,
    )?;
    write_result(&instance.simulate(req)?, output)
}

fn write_result(
    result: &sbmlsim_abi::SimulationResult,
    output: Option<&Path>,
) -> anyhow::Result<()> {
    let csv = to_csv(result);
    match output {
        Some(path) => {
            fs::write(path, csv).with_context(|| format!("cannot write {}", path.display()))?
        }
        None => std::io::stdout()
            .lock()
            .write_all(csv.as_bytes())
            .context("cannot write to stdout")?,
    }
    Ok(())
}

/// Generate a standalone file through the same reader and equation kernel as the bindings.
fn export_ode(
    model: &Path,
    format: &str,
    output: Option<&Path>,
    simulator: bool,
    standalone: bool,
    symbols: &str,
) -> anyhow::Result<()> {
    let system = sbmlsim_ode::OdeSystem::read_path(model, 10000).map_err(anyhow::Error::msg)?;
    let options = sbmlsim_ode::RenderOptions {
        simulator,
        standalone,
        symbols: symbols.into(),
        source: model.file_name().map(|s| s.to_string_lossy().into_owned()),
    };
    let export = system
        .render(format, &options)
        .map_err(anyhow::Error::msg)?;
    match output {
        Some(path) => std::fs::write(path, export.content)?,
        None => std::io::stdout()
            .lock()
            .write_all(export.content.as_bytes())?,
    }
    Ok(())
}

/// The command `petab`: the evaluation of a problem at its nominal values, its fit, the
/// sampling of its posterior, the prediction bands of an ensemble and the selection of its
/// model.
fn petab(args: &PetabArgs) -> anyhow::Result<()> {
    let (relative, absolute) = (args.relative_tolerance, args.absolute_tolerance);
    let started = std::time::Instant::now();
    let read = sbmlsim_petab::PetabProblem::from_path(&args.problem)?;
    let mut options = sbmlsim_petab::Options {
        parameter_jacobian: args.parameter_jacobian,
        ..sbmlsim_petab::Options::default()
    };
    if relative.is_some() || absolute.is_some() {
        let mut settings = sbmlsim_abi::IntegratorSettings {
            relative_tolerance: 1e-8,
            ..sbmlsim_abi::IntegratorSettings::default()
        };
        if let Some(relative) = relative {
            settings.relative_tolerance = relative;
        }
        if let Some(absolute) = absolute {
            settings.absolute_tolerance = sbmlsim_abi::Tolerance::Scalar(absolute);
        }
        options.integrator = Some(settings);
    }
    let plan = sbmlsim_petab::Plan::new(&read, &options)?;
    let executor = sbmlsim_petab::Executor::new(plan)?;
    let loaded = started.elapsed().as_secs_f64();
    let mut x = executor.plan().nominal();
    #[cfg(feature = "browser")]
    let evaluation = if args.browser {
        let plan = executor.plan();
        let mut instances = browser_instances(plan)?;
        let results: Vec<_> = plan
            .simulations
            .iter()
            .enumerate()
            .map(|(i, sim)| {
                instances[sim.model]
                    .simulate(&plan.request(i, &x))
                    .map_err(|error| error.to_string())
            })
            .collect();
        plan.evaluate(&x, &results)
    } else {
        executor.evaluate(&x)
    };
    #[cfg(not(feature = "browser"))]
    let evaluation = executor.evaluate(&x);
    for (simulation, message) in &evaluation.failures {
        eprintln!("simulation {simulation}: {message}");
    }
    println!(
        "{} measurements, {} simulations of {} models: llh {:e}, chi2 {:e}, log prior {:e} \
         (read and compiled in {loaded:.3} s, evaluated in {:.3} s)",
        executor.plan().measurements.len(),
        executor.plan().simulations.len(),
        executor.plan().models.len(),
        evaluation.llh,
        evaluation.chi2,
        evaluation.log_prior,
        started.elapsed().as_secs_f64() - loaded,
    );
    if let Some(path) = &args.simulations {
        fs::write(path, executor.plan().simulation_table(&evaluation))
            .with_context(|| format!("cannot write {}", path.display()))?;
    }
    let mut results =
        sbmlsim_petab::results::Results::new(sbmlsim_petab::results::Identity::of(executor.plan()));
    if args.fit {
        let threads = args.threads.unwrap_or_else(|| {
            std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
        });
        let sampling = sbmlsim_petab::starts::StartSampling::from_name(&args.sampling)
            .context("the sampling of the starts is uniform or prior")?;
        let starts = executor
            .plan()
            .fit_starts(args.starts, args.seed, sampling)?;
        let runs = executor.fit_runs(
            &starts,
            &sbmlsim_fit::Settings::default(),
            threads,
            args.hierarchical,
        )?;
        let best = runs.best().context("a fit has a run")?.clone();
        let names: Vec<String> = executor
            .plan()
            .estimated()
            .into_iter()
            .zip(&best.x)
            .map(|(k, value)| format!("{} = {value:e}", executor.plan().parameters[k].id))
            .collect();
        // every number at full precision (the shortest text which reads back as its double),
        // which a page compares its fit with bit for bit
        println!(
            "{} after {} evaluations in {:.3} s, objective {:e} ({})",
            names.join(", "),
            best.evaluations,
            best.seconds.unwrap_or(runs.seconds),
            best.objective,
            best.status
        );
        if runs.runs.len() > 1 {
            let failed = runs.runs.iter().filter(|r| r.error.is_some()).count();
            println!(
                "the best of {} starts ({} failed) in {:.3} s",
                runs.runs.len(),
                failed,
                runs.seconds
            );
        }
        results.push(sbmlsim_petab::results::FIT, None, &runs)?;
        x = best.x;
    }
    if let Some(path) = &args.sample {
        let request: sbmlsim_petab::sample::SampleRequest = read_json(path)?;
        request.check()?;
        let starts = if request.starts.is_empty() {
            vec![x.clone()]
        } else {
            request.starts
        };
        #[cfg(feature = "browser")]
        let answer = if args.browser {
            sample_on_engine_wasm(executor.plan(), &starts, &request.settings)?
        } else {
            executor.sample(&starts, &request.settings)?
        };
        #[cfg(not(feature = "browser"))]
        let answer = executor.sample(&starts, &request.settings)?;
        let chains = &answer.chains;
        eprintln!(
            "{} iterations of {} chains, {} evaluations in {:.3} s, burn-in {}, ess {:?}",
            chains.iterations,
            chains.chains.len(),
            chains.evaluations,
            answer.seconds,
            chains.diagnostics.burn_in,
            chains.diagnostics.ess
        );
        if let Some(nuts) = &chains.nuts {
            eprintln!(
                "nuts: {} iterations of adaptation, {} divergences, step sizes {:?}, {} gradients",
                nuts.tuned,
                nuts.divergences.iter().sum::<usize>(),
                nuts.step_size,
                nuts.gradients.iter().sum::<u64>()
            );
        }
        results.push(sbmlsim_petab::results::SAMPLE, None, &answer)?;
        write_answer(args.output.as_deref(), &serde_json::to_string(&answer)?)?;
    }
    if let Some(path) = &args.ensemble {
        let mut request: sbmlsim_petab::ensemble::EnsembleRequest = read_json(path)?;
        if request.members.is_empty() {
            request.members = vec![x];
        }
        let began = std::time::Instant::now();
        #[cfg(feature = "browser")]
        let answer = if args.browser {
            ensemble_on_engine_wasm(executor.plan(), &request)?
        } else {
            executor.predict_ensemble(&request.members, &request.settings)?
        };
        #[cfg(not(feature = "browser"))]
        let answer = executor.predict_ensemble(&request.members, &request.settings)?;
        eprintln!(
            "{} members, {} failed, {} curves in {:.3} s",
            answer.members,
            answer.failures.len(),
            answer.curves.len(),
            began.elapsed().as_secs_f64()
        );
        results.push(sbmlsim_petab::results::ENSEMBLE, None, &answer)?;
        write_answer(args.output.as_deref(), &serde_json::to_string(&answer)?)?;
    }
    if let Some(path) = &args.select {
        let request: sbmlsim_petab::select::SelectRequest = read_json(path)?;
        request.check()?;
        let threads = args.threads.unwrap_or_else(|| {
            std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
        });
        let others = select_problems(&args.problem, &request, &options)?;
        let problems: Vec<(String, &sbmlsim_petab::Executor)> = others
            .iter()
            .map(|(name, other)| (name.clone(), other))
            .collect();
        #[cfg(feature = "browser")]
        let answer = if args.browser {
            select_on_engine_wasm(executor.plan(), &others, &request)?
        } else {
            executor.select_with(&request, &problems, threads)?
        };
        #[cfg(not(feature = "browser"))]
        let answer = executor.select_with(&request, &problems, threads)?;
        let fits: usize = answer.candidates.iter().map(|c| c.runs.len().max(1)).sum();
        eprintln!(
            "{} candidates in {} steps ({fits} fits) in {:.3} s, selected {} ({:?})",
            answer.candidates.len(),
            answer.steps.len(),
            answer.seconds,
            answer.selected.as_deref().unwrap_or("none"),
            answer.stop
        );
        results.push(sbmlsim_petab::results::SELECT, None, &answer)?;
        write_answer(args.output.as_deref(), &serde_json::to_string(&answer)?)?;
    }
    if let Some(path) = &args.results {
        fs::write(path, results.to_json())
            .with_context(|| format!("cannot write {}", path.display()))?;
    }
    Ok(())
}

/// The problems of the subspaces of a selection (`model_subspace_petab_yaml`) and of its
/// start model, by their names: a name is a path relative to the directory of the problem of
/// the selection, which is its problem when it is that file, and every other problem is read
/// and compiled once with the options of the command line.
fn select_problems(
    problem: &Path,
    request: &sbmlsim_petab::select::SelectRequest,
    options: &sbmlsim_petab::Options,
) -> anyhow::Result<Vec<(String, sbmlsim_petab::Executor)>> {
    let mut names = request.space.problems();
    if let Some(sbmlsim_petab::select::Start::Model(model)) = &request.start
        && let Some(name) = &model.petab_yaml
        && !names.contains(name)
    {
        names.push(name.clone());
    }
    let directory = problem.parent().unwrap_or_else(|| Path::new("."));
    let own =
        fs::canonicalize(problem).with_context(|| format!("cannot read {}", problem.display()))?;
    let mut problems = Vec::new();
    for name in names {
        let path = directory.join(&name);
        let canonical = fs::canonicalize(&path).with_context(|| {
            format!(
                "the model space names the problem {name}, and there is no {}",
                path.display()
            )
        })?;
        if canonical == own {
            continue;
        }
        let read = sbmlsim_petab::PetabProblem::from_path(&path)?;
        let plan = sbmlsim_petab::Plan::new(&read, options)?;
        problems.push((name, sbmlsim_petab::Executor::new(plan)?));
    }
    Ok(problems)
}

/// Writes the JSON of an answer into a file, or to stdout without one.
fn write_answer(output: Option<&Path>, json: &str) -> anyhow::Result<()> {
    match output {
        Some(path) => {
            fs::write(path, json).with_context(|| format!("cannot write {}", path.display()))
        }
        None => {
            println!("{json}");
            Ok(())
        }
    }
}

/// Instantiate the same models and solver used by a browser.
#[cfg(feature = "browser")]
fn browser_instances(plan: &sbmlsim_petab::Plan) -> anyhow::Result<Vec<sbmlsim_host::Instance>> {
    let runtime = sbmlsim_host::Runtime::embedded()?;
    (0..plan.models.len())
        .map(|k| {
            let compiled = plan.compile(k)?;
            runtime.instantiate(&compiled.wasm, &compiled.description)
        })
        .collect()
}

/// Predicts the bands of an ensemble as a page does: the prediction asks for the simulations
/// of every batch (`EnsembleAsking`, the ask/tell of `compiler.wasm`) and they run one after
/// the other on instances of `engine.wasm`, the engine of a page, so the bands are the ones of
/// a page to the bit. `Executor::predict_ensemble` simulates on the native engine, whose
/// values may differ from the ones of `engine.wasm` within the tolerances of the integrator.
#[cfg(feature = "browser")]
fn ensemble_on_engine_wasm(
    plan: &sbmlsim_petab::Plan,
    request: &sbmlsim_petab::ensemble::EnsembleRequest,
) -> anyhow::Result<sbmlsim_petab::ensemble::EnsemblePrediction> {
    use sbmlsim_petab::ensemble::{EnsembleAsk, EnsembleAsking};
    let mut instances = browser_instances(plan)?;
    let mut asking = EnsembleAsking::new(plan, &request.members, &request.settings)?;
    loop {
        match asking.ask() {
            EnsembleAsk::Simulate(simulations) => {
                let results: Vec<_> = simulations
                    .iter()
                    .map(|simulation| {
                        instances[simulation.model]
                            .simulate(&simulation.request)
                            .map_err(|error| error.to_string())
                    })
                    .collect();
                asking.tell(&results)?;
            }
            EnsembleAsk::Done(answer) => return Ok(*answer),
        }
    }
}

/// Samples a problem as a page does: the sampling asks for the simulations of every batch
/// (`SampleAsking`, the ask/tell of `compiler.wasm`) and they run one after the other on
/// instances of `engine.wasm`, the engine of a page, so the chains are the ones of a page to the
/// bit. `Executor::sample` simulates on the native engine, whose doubles may differ from the
/// ones of `engine.wasm` in their last bits, which the adaptation of a proposal carries on.
#[cfg(feature = "browser")]
fn sample_on_engine_wasm(
    plan: &sbmlsim_petab::Plan,
    starts: &[Vec<f64>],
    settings: &sbmlsim_petab::sample::SampleSettings,
) -> anyhow::Result<sbmlsim_petab::sample::SampleAnswer> {
    use sbmlsim_petab::sample::{SampleAsk, SampleAsking};
    let began = std::time::Instant::now();
    let mut instances = browser_instances(plan)?;
    let mut asking = SampleAsking::new(plan, starts, settings)?;
    loop {
        match asking.ask() {
            SampleAsk::Simulate(simulations) => {
                let results: Vec<_> = simulations
                    .iter()
                    .map(|simulation| {
                        instances[simulation.model]
                            .simulate(&simulation.request)
                            .map_err(|error| error.to_string())
                    })
                    .collect();
                asking.tell(&results)?;
                if settings
                    .max_seconds
                    .is_some_and(|seconds| began.elapsed().as_secs_f64() >= seconds)
                {
                    asking.stop();
                }
            }
            SampleAsk::Done(mut answer) => {
                answer.seconds = began.elapsed().as_secs_f64();
                return Ok(*answer);
            }
        }
    }
}

/// Selects a model as a page does: the selection asks for the simulations of the fits of every
/// step (`SelectAsking`, the ask/tell of `compiler.wasm`) and they run one after the other on
/// instances of `engine.wasm`, the engine of a page. `Executor::select` simulates on the
/// native engine, whose doubles may differ from the ones of `engine.wasm` in their last bits,
/// which the steps of an optimizer carry on. The fits of a page differ from these only where
/// the math library of the platform and the libm of `compiler.wasm` do (`docs/selection.md`).
#[cfg(feature = "browser")]
fn select_on_engine_wasm(
    plan: &sbmlsim_petab::Plan,
    others: &[(String, sbmlsim_petab::Executor)],
    request: &sbmlsim_petab::select::SelectRequest,
) -> anyhow::Result<sbmlsim_petab::select::SelectAnswer> {
    use sbmlsim_petab::select::{SelectAsk, SelectAsking};
    let began = std::time::Instant::now();
    let runtime = sbmlsim_host::Runtime::embedded()?;
    let plans: Vec<(String, sbmlsim_petab::Plan)> = others
        .iter()
        .map(|(name, other)| (name.clone(), other.plan().clone()))
        .collect();
    // the models of every problem, numbered as the selection numbers them
    let mut instances = Vec::new();
    for planned in std::iter::once(plan).chain(plans.iter().map(|(_, plan)| plan)) {
        for k in 0..planned.models.len() {
            let compiled = planned.compile(k)?;
            instances.push(runtime.instantiate(&compiled.wasm, &compiled.description)?);
        }
    }
    let mut asking = SelectAsking::with_problems(plan, &plans, request)?;
    loop {
        match asking.ask()? {
            SelectAsk::Simulate(simulations) => {
                let results: Vec<_> = simulations
                    .iter()
                    .map(|simulation| instances[simulation.model].simulate(&simulation.request))
                    .collect();
                asking.tell(results)?;
            }
            SelectAsk::Done(mut answer) => {
                answer.seconds = began.elapsed().as_secs_f64();
                return Ok(*answer);
            }
        }
    }
}
