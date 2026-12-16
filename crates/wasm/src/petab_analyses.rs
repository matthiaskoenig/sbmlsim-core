//! The analyses of an open PEtab problem in a browser: the profile likelihood and the Fisher
//! information ask/tell, the design and the indices of a global sensitivity, and the requests
//! and the curves of a prediction, the Rust of `sbmlsim_petab::analyses` whose simulations the
//! engine of the page runs.
//!
//! 1. [`analysis_open`] starts an analysis of an open problem at a point, [`analysis_ask`]
//!    answers the requests of the simulations it needs next, each with the index of its model,
//!    and the points of the profiles it walked since the last ask, or the answer once it is
//!    done, [`analysis_tell`] takes their results, as `petab_fit_tell` takes them, and
//!    [`analysis_close`] drops it. A scan of a profile keeps the points it walked, so a page
//!    walks no point twice.
//! 2. [`sensitivity_design`] gives the points of the design of a global sensitivity, which the
//!    page evaluates (`petab_requests`, `petab_evaluate`), and [`sensitivity_indices`] the
//!    indices of their objectives and simulated values.
//! 3. [`predict_requests`] gives the requests of every experiment on a grid of times and
//!    [`predict`] reads the curves of the observables off their results.
//!
//! The C ABI carries them as `petab_analysis_open`, `petab_analysis_ask`, `petab_analysis_tell`,
//! `petab_analysis_close`, `petab_sensitivity_design`, `petab_sensitivity_indices`,
//! `petab_predict_requests` and `petab_predict`. Every number of an answer which is not finite
//! is the string `"NaN"`, `"Infinity"` or `"-Infinity"`.

use std::cell::RefCell;

