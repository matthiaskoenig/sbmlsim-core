//! The replicates of a stochastic simulation: the ensemble of a model on the threads of a
//! batch, and the command `replicates`, which measures it.
//!
//! An ensemble is one prepared request of the method of Gillespie and `n` points without
//! values: the point `i` is the replicate of the child seed `i` of the seed of the request,
//! so an ensemble does not depend on its threads.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use anyhow::Context;
use clap::Args;
use sbmlsim_abi::{
    IntegratorSettings, Method, NegativePropensity, Output, SIMULATION_CONTRACT, SimulationRequest,
    SimulationResult,
};
use sbmlsim_batch::{Outcome, Workers, thread_count};
use sbmlsim_host::{LoadedModel, ModuleCache, NativeBackend, NativeRuntime};
use serde::Serialize;

/// The values of `--negative-propensity`.
#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum NegativePropensityArg {
    /// A negative kinetic law fails the simulation.
    Error,
    /// A negative kinetic law fires its reaction in the reverse direction.
    Reverse,
}

impl NegativePropensityArg {
    /// The setting of a request.
    pub fn setting(self) -> NegativePropensity {
        match self {
            NegativePropensityArg::Error => NegativePropensity::Error,
            NegativePropensityArg::Reverse => NegativePropensity::Reverse,
        }
    }
}

/// The values of `--engine`.
#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineArg {
    /// The native engine with the model code of `--native-backend`, on the threads of a batch.
    Native,
    /// `engine.wasm` and `model.wasm` in wasmtime on one thread, as a page runs them (a build
    /// with the feature `browser`).
    Wasm,
}

/// The arguments of `replicates`.
#[derive(Args)]
pub struct ReplicatesArgs {
    /// The SBML file of the model.
    #[arg(required_unless_present = "ring", conflicts_with = "ring")]
    pub model: Option<PathBuf>,
    /// Instead of a file, the ring of this many species `S0 -> S1 -> ... -> S0`, each of 20
    /// particles and a reaction of the rate `S`: a network of as many reactions.
    #[arg(long, value_name = "SPECIES")]
    pub ring: Option<usize>,
    /// The end time (from 0).
    #[arg(long, default_value_t = 10.0)]
    pub end: f64,
    /// The uniform output steps of a replicate.
    #[arg(long, default_value_t = 50)]
    pub steps: u32,
    /// The replicates.
    #[arg(short = 'n', long, default_value_t = 1000)]
    pub replicates: usize,
    /// The times the ensemble is measured; the fastest one is the measurement.
    #[arg(long, default_value_t = 3)]
    pub rounds: usize,
    /// The seed of the ensemble.
    #[arg(long, default_value_t = 1)]
    pub seed: u64,
    /// The threads of the batch; the CPUs of the machine without.
    #[arg(short, long)]
    pub threads: Option<usize>,
    /// The selections of the output; every state of the model without.
    #[arg(long, value_delimiter = ',')]
    pub selections: Vec<String>,
    /// What a negative kinetic law does, `settings.negative_propensity` of the request.
    #[arg(long, value_enum, default_value_t = NegativePropensityArg::Error)]
    pub negative_propensity: NegativePropensityArg,
    /// The system size, `settings.system_size` of the request: the particles of one unit of
    /// the amounts of the model; the amounts are the particles without.
    #[arg(long)]
    pub system_size: Option<f64>,
    /// The engine.
    #[arg(long, value_enum, default_value_t = EngineArg::Native)]
    pub engine: EngineArg,
    /// The code of the functions of the model in the native engine.
    #[arg(long, value_enum, default_value_t = crate::NativeBackendArg::Jit)]
    pub native_backend: crate::NativeBackendArg,
    /// Write the measurement as JSON.
    #[arg(long)]
    pub json: Option<PathBuf>,
}

/// The SBML of the ring of `n` species `S0 -> S1 -> ... -> S0`, each of 20 particles, the
/// reaction of `Si` of the propensity `k * Si` with `k = 1`: a network of `n` reactions, in
/// which a firing changes two propensities.
pub fn ring_sbml(n: usize) -> String {
    let mut species = String::new();
    let mut reactions = String::new();
    for i in 0..n {
        let next = (i + 1) % n;
        species.push_str(&format!(
            r#"<species id="S{i}" compartment="c" initialAmount="20" hasOnlySubstanceUnits="true" boundaryCondition="false" constant="false"/>"#
        ));
        reactions.push_str(&format!(
            r#"<reaction id="R{i}" reversible="false"><listOfReactants><speciesReference species="S{i}" stoichiometry="1" constant="true"/></listOfReactants><listOfProducts><speciesReference species="S{next}" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k</ci><ci>S{i}</ci></apply></math></kineticLaw></reaction>"#
        ));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="ring{n}">
<listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
<listOfSpecies>{species}</listOfSpecies>
<listOfParameters><parameter id="k" value="1" constant="true"/></listOfParameters>
<listOfReactions>{reactions}</listOfReactions>
</model></sbml>"#
    )
}

