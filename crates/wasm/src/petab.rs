//! PEtab v2 in a browser: the problem read and planned in `compiler.wasm`, its simulations run
//! by the engine of the host, its likelihood evaluated in `compiler.wasm` again.
//!
//! The engine of a page is `engine.wasm` under the loader of JavaScript, which simulates a
//! request of `simulation/1`; everything else of a problem is Rust of `sbmlsim-petab`, so a
//! page evaluates a problem as the command line and python do:
//!
//! 1. [`open`] reads a problem from the text of its files and plans it, and gives a handle and
//!    a summary of it (its models, its estimated parameters with their nominal values and
//!    bounds, its simulations and measurements),
//! 2. [`model`] compiles a model of the plan, the observables of the problem added to it,
//! 3. [`requests`] gives the request of every simulation at the values of the estimated
//!    parameters, with the index of its model, which the host simulates,
//! 4. [`evaluate`] reads the results of those requests and gives the evaluation of PEtab: the
//!    log-likelihood, `chi2`, the log priors, the simulated value of every measurement and the
//!    simulation table; the values of the results come as the bytes of their `f64`s, the
//!    `Float64Array` of the loader, so they cross exactly, `NaN` and the infinities included,
//!    and are not written into JSON and parsed again,
//! 5. [`close`] drops the problem.
//!
//! A fit of the problem runs the same way, ask/tell ([`sbmlsim_fit::Asking`]): the optimizer is
//! the one of the command line, in this module, and the page simulates what it asks for.
//!
//! 1. [`fit_open`] starts a fit of an open problem with the settings of `sbmlsim-fit`,
//! 2. [`fit_ask`] answers the requests of the simulations the optimizer needs next, each with
//!    the index of its model, or the fit once it is done,
//! 3. [`fit_tell`] takes their results, as [`evaluate`] takes them,
//! 4. [`fit_stop`] stops it at its next step, and [`fit_close`] drops it.
//!
//! The C ABI of the module carries the same calls as `petab_open`, `petab_model`,
//! `petab_requests`, `petab_draw_starts`, `petab_evaluate`, `petab_close`, `petab_fit_open`,
//! `petab_fit_ask`, `petab_fit_tell`, `petab_fit_stop` and `petab_fit_close`, every text as
//! UTF-8 JSON in the buffers of [`crate::allocate`].

use std::cell::RefCell;
use std::collections::HashMap;

use sbmlsim_abi::{IntegratorSettings, SimulationResult, Tolerance};
#[cfg(feature = "fit")]
use sbmlsim_fit::{Ask, Asking, Opening, Settings};
use sbmlsim_petab::{DataAtChange, ExtensionPolicy, Options, PetabProblem, Plan};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[cfg(feature = "fit")]
use crate::tables::engine_results;
use crate::tables::{HostResult, tables};
use crate::{Compiled, answer, bytes, give, put_word};

thread_local! {
    /// The open problems, by their handle, their index.
    static PROBLEMS: RefCell<Vec<Option<Plan>>> = const { RefCell::new(Vec::new()) };
    /// The fits of the open problems, by their handle, their index.
    #[cfg(feature = "fit")]
    static FITS: RefCell<Vec<Option<RunningFit>>> = const { RefCell::new(Vec::new()) };
}

/// A fit of a problem: its optimizer and what its cost carries on top of the objective of
/// PEtab ([`Plan::cost_offset`]).
#[cfg(feature = "fit")]
struct RunningFit {
    asking: Asking,
    offset: f64,
    /// The inner parameters of a hierarchical fit.
    hierarchical: Option<Hierarchy>,
}

/// What a hierarchical fit needs once its optimizer is done: the inner parameters at their
/// optimum at the point it ended at, which complete the values of the estimated parameters
/// (`Executor::fit_hierarchical`), the ones of the evaluation of that point or, where the
/// problem does not remember it, out of the simulations of the point once more.
#[cfg(feature = "fit")]
struct Hierarchy {
    /// The ids of the inner parameters.
    ids: Vec<String>,
    /// The positions of the inner parameters among the estimated ones.
    positions: Vec<usize>,
    /// Where a run which fails leaves the inner parameters (`Plan::inner_start`).
    start: Vec<f64>,
    /// The fit of the optimizer, once it is done, and the values of the varying targets of
    /// its optimum whose simulations were asked for.
    done: Option<(sbmlsim_fit::Fit, Vec<f64>)>,
    /// The inner parameters at the optimum, or why it has none, once they are known.
    inner: Option<Result<Vec<f64>, String>>,
}