use sbmlsim_abi::SimulationResult;
use sbmlsim_petab::analyses::{
    AnalysisAnswer, AnalysisAsk, AnalysisAsking, AnalysisRequest, FisherAnswer, ObservableIndices,
    PredictedCurve, ProfilePoint, Profiles, SensitivityAnswer, SensitivityDesign,
    SensitivityOutput, SensitivityRequest,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::petab::{PlannedRequest, number, point, with_plan};
use crate::tables::{HostResult, engine_results, tables};
use crate::{answer, bytes};

thread_local! {
    /// The running analyses, by their handle, their index.
    static ANALYSES: RefCell<Vec<Option<AnalysisAsking>>> = const { RefCell::new(Vec::new()) };
}

/// The numbers of an answer.
fn numbers(values: &[f64]) -> Value {
    Value::Array(values.iter().copied().map(number).collect())
}

/// The rows of a matrix of an answer.
fn rows(values: &[Vec<f64>]) -> Value {
    Value::Array(values.iter().map(|row| numbers(row)).collect())
}

/// A number which may be absent.
fn optional(value: Option<f64>) -> Value {
    value.map_or(Value::Null, number)
}

fn point_json(point: &ProfilePoint) -> Value {
    json!({
        "parameter": point.parameter,
        "upwards": point.upwards,
        "value": number(point.value),
        "objective": number(point.objective),
        "converged": point.converged,
        "x": numbers(&point.x),
        "scans_done": point.scans_done,
        "scans": point.scans,
    })
}

fn profiles_json(profiles: &Profiles) -> Value {
    json!({
        "threshold": number(profiles.threshold),
        "minimum": number(profiles.minimum),
        "level": number(profiles.level),
        "parameters": profiles.parameters,
        "x": numbers(&profiles.x),
        "profiles": profiles.profiles.iter().map(|profile| json!({
            "parameter": profile.parameter,
            "values": numbers(&profile.values),
            "objectives": numbers(&profile.objectives),
            "converged": profile.converged,
            "paths": rows(&profile.paths),
            "value": number(profile.value),
            "objective": number(profile.objective),
            "lower": number(profile.lower),
            "upper": number(profile.upper),
            "scale": profile.scale,
            "interval": profile.interval.iter().map(|v| optional(*v)).collect::<Vec<_>>(),
            "identifiability": profile.identifiability,
        })).collect::<Vec<_>>(),
    })
}

fn fisher_json(fisher: &FisherAnswer) -> Value {
    json!({
        "parameters": fisher.parameters,
        "x": numbers(&fisher.x),
        "scales": fisher.scales,
        "objective": number(fisher.objective),
        "n": fisher.n,
        "information": rows(&fisher.information),
        "spectrum": numbers(&fisher.spectrum),
        "rank": fisher.rank,
        "condition": number(fisher.condition),
        "covariance": rows(&fisher.covariance),
        "standard_errors": numbers(&fisher.standard_errors),
        "correlation": rows(&fisher.correlation),
        "intervals": rows(&fisher.intervals),
        "level": number(fisher.level),
        "jacobian": fisher.jacobian,
        "step": number(fisher.step),
    })
}

/// The fields of the indices of an output or of an observable which it has.
fn indices_json(out: &mut Value, fields: [(&str, Option<Value>); 10]) {
    for (name, value) in fields {
        if let Some(value) = value {
            out[name] = value;
        }
    }
}

fn output_json(output: &SensitivityOutput) -> Value {
    let mut out = json!({ "name": output.name });
    let field = |values: &Option<Vec<f64>>| values.as_deref().map(numbers);
    indices_json(
        &mut out,
        [
            ("S1", field(&output.s1)),
            ("ST", field(&output.st)),
            ("S1_conf", field(&output.s1_conf)),
            ("ST_conf", field(&output.st_conf)),
            ("S1_sd", field(&output.s1_sd)),
            ("ST_sd", field(&output.st_sd)),
            ("mu", field(&output.mu)),
            ("mu_star", field(&output.mu_star)),
            ("sigma", field(&output.sigma)),
            ("mu_star_conf", field(&output.mu_star_conf)),
        ],
    );
    out
}

fn observable_json(indices: &ObservableIndices) -> Value {
    let mut out = json!({
        "observable": indices.observable,
        "measurements": indices.measurements,
        "experiments": indices.experiments,
        "times": numbers(&indices.times),
    });
    let field = |values: &Option<Vec<Vec<f64>>>| values.as_deref().map(rows);
    indices_json(
        &mut out,
        [
            ("S1", field(&indices.s1)),
            ("ST", field(&indices.st)),
            ("S1_conf", field(&indices.s1_conf)),
            ("ST_conf", field(&indices.st_conf)),
            ("S1_sd", field(&indices.s1_sd)),
            ("ST_sd", field(&indices.st_sd)),
            ("mu", field(&indices.mu)),
            ("mu_star", field(&indices.mu_star)),
            ("sigma", field(&indices.sigma)),
            ("mu_star_conf", field(&indices.mu_star_conf)),
        ],
    );
    out
}

fn sensitivity_json(answer: &SensitivityAnswer) -> Value {
    json!({
        "parameters": answer.parameters,
        "method": answer.method,
        "lower": numbers(&answer.lower),
        "upper": numbers(&answer.upper),
        "scales": answer.scales,
        "evaluations": answer.evaluations,
        "failed": answer.failed,
        "outputs": answer.outputs.iter().map(output_json).collect::<Vec<_>>(),
        "observables": answer.observables.iter().map(observable_json).collect::<Vec<_>>(),
    })
}

fn curves_json(curves: &[PredictedCurve]) -> Value {
    Value::Array(
        curves
            .iter()
            .map(|curve| {
                json!({
                    "observable": curve.observable,
                    "experiment": curve.experiment,
                    "simulation": curve.simulation,
                    "time": numbers(&curve.time),
                    "values": numbers(&curve.values),
                    "sigma": curve.sigma.as_deref().map(numbers),
                    "distribution": curve.distribution,
                })
            })
            .collect(),
    )
}

/// What [`analysis_open`] reads: the point (the nominal values when absent) and the analysis,
/// `{"profile": {...}}` or `{"fisher": {...}}`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenAnalysis {
    #[serde(default)]
    x: Option<Vec<f64>>,
    analysis: AnalysisRequest,
}

