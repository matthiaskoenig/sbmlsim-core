//! The sampling of the posterior of an open PEtab problem in a browser (`sample/1`): the
//! samplers of `sbmlsim-mcmc` driven ask/tell by `sbmlsim_petab::sample::SampleAsking`, whose
//! simulations the engine of the page runs.
//!
//! [`sample_open`] starts a sampling of an open problem from its starts, [`sample_ask`]
//! answers the requests of the simulations of the next batch of points, each with the index of
//! its model, and the progress of the chains, or the samples once the sampling is done,
//! [`sample_tell`] takes their results, as `petab_evaluate` takes them, [`sample_stop`] stops
//! it, so its next ask answers the samples of the iterations it completed, and [`sample_close`]
//! drops it. A page which simulates as the batch does samples the chains of
//! `Executor::sample` to the bit.
//!
//! The C ABI carries them as `petab_sample_open`, `petab_sample_ask`, `petab_sample_tell`,
//! `petab_sample_stop` and `petab_sample_close`. Every number of an answer which is not finite
//! is the string `"NaN"`, `"Infinity"` or `"-Infinity"`.

use std::cell::RefCell;

use sbmlsim_abi::SimulationResult;
use sbmlsim_petab::sample::{SampleAnswer, SampleAsk, SampleAsking, SampleRequest};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::petab::{PlannedRequest, number, point, with_plan};
use crate::tables::{HostResult, tables};
use crate::{answer, bytes};

thread_local! {
    /// The running samplings, by their handle, their index.
    static SAMPLINGS: RefCell<Vec<Option<SampleAsking>>> = const { RefCell::new(Vec::new()) };
}

fn numbers(values: &[f64]) -> Value {
    Value::Array(values.iter().copied().map(number).collect())
}

fn rows(values: &[Vec<f64>]) -> Value {
    Value::Array(values.iter().map(|row| numbers(row)).collect())
}

/// The JSON of the samples of a sampling, the fields of `SampleAnswer` with the numbers of
/// [`number`].
fn answer_json(answer: &SampleAnswer) -> Value {
    let chains = &answer.chains;
    let diagnostics = &chains.diagnostics;
    let as_numbers = |values: &[usize]| values.iter().map(|&v| json!(v)).collect::<Vec<_>>();
    let mut value = json!({
        "contract": answer.contract,
        "method": chains.method,
        "parameters": answer.parameters,
        "scales": answer.scales,
        "lower": numbers(&answer.lower),
        "upper": numbers(&answer.upper),
        "chains": chains.chains.iter().map(|chain| json!({
            "x": rows(&chain.x),
            "log_posterior": numbers(&chain.log_posterior),
            "log_prior": numbers(&chain.log_prior),
            "beta": number(chain.beta),
            "acceptance": number(chain.acceptance),
        })).collect::<Vec<_>>(),
        "values": answer.values.iter().map(|values| rows(values)).collect::<Vec<_>>(),
        "swap_rates": numbers(&chains.swap_rates),
        "iterations": chains.iterations,
        "evaluations": chains.evaluations,
        "stopped": chains.stopped,
        "diagnostics": {
            "burn_in": diagnostics.burn_in,
            "burn_ins": as_numbers(&diagnostics.burn_ins),
            "converged": diagnostics.converged,
            "autocorrelation": numbers(&diagnostics.autocorrelation),
            "ess": numbers(&diagnostics.ess),
            "rhat": numbers(&diagnostics.rhat),
        },
        "settings": answer.settings,
        "seconds": number(answer.seconds),
    });
    if let Some(nuts) = &chains.nuts {
        value["nuts"] = json!({
            "tuned": nuts.tuned,
            "divergences": nuts.divergences,
            "step_size": numbers(&nuts.step_size),
            "gradients": nuts.gradients,
        });
    }
    value
}

/// What [`sample_open`] reads: the request of `sample/1` and the point of the analysis, the
/// start of a request without starts.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenSample {
    #[serde(default)]
    x: Option<Vec<f64>>,
    #[serde(default)]
    request: SampleRequest,
}

/// Starts a sampling of an open problem from the JSON `{"x": [...], "request": {"starts":
/// [[...]], "settings": {...}}}` (the request of `sample/1`; its starts the point `x`, the
/// nominal values without, when it has none) and gives `{"sample": handle, "settings":
/// {...}}`, the handle the other calls take and the settings with the defaults of the method
/// filled in.
///
/// # Errors
///
/// A handle of no open problem, an input which is no such JSON, and what the sampler refuses.
pub fn sample_open(handle: usize, input: &[u8]) -> Result<String, String> {
    let input: OpenSample = serde_json::from_slice(input).map_err(|err| err.to_string())?;
    input.request.check().map_err(|err| err.to_string())?;
    let asking = with_plan(handle, |plan| {
        let starts = if input.request.starts.is_empty() {
            vec![point(plan, input.x)?]
        } else {
            input.request.starts.clone()
        };
        SampleAsking::new(plan, &starts, &input.request.settings).map_err(|err| err.to_string())
    })?;
    let settings = asking.sampling().settings().clone();
    let id = SAMPLINGS.with(|samplings| {
        let mut samplings = samplings.borrow_mut();
        samplings.push(Some(asking));
        samplings.len() - 1
    });
    Ok(json!({ "sample": id, "settings": settings }).to_string())
}