#[cfg(feature = "fit")]
impl Hierarchy {
    /// Every estimated parameter, the outer ones of `fit` and the inner ones of `inner`.
    fn point(&self, outer: &[f64], inner: &[f64]) -> Vec<f64> {
        let mut outer = outer.iter();
        (0..outer.len() + inner.len())
            .map(|k| match self.positions.iter().position(|&at| at == k) {
                Some(position) => inner[position],
                None => *outer.next().expect("one value per parameter"),
            })
            .collect()
    }
}

/// A problem a page opens: the name of the YAML file and the text of every file by its name.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenRequest {
    yaml: String,
    files: HashMap<String, String>,
    /// Name and length of each binary file after the NUL-terminated JSON header.
    #[serde(default)]
    binary: Vec<(String, usize)>,
    #[serde(default)]
    options: OpenOptions,
}

/// The options of [`open`], those of `sbmlsim_core.petab.Problem.from_files`.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct OpenOptions {
    parameter_jacobian: bool,
    relative_tolerance: Option<f64>,
    absolute_tolerance: Option<f64>,
    data_at_change: Option<String>,
    extension: Option<String>,
    /// The seed of the draws of distrib of the models, see `sbmlsim_petab::Options::seed`.
    seed: Option<u64>,
}

/// A request of a simulation of the plan and the index of its model.
#[derive(Serialize)]
pub(crate) struct PlannedRequest {
    pub(crate) model: usize,
    pub(crate) request: sbmlsim_abi::SimulationRequest,
}

/// What [`evaluate`] reads: the values of the estimated parameters (their nominal values when
/// absent) and the result of every request of [`requests`] at them, in their order.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvaluateRequest {
    #[serde(default)]
    x: Option<Vec<f64>>,
    results: Vec<HostResult>,
}

/// A number of an answer: JSON has no `NaN` and no infinities (`serde_json` writes `null` for
/// them), so they are the strings `"NaN"`, `"Infinity"` and `"-Infinity"`, which `Number` of
/// JavaScript reads back; a log-likelihood of a failed simulation is `NaN`, a log prior
/// outside of the bounds `-inf`.
pub(crate) fn number(value: f64) -> Value {
    if value.is_finite() {
        Value::from(value)
    } else if value.is_nan() {
        Value::from("NaN")
    } else if value > 0.0 {
        Value::from("Infinity")
    } else {
        Value::from("-Infinity")
    }
}

/// The JSON of an evaluation: the fields of [`sbmlsim_petab::Evaluation`], every number by
/// [`number`], with the unnormalized log posterior and the simulation table.
fn evaluation_answer(plan: &Plan, evaluation: &sbmlsim_petab::Evaluation) -> Value {
    let numbers = |values: &[f64]| Value::Array(values.iter().copied().map(number).collect());
    json!({
        "llh": number(evaluation.llh),
        "chi2": number(evaluation.chi2),
        "log_prior": number(evaluation.log_prior),
        "log_priors": evaluation
            .log_priors
            .iter()
            .map(|(id, value)| json!([id, number(*value)]))
            .collect::<Vec<_>>(),
        "unnorm_log_posterior": number(evaluation.unnorm_log_posterior()),
        "simulated": numbers(&evaluation.simulated),
        "sigma": numbers(&evaluation.sigma),
        "log_likelihoods": numbers(&evaluation.log_likelihoods),
        "failures": evaluation.failures,
        "simulation_table": plan.simulation_table(evaluation),
    })
}

pub(crate) fn with_plan<T>(
    handle: usize,
    work: impl FnOnce(&Plan) -> Result<T, String>,
) -> Result<T, String> {
    PROBLEMS.with(|problems| {
        let problems = problems.borrow();
        let plan = problems
            .get(handle)
            .and_then(Option::as_ref)
            .ok_or_else(|| format!("there is no open problem {handle}"))?;
        work(plan)
    })
}

pub(crate) fn point(plan: &Plan, x: Option<Vec<f64>>) -> Result<Vec<f64>, String> {
    let wanted = plan.estimated().len();
    match x {
        None => Ok(plan.nominal()),
        Some(x) if x.len() == wanted => Ok(x),
        Some(x) => Err(format!(
            "the problem estimates {wanted} parameters and the point has {} values",
            x.len()
        )),
    }
}