/// Starts an analysis of an open problem from the JSON `{"x": [...], "analysis": {"profile":
/// {"parameters": [...], "settings": {...}, "optimizer": {...}}}}` (or `{"fisher": {"level",
/// "jacobian", "step", "rank_tolerance"}}`) and gives `{"analysis": handle, "scans": n}`, the
/// handle the other calls take and the number of the scans of a profile analysis.
///
/// # Errors
///
/// A handle of no open problem, an input which is no such JSON, and what the analysis refuses
/// before it simulates.
pub fn analysis_open(handle: usize, input: &[u8]) -> Result<String, String> {
    let input: OpenAnalysis = serde_json::from_slice(input).map_err(|err| err.to_string())?;
    let asking = with_plan(handle, |plan| {
        let x = point(plan, input.x)?;
        AnalysisAsking::new(plan, &x, &input.analysis).map_err(|err| err.to_string())
    })?;
    let scans = asking.n_scans();
    let id = ANALYSES.with(|analyses| {
        let mut analyses = analyses.borrow_mut();
        analyses.push(Some(asking));
        analyses.len() - 1
    });
    Ok(json!({ "analysis": id, "scans": scans }).to_string())
}

fn with_analysis<T>(
    id: usize,
    work: impl FnOnce(&mut AnalysisAsking) -> Result<T, String>,
) -> Result<T, String> {
    ANALYSES.with(|analyses| {
        let mut analyses = analyses.borrow_mut();
        let asking = analyses
            .get_mut(id)
            .and_then(Option::as_mut)
            .ok_or_else(|| format!("there is no open analysis {id}"))?;
        work(asking)
    })
}

/// What an analysis needs next, as JSON: `{"simulate": [{"model": k, "request": {...}}, ...],
/// "points": [...]}`, the requests of the simulations it needs, which [`analysis_tell`]
/// answers in their order, or `{"done": {...}, "points": [...]}`, the answer (the `profiles`
/// or the `fisher` information); `points` are the points of the profiles walked since the
/// last ask.
///
/// # Errors
///
/// A handle of no open analysis and the errors of the analysis.
pub fn analysis_ask(id: usize) -> Result<String, String> {
    with_analysis(id, |asking| {
        let points = |points: &[ProfilePoint]| points.iter().map(point_json).collect::<Vec<_>>();
        Ok(match asking.ask().map_err(|err| err.to_string())? {
            AnalysisAsk::Simulate(simulations, walked) => {
                let requests: Vec<PlannedRequest> = simulations
                    .into_iter()
                    .map(|simulation| PlannedRequest {
                        model: simulation.model,
                        request: simulation.request,
                    })
                    .collect();
                json!({ "simulate": requests, "points": points(&walked) })
            }
            AnalysisAsk::Done(done, walked) => {
                let done = match *done {
                    AnalysisAnswer::Profile(profiles) => {
                        json!({ "profiles": profiles_json(&profiles) })
                    }
                    AnalysisAnswer::Fisher(fisher) => json!({ "fisher": fisher_json(&fisher) }),
                };
                json!({ "done": done, "points": points(&walked) })
            }
        }
        .to_string())
    })
}

/// What [`analysis_tell`] and [`predict`] read: the result of every simulation asked for, in
/// its order.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TellRequest {
    results: Vec<HostResult>,
}

/// Takes the results of the simulations of the last [`analysis_ask`]: the JSON `{"results":
/// [...]}` and the values of the tables, as `petab_fit_tell` takes them.
///
/// # Errors
///
/// A handle of no open analysis, an input which is no such JSON, results which are not one per
/// simulation and a failure of the engine which is no failed integration.
pub fn analysis_tell(id: usize, input: &[u8], values: &[u8]) -> Result<String, String> {
    let input: TellRequest = serde_json::from_slice(input).map_err(|err| err.to_string())?;
    let results = engine_results(tables(input.results, values)?);
    with_analysis(id, |asking| {
        asking.tell(results).map_err(|err| err.to_string())?;
        Ok(String::new())
    })
}

