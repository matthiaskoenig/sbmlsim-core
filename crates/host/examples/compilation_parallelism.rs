//! Compare serial and parallel cold Wasmtime compilation without a persistent cache.
//! Run with `--features parallel-compilation --release --example compilation_parallelism`.

use std::hint::black_box;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use wasmtime::{Config, Engine, Module};

fn main() -> Result<()> {
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    ensure!(!paths.is_empty(), "pass one or more WebAssembly modules");
    let inputs = paths
        .iter()
        .map(|path| {
            Ok((
                path,
                std::fs::read(path).with_context(|| path.display().to_string())?,
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    let serial = Engine::new(Config::new().parallel_compilation(false))?;
    let parallel = Engine::new(Config::new().parallel_compilation(true))?;
    println!("round,module,parallel,nanoseconds");
    for round in 0..7 {
        for (path, bytes) in &inputs {
            let order = if round % 2 == 0 {
                [false, true]
            } else {
                [true, false]
            };
            for enabled in order {
                let engine = if enabled { &parallel } else { &serial };
                let start = Instant::now();
                black_box(Module::new(engine, bytes)?);
                println!(
                    "{round},{},{enabled},{}",
                    path.display(),
                    start.elapsed().as_nanos()
                );
            }
        }
    }
    Ok(())
}