/// Reads and plans a problem from the JSON `{"yaml": name, "files": {name: text}, "options":
/// {...}}` and gives the JSON of its summary, whose `handle` the other calls take: its
/// `models`, its estimated `parameters` with their `nominal` values and their `lower` and
/// `upper` bounds (an infinite bound as the string of `number`), the numbers of its
/// `simulations` and `measurements`, the settings the engine takes where a call gives none
/// (`defaults`: the `relative_tolerance` and the `absolute_tolerance` of the integrator, the
/// latter `null` for one per state, the `fit_tolerance` of [`Plan::fit_tolerance`] and, with
/// the feature `fit`, the `max_iterations` of a fit), and its `tables` as its files give them:
/// the `yaml` as
/// JSON and every table (`conditions`, `experiments`, `observables`, `measurements`,
/// `parameters`, `mappings`) as `{"columns": [...], "rows": [[cell, ...], ...]}`.
///
/// # Errors
///
/// A request which is no such JSON and a problem which is not read or planned.
pub fn open(request: &[u8]) -> Result<String, String> {
    let mut parts = request.splitn(2, |b| *b == 0);
    let request: OpenRequest =
        serde_json::from_slice(parts.next().unwrap_or_default()).map_err(|err| err.to_string())?;
    let mut bytes = parts.next().unwrap_or_default();
    let mut files: HashMap<String, Vec<u8>> = request
        .files
        .into_iter()
        .map(|(name, text)| (name, text.into_bytes()))
        .collect();
    for (name, length) in request.binary {
        let (file, rest) = bytes
            .split_at_checked(length)
            .ok_or_else(|| format!("truncated binary file '{name}'"))?;
        if files.insert(name.clone(), file.to_vec()).is_some() {
            return Err(format!("duplicate file '{name}'"));
        }
        bytes = rest;
    }
    if !bytes.is_empty() {
        return Err("unclaimed binary data".into());
    }
    let mut options = Options::default();
    let o = request.options;
    options.seed = o.seed;
    options.parameter_jacobian = o.parameter_jacobian;
    if o.relative_tolerance.is_some() || o.absolute_tolerance.is_some() {
        let mut settings = IntegratorSettings {
            relative_tolerance: 1e-8,
            ..IntegratorSettings::default()
        };
        if let Some(relative) = o.relative_tolerance {
            settings.relative_tolerance = relative;
        }
        if let Some(absolute) = o.absolute_tolerance {
            settings.absolute_tolerance = Tolerance::Scalar(absolute);
        }
        options.integrator = Some(settings);
    }
    options.data_at_change = match o.data_at_change.as_deref() {
        None => None,
        Some("after") => Some(DataAtChange::After),
        Some("before") => Some(DataAtChange::Before),
        Some(other) => {
            return Err(format!(
                "data_at_change is 'after' or 'before', not '{other}'"
            ));
        }
    };
    options.extension = match o.extension.as_deref() {
        None | Some("read") => ExtensionPolicy::Read,
        Some("ignore") => ExtensionPolicy::Ignore,
        Some(other) => return Err(format!("extension is 'read' or 'ignore', not '{other}'")),
    };
    let problem = PetabProblem::read(&request.yaml, &files).map_err(|err| err.to_string())?;
    let plan = Plan::new(&problem, &options).map_err(|err| err.to_string())?;
    let table =
        |table: &sbmlsim_petab::Table| json!({ "columns": table.header, "rows": table.rows });
    let read = &problem.tables;
    let integrator = plan
        .simulations
        .first()
        .map(|simulation| simulation.request.settings.clone())
        .unwrap_or_default();
    #[allow(unused_mut)]
    let mut defaults = json!({
        "relative_tolerance": number(integrator.relative_tolerance),
        "absolute_tolerance": match integrator.absolute_tolerance {
            Tolerance::Scalar(value) => number(value),
            Tolerance::PerState(_) => Value::Null,
        },
        "fit_tolerance": number(plan.fit_tolerance()),
    });
    #[cfg(feature = "fit")]
    {
        defaults["max_iterations"] = Value::from(Settings::default().max_iterations);
    }
    let estimated = plan.estimated();
    let numbers = |values: Vec<f64>| Value::Array(values.into_iter().map(number).collect());
    let mut summary = json!({
        "networks": problem.networks.iter().map(|n| &n.summary).collect::<Vec<_>>(),
        "models": plan.models.iter().map(|model| model.id.clone()).collect::<Vec<_>>(),
        "parameters": estimated
            .iter()
            .map(|k| plan.parameters[*k].id.clone())
            .collect::<Vec<_>>(),
        "nominal": numbers(plan.nominal()),
        "lower": numbers(estimated.iter().map(|k| plan.parameters[*k].lower).collect()),
        "upper": numbers(estimated.iter().map(|k| plan.parameters[*k].upper).collect()),
        "simulations": plan.simulations.len(),
        "measurements": plan.measurements.len(),
        "identity": sbmlsim_petab::results::Identity::of(&plan),
        "defaults": defaults,
        "tables": {
            "yaml": read.yaml,
            "conditions": table(&read.conditions),
            "experiments": table(&read.experiments),
            "observables": table(&read.observables),
            "measurements": table(&read.measurements),
            "parameters": table(&read.parameters),
            "mappings": table(&read.mappings),
        },
    });
    summary["handle"] = Value::from(PROBLEMS.with(|problems| {
        let mut problems = problems.borrow_mut();
        problems.push(Some(plan));
        problems.len() - 1
    }));
    Ok(summary.to_string())
}