/// The request of the replicates of a model: the method of Gillespie from 0 to `end` with
/// `steps` uniform output steps of `selections` (`time` first).
pub fn request(
    end: f64,
    steps: u32,
    selections: &[String],
    seed: u64,
    negative_propensity: NegativePropensity,
) -> SimulationRequest {
    SimulationRequest {
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end,
        output: Output::Uniform { steps },
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: std::iter::once("time".to_string())
            .chain(selections.iter().cloned())
            .collect(),
        settings: IntegratorSettings {
            method: Method::Gillespie,
            negative_propensity,
            ..IntegratorSettings::default()
        },
        seed: Some(seed),
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
    }
}

/// What `reduce` keeps of a replicate, and the count of its firings.
pub struct Replicate<R> {
    /// What the caller keeps of the table of the output.
    pub kept: R,
    /// The firings of the reactions.
    pub firings: u64,
}

/// The replicates `0..n` of `req` on the workers of a batch, in their order. `reduce` runs on
/// the thread of its replicate and keeps what the caller needs of its table, so an ensemble
/// holds no table per replicate.
pub fn ensemble<R: Send>(
    workers: &Workers,
    req: &SimulationRequest,
    n: usize,
    reduce: impl Fn(SimulationResult) -> R + Sync,
) -> anyhow::Result<Vec<Outcome<Replicate<R>>>> {
    let prepared = workers.model().prepare(req, &[])?;
    let points: Vec<u64> = (0..n as u64).collect();
    Ok(workers.map(&points, |instance, &point| {
        let result = instance.simulate_prepared_at(&prepared, &[], point)?;
        Ok(Replicate {
            kept: reduce(result),
            firings: instance.stats().steps,
        })
    }))
}

/// A model of the native engine with the model code of `backend`.
pub fn load(sbml: &str, backend: NativeBackend) -> anyhow::Result<Arc<LoadedModel>> {
    let runtime = NativeRuntime::new(None, ModuleCache::Default)?.with_backend(backend);
    Ok(Arc::new(runtime.load_sbml(sbml, &[])?))
}

/// The measurement of `replicates`.
#[derive(Debug, Serialize)]
pub struct Measurement {
    /// The id of the model.
    pub model: String,
    /// The reactions and the states of the model.
    pub reactions: usize,
    /// The states of the model.
    pub states: usize,
    /// `native-jit`, `native-c` or `wasm`.
    pub engine: String,
    /// The threads of the batch.
    pub threads: usize,
    /// The replicates which ran and the ones which failed.
    pub replicates: usize,
    /// The replicates which failed.
    pub failed: usize,
    /// The firings of all replicates.
    pub firings: u64,
    /// The time of the fastest round of the ensemble, without loading the model, in seconds.
    pub seconds: f64,
    /// The time of every round, in seconds.
    pub rounds: Vec<f64>,
    /// The replicates per second.
    pub replicates_per_second: f64,
    /// The firings per second.
    pub firings_per_second: f64,
    /// The mean of the last row of the first selection, which a change of the method shows in.
    pub mean_end: f64,
}

/// The command `replicates`.
pub fn run(args: &ReplicatesArgs) -> anyhow::Result<bool> {
    let sbml = match (&args.model, args.ring) {
        (Some(path), _) => read_sbml(path)?,
        (None, Some(n)) => ring_sbml(n),
        (None, None) => unreachable!("clap requires the model or the ring"),
    };
    let measured = match args.engine {
        EngineArg::Native => measure_native(args, &sbml)?,
        EngineArg::Wasm => measure_wasm(args, &sbml)?,
    };
    let json = serde_json::to_string_pretty(&measured)?;
    println!("{json}");
    if let Some(path) = &args.json {
        std::fs::write(path, json + "\n")
            .with_context(|| format!("cannot write {}", path.display()))?;
    }
    Ok(measured.failed == 0)
}

/// The SBML of a file, a composed model flattened with the documents beside it.
pub fn read_sbml(path: &Path) -> anyhow::Result<String> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let base = path.parent().unwrap_or(Path::new("."));
    Ok(sbmlsim_sbml::flatten_comp(&text, &|name: &str| {
        std::fs::read_to_string(base.join(name)).map_err(|e| e.to_string())
    })?)
}

