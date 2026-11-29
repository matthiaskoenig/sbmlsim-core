//! The analyses of a document `fitproblem/1` at a parameter set in a browser, driven ask/tell
//! (`sbmlsim_fitproblem::analyses::AnalysisAsking`), which `js/fit.mjs` calls: the Fisher
//! information, the Laplace posterior, the tables of the metrics, the profiles of the likelihood
//! and a predictive check, the arithmetic of the analyses in this module and the simulations and
//! the observables of the host (sbmlsim's `Custom`) in the page.
//!
//! - `fitproblem_analysis_open` of `{"document", "models", "analysis", "fitted"}` (the document and the
//!   models as `fitproblem_build` takes them, and the request of the analyses,
//!   `sbmlsim_fitproblem::analyses::AnalysisRequest`: `parameter_set`, `fisher`, `posterior`,
//!   `metrics`, `profile`, `predictive_check`, and `fitted`, the values of the parameters of a fit
//!   in the units of the model, the parameter set `fit` of a request which gives none): 1 and
//!   `{"analysis": handle}`; what the analyses
//!   refuse is refused here, before a simulation (a profile of no parameter of the document, a
//!   timeout of a profile, which a page has no clock for, a factor of a target a simulation sets);
//! - `fitproblem_analysis_ask` of the handle: 1 and `{"simulate": [{"model": k, "request"}],
//!   "models": "cost"|"evaluation"}`, the requests of `simulation/1` of the evaluations the
//!   analyses miss and the request of the document whose compiled models (`fitproblem_compile`)
//!   simulate them, `{"observe": question, "models"}`, the question of the observables of the
//!   host (its numbers the bytes of the second buffer), or `{"done": answer}`, the answer of every
//!   analysis asked for (`fisher`, `posterior`, `metrics`, `profile`, `predictive_check`);
//! - `fitproblem_analysis_tell` and `fitproblem_analysis_observed` of the handle, as
//!   `fitproblem_fit_tell` and `fitproblem_fit_observed` take them;
//! - `fitproblem_analysis_close` of the handle.
//!
//! The tables of a page carry no forward sensitivities, so the Fisher information of a page is
//! the one of the central differences (`fisher.jacobian` `"sensitivities"` is refused at the
//! first evaluation), and a profile starts from the standard errors of that information. An
//! error is 0 and the JSON `{"kind", "message", "gaps"}`, as the other calls of `fitproblem`.

use std::cell::RefCell;

use serde::Deserialize;
use serde_json::json;

use sbmlsim_fitproblem::analyses::{
    Analyses, AnalysisAsk, AnalysisAsking, JacobianOf, Of, ParameterSet,
};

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
    let built = sbmlsim_fitproblem::build(&document, &models).map_err(of_error)?;
    let mut analyses = Analyses::new(&document, &built).map_err(of_error)?;
    if let Some(check) = &request.predictive_check {
        analyses = analyses
            .with_variability(&models, &check.variability)
            .map_err(of_error)?;
    }
    if request
        .fisher
        .as_ref()
        .is_some_and(|f| f.jacobian == JacobianOf::Sensitivities)
    {
        return Err(of_error(sbmlsim_fitproblem::FitProblemError::unsupported(
            format!(
                "'{}': the jacobian of the Fisher information cannot come from the engine: a page \
             hands in tables, which carry no forward sensitivities.",
                document.id
            ),
        )));
    }
    let set = input.fitted.map(|values| {
        let factors = sbmlsim_fitproblem::analyses::factors(&document);
        ParameterSet {
            sid: "fit".to_string(),
            values: sbmlsim_scan::Ordered(
                document
                    .parameters
                    .iter()
                    .zip(values.iter().zip(&factors))
                    .map(|(p, (value, factor))| (p.id.clone(), value / factor))
                    .collect(),
            ),
        }
    });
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
        let answer = match asking.ask().map_err(analysis_failure)? {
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
#[unsafe(no_mangle)]
pub extern "C" fn fitproblem_analysis_close(handle: usize) {
    ANALYSES.with(|analyses| {
        if let Some(slot) = analyses.borrow_mut().get_mut(handle) {
            *slot = None;
        }
    });
}
