//! The selection of a model of an open PEtab problem in a browser (`select/1`): the search of
//! `sbmlsim_petab::select::SelectAsking`, whose fits of the candidates of a step ask for their
//! simulations together and the engine of the page runs them.
//!
//! [`select_open`] starts a selection of an open problem from a request of `select/1` (and of
//! other open problems the subspaces of its space name), [`select_ask`] answers the requests of
//! the simulations of every fit of the step in progress, each with the index of its problem
//! and of its model in it, and the progress of the search, or the answer once the search
//! ended, [`select_tell`] takes their results, as `petab_fit_tell` takes them, and
//! [`select_close`] drops it. A page which simulates as the batch does selects the model of
//! `Executor::select` with the same fits to the bit.
//!
//! The C ABI carries them as `petab_select_open`, `petab_select_ask`, `petab_select_tell` and
//! `petab_select_close`. Every number of an answer which is not finite is the string `"NaN"`,
//! `"Infinity"` or `"-Infinity"`.

use std::cell::RefCell;

use sbmlsim_petab::select::{SelectAnswer, SelectAsk, SelectAsking, SelectRequest};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::petab::{PlannedRequest, number, with_plan};
use crate::tables::{HostResult, engine_results, tables};
use crate::{answer, bytes};

thread_local! {
    /// The running selections, by their handle, their index.
    static SELECTIONS: RefCell<Vec<Option<SelectAsking>>> = const { RefCell::new(Vec::new()) };
}

fn numbers(values: &[f64]) -> Value {
    Value::Array(values.iter().copied().map(number).collect())
}

/// The JSON of the answer of a selection: the fields of `SelectAnswer`, every number which may
/// not be finite one of [`number`].
fn answer_json(answer: &SelectAnswer) -> Value {
    let mut value = serde_json::to_value(answer).unwrap_or(Value::Null);
    value["threshold"] = number(answer.threshold);
    value["seconds"] = number(answer.seconds);
    for (k, candidate) in answer.candidates.iter().enumerate() {
        let row = &mut value["candidates"][k];
        row["x"] = numbers(&candidate.x);
        row["objective"] = number(candidate.objective);
        row["criteria"] = json!({
            "AIC": number(candidate.criteria.aic),
            "AICc": number(candidate.criteria.aicc),
            "BIC": number(candidate.criteria.bic),
        });
        for (r, run) in candidate.runs.iter().enumerate() {
            row["runs"][r]["objective"] = number(run.objective);
            row["runs"][r]["x"] = numbers(&run.x);
        }
    }
    for (k, ranked) in answer.ranking.iter().enumerate() {
        let row = &mut value["ranking"][k];
        row["criterion"] = number(ranked.criterion);
        row["delta"] = number(ranked.delta);
        row["weight"] = number(ranked.weight);
    }
    value
}

/// An open problem the subspaces of a space name, by that name.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NamedProblem {
    name: String,
    handle: usize,
}

/// What [`select_open`] reads: the request of `select/1` and the other problems.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenSelect {
    request: SelectRequest,
    #[serde(default)]
    problems: Vec<NamedProblem>,
}