/// The selections of the measurement: the ones of the arguments, else the states.
fn selections(args: &ReplicatesArgs, desc: &sbmlsim_abi::ModelDescription) -> Vec<String> {
    if args.selections.is_empty() {
        desc.states.iter().map(|state| state.id.clone()).collect()
    } else {
        args.selections.clone()
    }
}

fn measurement(
    desc: &sbmlsim_abi::ModelDescription,
    engine: &str,
    threads: usize,
    rounds: Vec<f64>,
    outcomes: impl Iterator<Item = Result<(f64, u64), String>>,
) -> Measurement {
    let seconds = rounds.iter().copied().fold(f64::INFINITY, f64::min);
    let (mut done, mut failed, mut firings, mut sum) = (0usize, 0usize, 0u64, 0.0);
    for outcome in outcomes {
        match outcome {
            Ok((end, count)) => {
                done += 1;
                firings += count;
                sum += end;
            }
            Err(message) => {
                if failed == 0 {
                    eprintln!("a replicate failed: {message}");
                }
                failed += 1;
            }
        }
    }
    Measurement {
        model: desc.id.clone(),
        reactions: desc.stochastic.as_ref().map_or(0, |s| s.reactions.len()),
        states: desc.states.len(),
        engine: engine.to_string(),
        threads,
        replicates: done + failed,
        failed,
        firings,
        seconds,
        rounds,
        replicates_per_second: (done + failed) as f64 / seconds,
        firings_per_second: firings as f64 / seconds,
        mean_end: sum / done.max(1) as f64,
    }
}

/// The value of the first selection in the last row.
fn end_value(result: &SimulationResult) -> f64 {
    let columns = result.columns.len();
    result.values[(result.n_rows - 1) * columns + 1.min(columns - 1)]
}

fn measure_native(args: &ReplicatesArgs, sbml: &str) -> anyhow::Result<Measurement> {
    let backend = args.native_backend.backend();
    let model = load(sbml, backend)?;
    let threads = thread_count(args.threads.map(|t| t as i64))?;
    let workers = Workers::new(model.clone(), threads)?;
    let desc = model.description();
    let mut req = request(
        args.end,
        args.steps,
        &selections(args, desc),
        args.seed,
        args.negative_propensity.setting(),
    );
    req.settings.system_size = args.system_size;
    // the instances of the threads, which the measurement does not make
    ensemble(&workers, &req, threads, drop)?;
    let mut rounds = Vec::with_capacity(args.rounds);
    let mut outcomes = Vec::new();
    for _ in 0..args.rounds.max(1) {
        let started = Instant::now();
        outcomes = ensemble(&workers, &req, args.replicates, |result| end_value(&result))?;
        rounds.push(started.elapsed().as_secs_f64());
    }
    Ok(measurement(
        desc,
        backend.name(),
        threads,
        rounds,
        outcomes.into_iter().map(|outcome| {
            outcome
                .map(|replicate| (replicate.kept, replicate.firings))
                .map_err(|failure| failure.to_string())
        }),
    ))
}

#[cfg(feature = "browser")]
fn measure_wasm(args: &ReplicatesArgs, sbml: &str) -> anyhow::Result<Measurement> {
    let compiled = sbmlsim_compiler::compile(sbml, &sbmlsim_compiler::CompileOptions::default())?;
    let runtime = sbmlsim_host::Runtime::embedded()?.with_execution_timeout(None);
    let mut instance = runtime.instantiate(&compiled.wasm, &compiled.description)?;
    let desc = &compiled.description;
    let mut req = request(
        args.end,
        args.steps,
        &selections(args, desc),
        args.seed,
        args.negative_propensity.setting(),
    );
    req.settings.system_size = args.system_size;
    let prepared = instance.prepare(&req, &[])?;
    instance.simulate_prepared_at(&prepared, &[], 0)?;
    let mut rounds = Vec::with_capacity(args.rounds);
    let mut outcomes = Vec::new();
    for _ in 0..args.rounds.max(1) {
        let started = Instant::now();
        outcomes.clear();
        for point in 0..args.replicates as u64 {
            outcomes.push(
                instance
                    .simulate_prepared_at(&prepared, &[], point)
                    .map_err(|error| error.to_string())
                    .and_then(|result| {
                        let stats = instance.stats().map_err(|error| error.to_string())?;
                        Ok((end_value(&result), stats.steps))
                    }),
            );
        }
        rounds.push(started.elapsed().as_secs_f64());
    }
    Ok(measurement(desc, "wasm", 1, rounds, outcomes.into_iter()))
}

#[cfg(not(feature = "browser"))]
fn measure_wasm(_: &ReplicatesArgs, _: &str) -> anyhow::Result<Measurement> {
    anyhow::bail!("--engine wasm requires a build with the browser feature")
}
