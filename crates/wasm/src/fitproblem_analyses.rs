//! The analyses of a document `fitproblem/1` at a parameter set in a browser, driven ask/tell
//! (`sbmlsim_fitproblem::analyses::AnalysisAsking`), which `js/fit.mjs` calls: the Fisher
//! information, the Laplace posterior, the tables of the metrics, the profiles of the likelihood,
//! a predictive check and the samples of the posterior, the arithmetic of the analyses in this
//! module and the simulations and the observables of the host (sbmlsim's `Custom`) in the page.
//!
//! - `fitproblem_analysis_open` of `{"document", "models", "analysis", "fitted", "seed"}` (the
//!   document and the models as `fitproblem_build` takes them, `seed` the seed of the draws of
//!   distrib of the models, which `drawSeed` of `js/fit.mjs` gives and a document of models with
//!   draws needs, and the request of the analyses,
//!   `sbmlsim_fitproblem::analyses::AnalysisRequest`: `parameter_set`, `fisher`, `posterior`,
//!   `metrics`, `profile`, `predictive_check`, `sample`, and `fitted`, the values of the parameters of a fit
//!   in the units of the model, the parameter set `fit` of a request which gives none): 1 and
//!   `{"analysis": handle}`; what the analyses
//!   refuse is refused here, before a simulation (a profile of no parameter of the document, a
//!   timeout of a profile, which a page has no clock for, a factor of a target a simulation sets);
//! - `fitproblem_analysis_ask` of the handle: 1 and `{"simulate": [{"model": k, "request"}],
//!   "models": "cost"|"evaluation"}`, the requests of `simulation/1` of the evaluations the
//!   analyses miss and the request of the document whose compiled models (`fitproblem_compile`)
//!   simulate them, `{"observe": question, "models"}`, the question of the observables of the
//!   host (its numbers the bytes of the second buffer), or `{"done": answer}`, the answer of every
//!   analysis asked for (`fisher`, `posterior`, `metrics`, `profile`, `predictive_check`,
//!   `sample`);
//! - `fitproblem_analysis_tell` and `fitproblem_analysis_observed` of the handle, as
//!   `fitproblem_fit_tell` and `fitproblem_fit_observed` take them;
//! - `fitproblem_analysis_close` of the handle.
//!
//! The jacobian of a Fisher information and the gradient of the sampler `nuts` are the forward
//! sensitivities of the engine: the requests of an ask carry `sensitivities` where the analyses
//! read them, and the tables of their tell carry them. The samples of the posterior (`sample`
//! of the request) are sampled batch by batch: an ask of them carries their `progress`
//! (`iterations`, `evaluations`), and `fitproblem_analysis_stop` of the handle stops them at
//! their next batch, which a page does for a signal and for their time limit, since
//! `compiler.wasm` has no clock. An error is 0 and the JSON `{"kind", "message", "gaps"}`, as
//! the other calls of `fitproblem`.

use std::cell::RefCell;

use serde::Deserialize;
use serde_json::json;

use sbmlsim_fitproblem::analyses::{Analyses, AnalysisAsk, AnalysisAsking, Of, ParameterSet};

use crate::bytes;
use crate::fitproblem::{deliver, failure, of_error, read};
use crate::tables::{HostResult, engine_results, tables};

thread_local! {
    /// The open analyses, by their handle, their index.
    static ANALYSES: RefCell<Vec<Option<AnalysisAsking>>> = const { RefCell::new(Vec::new()) };
}

/// The error of an analysis, of its kind.
fn analysis_failure(error: sbmlsim_fitproblem::FitProblemError) -> String {
    of_error(error)
}

fn with_analysis<T>(
    handle: usize,
    work: impl FnOnce(&mut AnalysisAsking) -> Result<T, String>,
) -> Result<T, String> {
    ANALYSES.with(|analyses| {
        let mut analyses = analyses.borrow_mut();
        let asking = analyses
            .get_mut(handle)
            .and_then(Option::as_mut)
            .ok_or_else(|| {
                failure(
                    "analysis",
                    format!("there is no open analysis {handle}"),
                    &[],
                )
            })?;
        work(asking)
    })
}

/// Opens the analyses of a document, see the module.
fn open(input: &[u8]) -> Result<String, String> {
    let (input, document, models) = read(input)?;
    let request = input
        .analysis
        .ok_or_else(|| failure("TypeError", "the input of the call has no analysis", &[]))?;
    let options = sbmlsim_fitproblem::Options {
        fit: None,
        seed: input.seed,
    };
    let built = sbmlsim_fitproblem::build_with(&document, &models, &options).map_err(of_error)?;
    built
        .check_draw_seed(input.seed, "drawSeed")
        .map_err(of_error)?;
    let mut analyses = Analyses::new(&document, &built).map_err(of_error)?;
    if let Some(check) = &request.predictive_check {
        analyses = analyses
            .with_variability(
                &models,
                &check.variability,
                check.options.indices.as_deref(),
            )
            .map_err(of_error)?;
    }
    // this analysis requests ordinary tables
    request
        .check_with(&analyses, || {
            sbmlsim_fitproblem::analyses::refused_sensitivities(&analyses)
        })
        .map_err(of_error)?;
    let set = input
        .fitted
        .map(|values| ParameterSet::of_fitted(&document, &values));
    let asking = AnalysisAsking::new(analyses, request, set).map_err(of_error)?;
    let handle = ANALYSES.with(|analyses| {
        let mut analyses = analyses.borrow_mut();
        analyses.push(Some(asking));
        analyses.len() - 1
    });
    Ok(json!({ "analysis": handle }).to_string())
}