/// Compiles the model `k` of an open problem, with the observables the plan added to it.
///
/// # Errors
///
/// A handle of no open problem, a model it has not and the refusal of the compiler.
pub fn model(handle: usize, k: usize) -> Result<Compiled, String> {
    with_plan(handle, |plan| {
        if k >= plan.models.len() {
            return Err(format!("the problem has {} models", plan.models.len()));
        }
        let compiled = plan.compile(k).map_err(|err| err.to_string())?;
        let description =
            serde_json::to_string(&compiled.description).map_err(|err| err.to_string())?;
        Ok(Compiled {
            description,
            wasm: compiled.wasm,
        })
    })
}

/// The JSON of the requests of every simulation of an open problem at the values of its
/// estimated parameters (a JSON array, `null` or nothing for the nominal values), each with
/// the index of its model.
///
/// # Errors
///
/// A handle of no open problem and values which are not one per estimated parameter.
pub fn requests(handle: usize, x: &[u8]) -> Result<String, String> {
    with_plan(handle, |plan| {
        let x: Option<Vec<f64>> = if x.is_empty() {
            None
        } else {
            serde_json::from_slice(x).map_err(|err| err.to_string())?
        };
        let x = point(plan, x)?;
        let requests: Vec<PlannedRequest> = (0..plan.simulations.len())
            .map(|simulation| PlannedRequest {
                model: plan.simulations[simulation].model,
                request: plan.request(simulation, &x),
            })
            .collect();
        serde_json::to_string(&requests).map_err(|err| err.to_string())
    })
}

/// The starts of a fit of an open problem drawn with a seed (`Plan::draw_starts`), as JSON
/// `{"starts": [[...], ...]}`: the JSON `{"count": n, "seed": s, "sampling": "uniform" |
/// "prior"}`, the seed an integer of `[0, 2^64)`, so a page draws the starts of python and of
/// the command line to the bit.
///
/// # Errors
///
/// A handle of no open problem, an input which is no such JSON and a parameter drawn
/// uniformly whose bounds are not finite.
pub fn draw_starts(handle: usize, input: &[u8]) -> Result<String, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Request {
        count: usize,
        #[serde(default)]
        seed: u64,
        #[serde(default)]
        sampling: sbmlsim_petab::starts::StartSampling,
    }
    let request: Request = serde_json::from_slice(input).map_err(|err| err.to_string())?;
    with_plan(handle, |plan| {
        let starts = plan
            .draw_starts(request.count, request.seed, request.sampling)
            .map_err(|err| err.to_string())?;
        let starts: Vec<Vec<Value>> = starts
            .into_iter()
            .map(|start| start.into_iter().map(number).collect())
            .collect();
        Ok(json!({ "starts": starts }).to_string())
    })
}

/// The JSON of the evaluation of an open problem from the results of its requests (`llh`,
/// `chi2`, `log_prior`, `log_priors` as pairs of the id and the value, `unnorm_log_posterior`,
/// `simulated` and `sigma` per measurement, `failures` as pairs of the simulation and the
/// message and `simulation_table`, the numbers which are not finite as strings): the JSON
/// `{"x": [...], "results": [...]}` of the shape `{"columns": [...], "n_rows": n}` of a result
/// of `simulation/1` or `{"error": message}` per request, and the values of the tables of the
/// results one after the other, each row major, as the little-endian bytes of their `f64`s.
///
/// # Errors
///
/// A handle of no open problem, an input which is no such JSON, results which are not one
/// per simulation and values which are not those of the tables.
pub fn evaluate(handle: usize, input: &[u8], values: &[u8]) -> Result<String, String> {
    with_plan(handle, |plan| {
        let input: EvaluateRequest =
            serde_json::from_slice(input).map_err(|err| err.to_string())?;
        let x = point(plan, input.x)?;
        if input.results.len() != plan.simulations.len() {
            return Err(format!(
                "the problem has {} simulations and the input {} results",
                plan.simulations.len(),
                input.results.len()
            ));
        }
        let results: Vec<Result<SimulationResult, String>> = tables(input.results, values)?
            .into_iter()
            .map(|result| result.map_err(|(error, _)| error))
            .collect();
        let evaluation = plan.evaluate(&x, &results);
        Ok(evaluation_answer(plan, &evaluation).to_string())
    })
}

/// What [`fit_open`] reads: the settings of the optimizer of `sbmlsim-fit` (the command line
/// fits with their defaults) and the values of the estimated parameters it starts from, their
/// nominal values when absent.
#[cfg(feature = "fit")]
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct FitRequest {
    jacobian: sbmlsim_fit::JacobianChoice,
    settings: Settings,
    start: Option<Vec<f64>>,
    /// The number of the run in a fit of several starts, each a fit of its own on the host:
    /// the run `k` of a differential evolution draws the population of run `k` of its seed.
    run: u64,
    /// Whether the fit is hierarchical: the offsets, scalings and sigmas the problem marks
    /// solved in closed form (`Executor::fit_hierarchical`).
    hierarchical: bool,
}

