//! The replicates of a stochastic simulation on a pool of threads: `cargo run --example
//! replicates` in a directory with a `model.xml` which has a species `X`, e.g.
//! `testdata/models/immigration_death.xml`.

use std::sync::Arc;

use sbmlsim_abi::{IntegratorSettings, Method, Output, SIMULATION_CONTRACT, SimulationRequest};
use sbmlsim_batch::{WorkerPool, thread_count};
use sbmlsim_compiler::{CompileOptions, compile};
use sbmlsim_host::Runtime;

fn main() -> anyhow::Result<()> {
    let sbml = std::fs::read_to_string("model.xml")?;
    let compiled = compile(&sbml, &CompileOptions::default())?;

    let runtime = Runtime::embedded()?;
    let model = Arc::new(runtime.load(&compiled.wasm, &compiled.description)?);

    let request = SimulationRequest {
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 10.0,
        output: Output::Uniform { steps: 10 },
        selections: vec!["time".to_string(), "X".to_string()],
        settings: IntegratorSettings {
            method: Method::Gillespie,
            ..IntegratorSettings::default()
        },
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        seed: Some(7),
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
    };
    // the point `i` of the batch is the replicate of the child seed `i` of the seed 7; a
    // request without varying targets has points without values
    let prepared = model.prepare(&request, &[])?;
    let points = vec![Vec::new(); 1000];

    let mut pool = WorkerPool::new(model, thread_count(None)?);
    pool.ensure(points.len())?;
    let workers = pool.workers().expect("the workers of a pool which grew");
    let mut ends = Vec::with_capacity(points.len());
    for (replicate, outcome) in workers
        .simulate_prepared(&prepared, &points)
        .into_iter()
        .enumerate()
    {
        match outcome {
            Ok(table) => ends.extend(table.values.last()),
            // a replicate which fails leaves the ones around it their results
            Err(failure) => println!("replicate {replicate}: {failure}"),
        }
    }
    let n = ends.len() as f64;
    let mean = ends.iter().sum::<f64>() / n;
    let variance = ends.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0);
    println!("X(10) of {n} replicates: mean {mean}, variance {variance}");
    Ok(())
}
