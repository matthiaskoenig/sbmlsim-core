//! The planner of the requests `fit/1` of a document `fitproblem/1` (`sbmlsim-fitproblem`) in a
//! browser, which `js/fitproblem.mjs` calls.
//!
//! Every call takes one buffer, the UTF-8 JSON of `{"document": <the document>, "models": {<id>:
//! {"sbml": <its SBML>, "description": <its description model/2, optional>}}}`, and writes four
//! words to `out`: the first buffer and the second one. A model without a description is
//! compiled to plan the document. `fitproblem_build` takes the fit of the document as `fit`
//! (`sbmlsim_fitproblem::FitOptions`: `algorithm`, `size`, `seed`, `sampling`, `min_bound`,
//! `max_seconds` and the `arguments` of scipy), whose optimizer and starts the request of the
//! cost carries.
//!
//! - `fitproblem_build`: 1 and the JSON `{"cost": ..., "evaluation": ..., "evaluation_error":
//!   ...}` (`evaluation` `null` and `evaluation_error` `{"kind", "message"}` where a validation
//!   or outlier mapping is no curve of a request), each request `{"request",
//!   "rows", "mappings", "priors", "models"}` with the request `fit/1` (an infinite noise
//!   `"inf"`, a `NaN` of a batch of pkpdutils `"NaN"`), the position in the residual vector of
//!   every row of the request, the `mapping`, `start` and `measurements` of every mapping of
//!   the vector, the number of the rows of the priors and per model of the fit its
//!   `constants`, `rules` and `observables`, and `draws`, the ids of the draws of distrib of
//!   every model which draws by its id; the second buffer is empty.
//! - `fitproblem_compile` of `{"document", "models", "request": "cost"|"evaluation", "model":
//!   <id>}`: 1 and the description of the compiled model of the fit and its `model.wasm`, so a
//!   page loads the model of a fit without writing SBML.
//! - `fitproblem_plans`: 1 and the JSON of the plan of every group, `[{"plan", "end"}]`.
//!
//! The fit of a request `fit/1` runs ask/tell ([`sbmlsim_fit::Asking`]), the optimizer in this
//! module and the simulations and the observables of the host (sbmlsim's `Custom`) in the page:
//!
//! - `fitproblem_fit_open` of `{"request": <fit/1>, "models": [<id>, ...]}` (the ids of the
//!   models in the order of the indices of the simulations the fit asks for, `["model"]` for a
//!   fit of one model): 1 and `{"fit": handle}`; the fit runs from every start of the request
//!   (the start of its parameters without) with the optimizer and the loss of the request, and a
//!   request with an `identifiability` is refused (kind `fit`), which the fit of a page does not
//!   compute;
//! - `fitproblem_fit_ask` of the handle: 1 and `{"simulate": [{"model": k, "request": {...}}]}`,
//!   the requests of `simulation/1` the optimizer needs, `{"observe": question}`, the question
//!   of the observables of the host of the simulations told last as `scan_ask` writes it (its
//!   numbers the bytes of the second buffer), or `{"done": {...}}`, the fit: the best of its
//!   runs, the first of the lowest cost, with `runs`, every run in the order of its starts in
//!   the shape of a run of a native fit (`start`, `values`, `cost`, `status`, `polish_status`,
//!   `iterations`, `evaluations`, `jacobians`, `jacobian`, `seconds`, and the `message` of a run
//!   of the status `Failed`, which failed with an error of its own while the other runs went
//!   on, as natively);
//! - `fitproblem_fit_tell` of the handle, `{"results": [...]}` (the shape of a table or
//!   `{"error", "kind"}` per simulation) and the values of the tables as the bytes of their
//!   `f64`s, as `petab_fit_tell` takes them;
//! - `fitproblem_fit_observed` of the handle and the answer as `scan_observed` takes it, its
//!   JSON and the bytes of its values;
//! - `fitproblem_fit_fail` of the handle and the UTF-8 text of an error of the host (its
//!   function of the observables or of the simulations threw): the run which asked fails with
//!   it, as a run of a native fit whose host failed, and the others go on;
//! - `fitproblem_fit_stop` and `fitproblem_fit_close` of the handle.
//!
//! An error is 0 and the JSON `{"kind", "message", "gaps"}`: the kind of
//! `sbmlsim_fitproblem::ErrorKind` (`document`, `model`, `gap`, `unsupported`) and the
//! `[code, message]` of every gap of a problem the engine does not fit, `TypeError` for an
//! input which is none of the above.

