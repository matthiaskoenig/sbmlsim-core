//! Measure the compiler stages and end-to-end compilation with each parameter-Jacobian mode.
//! Run with `cargo run --release -p sbmlsim-compiler --example compile_timings -- MODEL ROUNDS [PREFIX]`.
//! Each CSV row reports a round, stage, and elapsed nanoseconds. An optional prefix saves
//! both generated modules from the first round for byte comparisons between builds.

use std::hint::black_box;
use std::time::Instant;

use sbmlsim_compiler::{CompileOptions, compile};
use sbmlsim_ir::{derive, optimize};

fn measure<T>(round: usize, stage: &str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let value = black_box(f());
    println!("{round},{stage},{}", start.elapsed().as_nanos());
    value
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !(2..=3).contains(&args.len()) {
        return Err("usage: compile_timings MODEL ROUNDS [PREFIX]".into());
    }
    let xml = std::fs::read_to_string(&args[0])?;
    let rounds = args[1].parse::<std::num::NonZeroUsize>()?.get();
    for round in 0..rounds {
        let doc = measure(round, "read", || sbmlsim_sbml::read(&xml))?;
        let model = measure(round, "build", || sbmlsim_ir::build(&doc))?;
        let state = measure(round, "state", || derive::jacobian(&model));
        let params = measure(round, "params", || derive::parameter_jacobian(&model).ok());
        let roots = model.try_discontinuity_roots()?;
        measure(round, "optimize", || {
            optimize::plan(&model, &state, params.as_ref(), &roots, true)
        });
        for (parameters, stage) in [(true, "compile_on"), (false, "compile_off")] {
            let compiled = measure(round, stage, || {
                compile(
                    &xml,
                    &CompileOptions {
                        parameter_jacobian: parameters,
                        ..CompileOptions::default()
                    },
                )
            })?;
            if round == 0 {
                eprintln!(
                    "{stage} {} bytes, {} constants",
                    compiled.wasm.len(),
                    compiled.description.n_constants
                );
                if let Some(prefix) = args.get(2) {
                    std::fs::write(format!("{prefix}-{stage}.wasm"), &compiled.wasm)?;
                }
            }
        }
    }
    Ok(())
}
