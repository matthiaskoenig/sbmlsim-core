//! The prediction bands of an ensemble of an open PEtab problem in a browser: the prediction of
//! every member of the ensemble driven ask/tell by `sbmlsim_petab::ensemble::EnsembleAsking`,
//! whose simulations the engine of the page runs, and its summary per experiment, observable
//! and time.
//!
//! [`ensemble_open`] starts the prediction of the members of an ensemble of an open problem,
//! [`ensemble_ask`] answers the requests of the simulations of the next batch of members, each
//! with the index of its model, or the bands once every member is told, [`ensemble_tell`] takes
//! their results, as `petab_evaluate` takes them, and [`ensemble_close`] drops it. A page which
//! simulates as the batch does gives the bands of `Executor::predict_ensemble` to the bit.
//!
//! The C ABI carries them as `petab_ensemble_open`, `petab_ensemble_ask`,
//! `petab_ensemble_tell` and `petab_ensemble_close`. Every number of an answer which is not
//! finite is the string `"NaN"`, `"Infinity"` or `"-Infinity"`.

use std::cell::RefCell;

use sbmlsim_abi::SimulationResult;
use sbmlsim_petab::ensemble::{
    EnsembleAsk, EnsembleAsking, EnsemblePrediction, EnsembleRequest, Summary,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::petab::{PlannedRequest, number, with_plan};
use crate::tables::{HostResult, tables};
use crate::{answer, bytes};

thread_local! {
    /// The running predictions of ensembles, by their handle, their index.
    static ENSEMBLES: RefCell<Vec<Option<EnsembleAsking>>> = const { RefCell::new(Vec::new()) };
}

fn numbers(values: &[f64]) -> Value {
    Value::Array(values.iter().copied().map(number).collect())
}

fn summary_json(summary: &Summary) -> Value {
    json!({
        "median": numbers(&summary.median),
        "mean": numbers(&summary.mean),
        "std": numbers(&summary.std),
        "bands": summary.bands.iter().map(|band| json!({
            "level": number(band.level),
            "lower": numbers(&band.lower),
            "upper": numbers(&band.upper),
        })).collect::<Vec<_>>(),
        "quantiles": summary.quantiles.iter().map(|row| numbers(row)).collect::<Vec<_>>(),
    })
}

/// The JSON of the bands of an ensemble, the fields of `EnsemblePrediction` with the numbers of
/// [`number`].
fn answer_json(answer: &EnsemblePrediction) -> Value {
    json!({
        "parameters": answer.parameters,
        "members": answer.members,
        "failures": answer.failures,
        "weighted": answer.weighted,
        "levels": numbers(&answer.levels),
        "quantiles": numbers(&answer.quantiles),
        "curves": answer.curves.iter().map(|curve| json!({
            "observable": curve.observable,
            "experiment": curve.experiment,
            "simulation": curve.simulation,
            "distribution": curve.distribution,
            "time": numbers(&curve.time),
            "prediction": summary_json(&curve.prediction),
            "observation": curve.observation.as_ref().map(summary_json),
        })).collect::<Vec<_>>(),
    })
}

/// Starts the prediction of an ensemble of an open problem from the JSON of its request,
/// `{"members": [[...], ...], "settings": {"points", "levels", "quantiles", "weights",
/// "noise", "batch"}}`, the members the values of the estimated parameters in the units of the
/// model, and gives `{"ensemble": handle, "members": n}`, the handle the other calls take.
///
/// # Errors
///
/// A handle of no open problem, an input which is no such JSON, and what the prediction
/// refuses before it simulates.
pub fn ensemble_open(handle: usize, input: &[u8]) -> Result<String, String> {
    let input: EnsembleRequest = serde_json::from_slice(input).map_err(|err| err.to_string())?;
    let asking = with_plan(handle, |plan| {
        EnsembleAsking::new(plan, &input.members, &input.settings).map_err(|err| err.to_string())
    })?;
    let members = asking.members();
    let id = ENSEMBLES.with(|ensembles| {
        let mut ensembles = ensembles.borrow_mut();
        ensembles.push(Some(asking));
        ensembles.len() - 1
    });
    Ok(json!({ "ensemble": id, "members": members }).to_string())
}

fn with_ensemble<T>(
    id: usize,
    work: impl FnOnce(&mut EnsembleAsking) -> Result<T, String>,
) -> Result<T, String> {
    ENSEMBLES.with(|ensembles| {
        let mut ensembles = ensembles.borrow_mut();
        let asking = ensembles
            .get_mut(id)
            .and_then(Option::as_mut)
            .ok_or_else(|| format!("there is no open ensemble {id}"))?;
        work(asking)
    })
}

/// What the prediction of an ensemble needs next, as JSON: `{"simulate": [{"model": k,
/// "request": {...}}, ...], "members": [first, end]}`, the requests of the simulations of the
/// members `first..end`, which [`ensemble_tell`] answers in their order, or `{"done": {...}}`,
/// the bands.
///
/// # Errors
///
/// A handle of no open ensemble.
pub fn ensemble_ask(id: usize) -> Result<String, String> {
    with_ensemble(id, |asking| {
        Ok(match asking.ask() {
            EnsembleAsk::Simulate(simulations) => {
                let requests: Vec<PlannedRequest> = simulations
                    .into_iter()
                    .map(|simulation| PlannedRequest {
                        model: simulation.model,
                        request: simulation.request,
                    })
                    .collect();
                let (first, end) = asking.asked();
                json!({ "simulate": requests, "members": [first, end] })
            }
            EnsembleAsk::Done(answer) => json!({ "done": answer_json(&answer) }),
        }
        .to_string())
    })
}

/// What [`ensemble_tell`] reads: the result of every simulation asked for, in its order.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TellRequest {
    results: Vec<HostResult>,
}