use std::cell::RefCell;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use sbmlsim_abi::ModelDescription;
use sbmlsim_fit::{Ask, Asking, FitRequest, Opening};
use sbmlsim_fitproblem::{FitProblem, FitProblemError, ModelInput, Planned};

use crate::tables::{HostResult, engine_results, tables};
use crate::{bytes, give};

thread_local! {
    /// The open fits of requests `fit/1`, by their handle, their index.
    static FITS: RefCell<Vec<Option<Asking>>> = const { RefCell::new(Vec::new()) };
}

/// A model of a document as a page gives it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelJson {
    sbml: String,
    #[serde(default)]
    description: Option<ModelDescription>,
}

/// The input of a call.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Input {
    /// The document as its text, so every mapping of it keeps its order (a `Value` sorts the
    /// keys of an object).
    document: Box<serde_json::value::RawValue>,
    models: serde_json::Map<String, Value>,
    #[serde(default)]
    request: Option<String>,
    #[serde(default)]
    model: Option<String>,
    /// The fit of the document, whose optimizer and starts the request of the cost carries,
    /// see `sbmlsim_fitproblem::Options`.
    #[serde(default)]
    fit: Option<sbmlsim_fitproblem::FitOptions>,
    /// The seed of the draws of distrib of the models, see `sbmlsim_fitproblem::Options::seed`;
    /// `fitproblem_analysis_open` takes it too.
    #[serde(default)]
    pub(crate) seed: Option<u64>,
    /// The analyses of the document, which `fitproblem_analysis_open` runs.
    #[serde(default)]
    pub(crate) analysis: Option<sbmlsim_fitproblem::analyses::AnalysisRequest>,
    /// The values of the parameters of a fit in the units of the model, the parameter set `fit`
    /// of the analyses of a request which gives none.
    #[serde(default)]
    pub(crate) fitted: Option<Vec<f64>>,
}

/// An error of a call as its JSON.
pub(crate) fn failure(kind: &str, message: impl Into<String>, gaps: &[(String, String)]) -> String {
    json!({"kind": kind, "message": message.into(), "gaps": gaps}).to_string()
}

pub(crate) fn of_error(error: FitProblemError) -> String {
    let gaps: Vec<(String, String)> = error
        .gaps
        .iter()
        .map(|g| (g.code.clone(), g.message.clone()))
        .collect();
    failure(error.kind.name(), error.message, &gaps)
}

/// The document and the models of an input.
pub(crate) fn read(input: &[u8]) -> Result<(Input, FitProblem, Vec<ModelInput>), String> {
    let input: Input = serde_json::from_slice(input)
        .map_err(|err| failure("TypeError", format!("the input of the call: {err}"), &[]))?;
    let document = FitProblem::from_json(input.document.get()).map_err(of_error)?;
    let mut models = Vec::new();
    for (id, model) in &input.models {
        let model: ModelJson = serde_json::from_value(model.clone())
            .map_err(|err| failure("TypeError", format!("the model '{id}': {err}"), &[]))?;
        let description = match model.description {
            Some(description) => description,
            // the description plans the document, its module is never loaded
            None => {
                sbmlsim_compiler::compile(
                    &model.sbml,
                    &sbmlsim_compiler::CompileOptions {
                        parameter_jacobian: false,
                        ..sbmlsim_compiler::CompileOptions::default()
                    },
                )
                .map_err(|err| {
                    of_error(FitProblemError::model(format!(
                        "The model '{id}' does not compile: {err}"
                    )))
                })?
                .description
            }
        };
        models.push(ModelInput {
            id: id.clone(),
            sbml: model.sbml,
            description,
        });
    }
    Ok((input, document, models))
}

/// A request of a document as its JSON.
fn planned_json(planned: &Planned) -> Result<Value, String> {
    let request = serde_json::to_value(&planned.request)
        .map_err(|err| failure("document", format!("the request as JSON: {err}"), &[]))?;
    let mut models = Map::new();
    for model in &planned.models {
        models.insert(
            model.id.clone(),
            json!({
                "constants": model.entities.constants,
                "rules": model.entities.rules.iter().map(|(id, _)| id).collect::<Vec<_>>(),
                "observables": model.entities.observables.iter().map(|(id, _)| id).collect::<Vec<_>>(),
            }),
        );
    }
    let mappings: Vec<Value> = planned
        .mappings
        .iter()
        .map(|m| json!({"mapping": m.mapping, "start": m.start, "measurements": m.measurements}))
        .collect();
    Ok(json!({
        "request": request,
        "rows": planned.rows,
        "mappings": mappings,
        "priors": planned.priors,
        "models": models,
    }))
}

