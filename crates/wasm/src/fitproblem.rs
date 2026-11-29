//! The planner of the requests `fit/1` of a document `fitproblem/1` (`sbmlsim-fitproblem`) in a
//! browser, which `js/fitproblem.mjs` calls.
//!
//! Every call takes one buffer, the UTF-8 JSON of `{"document": <the document>, "models": {<id>:
//! {"sbml": <its SBML>, "description": <its description model/2, optional>}}}`, and writes four
//! words to `out`: the first buffer and the second one. A model without a description is
//! compiled to plan the document.
//!
//! - `fitproblem_build`: 1 and the JSON `{"cost": ..., "evaluation": ..., "evaluation_error":
//!   ...}` (`evaluation` `null` and `evaluation_error` `{"kind", "message"}` where a validation
//!   or outlier mapping is no curve of a request), each request `{"request",
//!   "rows", "mappings", "priors", "models"}` with the request `fit/1` (an infinite noise
//!   `"inf"`, a `NaN` of a batch of pkpdutils `"NaN"`), the position in the residual vector of
//!   every row of the request, the `mapping`, `start` and `measurements` of every mapping of
//!   the vector, the number of the rows of the priors and per model of the fit its
//!   `constants`, `rules` and `observables`; the second buffer is empty.
//! - `fitproblem_compile` of `{"document", "models", "request": "cost"|"evaluation", "model":
//!   <id>}`: 1 and the description of the compiled model of the fit and its `model.wasm`, so a
//!   page loads the model of a fit without writing SBML.
//! - `fitproblem_plans`: 1 and the JSON of the plan of every group, `[{"plan", "end"}]`.
//!
//! An error is 0 and the JSON `{"kind", "message", "gaps"}`: the kind of
//! `sbmlsim_fitproblem::ErrorKind` (`document`, `model`, `gap`, `unsupported`) and the
//! `[code, message]` of every gap of a problem the engine does not fit, `TypeError` for an
//! input which is none of the above.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use sbmlsim_abi::ModelDescription;
use sbmlsim_fitproblem::{FitProblem, FitProblemError, ModelInput, Planned};

use crate::{bytes, give};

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
struct Input {
    /// The document as its text, so every mapping of it keeps its order (a `Value` sorts the
    /// keys of an object).
    document: Box<serde_json::value::RawValue>,
    models: serde_json::Map<String, Value>,
    #[serde(default)]
    request: Option<String>,
    #[serde(default)]
    model: Option<String>,
    /// Whether the refusals of the optimizer are lifted, see `sbmlsim_fitproblem::Options`.
    #[serde(default)]
    optimizer: bool,
}

/// An error of a call as its JSON.
fn failure(kind: &str, message: impl Into<String>, gaps: &[(String, String)]) -> String {
    json!({"kind": kind, "message": message.into(), "gaps": gaps}).to_string()
}

fn of_error(error: FitProblemError) -> String {
    let gaps: Vec<(String, String)> = error
        .gaps
        .iter()
        .map(|g| (g.code.clone(), g.message.clone()))
        .collect();
    failure(error.kind.name(), error.message, &gaps)
}

/// The document and the models of an input.
fn read(input: &[u8]) -> Result<(Input, FitProblem, Vec<ModelInput>), String> {
    let input: Input = serde_json::from_slice(input)
        .map_err(|err| failure("TypeError", format!("the input of the call: {err}"), &[]))?;
    let document = FitProblem::from_json(input.document.get()).map_err(of_error)?;
    let mut models = Vec::new();
    for (id, model) in &input.models {
        let model: ModelJson = serde_json::from_value(model.clone())
            .map_err(|err| failure("TypeError", format!("the model '{id}': {err}"), &[]))?;
        let description = match model.description {
            Some(description) => description,
            None => {
                sbmlsim_compiler::compile(&model.sbml, &sbmlsim_compiler::CompileOptions::default())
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
        optimizer: input.optimizer,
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
    let compiled = model.compile().map_err(of_error)?;
    let description = serde_json::to_string(&compiled.description)
        .map_err(|err| failure("model", format!("the description as JSON: {err}"), &[]))?;
    Ok((description, compiled.wasm))
}

/// Writes an answer of the module into the four words at `out`.
///
/// # Safety
///
/// `out` points at four words of the caller.
unsafe fn deliver(result: Result<(String, Vec<u8>), String>, out: *mut usize) -> u32 {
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