/// What [`fit_tell`] reads: the result of every simulation of the last [`fit_ask`], in its
/// order, as [`evaluate`] reads the results of the requests of a problem.
#[cfg(feature = "fit")]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TellRequest {
    results: Vec<HostResult>,
}

#[cfg(feature = "fit")]
fn with_fit<T>(
    fit: usize,
    work: impl FnOnce(&mut RunningFit) -> Result<T, String>,
) -> Result<T, String> {
    FITS.with(|fits| {
        let mut fits = fits.borrow_mut();
        let running = fits
            .get_mut(fit)
            .and_then(Option::as_mut)
            .ok_or_else(|| format!("there is no open fit {fit}"))?;
        work(running)
    })
}

/// Starts a fit of an open problem from the JSON `{"settings": {...}, "start": [...], "run": k,
/// "hierarchical": false}` (all optional; `run` the number of the start in a fit of several, 0
/// by default; the settings of `sbmlsim_fit::Settings`, whose `max_seconds` the host measures;
/// `hierarchical` the hierarchical fit of `Executor::fit_hierarchical`, whose inner
/// parameters at the optimum are the ones of its evaluation, and which asks for the
/// simulations of its optimum once more only where it does not remember them)
/// and gives the JSON `{"fit": handle, "offset": number}`: the handle the other calls of a
/// fit take and what its cost carries on top of the objective of PEtab.
///
/// The fit is the one of `Executor::fit` of the command line: the same definition, the same
/// optimizer with the same tolerances where the settings give none (`Plan::fit_settings`) and,
/// when the host simulates with `engine.wasm`, the same evaluations.
///
/// # Errors
///
/// A handle of no open problem, an input which is no such JSON, a start which is not one value
/// per estimated parameter, and a problem whose fit the engine does not carry.
#[cfg(feature = "fit")]
pub fn fit_open(handle: usize, input: &[u8]) -> Result<String, String> {
    let request: FitRequest = if input.is_empty() {
        FitRequest::default()
    } else {
        serde_json::from_slice(input).map_err(|err| err.to_string())?
    };
    let (asking, offset, hierarchical) = with_plan(handle, |plan| {
        let start = point(plan, request.start)?;
        let offset = plan.cost_offset().map_err(|err| err.to_string())?;
        let models: Vec<String> = plan.models.iter().map(|model| model.id.clone()).collect();
        let (opening, hierarchical) = if request.hierarchical {
            let (mut definition, inner) = plan
                .hierarchical_definition(&start)
                .map_err(|err| err.to_string())?;
            let estimated = plan.estimated();
            let inner_plan = plan.inner_plan().map_err(|err| err.to_string())?;
            let hierarchy = Hierarchy {
                ids: inner.parameters.iter().map(|p| p.id.clone()).collect(),
                positions: inner_plan
                    .parameters
                    .iter()
                    .map(|(k, _)| {
                        estimated
                            .iter()
                            .position(|at| at == k)
                            .expect("an inner parameter is estimated")
                    })
                    .collect(),
                start: plan.inner_start(&start).map_err(|err| err.to_string())?,
                done: None,
                inner: None,
            };
            definition.jacobian = request.jacobian;
            let opening = Opening::new(definition, &models)
                .and_then(|opening| opening.with_inner(inner))
                .map_err(|err| err.to_string())?;
            (opening, Some(hierarchy))
        } else {
            let mut definition = plan.definition(&start).map_err(|err| err.to_string())?;
            definition.jacobian = request.jacobian;
            let opening = Opening::new(definition, &models).map_err(|err| err.to_string())?;
            (opening, None)
        };
        let settings = plan.fit_settings(&request.settings);
        // the settings the optimizer would ignore or refuses are refused before any simulation,
        // as the batch refuses them
        opening.check(&settings).map_err(|err| err.to_string())?;
        Ok((
            Asking::open(opening, settings, Vec::new()).numbered_from(request.run),
            offset,
            hierarchical,
        ))
    })?;
    let fit = FITS.with(|fits| {
        let mut fits = fits.borrow_mut();
        fits.push(Some(RunningFit {
            asking,
            offset,
            hierarchical,
        }));
        fits.len() - 1
    });
    Ok(json!({ "fit": fit, "offset": number(offset) }).to_string())
}