/// The models of the request of an evaluation, as the page names them.
fn models_of(of: Of) -> &'static str {
    if of == Of::Cost { "cost" } else { "evaluation" }
}

/// What the analyses need next, or their answer, see the module.
fn ask(handle: usize) -> Result<(String, Vec<u8>), String> {
    with_analysis(handle, |asking| {
        let mut values = Vec::new();
        let asked = asking.ask().map_err(analysis_failure)?;
        // the progress of the sampling of the posterior, once it began
        let progress = asking.sampled().map(|(iterations, evaluations)| {
            json!({ "iterations": iterations, "evaluations": evaluations })
        });
        let mut answer = match asked {
            AnalysisAsk::Simulate(of, simulations) => {
                let requests: Vec<serde_json::Value> = simulations
                    .into_iter()
                    .map(|s| json!({"model": s.model, "request": s.request}))
                    .collect();
                json!({ "simulate": requests, "models": models_of(of) })
            }
            AnalysisAsk::Observe(of, question) => json!({
                "observe": crate::host::question_json(&question, &mut values),
                "models": models_of(of),
            }),
            AnalysisAsk::Done(answer) => {
                let answer = serde_json::to_value(&*answer).map_err(|err| {
                    failure("analysis", format!("the answer as JSON: {err}"), &[])
                })?;
                json!({ "done": answer })
            }
        };
        if let (Some(progress), None) = (progress, answer.get("done")) {
            answer["progress"] = progress;
        }
        Ok((answer.to_string(), values))
    })
}

/// What [`tell`] reads.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tell {
    results: Vec<HostResult>,
}

/// Takes the results of the simulations of the last [`ask`].
fn tell(handle: usize, input: &[u8], values: &[u8]) -> Result<String, String> {
    let input: Tell =
        serde_json::from_slice(input).map_err(|err| failure("TypeError", err.to_string(), &[]))?;
    let results =
        engine_results(tables(input.results, values).map_err(|err| failure("analysis", err, &[]))?);
    with_analysis(handle, |asking| {
        asking.tell(results).map_err(analysis_failure)?;
        Ok(String::new())
    })
}

/// Takes the answer of the host to the question of the last [`ask`].
fn observed(handle: usize, input: &[u8], values: &[u8]) -> Result<String, String> {
    let answer =
        crate::host::observed_of(input, values).map_err(|err| failure("analysis", err, &[]))?;
    with_analysis(handle, |asking| {
        asking.tell_observed(answer).map_err(analysis_failure)?;
        Ok(String::new())
    })
}

/// [`open`] of the C ABI.
///
/// # Safety
///
/// `input` is a buffer of [`crate::allocate`] of its length, `out` four words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fitproblem_analysis_open(
    input: *const u8,
    len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { deliver(open(bytes(input, len)).map(|t| (t, Vec::new())), out) }
}

/// [`ask`] of the C ABI.
///
/// # Safety
///
/// `out` is four words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fitproblem_analysis_ask(handle: usize, out: *mut usize) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { deliver(ask(handle), out) }
}

/// [`tell`] of the C ABI: the JSON of the results and the bytes of the values of their tables.
///
/// # Safety
///
/// `input` and `values` are buffers of [`crate::allocate`] of their lengths, `out` four words
/// of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fitproblem_analysis_tell(
    handle: usize,
    input: *const u8,
    len: usize,
    values: *const u8,
    values_len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe {
        deliver(
            tell(handle, bytes(input, len), bytes(values, values_len)).map(|t| (t, Vec::new())),
            out,
        )
    }
}

/// [`observed`] of the C ABI: the JSON of the answer and the bytes of its values.
///
/// # Safety
///
/// `input` and `values` are buffers of [`crate::allocate`] of their lengths, `out` four words
/// of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fitproblem_analysis_observed(
    handle: usize,
    input: *const u8,
    len: usize,
    values: *const u8,
    values_len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe {
        deliver(
            observed(handle, bytes(input, len), bytes(values, values_len)).map(|t| (t, Vec::new())),
            out,
        )
    }
}

/// Drops an analysis; a handle of none is ignored.
/// Stops the sampling of the posterior of the analyses `handle` at its next batch, which ends
/// with the samples of the iterations it completed; nothing for a handle which is not open.
#[unsafe(no_mangle)]
pub extern "C" fn fitproblem_analysis_stop(handle: usize) {
    ANALYSES.with(|analyses| {
        if let Some(Some(asking)) = analyses.borrow_mut().get_mut(handle) {
            asking.stop();
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn fitproblem_analysis_close(handle: usize) {
    ANALYSES.with(|analyses| {
        if let Some(slot) = analyses.borrow_mut().get_mut(handle) {
            *slot = None;
        }
    });
}