/// Drops an analysis; a handle of none is ignored.
pub fn analysis_close(id: usize) {
    ANALYSES.with(|analyses| {
        if let Some(slot) = analyses.borrow_mut().get_mut(id) {
            *slot = None;
        }
    });
}

fn design_of(handle: usize, input: &[u8]) -> Result<SensitivityDesign, String> {
    let request: SensitivityRequest = if input.is_empty() {
        SensitivityRequest::default()
    } else {
        serde_json::from_slice(input).map_err(|err| err.to_string())?
    };
    with_plan(handle, |plan| {
        let definition = plan
            .definition(&plan.nominal())
            .map_err(|err| err.to_string())?;
        SensitivityDesign::new(plan, &definition, &request).map_err(|err| err.to_string())
    })
}

/// The design of a global sensitivity of an open problem from the JSON of its request (`method`,
/// `samples`, `levels`, `seed`, `objective`, `observables`, `conf_level`, `resamples`), as JSON:
/// `{"points": [[...], ...], "measurements": [...]}`, the points to evaluate (the values of the
/// estimated parameters) and the rows of the measurement table whose simulated values the
/// indices read.
///
/// # Errors
///
/// A handle of no open problem, an input which is no such JSON, and what the design refuses.
pub fn sensitivity_design(handle: usize, input: &[u8]) -> Result<String, String> {
    let design = design_of(handle, input)?;
    Ok(json!({
        "points": rows(&design.points),
        "measurements": design.measurements,
    })
    .to_string())
}

/// The indices of a global sensitivity of an open problem: the JSON of its request, as
/// [`sensitivity_design`] reads it, and the evaluations of the points of its design as the
/// little-endian bytes of `f64`s, the objective of every point and then the simulated values of
/// the measurements of the design of every point, point after point (`NaN` where the
/// simulations of a point failed).
///
/// # Errors
///
/// A handle of no open problem, an input which is no such JSON, values which are not one
/// objective and the measurements of every point, and the refusals of the estimators.
pub fn sensitivity_indices(handle: usize, input: &[u8], values: &[u8]) -> Result<String, String> {
    let design = design_of(handle, input)?;
    let (chunks, rest) = values.as_chunks::<8>();
    if !rest.is_empty() {
        return Err(format!(
            "the values are {} bytes, no whole number of f64",
            values.len()
        ));
    }
    let values: Vec<f64> = chunks.iter().map(|b| f64::from_le_bytes(*b)).collect();
    let (n, m) = (design.points.len(), design.measurements.len());
    if values.len() != n * (1 + m) {
        return Err(format!(
            "the design has {n} points of {m} measurements, so {} values, not {}",
            n * (1 + m),
            values.len()
        ));
    }
    let (objectives, simulated) = values.split_at(n);
    let simulated: Vec<Vec<f64>> = if m == 0 {
        vec![Vec::new(); n]
    } else {
        simulated.chunks(m).map(<[f64]>::to_vec).collect()
    };
    let answer = design
        .indices(objectives, &simulated)
        .map_err(|err| err.to_string())?;
    Ok(sensitivity_json(&answer).to_string())
}

/// What [`predict_requests`] reads: the point (the nominal values when absent) and the number of
/// the times of the grid.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PredictRequest {
    #[serde(default)]
    x: Option<Vec<f64>>,
    #[serde(default = "prediction_points")]
    points: usize,
}

fn prediction_points() -> usize {
    sbmlsim_petab::analyses::PREDICTION_POINTS
}

/// The requests of a prediction of an open problem from the JSON `{"x": [...], "points": n}`,
/// every simulation on `n` times from its start to its last measured time, as JSON: one
/// `{"model": k, "request": {...}}` per simulation of the problem.
///
/// # Errors
///
/// A handle of no open problem, an input which is no such JSON and a point which is not one
/// value per estimated parameter.
pub fn predict_requests(handle: usize, input: &[u8]) -> Result<String, String> {
    let input: PredictRequest = serde_json::from_slice(input).map_err(|err| err.to_string())?;
    with_plan(handle, |plan| {
        let x = point(plan, input.x)?;
        let requests: Vec<PlannedRequest> = plan
            .prediction_requests(&x, input.points)
            .into_iter()
            .zip(&plan.simulations)
            .map(|(request, simulation)| PlannedRequest {
                model: simulation.model,
                request,
            })
            .collect();
        serde_json::to_string(&requests).map_err(|err| err.to_string())
    })
}