/// What a fit needs next, as JSON: `{"simulate": [{"model": k, "request": {...}}, ...],
/// "iteration": n, "cost": c}`, the requests of `simulation/1` of the simulations its optimizer
/// needs, which [`fit_tell`] answers in their order, with the iteration the optimizer is at and
/// the `cost` of its point there (both `null` before it evaluated its start), or
/// `{"done": {...}}`, the fit: the values of the estimated parameters at the optimum (`x`; of a
/// hierarchical fit, its inner parameters at their optimum there, their ids
/// `inner_parameters`, empty for a fit of every parameter), the
/// `objective` of PEtab there (the negative log posterior, the negative log-likelihood of a
/// problem without priors), the `cost` of `sbmlsim-fit`, the `iterations`, the `evaluations` and
/// the `jacobians` the optimizer took, its `status`, the `polish_status` of the polish of an
/// evolution (`null` without one), its `trace`, the cost at the start and after every
/// iteration, and its `error`: a run which a failure of the engine other than a failed
/// integration ended has the status `Failed`, stays at its start with an infinite cost and an
/// empty trace and gives the message of the failure, `null` for every other run.
///
/// # Errors
///
/// A handle of no open fit and a failure of the optimizer.
#[cfg(feature = "fit")]
pub fn fit_ask(fit: usize) -> Result<String, String> {
    with_fit(fit, |running| {
        // the optimizer of a hierarchical fit is done: its answer once the host simulated its
        // optimum
        if let Some(hierarchy) = &running.hierarchical
            && let Some((fit, _)) = &hierarchy.done
        {
            let inner = hierarchy.inner.as_ref().ok_or_else(|| {
                "the simulations of the optimum of a hierarchical fit are not told".to_string()
            })?;
            return Ok(hierarchical_done(running, hierarchy, fit, inner).to_string());
        }
        let ask = running.asking.ask().map_err(|err| err.to_string())?;
        let simulate = |running: &RunningFit, simulations: Vec<sbmlsim_fit::Simulation>| {
            let requests: Vec<PlannedRequest> = simulations
                .into_iter()
                .map(|simulation| PlannedRequest {
                    model: simulation.model,
                    request: simulation.request,
                })
                .collect();
            let trace = running.asking.trace();
            let (iteration, cost) = match trace.last() {
                Some(cost) => (json!(trace.len() - 1), number(*cost)),
                None => (Value::Null, Value::Null),
            };
            json!({ "simulate": requests, "iteration": iteration, "cost": cost }).to_string()
        };
        match ask {
            Ask::Simulate(simulations) => Ok(simulate(running, simulations)),
            // a PEtab problem has no observable of the host
            Ask::Observe(_) => Err("the fit of a PEtab problem asks no observables of the \
                                    host"
                .to_string()),
            // a failure of the engine which is no failed integration ends the run as failed,
            // at its start with an infinite cost and its error, as a failed run of the batch:
            // the host decides what the failure of one start of several means
            // the inner parameters of the optimum of a hierarchical fit are the ones of its
            // evaluation, as `Problem::inner_optimum` of the batch, and where the problem does
            // not remember them the optimum is simulated once more; a run which failed keeps
            // them at their start
            Ask::Done(fit) if running.hierarchical.is_some() => {
                let failed = fit.status == sbmlsim_fit::FAILED_RUN;
                let hierarchy = running.hierarchical.as_ref().expect("a hierarchical fit");
                let known = match running.asking.problem().filter(|_| !failed) {
                    None => Some(Ok(hierarchy.start.clone())),
                    Some(problem) => problem
                        .inner_remembered(&fit.x)
                        .map(|inner| inner.map_err(|err| err.to_string())),
                };
                if let Some(inner) = known {
                    let answer = hierarchical_done(running, hierarchy, &fit, &inner).to_string();
                    let hierarchy = running.hierarchical.as_mut().expect("a hierarchical fit");
                    hierarchy.inner = Some(inner);
                    hierarchy.done = Some((fit, Vec::new()));
                    return Ok(answer);
                }
                let problem = running
                    .asking
                    .problem()
                    .expect("the problem of a run which did not fail");
                let values = problem.values(&fit.x);
                let simulations = (0..problem.n_conditions())
                    .map(|condition| problem.simulation(condition, &values))
                    .collect();
                running
                    .hierarchical
                    .as_mut()
                    .expect("a hierarchical fit")
                    .done = Some((fit, values));
                Ok(simulate(running, simulations))
            }
            Ask::Done(fit) => {
                let x = fit.values.clone();
                Ok(done(running, &fit, x, &[], None).to_string())
            }
            _ => Err("the fit asked for what this host does not answer".to_string()),
        }
    })
}