/// The requests of a document, see the module.
///
/// # Errors
///
/// The JSON of the error, see the module.
pub fn build(input: &[u8]) -> Result<String, String> {
    let (input, document, models) = read(input)?;
    let options = sbmlsim_fitproblem::Options {
        fit: input.fit,
        seed: input.seed,
    };
    let built = sbmlsim_fitproblem::build_with(&document, &models, &options).map_err(of_error)?;
    let (evaluation, evaluation_error) = match &built.evaluation {
        Ok(evaluation) => (planned_json(evaluation)?, Value::Null),
        Err(error) => (
            Value::Null,
            json!({"kind": error.kind.name(), "message": error.message}),
        ),
    };
    Ok(json!({
        "cost": planned_json(&built.cost)?,
        "evaluation": evaluation,
        "evaluation_error": evaluation_error,
        "draws": built.draws,
    })
    .to_string())
}

/// The plans of the groups of a document, see the module.
///
/// # Errors
///
/// The JSON of the error, see the module.
pub fn plans(input: &[u8]) -> Result<String, String> {
    let (_, document, models) = read(input)?;
    let plans = sbmlsim_fitproblem::plans(&document, &models).map_err(of_error)?;
    serde_json::to_string(&plans)
        .map_err(|err| failure("document", format!("the plans as JSON: {err}"), &[]))
}

/// The compiled model of the fit of a model of a request, see the module: the JSON of its
/// description and its `model.wasm`.
///
/// # Errors
///
/// The JSON of the error, see the module.
pub fn compile(input: &[u8]) -> Result<(String, Vec<u8>), String> {
    let (input, document, models) = read(input)?;
    let built = sbmlsim_fitproblem::build(&document, &models).map_err(of_error)?;
    let planned = match input.request.as_deref() {
        Some("cost") | None => &built.cost,
        Some("evaluation") => built.evaluation.as_ref().map_err(|e| of_error(e.clone()))?,
        Some(other) => {
            return Err(failure(
                "TypeError",
                format!("the request '{other}' is none of 'cost' and 'evaluation'"),
                &[],
            ));
        }
    };
    let id = input
        .model
        .or_else(|| document.models.first().cloned())
        .unwrap_or_default();
    let model = planned
        .models
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| failure("model", format!("the document has no model '{id}'"), &[]))?;
    // only the request of the cost asks for forward sensitivities
    let sensitive = !matches!(input.request.as_deref(), Some("evaluation"));
    let compiled = model.compile_with(sensitive).map_err(of_error)?;
    let description = serde_json::to_string(&compiled.description)
        .map_err(|err| failure("model", format!("the description as JSON: {err}"), &[]))?;
    Ok((description, compiled.wasm))
}

/// What [`fit_open`] reads: the request and the ids of its models.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FitOpen {
    request: FitRequest,
    #[serde(default = "one_model")]
    models: Vec<String>,
}

/// The models of a fit of one model, [`sbmlsim_fit::DEFAULT_MODEL`].
fn one_model() -> Vec<String> {
    vec![sbmlsim_fit::DEFAULT_MODEL.to_string()]
}

/// What [`fit_tell`] reads.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FitTell {
    results: Vec<HostResult>,
}

/// The error of a fit, of the kind `fit`.
pub(crate) fn fit_failure(message: impl std::fmt::Display) -> String {
    failure("fit", message.to_string(), &[])
}

fn with_fit<T>(
    fit: usize,
    work: impl FnOnce(&mut Asking) -> Result<T, String>,
) -> Result<T, String> {
    FITS.with(|fits| {
        let mut fits = fits.borrow_mut();
        let asking = fits
            .get_mut(fit)
            .and_then(Option::as_mut)
            .ok_or_else(|| fit_failure(format!("there is no open fit {fit}")))?;
        work(asking)
    })
}