/// The curves of a prediction from the results of the requests of [`predict_requests`], the
/// JSON `{"results": [...]}` and the values of their tables: one `{"observable", "experiment",
/// "simulation", "time", "values"}` per observable of the measurements of every simulation.
///
/// # Errors
///
/// A handle of no open problem, an input which is no such JSON, results which are not one per
/// simulation and a simulation which failed.
pub fn predict(handle: usize, input: &[u8], values: &[u8]) -> Result<String, String> {
    let input: TellRequest = serde_json::from_slice(input).map_err(|err| err.to_string())?;
    let results: Vec<Result<SimulationResult, String>> = tables(input.results, values)?
        .into_iter()
        .map(|result| result.map_err(|(error, _)| error))
        .collect();
    with_plan(handle, |plan| {
        if results.len() != plan.simulations.len() {
            return Err(format!(
                "the problem has {} simulations and the input {} results",
                plan.simulations.len(),
                results.len()
            ));
        }
        let curves = plan.predictions(&results).map_err(|err| err.to_string())?;
        Ok(curves_json(&curves).to_string())
    })
}

/// [`analysis_open`] of the C ABI, with the two words of `petab_open` at `out`.
///
/// # Safety
///
/// `pointer` is a buffer of [`crate::allocate`] of `len` bytes, `out` two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_analysis_open(
    handle: usize,
    pointer: *const u8,
    len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { answer(analysis_open(handle, bytes(pointer, len)), out) }
}

/// [`analysis_ask`] of the C ABI, with the two words of `petab_open` at `out`.
///
/// # Safety
///
/// `out` is two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_analysis_ask(id: usize, out: *mut usize) -> u32 {
    // SAFETY: the buffer is the caller's, as documented
    unsafe { answer(analysis_ask(id), out) }
}

/// [`analysis_tell`] of the C ABI, with the buffers of `petab_evaluate`.
///
/// # Safety
///
/// `pointer` and `values` are buffers of [`crate::allocate`] of `len` and `values_len` bytes
/// (or null and 0), `out` two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_analysis_tell(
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
            analysis_tell(id, bytes(pointer, len), bytes(values, values_len)),
            out,
        )
    }
}

/// [`analysis_close`] of the C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn petab_analysis_close(id: usize) {
    analysis_close(id);
}

/// [`sensitivity_design`] of the C ABI, with the two words of `petab_open` at `out`.
///
/// # Safety
///
/// As [`petab_analysis_open`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_sensitivity_design(
    handle: usize,
    pointer: *const u8,
    len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { answer(sensitivity_design(handle, bytes(pointer, len)), out) }
}

/// [`sensitivity_indices`] of the C ABI, with the buffers of `petab_evaluate`.
///
/// # Safety
///
/// As [`petab_analysis_tell`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_sensitivity_indices(
    handle: usize,
    pointer: *const u8,
    len: usize,
    values: *const u8,
    values_len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe {
        answer(
            sensitivity_indices(handle, bytes(pointer, len), bytes(values, values_len)),
            out,
        )
    }
}

/// [`predict_requests`] of the C ABI, with the two words of `petab_open` at `out`.
///
/// # Safety
///
/// As [`petab_analysis_open`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_predict_requests(
    handle: usize,
    pointer: *const u8,
    len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { answer(predict_requests(handle, bytes(pointer, len)), out) }
}

/// [`predict`] of the C ABI, with the buffers of `petab_evaluate`.
///
/// # Safety
///
/// As [`petab_analysis_tell`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_predict(
    handle: usize,
    pointer: *const u8,
    len: usize,
    values: *const u8,
    values_len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe {
        answer(
            predict(handle, bytes(pointer, len), bytes(values, values_len)),
            out,
        )
    }
}