/// The answer `{"done": {...}}` of [`fit_ask`] of a hierarchical fit with the inner parameters
/// at its optimum, or why they have none: then a failed run at the outer values of the fit and
/// the start of its inner parameters, of an infinite cost, an empty trace and that error.
#[cfg(feature = "fit")]
fn hierarchical_done(
    running: &RunningFit,
    hierarchy: &Hierarchy,
    fit: &sbmlsim_fit::Fit,
    inner: &Result<Vec<f64>, String>,
) -> Value {
    match inner {
        Ok(inner) => {
            let x = hierarchy.point(&fit.values, inner);
            done(running, fit, x, &hierarchy.ids, None)
        }
        Err(message) => {
            let failed = sbmlsim_fit::Fit {
                cost: f64::INFINITY,
                status: sbmlsim_fit::FAILED_RUN.to_string(),
                trace: Vec::new(),
                ..fit.clone()
            };
            let x = hierarchy.point(&fit.values, &hierarchy.start);
            let error = format!(
                "the hierarchical fit ended at {:?}, where {message}",
                fit.values
            );
            done(running, &failed, x, &hierarchy.ids, Some(error))
        }
    }
}

/// The answer `{"done": {...}}` of [`fit_ask`] of a fit at the values `x` of the estimated
/// parameters, of the inner parameters `inner` of a hierarchical fit; `error` the error of a
/// failed run, the first message of the fit without.
#[cfg(feature = "fit")]
fn done(
    running: &RunningFit,
    fit: &sbmlsim_fit::Fit,
    x: Vec<f64>,
    inner: &[String],
    error: Option<String>,
) -> Value {
    json!({
        "done": {
            "x": x.into_iter().map(number).collect::<Vec<_>>(),
            "inner_parameters": inner,
            "objective": number(fit.cost - running.offset),
            "cost": number(fit.cost),
            "iterations": fit.iterations,
            "evaluations": fit.evaluations,
            "jacobians": fit.jacobians,
            "status": fit.status,
            "polish_status": fit.polish_status,
            "trace": fit.trace.iter().copied().map(number).collect::<Vec<_>>(),
            "error": (fit.status == sbmlsim_fit::FAILED_RUN).then(|| {
                error.unwrap_or_else(|| {
                    running
                        .asking
                        .messages()
                        .first()
                        .cloned()
                        .flatten()
                        .unwrap_or_else(|| sbmlsim_fit::FAILED_RUN.to_string())
                })
            }),
        }
    })
}

/// Takes the results of the simulations of the last [`fit_ask`]: the JSON `{"results": [...]}`
/// of the shape of a table or `{"error": message, "kind": kind}` per simulation and the values
/// of the tables as the bytes of [`evaluate`]. An integration which failed (`kind`
/// `integration`) is a point the fit may not take; any other failure ends the fit as a failed
/// run, which the next [`fit_ask`] gives with its `error`.
///
/// # Errors
///
/// A handle of no open fit, an input which is no such JSON, results which are not one per
/// simulation asked for, and values which are not those of the tables.
#[cfg(feature = "fit")]
pub fn fit_tell(fit: usize, input: &[u8], values: &[u8]) -> Result<String, String> {
    let input: TellRequest = serde_json::from_slice(input).map_err(|err| err.to_string())?;
    let results = engine_results(tables(input.results, values)?);
    with_fit(fit, |running| {
        if let Some(hierarchy) = &mut running.hierarchical
            && let Some((_, values)) = &hierarchy.done
        {
            // the simulations of the optimum of a hierarchical fit: its inner parameters, or
            // why it has none
            let problem = running
                .asking
                .problem()
                .ok_or_else(|| "a hierarchical fit without its problem".to_string())?;
            if results.len() != problem.n_conditions() {
                return Err(format!(
                    "the fit asked for {} simulations and was told {}",
                    problem.n_conditions(),
                    results.len()
                ));
            }
            let tables: Vec<Option<SimulationResult>> =
                results.into_iter().map(Result::ok).collect();
            hierarchy.inner = Some(problem.inner_values(values, &tables).ok_or_else(|| {
                "the inner problem of the fit has no optimum at the point: a condition of an \
                 inner measurement fails to integrate there"
                    .to_string()
            }));
            return Ok(String::new());
        }
        running
            .asking
            .tell(results)
            .map_err(|err| err.to_string())?;
        Ok(String::new())
    })
}

/// Stops a fit at its next step: its next ask gives the best point it reached.
#[cfg(feature = "fit")]
pub fn fit_stop(fit: usize) {
    let _ = with_fit(fit, |running| {
        running.asking.stop();
        Ok(())
    });
}

/// Drops a fit; a handle of none is ignored.
#[cfg(feature = "fit")]
pub fn fit_close(fit: usize) {
    FITS.with(|fits| {
        if let Some(slot) = fits.borrow_mut().get_mut(fit) {
            *slot = None;
        }
    });
}