/// Opens a fit of a request `fit/1`: its definition against the ids of its models, with the
/// optimizer of the request, from every start of the request; the first ask is the simulations
/// of its conditions at the start. A request whose fit the page would not run as it says is
/// refused: its `identifiability`, which the fit of a page does not compute.
fn fit_open(input: &[u8]) -> Result<String, String> {
    let input: FitOpen =
        serde_json::from_slice(input).map_err(|err| failure("TypeError", err.to_string(), &[]))?;
    let request = &input.request;
    if request.identifiability.is_some() {
        return Err(fit_failure(
            "the request carries the identifiability of the engine, which the fit of a page does \
             not walk; the analyses of the optimum of a document (the identifiability of `fit` of \
             `fit.mjs`) run with `fitproblem_analysis_open`",
        ));
    }
    let definition = sbmlsim_fit::definition(request).map_err(fit_failure)?;
    let opening = Opening::new(definition, &input.models).map_err(fit_failure)?;
    // the settings the optimizer would ignore or refuses are refused before any simulation
    opening
        .check(&input.request.optimizer)
        .map_err(fit_failure)?;
    let asking = Asking::open(
        opening,
        input.request.optimizer.clone(),
        input.request.starts.clone(),
    );
    let fit = FITS.with(|fits| {
        let mut fits = fits.borrow_mut();
        fits.push(Some(asking));
        fits.len() - 1
    });
    Ok(json!({ "fit": fit }).to_string())
}

/// What a fit needs next and the values of a question of the host, see the module.
fn fit_ask(fit: usize) -> Result<(String, Vec<u8>), String> {
    with_fit(fit, |asking| {
        let mut values = Vec::new();
        let answer = match asking.ask().map_err(fit_failure)? {
            Ask::Simulate(simulations) => {
                let requests: Vec<Value> = simulations
                    .into_iter()
                    .map(|simulation| {
                        json!({"model": simulation.model, "request": simulation.request})
                    })
                    .collect();
                json!({ "simulate": requests })
            }
            Ask::Observe(question) => {
                json!({ "observe": crate::host::question_json(&question, &mut values) })
            }
            Ask::Done(fit) => {
                // the shape of a run of the answer of a native fit (`RunAnswer`), whose time the
                // page measures and whose jacobian is the one of the differences
                let numbers =
                    |values: &[f64]| values.iter().copied().map(number).collect::<Vec<_>>();
                let runs: Vec<Value> = asking
                    .runs()
                    .iter()
                    .zip(asking.starts())
                    .zip(asking.messages())
                    .map(|((run, start), message)| {
                        let mut run = json!({
                            "start": numbers(&start),
                            "values": numbers(&run.values),
                            "cost": number(run.cost),
                            "status": run.status,
                            "polish_status": run.polish_status,
                            "iterations": run.iterations,
                            "evaluations": run.evaluations,
                            "jacobians": run.jacobians,
                            "jacobian": "difference_quotient",
                            "seconds": run.seconds,
                        });
                        // the error of a run which failed, as a native run carries it
                        if let Some(message) = message {
                            run["message"] = json!(message);
                        }
                        run
                    })
                    .collect();
                json!({
                    "done": {
                        "x": fit.values.iter().copied().map(number).collect::<Vec<_>>(),
                        "cost": number(fit.cost),
                        "residuals": fit
                            .residuals
                            .iter()
                            .copied()
                            .map(number)
                            .collect::<Vec<Value>>(),
                        "iterations": fit.iterations,
                        "evaluations": fit.evaluations,
                        "jacobians": fit.jacobians,
                        "status": fit.status,
                        "polish_status": fit.polish_status,
                        "runs": runs,
                    }
                })
            }
            _ => return Err("the fit asked for what this host does not answer".to_string()),
        };
        Ok((answer.to_string(), values))
    })
}

/// A number of an answer, a text where JSON has none.
pub(crate) fn number(x: f64) -> Value {
    if x.is_finite() {
        json!(x)
    } else if x.is_nan() {
        json!("NaN")
    } else if x > 0.0 {
        json!("inf")
    } else {
        json!("-inf")
    }
}

/// Takes the results of the simulations of the last [`fit_ask`].
fn fit_tell(fit: usize, input: &[u8], values: &[u8]) -> Result<String, String> {
    let input: FitTell =
        serde_json::from_slice(input).map_err(|err| failure("TypeError", err.to_string(), &[]))?;
    let results = engine_results(tables(input.results, values).map_err(fit_failure)?);
    with_fit(fit, |asking| {
        asking.tell(results).map_err(fit_failure)?;
        Ok(String::new())
    })
}

/// Fails the run whose evaluations the host was asked for with the error of the host, the UTF-8
/// text of `input`, see `Asking::fail`.
fn fit_fail(fit: usize, input: &[u8]) -> Result<String, String> {
    let message = String::from_utf8_lossy(input).into_owned();
    with_fit(fit, |asking| {
        asking.fail(&message);
        Ok(String::new())
    })
}