/// Starts a selection of an open problem from the JSON `{"request": {...}, "problems":
/// [{"name": "other.yaml", "handle": h}, ...]}`, a request of `select/1` and the open problems
/// the subspaces of its space name (`model_subspace_petab_yaml`), the problem `k` of the asks
/// the `k`-th of them (0 the problem of `handle`), and gives `{"select": handle, "fit":
/// {...}}`, the handle the other calls take and the fit of the candidates with the tolerances
/// of the problem.
///
/// # Errors
///
/// A handle of no open problem, an input which is no such JSON, and what the selection refuses.
pub fn select_open(handle: usize, input: &[u8]) -> Result<String, String> {
    let input: OpenSelect = serde_json::from_slice(input).map_err(|err| err.to_string())?;
    let others = input
        .problems
        .iter()
        .map(|problem| {
            with_plan(problem.handle, |plan| {
                Ok((problem.name.clone(), plan.clone()))
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let asking = with_plan(handle, |plan| {
        SelectAsking::with_problems(plan, &others, &input.request).map_err(|err| err.to_string())
    })?;
    let fit = asking.selection().request().fit.clone();
    let id = SELECTIONS.with(|selections| {
        let mut selections = selections.borrow_mut();
        selections.push(Some(asking));
        selections.len() - 1
    });
    Ok(json!({ "select": id, "fit": fit }).to_string())
}

fn with_selection<T>(
    id: usize,
    work: impl FnOnce(&mut SelectAsking) -> Result<T, String>,
) -> Result<T, String> {
    SELECTIONS.with(|selections| {
        let mut selections = selections.borrow_mut();
        let asking = selections
            .get_mut(id)
            .and_then(Option::as_mut)
            .ok_or_else(|| format!("there is no open selection {id}"))?;
        work(asking)
    })
}

/// What a selection needs next, as JSON: `{"simulate": [{"problem": p, "model": k, "request":
/// {...}}, ...], "progress": {"step": n, "method": "forward", "candidates": [...], "fitted":
/// m}}`, the requests of the simulations of the fits of the step in progress, each of the model
/// `k` of the problem `p` (0 the problem of the selection, see [`select_open`]), which
/// [`select_tell`] answers in their order, with the number and the method of the step, the
/// ids of its candidates and the number of the candidates fitted before it, or `{"done":
/// {...}}`, the answer, whose `seconds` are the page's to set.
///
/// # Errors
///
/// A handle of no open selection, and an ask before the simulations of the last were told.
pub fn select_ask(id: usize) -> Result<String, String> {
    with_selection(id, |asking| {
        Ok(match asking.ask().map_err(|err| err.to_string())? {
            SelectAsk::Simulate(simulations) => {
                let requests: Vec<Value> = simulations
                    .into_iter()
                    .map(|simulation| {
                        let (problem, model) = asking.model_of(simulation.model);
                        let mut value = serde_json::to_value(PlannedRequest {
                            model,
                            request: simulation.request,
                        })
                        .unwrap_or(Value::Null);
                        value["problem"] = json!(problem);
                        value
                    })
                    .collect();
                let selection = asking.selection();
                let step = selection.steps().last();
                json!({
                    "simulate": requests,
                    "progress": {
                        "step": step.map_or(0, |step| step.step),
                        "method": step.and_then(|step| step.method),
                        "candidates": step.map(|step| step.candidates.clone()).unwrap_or_default(),
                        "fitted": selection.candidates().len(),
                    },
                })
            }
            SelectAsk::Done(answer) => json!({ "done": answer_json(&answer) }),
        }
        .to_string())
    })
}

/// What [`select_tell`] reads: the result of every simulation asked for, in its order.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TellRequest {
    results: Vec<HostResult>,
}

/// Takes the results of the simulations of the last [`select_ask`]: the JSON `{"results":
/// [...]}` and the values of the tables, as `petab_fit_tell` takes them. An integration which
/// failed (`kind` `integration`) is a point a fit may not take; any other failure fails the
/// start of the fit whose simulation it is.
///
/// # Errors
///
/// A handle of no open selection, an input which is no such JSON and results which are not one
/// per simulation asked for.
pub fn select_tell(id: usize, input: &[u8], values: &[u8]) -> Result<String, String> {
    let input: TellRequest = serde_json::from_slice(input).map_err(|err| err.to_string())?;
    let results = engine_results(tables(input.results, values)?);
    with_selection(id, |asking| {
        asking.tell(results).map_err(|err| err.to_string())?;
        Ok(String::new())
    })
}

/// Drops a selection; a handle of none is ignored.
pub fn select_close(id: usize) {
    SELECTIONS.with(|selections| {
        if let Some(slot) = selections.borrow_mut().get_mut(id) {
            *slot = None;
        }
    });
}

/// [`select_open`] of the C ABI, with the two words of `petab_open` at `out`.
///
/// # Safety
///
/// `pointer` is a buffer of [`crate::allocate`] of `len` bytes, `out` two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_select_open(
    handle: usize,
    pointer: *const u8,
    len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { answer(select_open(handle, bytes(pointer, len)), out) }
}

/// [`select_ask`] of the C ABI, with the two words of `petab_open` at `out`.
///
/// # Safety
///
/// `out` is two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_select_ask(id: usize, out: *mut usize) -> u32 {
    // SAFETY: the buffer is the caller's, as documented
    unsafe { answer(select_ask(id), out) }
}

/// [`select_tell`] of the C ABI, with the buffers of `petab_evaluate`.
///
/// # Safety
///
/// `pointer` and `values` are buffers of [`crate::allocate`] of `len` and `values_len` bytes
/// (or null and 0), `out` two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_select_tell(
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
            select_tell(id, bytes(pointer, len), bytes(values, values_len)),
            out,
        )
    }
}

/// [`select_close`] of the C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn petab_select_close(id: usize) {
    select_close(id);
}