/// Drops an open problem; a handle of none is ignored.
pub fn close(handle: usize) {
    PROBLEMS.with(|problems| {
        if let Some(slot) = problems.borrow_mut().get_mut(handle) {
            *slot = None;
        }
    });
}

/// [`open`] of the C ABI: writes the summary, or the message of a refusal, to the two words at
/// `out` and gives 1, or 0 for a refusal.
///
/// # Safety
///
/// `pointer` is a buffer of [`crate::allocate`] of `len` bytes, `out` two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_open(pointer: *const u8, len: usize, out: *mut usize) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { answer(open(bytes(pointer, len)), out) }
}

/// [`model`] of the C ABI, with the four words of [`crate::compile`] at `out`.
///
/// # Safety
///
/// `out` is four words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_model(handle: usize, k: usize, out: *mut usize) -> u32 {
    match model(handle, k) {
        Ok(compiled) => {
            // SAFETY: the caller gives four words of its own memory
            unsafe {
                give(compiled.description.into_bytes(), out);
                give(compiled.wasm, out.add(2));
            }
            1
        }
        Err(message) => {
            // SAFETY: the caller gives four words of its own memory
            unsafe {
                give(message.into_bytes(), out);
                put_word(out, 2, 0);
                put_word(out, 3, 0);
            }
            0
        }
    }
}

/// Export fitted and frozen SciML parameters to a single HDF5 buffer.
///
/// # Safety
///
/// As [`petab_open`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_network_arrays(
    handle: usize,
    pointer: *const u8,
    len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented.
    let input = unsafe { bytes(pointer, len) };
    let result = with_plan(handle, |plan| {
        let point = point(
            plan,
            serde_json::from_slice(input).map_err(|e| e.to_string())?,
        )?;
        plan.network_arrays(&point).map_err(|e| e.to_string())
    });
    let (status, data) = match result {
        Ok(data) => (1, data),
        Err(message) => (0, message.into_bytes()),
    };
    // SAFETY: the caller provides two words for the buffer.
    unsafe {
        give(data, out);
    }
    status
}

/// [`requests`] of the C ABI, with the two words of [`petab_open`] at `out`.
///
/// # Safety
///
/// As [`petab_open`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_requests(
    handle: usize,
    pointer: *const u8,
    len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { answer(requests(handle, bytes(pointer, len)), out) }
}

/// [`draw_starts`] of the C ABI, with the two words of [`petab_open`] at `out`.
///
/// # Safety
///
/// As [`petab_open`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_draw_starts(
    handle: usize,
    pointer: *const u8,
    len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { answer(draw_starts(handle, bytes(pointer, len)), out) }
}

/// [`evaluate`] of the C ABI: the JSON at `pointer`, the bytes of the values at `values`,
/// with the two words of [`petab_open`] at `out`.
///
/// # Safety
///
/// `pointer` and `values` are buffers of [`crate::allocate`] of `len` and `values_len` bytes
/// (or null and 0), `out` two words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_evaluate(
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
            evaluate(handle, bytes(pointer, len), bytes(values, values_len)),
            out,
        )
    }
}

/// [`close`] of the C ABI.
#[unsafe(no_mangle)]
pub extern "C" fn petab_close(handle: usize) {
    close(handle);
}

/// [`fit_open`] of the C ABI, with the two words of [`petab_open`] at `out`.
///
/// # Safety
///
/// As [`petab_open`].
#[cfg(feature = "fit")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_fit_open(
    handle: usize,
    pointer: *const u8,
    len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { answer(fit_open(handle, bytes(pointer, len)), out) }
}

/// [`fit_ask`] of the C ABI, with the two words of [`petab_open`] at `out`.
///
/// # Safety
///
/// `out` is two words of the caller.
#[cfg(feature = "fit")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_fit_ask(fit: usize, out: *mut usize) -> u32 {
    // SAFETY: the buffer is the caller's, as documented
    unsafe { answer(fit_ask(fit), out) }
}

/// [`fit_tell`] of the C ABI, with the buffers of [`petab_evaluate`].
///
/// # Safety
///
/// As [`petab_evaluate`].
#[cfg(feature = "fit")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn petab_fit_tell(
    fit: usize,
    pointer: *const u8,
    len: usize,
    values: *const u8,
    values_len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe {
        answer(
            fit_tell(fit, bytes(pointer, len), bytes(values, values_len)),
            out,
        )
    }
}

/// [`fit_stop`] of the C ABI.
#[cfg(feature = "fit")]
#[unsafe(no_mangle)]
pub extern "C" fn petab_fit_stop(fit: usize) {
    fit_stop(fit);
}

/// [`fit_close`] of the C ABI.
#[cfg(feature = "fit")]
#[unsafe(no_mangle)]
pub extern "C" fn petab_fit_close(fit: usize) {
    fit_close(fit);
}