fn with_sampling<T>(
    id: usize,
    work: impl FnOnce(&mut SampleAsking) -> Result<T, String>,
) -> Result<T, String> {
    SAMPLINGS.with(|samplings| {
        let mut samplings = samplings.borrow_mut();
        let asking = samplings
            .get_mut(id)
            .and_then(Option::as_mut)
            .ok_or_else(|| format!("there is no open sampling {id}"))?;
        work(asking)
    })
}

/// The progress of a sampling: the `iterations` and `evaluations` so far and the
/// `acceptance`, the point `x` and the `log_posterior` of every chain.
fn progress(asking: &SampleAsking) -> Value {
    let progress = asking.sampling().progress();
    json!({
        "iterations": progress.iterations,
        "evaluations": progress.evaluations,
        "acceptance": numbers(&progress.acceptance),
        "x": progress.latest.iter().map(|(x, _)| numbers(x)).collect::<Vec<_>>(),
        "log_posterior": progress.latest.iter().map(|(_, density)| number(density.posterior)).collect::<Vec<_>>(),
    })
}

/// What a sampling needs next, as JSON: `{"simulate": [{"model": k, "request": {...}}, ...]}`,
/// the requests of the simulations of the next batch, which [`sample_tell`] answers in their
/// order, or `{"done": {...}}`, the samples, whose `seconds` are the page's to set.
///
/// # Errors
///
/// A handle of no open sampling.
pub fn sample_ask(id: usize) -> Result<String, String> {
    with_sampling(id, |asking| {
        Ok(match asking.ask() {
            SampleAsk::Simulate(simulations) => {
                let requests: Vec<PlannedRequest> = simulations
                    .into_iter()
                    .map(|simulation| PlannedRequest {
                        model: simulation.model,
                        request: simulation.request,
                    })
                    .collect();
                json!({ "simulate": requests })
            }
            SampleAsk::Done(answer) => json!({ "done": answer_json(&answer) }),
        }
        .to_string())
    })
}

/// What [`sample_tell`] reads: the result of every simulation asked for, in its order.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TellRequest {
    results: Vec<HostResult>,
}

/// Takes the results of the simulations of the last [`sample_ask`]: the JSON `{"results":
/// [...]}` and the values of the tables, as `petab_evaluate` takes them; a failed simulation
/// rejects its point. Answers `{"progress": {...}}`, the progress of the sampling after the
/// batch: the `iterations` and `evaluations` so far and the `acceptance`, the point `x` and the
/// `log_posterior` of every chain.
///
/// # Errors
///
/// A handle of no open sampling, an input which is no such JSON, results which are not one per
/// simulation and a start whose log posterior is not finite.
pub fn sample_tell(id: usize, input: &[u8], values: &[u8]) -> Result<String, String> {
    let input: TellRequest = serde_json::from_slice(input).map_err(|err| err.to_string())?;
    let results: Vec<Result<SimulationResult, String>> = tables(input.results, values)?
        .into_iter()
        .map(|result| result.map_err(|(error, _)| error))
        .collect();
    with_sampling(id, |asking| {
        asking.tell(&results).map_err(|err| err.to_string())?;
        Ok(json!({ "progress": progress(asking) }).to_string())
    })
}

/// Stops a sampling: its next ask answers the samples of the iterations it completed; a handle
/// of none is ignored.
pub fn sample_stop(id: usize) {
    let _ = with_sampling(id, |asking| {
        asking.stop();
        Ok(())
    });
}

/// Drops a sampling; a handle of none is ignored.
pub fn sample_close(id: usize) {
    SAMPLINGS.with(|samplings| {
        if let Some(slot) = samplings.borrow_mut().get_mut(id) {
            *slot = None;
        }
    });
}

/// [`sample_open`] of the C ABI, with the two words of `petab_open` at `out`.
///
/// # Safety
///
/// `pointer` is a buffer of [`crate::allocate`] of `len` bytes, `out` two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_sample_open(
    handle: usize,
    pointer: *const u8,
    len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { answer(sample_open(handle, bytes(pointer, len)), out) }
}

/// [`sample_ask`] of the C ABI, with the two words of `petab_open` at `out`.
///
/// # Safety
///
/// `out` is two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_sample_ask(id: usize, out: *mut usize) -> u32 {
    // SAFETY: the buffer is the caller's, as documented
    unsafe { answer(sample_ask(id), out) }
}

/// [`sample_tell`] of the C ABI, with the buffers of `petab_evaluate`.
///
/// # Safety
///
/// `pointer` and `values` are buffers of [`crate::allocate`] of `len` and `values_len` bytes
/// (or null and 0), `out` two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_sample_tell(
    id: usize,
    pointer: *const u8,
    len: usize,
    values: *const u8,
    values_len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe {
        answer(
            sample_tell(id, bytes(pointer, len), bytes(values, values_len)),
            out,
        )
    }
}

/// [`sample_stop`] of the C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn petab_sample_stop(id: usize) {
    sample_stop(id);
}

/// [`sample_close`] of the C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn petab_sample_close(id: usize) {
    sample_close(id);
}