/// Takes the answer of the host to the question of the last [`fit_ask`], as `scan_observed`
/// takes it.
fn fit_observed(fit: usize, input: &[u8], values: &[u8]) -> Result<String, String> {
    let answer = crate::host::observed_of(input, values).map_err(fit_failure)?;
    with_fit(fit, |asking| {
        asking.tell_observed(answer).map_err(fit_failure)?;
        Ok(String::new())
    })
}

/// Writes an answer of the module into the four words at `out`.
///
/// # Safety
///
/// `out` points at four words of the caller.
pub(crate) unsafe fn deliver(result: Result<(String, Vec<u8>), String>, out: *mut usize) -> u32 {
    let (status, text, binary) = match result {
        Ok((text, binary)) => (1, text, binary),
        Err(error) => (0, error, Vec::new()),
    };
    // SAFETY: the caller gives four words of its own memory
    unsafe {
        give(text.into_bytes(), out);
        give(binary, out.add(2));
    }
    status
}

/// [`build`] of the C ABI.
///
/// # Safety
///
/// `input` is a buffer of [`crate::allocate`] of its length, `out` four words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fitproblem_build(input: *const u8, len: usize, out: *mut usize) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { deliver(build(bytes(input, len)).map(|t| (t, Vec::new())), out) }
}

/// [`plans`] of the C ABI.
///
/// # Safety
///
/// `input` is a buffer of [`crate::allocate`] of its length, `out` four words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fitproblem_plans(input: *const u8, len: usize, out: *mut usize) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { deliver(plans(bytes(input, len)).map(|t| (t, Vec::new())), out) }
}

/// [`compile`] of the C ABI.
///
/// # Safety
///
/// `input` is a buffer of [`crate::allocate`] of its length, `out` four words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fitproblem_compile(input: *const u8, len: usize, out: *mut usize) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { deliver(compile(bytes(input, len)), out) }
}

/// [`fit_open`] of the C ABI.
///
/// # Safety
///
/// `input` is a buffer of [`crate::allocate`] of its length, `out` four words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fitproblem_fit_open(input: *const u8, len: usize, out: *mut usize) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { deliver(fit_open(bytes(input, len)).map(|t| (t, Vec::new())), out) }
}

/// [`fit_ask`] of the C ABI.
///
/// # Safety
///
/// `out` is four words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fitproblem_fit_ask(fit: usize, out: *mut usize) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { deliver(fit_ask(fit), out) }
}

/// [`fit_tell`] of the C ABI: the JSON of the results and the bytes of the values of their
/// tables.
///
/// # Safety
///
/// `input` and `values` are buffers of [`crate::allocate`] of their lengths, `out` four words
/// of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fitproblem_fit_tell(
    fit: usize,
    input: *const u8,
    len: usize,
    values: *const u8,
    values_len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe {
        deliver(
            fit_tell(fit, bytes(input, len), bytes(values, values_len)).map(|t| (t, Vec::new())),
            out,
        )
    }
}

/// [`fit_observed`] of the C ABI: the JSON of the answer and the bytes of its values.
///
/// # Safety
///
/// `input` and `values` are buffers of [`crate::allocate`] of their lengths, `out` four words
/// of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fitproblem_fit_observed(
    fit: usize,
    input: *const u8,
    len: usize,
    values: *const u8,
    values_len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe {
        deliver(
            fit_observed(fit, bytes(input, len), bytes(values, values_len))
                .map(|t| (t, Vec::new())),
            out,
        )
    }
}

/// [`fit_fail`] of the C ABI: the text of the error of the host.
///
/// # Safety
///
/// `input` is a buffer of [`crate::allocate`] of its length, `out` four words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fitproblem_fit_fail(
    fit: usize,
    input: *const u8,
    len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffer is the caller's, as documented
    unsafe {
        deliver(
            fit_fail(fit, bytes(input, len)).map(|t| (t, Vec::new())),
            out,
        )
    }
}

/// Stops a fit at its next step: its next ask gives the best point it reached; a handle of no
/// open fit is ignored.
#[unsafe(no_mangle)]
pub extern "C" fn fitproblem_fit_stop(fit: usize) {
    let _ = with_fit(fit, |asking| {
        asking.stop();
        Ok(())
    });
}

/// Drops a fit; a handle of none is ignored.
#[unsafe(no_mangle)]
pub extern "C" fn fitproblem_fit_close(fit: usize) {
    FITS.with(|fits| {
        if let Some(slot) = fits.borrow_mut().get_mut(fit) {
            *slot = None;
        }
    });
}