/// Takes the results of the simulations of the last [`ensemble_ask`]: the JSON `{"results":
/// [...]}` and the values of the tables, as `petab_evaluate` takes them; a failed simulation
/// fails its member.
///
/// # Errors
///
/// A handle of no open ensemble, an input which is no such JSON and results which are not one
/// per simulation.
pub fn ensemble_tell(id: usize, input: &[u8], values: &[u8]) -> Result<String, String> {
    let input: TellRequest = serde_json::from_slice(input).map_err(|err| err.to_string())?;
    let results: Vec<Result<SimulationResult, String>> = tables(input.results, values)?
        .into_iter()
        .map(|result| result.map_err(|(error, _)| error))
        .collect();
    with_ensemble(id, |asking| {
        asking.tell(&results).map_err(|err| err.to_string())?;
        Ok(String::new())
    })
}

/// Drops the prediction of an ensemble; a handle of none is ignored.
pub fn ensemble_close(id: usize) {
    ENSEMBLES.with(|ensembles| {
        if let Some(slot) = ensembles.borrow_mut().get_mut(id) {
            *slot = None;
        }
    });
}

/// [`ensemble_open`] of the C ABI, with the two words of `petab_open` at `out`.
///
/// # Safety
///
/// `pointer` is a buffer of [`crate::allocate`] of `len` bytes, `out` two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_ensemble_open(
    handle: usize,
    pointer: *const u8,
    len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { answer(ensemble_open(handle, bytes(pointer, len)), out) }
}

/// [`ensemble_ask`] of the C ABI, with the two words of `petab_open` at `out`.
///
/// # Safety
///
/// `out` is two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_ensemble_ask(id: usize, out: *mut usize) -> u32 {
    // SAFETY: the buffer is the caller's, as documented
    unsafe { answer(ensemble_ask(id), out) }
}

/// [`ensemble_tell`] of the C ABI, with the buffers of `petab_evaluate`.
///
/// # Safety
///
/// `pointer` and `values` are buffers of [`crate::allocate`] of `len` and `values_len` bytes
/// (or null and 0), `out` two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_ensemble_tell(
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
            ensemble_tell(id, bytes(pointer, len), bytes(values, values_len)),
            out,
        )
    }
}

/// [`ensemble_close`] of the C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn petab_ensemble_close(id: usize) {
    ensemble_close(id);
}
