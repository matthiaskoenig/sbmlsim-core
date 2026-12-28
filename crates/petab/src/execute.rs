//! The execution of a plan on the engine: its simulations, its evaluation and its fit.
//!
//! The definition of the fit of a plan in `sbmlsim-fit` ([`Plan::definition`]) is pure, so a
//! host of JavaScript which simulates the fit itself (`sbmlsim_fit::Asking`) takes it as well;
//! the rest is the feature `native`.

use std::collections::HashMap;
use std::sync::Arc;

#[cfg(feature = "native")]
use sbmlsim_abi::EngineError;
#[cfg(feature = "native")]
use sbmlsim_abi::{SimulationRequest, SimulationResult};
#[cfg(feature = "native")]
use sbmlsim_batch::{Outcome, PointFailure, Workers};
use sbmlsim_fit::{
    Condition, Curve, Definition, Derived, Form, JacobianChoice, Likelihood, NoiseKind, Parameter,
    Scale, Settings, Term,
};
#[cfg(feature = "native")]
use sbmlsim_fit::{DIFF_STEP, Fit, Problem, Stencil};
#[cfg(feature = "wasm-runtime")]
use sbmlsim_host::Runtime;
#[cfg(feature = "native")]
use sbmlsim_host::{LoadedModel, NativeInstance, PreparedSimulation};
use sbmlsim_sbml::math::{Node, Op};
#[cfg(feature = "native")]
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::PetabError;
use crate::hierarchical::{Hierarchical, InnerPlan};
use crate::likelihood::{NoiseDistribution, PriorKind};
use crate::math::{self, Formula};
#[cfg(feature = "native")]
use crate::plan::Evaluation;
use crate::plan::{Noise, ParameterScale, Plan};

impl PriorKind {
    pub(crate) fn fit_kind(self) -> sbmlsim_fit::PriorKind {
        match self {
            PriorKind::Normal => sbmlsim_fit::PriorKind::Normal,
            PriorKind::LogNormal => sbmlsim_fit::PriorKind::LogNormal,
            PriorKind::Uniform => sbmlsim_fit::PriorKind::Uniform,
            PriorKind::LogUniform => sbmlsim_fit::PriorKind::LogUniform,
            PriorKind::Laplace => sbmlsim_fit::PriorKind::Laplace,
            PriorKind::LogLaplace => sbmlsim_fit::PriorKind::LogLaplace,
            PriorKind::Cauchy => sbmlsim_fit::PriorKind::Cauchy,
            PriorKind::Gamma => sbmlsim_fit::PriorKind::Gamma,
            PriorKind::ChiSquare => sbmlsim_fit::PriorKind::ChiSquare,
            PriorKind::Exponential => sbmlsim_fit::PriorKind::Exponential,
            PriorKind::Rayleigh => sbmlsim_fit::PriorKind::Rayleigh,
        }
    }
}

/// A plan whose models are compiled and loaded into the engine.
#[cfg(feature = "native")]
pub struct Executor {
    plan: Plan,
    models: Vec<Arc<LoadedModel>>,
    workers: Mutex<Option<Arc<Workers>>>,
    // One immutable template per simulation. The host owns the binding of
    // each handle to its loaded model and resolves it once per worker engine.
    prepared: Vec<OnceLock<Option<PreparedSimulation>>>,
}

/// The answer of a fit of a problem.
#[cfg(feature = "native")]
#[derive(Debug, Clone)]
pub struct FitAnswer {
    /// The values of the estimated parameters at the optimum, in the order of
    /// [`Plan::estimated`].
    pub x: Vec<f64>,
    /// The negative log posterior of the optimum, the negative log-likelihood for a problem
    /// without priors: PEtab's objective.
    pub objective: f64,
    /// The fit of `sbmlsim-fit`, whose cost carries the offsets of its rows; the values of
    /// a hierarchical fit are the ones of its outer parameters alone.
    pub fit: Fit,
    /// The ids of the inner parameters of a hierarchical fit, whose values in `x` are their
    /// optimum at the outer ones ([`Executor::fit_hierarchical`]); empty for a fit of every
    /// parameter.
    pub inner_parameters: Vec<String>,
}

#[cfg(feature = "native")]
impl Executor {
    /// Compiles the models of a plan and loads them into the embedded engine.
    ///
    /// # Errors
    ///
    /// A model which does not compile and an engine which cannot be loaded.
    pub fn new(plan: Plan) -> Result<Executor, PetabError> {
        let runtime = sbmlsim_host::NativeRuntime::new(None, sbmlsim_host::ModuleCache::Default)
            .map_err(|err| PetabError::Engine(err.to_string()))?;
        Executor::with_native_runtime(plan, &runtime)
    }

    /// Compiles the models of a plan and loads them into a runtime.
    ///
    /// # Errors
    ///
    /// As [`Executor::new`].
    #[cfg(feature = "wasm-runtime")]
    pub fn with_runtime(plan: Plan, runtime: &Runtime) -> Result<Executor, PetabError> {
        Self::with_loader(plan, |plan, k| {
            let compiled = plan.compile(k)?;
            runtime
                .load(&compiled.wasm, &compiled.description)
                .map_err(|err| PetabError::Engine(err.to_string()))
        })
    }

    /// Load the edited PEtab model documents directly into a native runtime.
    ///
    /// # Errors
    ///
    /// A model which neither the JIT nor the C target (and its compiler) loads.
    pub fn with_native_runtime(
        plan: Plan,
        runtime: &sbmlsim_host::NativeRuntime,
    ) -> Result<Executor, PetabError> {
        Self::with_loader(plan, |plan, k| {
            let model = &plan.models[k];
            runtime
                .load_document_with_parameter_jacobian(
                    &model.document,
                    &[],
                    plan.parameter_jacobian,
                )
                .map_err(|err| {
                    if matches!(
                        err.downcast_ref::<sbmlsim_host::NativeCError>(),
                        Some(sbmlsim_host::NativeCError::Unsupported { .. })
                    ) {
                        PetabError::Unsupported(format!("{}: {err:#}", model.id))
                    } else {
                        PetabError::Compile {
                            model: model.id.clone(),
                            message: format!("{err:#}"),
                        }
                    }
                })
        })
    }

    fn with_loader(
        plan: Plan,
        mut load: impl FnMut(&Plan, usize) -> Result<LoadedModel, PetabError>,
    ) -> Result<Executor, PetabError> {
        let models = (0..plan.models.len())
            .map(|k| load(&plan, k).map(Arc::new))
            .collect::<Result<_, _>>()?;
        Ok(Executor {
            prepared: plan.simulations.iter().map(|_| OnceLock::new()).collect(),
            plan,
            models,
            workers: Mutex::new(None),
        })
    }

    /// The loaded models, in the order of the plan, which a pool of the batch shares.
    pub(crate) fn model_arcs(&self) -> Vec<Arc<LoadedModel>> {
        self.models.clone()
    }

    /// The model artifacts actually used for each model of the plan, in plan order.
    pub fn loaded_models(&self) -> impl Iterator<Item = &LoadedModel> {
        self.models.iter().map(Arc::as_ref)
    }

    /// The plan.
    #[must_use]
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// Simulates every simulation of the plan at the values of the estimated parameters, next
    /// to each other on at most one thread per simulation. The native instances are kept
    /// across evaluations, as in a fit, and reset by each request.
    #[must_use]
    pub fn simulate(&self, x: &[f64]) -> Vec<Result<SimulationResult, String>> {
        self.run_points(std::iter::once(x))
    }

    /// Evaluates the problem at points of the estimated parameters, the simulations of every
    /// point next to each other, as many points at once as fill the threads.
    #[must_use]
    pub fn evaluate_many(&self, points: &[Vec<f64>]) -> Vec<Evaluation> {
        let n = self.plan.simulations.len();
        // a chunk of points is one run of the workers, so the requests of a design of
        // thousands of points are not all in memory at once
        let chunk = (4096 / n.max(1)).max(1);
        let mut evaluations = Vec::with_capacity(points.len());
        for part in points.chunks(chunk) {
            let results = self.run_points(part.iter().map(Vec::as_slice));
            for (x, results) in part.iter().zip(results.chunks(n.max(1))) {
                evaluations.push(self.plan.evaluate(x, results));
            }
        }
        evaluations
    }

    /// Runs requests of the simulations of the plan, the requests of every simulation in its
    /// order once or several times over (of several points), next to each other.
    pub(crate) fn run_requests(
        &self,
        requests: &[SimulationRequest],
    ) -> Vec<Result<SimulationResult, String>> {
        let n = self.plan.simulations.len();
        if requests.is_empty() || n == 0 {
            return Vec::new();
        }
        let workers = match self.workers(requests.len()) {
            Ok(workers) => workers,
            Err(message) => return vec![Err(message.clone()); requests.len()],
        };
        let items: Vec<_> = requests
            .iter()
            .enumerate()
            .map(|(k, request)| (request, &self.plan.simulations[k % n]))
            .collect();
        workers
            .map_at(
                &items,
                |(_, simulation)| simulation.model,
                |instance, (request, _)| instance.simulate(request),
            )
            .into_iter()
            .map(|result| result.map_err(|err| err.to_string()))
            .collect()
    }

    /// Repeated likelihoods change only pre-initialization values. A point
    /// always uses the request's original seed, including in evaluate_many.
    fn run_points<'a>(
        &self,
        points: impl Iterator<Item = &'a [f64]>,
    ) -> Vec<Result<SimulationResult, String>> {
        let items: Vec<_> = points
            .flat_map(|x| {
                (0..self.plan.simulations.len()).map(move |k| (k, self.plan.preinit_values(k, x)))
            })
            .collect();
        self.dispatch(&items, |instance, (k, values)| {
            // Keep the named diagnostic and validation order for nonfinite
            // parameters or derived values. They must not poison the template.
            if values.iter().all(|v| v.is_finite()) {
                let prepared = self.prepared[*k].get_or_init(|| {
                    let request = self.plan.named_request(*k, values);
                    let varying = request
                        .preinit
                        .iter()
                        .map(|(name, _)| name.clone())
                        .collect::<Vec<_>>();
                    instance.prepare(&request, &varying).ok()
                });
                if let Some(prepared) = prepared {
                    return instance.simulate_prepared(prepared, values);
                }
            }
            // If preparation is unavailable use the ordinary validating path.
            instance.simulate(&self.plan.named_request(*k, values))
        })
        .into_iter()
        .map(|result| result.map_err(|err| err.to_string()))
        .collect()
    }

    /// Sensitivity requests can have a different structure from the template.
    fn run_at(&self, items: &[(usize, &SimulationRequest)]) -> Vec<Outcome<SimulationResult>> {
        self.dispatch(items, |instance, (_, request)| instance.simulate(request))
    }

    fn dispatch<T: Sync>(
        &self,
        items: &[(usize, T)],
        simulate: impl Fn(&mut NativeInstance, &(usize, T)) -> Result<SimulationResult, EngineError>
        + Sync,
    ) -> Vec<Outcome<SimulationResult>> {
        if items.is_empty() {
            return Vec::new();
        }
        let workers = match self.workers(items.len()) {
            Ok(workers) => workers,
            Err(message) => {
                return items
                    .iter()
                    .map(|_| Err(PointFailure::Engine(EngineError::Internal(message.clone()))))
                    .collect();
            }
        };
        let model = |(simulation, _): &(usize, T)| self.plan.simulations[*simulation].model;
        if items.len() == 1 {
            workers.map_at_serial(items, model, simulate)
        } else {
            workers.map_at(items, model, simulate)
        }
    }

    /// The workers of a batch of `points` points: a pool of as many threads as the points
    /// fill, up to the threads available to the caller. The pool is kept across batches and
    /// grows, with the instances its threads made, when a larger batch arrives, so a small
    /// first batch (one evaluation) does not limit the batches after it.
    ///
    /// Keeps only successfully created workers, so a temporary failure to start threads can
    /// recover at the next evaluation; a pool which does not grow runs the batch on the
    /// threads it has. No lock is held while a simulation runs.
    fn workers(&self, points: usize) -> Result<Arc<Workers>, String> {
        let available = sbmlsim_batch::thread_count(None).map_err(|err| err.to_string())?;
        // Respect a caller's Rayon pool or environment without starting the global pool
        // just to evaluate a problem with one or two experiments.
        let limit = if rayon::current_thread_index().is_some() {
            rayon::current_num_threads()
        } else {
            std::env::var("RAYON_NUM_THREADS")
                .ok()
                .and_then(|value| value.parse::<usize>().ok())
                .filter(|&threads| threads > 0)
                .unwrap_or(available)
        };
        let threads = points.min(available).min(limit).max(1);
        let mut cached = self.workers.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(workers) = cached.as_mut() {
            if workers.threads() < threads {
                match Arc::get_mut(workers) {
                    // a failure to start the larger pool keeps the one which runs
                    Some(unique) => unique.grow(threads).unwrap_or(()),
                    // a batch of another caller runs on the pool: the larger pool is a new
                    // one, and the old one is dropped with the last batch on it
                    None => {
                        if let Ok(larger) = Workers::of_models(self.models.clone(), threads) {
                            *workers = Arc::new(larger);
                        }
                    }
                }
            }
            return Ok(Arc::clone(workers));
        }
        let workers = Arc::new(
            Workers::of_models(self.models.clone(), threads).map_err(|err| err.to_string())?,
        );
        *cached = Some(Arc::clone(&workers));
        Ok(workers)
    }

    /// Evaluates the problem at the values of the estimated parameters.
    #[must_use]
    pub fn evaluate(&self, x: &[f64]) -> Evaluation {
        let results = self.simulate(x);
        self.plan.evaluate(x, &results)
    }

    /// Evaluates the problem at the values of the estimated parameters with the derivatives of
    /// the simulated values of the measurements in them, out of the forward sensitivities of
    /// the simulations ([`Plan::simulated_sensitivities`]): `n_measurements * n_estimated`
    /// values, row major, exact to the tolerances of the integration.
    ///
    /// A simulation whose sensitivities fail to integrate, or are not finite where its
    /// simulated values are, while its simulation succeeds, takes the central differences of
    /// its simulated values instead, as the jacobian of a fit does
    /// ([`sbmlsim_fit::Problem::linearize`]): its evaluation is the one of its simulation and
    /// [`SensitivityEvaluation::fallbacks`] names it. A simulation which fails without its
    /// sensitivities as well, or refuses them, is a failure of the evaluation, with `NaN`
    /// derivatives.
    ///
    /// # Errors
    ///
    /// As [`Plan::sensitivity_request`].
    pub fn evaluate_sensitivities(&self, x: &[f64]) -> Result<SensitivityEvaluation, PetabError> {
        let (requests, links): (Vec<_>, Vec<_>) = (0..self.plan.simulations.len())
            .map(|simulation| self.plan.sensitivity_request(simulation, x))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .unzip();
        let items: Vec<_> = requests.iter().enumerate().collect();
        let outcomes = self.run_at(&items);
        let mut failed: Vec<usize> = outcomes
            .iter()
            .enumerate()
            .filter(|(_, outcome)| {
                matches!(
                    outcome,
                    Err(PointFailure::Engine(EngineError::Integration { .. }))
                )
            })
            .map(|(simulation, _)| simulation)
            .collect();
        let mut results: Vec<Result<SimulationResult, String>> = outcomes
            .into_iter()
            .map(|result| result.map_err(|err| err.to_string()))
            .collect();
        let mut derivatives = self.plan.simulated_sensitivities(&results, &links);
        let n = x.len();
        for (simulation, result) in results.iter().enumerate() {
            let Ok(table) = result else { continue };
            let simulated = self.plan.simulated_of(simulation, table);
            let measurements = &self.plan.simulations[simulation].measurements;
            if measurements.iter().zip(&simulated).any(|(&k, value)| {
                value.is_finite()
                    && derivatives[k * n..(k + 1) * n]
                        .iter()
                        .any(|d| !d.is_finite())
            }) {
                failed.push(simulation);
            }
        }
        failed.sort_unstable();
        let mut fallbacks = Vec::new();
        for (simulation, fallback) in failed.iter().zip(self.differences(x, &failed)) {
            let Some((table, rows)) = fallback else {
                continue;
            };
            for (at, &k) in self.plan.simulations[*simulation]
                .measurements
                .iter()
                .enumerate()
            {
                derivatives[k * n..(k + 1) * n].copy_from_slice(&rows[at * n..(at + 1) * n]);
            }
            results[*simulation] = Ok(table);
            fallbacks.push(*simulation);
        }
        Ok(SensitivityEvaluation {
            evaluation: self.plan.evaluate(x, &results),
            derivatives,
            fallbacks,
        })
    }

    /// The simulations of `simulations` at the values of the estimated parameters without
    /// their sensitivities, and the derivatives of their simulated values in the estimated
    /// parameters (one row per measurement of a simulation, in its order) out of the central
    /// differences of a fit ([`sbmlsim_fit::JacobianChoice::CentralDifferences`]): over a step
    /// of [`DIFF_STEP`] of the search space ([`Plan::search_space`]), one-sided where the
    /// central difference would cross a bound, and a forward difference where one of its two
    /// points fails. `None` for a simulation which fails at the point, or at both points of a
    /// difference.
    fn differences(
        &self,
        x: &[f64],
        simulations: &[usize],
    ) -> Vec<Option<(SimulationResult, Vec<f64>)>> {
        if simulations.is_empty() {
            return Vec::new();
        }
        let space = self.plan.search_space();
        let u = space.to_search(x);
        let stencils: Vec<Stencil> = (0..x.len())
            .map(|k| {
                let step = DIFF_STEP * u[k].abs().max(1.0);
                let lower = space.scales[k].to_search(space.lower[k]);
                let upper = space.scales[k].to_search(space.upper[k]);
                if u[k] - step >= lower && u[k] + step <= upper {
                    Stencil::Central(step)
                } else if u[k] + 2.0 * step <= upper {
                    Stencil::OneSided(step)
                } else {
                    Stencil::OneSided(-step)
                }
            })
            .collect();
        // the points of the differences move one parameter each, the others stay at `x`
        let points: Vec<Vec<f64>> = stencils
            .iter()
            .enumerate()
            .flat_map(|(k, stencil)| stencil.shifts().into_iter().map(move |shift| (k, shift)))
            .map(|(k, shift)| {
                let mut point = x.to_vec();
                point[k] = space.scales[k].to_model(u[k] + shift);
                point
            })
            .collect();
        let requests: Vec<(usize, SimulationRequest)> = simulations
            .iter()
            .flat_map(|&simulation| {
                std::iter::once(x)
                    .chain(points.iter().map(Vec::as_slice))
                    .map(move |point| (simulation, self.plan.request(simulation, point)))
            })
            .collect();
        let items: Vec<_> = requests
            .iter()
            .map(|(simulation, request)| (*simulation, request))
            .collect();
        let outcomes = self.run_at(&items);
        let n = x.len();
        outcomes
            .chunks(points.len() + 1)
            .zip(simulations)
            .map(|(outcomes, &simulation)| {
                let Ok(table) = &outcomes[0] else {
                    return None;
                };
                let at = self.plan.simulated_of(simulation, table);
                let moved: Vec<Option<Vec<f64>>> = outcomes[1..]
                    .iter()
                    .map(|outcome| {
                        outcome
                            .as_ref()
                            .ok()
                            .map(|table| self.plan.simulated_of(simulation, table))
                    })
                    .collect();
                let mut rows = vec![0.0; at.len() * n];
                let mut first = 0;
                let mut values = Vec::with_capacity(2);
                for (k, stencil) in stencils.iter().enumerate() {
                    let moved = &moved[first..first + stencil.shifts().len()];
                    first += moved.len();
                    let (stencil, moved): (Stencil, Vec<&Vec<f64>>) = match (*stencil, moved) {
                        (Stencil::Central(h), [Some(above), None]) => {
                            (Stencil::Forward(h), vec![above])
                        }
                        (Stencil::Central(h), [None, Some(below)]) => {
                            (Stencil::Forward(-h), vec![below])
                        }
                        (stencil, moved) => (
                            stencil,
                            moved.iter().map(Option::as_ref).collect::<Option<_>>()?,
                        ),
                    };
                    // the difference is in the search space, the derivative in the value
                    let chain = 1.0 / space.scales[k].derivative(u[k]);
                    for (row, value) in at.iter().enumerate() {
                        values.clear();
                        values.extend(moved.iter().map(|point| point[row]));
                        rows[row * n + k] = stencil.quotient(*value, &values) * chain;
                    }
                }
                Some((table.clone(), rows))
            })
            .collect()
    }

    /// The definition of the fit of the problem, [`Plan::definition`].
    ///
    /// # Errors
    ///
    /// As [`Plan::definition`].
    pub fn definition(&self, start: &[f64]) -> Result<Definition, PetabError> {
        self.plan.definition(start)
    }
}

/// The evaluation of a problem with the derivatives of its simulated values in the estimated
/// parameters, of [`Executor::evaluate_sensitivities`].
#[cfg(feature = "native")]
#[derive(Debug, Clone)]
pub struct SensitivityEvaluation {
    /// The evaluation at the point.
    pub evaluation: Evaluation,
    /// The derivatives of the simulated values of the measurements (in the order of the
    /// measurement table) in the estimated parameters (in the order of [`Plan::estimated`]),
    /// `n_measurements * n_estimated` values, row major, `NaN` in the rows of a failed
    /// simulation.
    pub derivatives: Vec<f64>,
    /// The simulations, by their index, whose sensitivities failed to integrate, or were not
    /// finite, where their simulation succeeded: their derivatives are the central
    /// differences of their simulated values.
    pub fallbacks: Vec<usize>,
}

/// The space a fit and a sampling search the estimated parameters of a plan in, in their
/// order: the box of a parameter is its bounds within the support of its prior, outside which
/// the posterior is zero, and its scale the one of the extension `sbmlsim`, else `log10` for a
/// box of positive finite bounds, else the linear scale.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchSpace {
    /// The ids of the parameters in the problem.
    pub ids: Vec<String>,
    /// Their scales.
    pub scales: Vec<Scale>,
    /// The bounds of their boxes, in the units of the model.
    pub lower: Vec<f64>,
    pub upper: Vec<f64>,
}

impl SearchSpace {
    /// A point of the space of the values of the parameters: the logarithms of the ones of a
    /// logarithmic scale, of the functions of libm, the same bits on every target.
    #[must_use]
    pub fn to_search(&self, values: &[f64]) -> Vec<f64> {
        values
            .iter()
            .zip(&self.scales)
            .map(|(&value, scale)| match scale {
                Scale::Lin => value,
                Scale::Log => libm::log(value),
                Scale::Log10 => libm::log10(value),
            })
            .collect()
    }

    /// The values of the parameters of a point of the space, of the functions of libm.
    #[must_use]
    pub fn to_model(&self, x: &[f64]) -> Vec<f64> {
        x.iter()
            .zip(&self.scales)
            .map(|(&value, &scale)| model_value(scale, value))
            .collect()
    }
}

/// The value of a parameter of its point `value` of a scale, of the functions of libm.
pub(crate) fn model_value(scale: Scale, value: f64) -> f64 {
    match scale {
        Scale::Lin => value,
        Scale::Log => libm::exp(value),
        Scale::Log10 => libm::pow(10.0, value),
    }
}

impl Plan {
    /// The space the fit and a sampling search the estimated parameters in.
    #[must_use]
    pub fn search_space(&self) -> SearchSpace {
        let estimated = self.estimated();
        let mut space = SearchSpace {
            ids: Vec::with_capacity(estimated.len()),
            scales: Vec::with_capacity(estimated.len()),
            lower: Vec::with_capacity(estimated.len()),
            upper: Vec::with_capacity(estimated.len()),
        };
        for &k in &estimated {
            let parameter = &self.parameters[k];
            let (lower, upper) = match &parameter.prior {
                Some(prior) => {
                    let (low, high) = prior.support();
                    (parameter.lower.max(low), parameter.upper.min(high))
                }
                None => (parameter.lower, parameter.upper),
            };
            let scale = match parameter.scale {
                Some(ParameterScale::Linear) => Scale::Lin,
                Some(ParameterScale::Log) => Scale::Log,
                Some(ParameterScale::Log10) => Scale::Log10,
                None if lower > 0.0 && upper.is_finite() => Scale::Log10,
                None => Scale::Lin,
            };
            space.ids.push(parameter.id.clone());
            space.scales.push(scale);
            space.lower.push(lower);
            space.upper.push(upper);
        }
        space
    }
}

impl Plan {
    /// The definition of the fit of the problem in `sbmlsim-fit`, starting at the values of
    /// the estimated parameters `start`, see [`Executor::problem`].
    ///
    /// # Errors
    ///
    /// What the fit of the engine cannot carry: a prior whose density is not bounded between
    /// the bounds of its parameter, so that the posterior has no largest value (a gamma prior
    /// of a shape below one, a chi-squared prior of fewer than two degrees of freedom and a
    /// log-Laplace prior of a scale above one, at a lower bound of zero, e.g. the
    /// `log-laplace(3, 5)` of the cases 0024 and 0025 of the test suite).
    pub fn definition(&self, start: &[f64]) -> Result<Definition, PetabError> {
        Ok(self.definition_with(start, None)?.0)
    }

    /// The definition of the hierarchical fit of the problem in `sbmlsim-fit` and its inner
    /// problem, starting at the values of the estimated parameters `start` (every estimated
    /// parameter, the inner ones whose values the fit does not read among them), see
    /// [`crate::hierarchical`].
    ///
    /// The parameters of the definition are the estimated parameters which are no inner
    /// parameters, in their order. The measurements of an inner parameter are the curves of
    /// least squares of their simulated value `y` and of their noise of a column (the column of
    /// `y` again for a noise which is none), which the inner problem profiles into the two rows
    /// of their likelihood at the optimum of the inner parameters
    /// ([`sbmlsim_fit::Problem::with_inner`]): the residuals of the fit are the ones of
    /// [`Plan::definition`] at that optimum, and its cost carries [`Plan::cost_offset`] on top
    /// of the negative log posterior there, as the one of [`Plan::definition`] does.
    ///
    /// # Errors
    ///
    /// A problem which marks no inner parameter, one whose hierarchical fit is refused (see
    /// [`crate::Hierarchical::Refused`]), an inner parameter without a measurement which is
    /// data of the likelihood, and the refusals of [`Plan::definition`].
    pub fn hierarchical_definition(
        &self,
        start: &[f64],
    ) -> Result<(Definition, sbmlsim_fit::Inner), PetabError> {
        let inner = self.inner_plan()?;
        let (definition, profiled) = self.definition_with(start, Some(inner))?;
        Ok((
            definition,
            profiled.expect("the inner problem of an inner plan"),
        ))
    }

    /// The inner parameters of a hierarchical fit of the plan.
    ///
    /// # Errors
    ///
    /// A problem which marks no inner parameter, or whose hierarchical fit is refused.
    pub fn inner_plan(&self) -> Result<&InnerPlan, PetabError> {
        match &self.hierarchical {
            Hierarchical::Ready(inner) => Ok(inner),
            Hierarchical::None => Err(PetabError::Unsupported(
                "hierarchical optimization of a problem which marks no estimated parameter as \
                 an offset, a scaling or a sigma (the column parameterType of the parameter \
                 table, or parameters.<id>.parameter_type of the extension sbmlsim)"
                    .to_string(),
            )),
            Hierarchical::Refused(message) => Err(PetabError::Unsupported(format!(
                "hierarchical optimization: {message}"
            ))),
        }
    }

    /// The values of every estimated parameter, in the order of [`Plan::estimated`], from the
    /// values of the parameters of a hierarchical fit (the estimated parameters which are no
    /// inner parameters, in their order) and of the inner parameters (in the order of
    /// [`InnerPlan::parameters`]).
    ///
    /// # Errors
    ///
    /// A plan of no hierarchical fit, and values which are not one per parameter.
    pub fn hierarchical_point(&self, outer: &[f64], inner: &[f64]) -> Result<Vec<f64>, PetabError> {
        let plan = self.inner_plan()?;
        let estimated = self.estimated();
        if inner.len() != plan.parameters.len() || outer.len() + inner.len() != estimated.len() {
            return Err(PetabError::Invalid(format!(
                "a hierarchical fit has {} parameters and {} inner parameters, not {} and {}",
                estimated.len() - plan.parameters.len(),
                plan.parameters.len(),
                outer.len(),
                inner.len()
            )));
        }
        let mut outer = outer.iter();
        Ok(estimated
            .iter()
            .map(
                |k| match plan.parameters.iter().position(|(at, _)| at == k) {
                    Some(position) => inner[position],
                    None => *outer.next().expect("one value per parameter"),
                },
            )
            .collect())
    }

    /// The definition of [`Plan::definition`] and, with the inner parameters of a hierarchical
    /// fit, of [`Plan::hierarchical_definition`].
    #[allow(clippy::too_many_lines)]
    fn definition_with(
        &self,
        start: &[f64],
        inner: Option<&InnerPlan>,
    ) -> Result<(Definition, Option<sbmlsim_fit::Inner>), PetabError> {
        let plan = self;
        let is_inner =
            |k: usize| inner.is_some_and(|inner| inner.parameters.iter().any(|(at, _)| *at == k));
        let full = plan.estimated();
        let values = plan.values(start);
        // the parameters of the fit: the estimated ones, but the inner ones of a hierarchical
        // fit, which its inner problem solves
        let estimated: Vec<usize> = full.iter().copied().filter(|&k| !is_inner(k)).collect();
        let start: Vec<f64> = estimated.iter().map(|&k| values[k]).collect();
        let position: HashMap<usize, usize> = estimated
            .iter()
            .enumerate()
            .map(|(k, &parameter)| (parameter, k))
            .collect();
        let gap = |message: String| PetabError::Unsupported(format!("in a fit: {message}"));

        // the search space of the parameters of the fit, the inner ones left out
        let mut space = plan.search_space();
        let kept: Vec<bool> = full.iter().map(|&k| !is_inner(k)).collect();
        retain_kept(&mut space.ids, &kept);
        retain_kept(&mut space.scales, &kept);
        retain_kept(&mut space.lower, &kept);
        retain_kept(&mut space.upper, &kept);
        let boxes: Vec<(f64, f64)> = space
            .lower
            .iter()
            .copied()
            .zip(space.upper.iter().copied())
            .collect();
        let parameters = estimated
            .iter()
            .zip(&start)
            .enumerate()
            .map(|(position, (&k, &value))| {
                let (lower, upper) = boxes[position];
                Parameter {
                    id: plan.parameters[k].target.clone(),
                    start: value.max(lower).min(upper),
                    lower,
                    upper,
                    scale: space.scales[position],
                }
            })
            .collect();

        let mut conditions = Vec::with_capacity(plan.simulations.len());
        for simulation in &plan.simulations {
            let mut request = simulation.request.clone();
            request.preinit = plan
                .parameters
                .iter()
                .zip(&values)
                .filter(|(parameter, _)| !parameter.estimate)
                .map(|(parameter, value)| (parameter.target.clone(), *value))
                .collect();
            let mut derived = Vec::new();
            for initial in &simulation.initial {
                let reads_estimated = initial
                    .parameters
                    .iter()
                    .any(|k| plan.parameters[*k].estimate);
                if !reads_estimated {
                    let read: Vec<f64> = initial.parameters.iter().map(|&k| values[k]).collect();
                    request.preinit.push((
                        initial.target.clone(),
                        initial.formula.evaluate(&read, request.start),
                    ));
                    continue;
                }
                let estimated_of = |symbol: &str| {
                    plan.parameters
                        .iter()
                        .position(|p| p.target == symbol)
                        .and_then(|k| position.get(&k).copied())
                };
                let fixed_of = |symbol: &str| {
                    plan.parameters
                        .iter()
                        .position(|p| p.target == symbol)
                        .map_or(f64::NAN, |k| values[k])
                };
                // a linear form is exact and needs nothing of the plan, every other value is
                // its formula, evaluated where the optimizer is
                derived.push(match linear_form(&initial.node, &estimated_of, &fixed_of) {
                    Some((constant, terms)) => Derived {
                        target: initial.target.clone(),
                        constant,
                        terms: terms
                            .into_iter()
                            .map(|(parameter, factor)| Term { parameter, factor })
                            .collect(),
                        form: None,
                    },
                    None => Derived {
                        target: initial.target.clone(),
                        constant: 0.0,
                        terms: Vec::new(),
                        form: Some(Arc::new(
                            InitialForm::new(
                                &initial.formula,
                                initial
                                    .parameters
                                    .iter()
                                    .map(|k| match position.get(k) {
                                        Some(at) => Read::Estimated(*at),
                                        None => Read::Fixed(values[*k]),
                                    })
                                    .collect(),
                                request.start,
                            )
                            .map_err(|message| {
                                gap(format!(
                                    "the value of '{}' of a first period has no derivative \
                                         in the estimated parameters: {message}",
                                    initial.target
                                ))
                            })?,
                        )),
                    },
                });
            }
            conditions.push(Condition {
                request,
                model: Some(plan.models[simulation.model].id.clone()),
                derived,
                pinned: Vec::new(),
                host: Vec::new(),
            });
        }

        // a curve per column, noise and distribution of the measurements of a simulation
        let mut curves: Vec<Curve> = Vec::new();
        let mut curve_of: HashMap<(usize, String, Option<String>, NoiseDistribution), usize> =
            HashMap::new();
        // the curves of least squares of the columns of the inner problem: of the simulated
        // values, by their simulation and column, and of the noise of the inner measurements,
        // by their simulation and column, the rows of whose scales they carry
        let mut raw_of: HashMap<(bool, usize, String), usize> = HashMap::new();
        let mut inner_measurements = Vec::new();
        for (k, m) in plan
            .measurements
            .iter()
            .enumerate()
            .filter(|(_, m)| m.enters)
        {
            if let Some(of) = inner.and_then(|inner| inner.measurements[k].as_ref()) {
                let noise_column = match (&m.noise, of.sigma) {
                    (Noise::Column(column), None) => Some(column.clone()),
                    _ => None,
                };
                let data = raw_point(
                    &mut curves,
                    &mut raw_of,
                    (false, m.simulation, of.column.clone()),
                    m,
                );
                let scale = raw_point(
                    &mut curves,
                    &mut raw_of,
                    (
                        true,
                        m.simulation,
                        noise_column.clone().unwrap_or_else(|| of.column.clone()),
                    ),
                    m,
                );
                let selections = &mut conditions[m.simulation].request.selections;
                for column in [Some(&of.column), noise_column.as_ref()]
                    .into_iter()
                    .flatten()
                {
                    if !selections.contains(column) {
                        selections.push(column.clone());
                    }
                }
                inner_measurements.push(sbmlsim_fit::InnerMeasurement {
                    data,
                    scale,
                    value: m.value,
                    constant: of.constant,
                    offset: of.offset,
                    scaling: of.scaling,
                    noise: match (of.sigma, &m.noise) {
                        (Some(at), _) => sbmlsim_fit::InnerNoise::Parameter(at),
                        (None, Noise::Number(value)) => sbmlsim_fit::InnerNoise::Number(*value),
                        (None, Noise::Column(_)) => sbmlsim_fit::InnerNoise::Column,
                    },
                });
                continue;
            }
            let column = m.log_column.clone().unwrap_or_else(|| m.column.clone());
            let noise_column = match &m.noise {
                Noise::Column(column) => Some(column.clone()),
                Noise::Number(_) => None,
            };
            let key = (
                m.simulation,
                column.clone(),
                noise_column.clone(),
                m.distribution,
            );
            let at = *curve_of.entry(key).or_insert_with(|| {
                curves.push(Curve {
                    condition: m.simulation,
                    column,
                    times: Vec::new(),
                    values: Vec::new(),
                    noise: noise_column.is_none().then(Vec::new),
                    weight: 1.0,
                    negated: false,
                    after_change: Some(Vec::new()),
                    likelihood: Some(Likelihood {
                        distribution: noise_kind(m.distribution),
                        noise_column,
                    }),
                    reduction: None,
                    baseline: false,
                    skip: Vec::new(),
                    dimension: None,
                });
                curves.len() - 1
            });
            let curve = &mut curves[at];
            curve.times.push(m.time);
            curve.values.push(if m.distribution.logarithmic() {
                libm::log(m.value)
            } else {
                m.value
            });
            if let (Some(noise), Noise::Number(value)) = (curve.noise.as_mut(), &m.noise) {
                noise.push(*value);
            }
            if let Some(after) = curve.after_change.as_mut() {
                after.push(m.after);
            }
        }

        let profiled = match inner {
            None => None,
            Some(inner) => {
                let parameters = inner
                    .parameters
                    .iter()
                    .enumerate()
                    .map(|(at, &(k, kind))| {
                        let parameter = &plan.parameters[k];
                        let measured =
                            inner_measurements
                                .iter()
                                .any(|m: &sbmlsim_fit::InnerMeasurement| {
                                    m.offset == Some(at)
                                        || m.scaling == Some(at)
                                        || m.noise == sbmlsim_fit::InnerNoise::Parameter(at)
                                });
                        if !measured {
                            return Err(PetabError::Unsupported(format!(
                                "hierarchical optimization: the {} '{}' has no measurement which \
                                 is data of the likelihood",
                                kind.name(),
                                parameter.id
                            )));
                        }
                        Ok(sbmlsim_fit::InnerParameter {
                            id: parameter.id.clone(),
                            kind,
                            lower: parameter.lower,
                            upper: parameter.upper,
                        })
                    })
                    .collect::<Result<Vec<_>, PetabError>>()?;
                Some(sbmlsim_fit::Inner {
                    parameters,
                    measurements: inner_measurements,
                })
            }
        };

        let mut priors = Vec::new();
        for (position, (&k, &(lower, upper))) in estimated.iter().zip(&boxes).enumerate() {
            let parameter = &plan.parameters[k];
            let Some(prior) = &parameter.prior else {
                continue;
            };
            let kind = prior.kind.fit_kind();
            priors.push(sbmlsim_fit::Prior {
                parameter: position,
                kind,
                parameters: prior.parameters.clone(),
                offset: prior_offset(prior, lower, upper).ok_or_else(|| {
                    gap(format!(
                        "the {} prior of '{}' has a density which is not bounded between \
                         {lower} and {upper}, so the posterior has no largest value and a fit \
                         no optimum",
                        prior.kind.name(),
                        parameter.id
                    ))
                })?,
                // the mass of the prior between the bounds of the parameter, which is its mass
                // in the box of its support as well
                normalizer: prior.log_mass,
                lower,
                upper,
            });
        }

        Ok((
            Definition {
                parameters,
                conditions,
                curves,
                jacobian: JacobianChoice::Auto,
                priors,
                prior_correlation: None,
                loss: None,
            },
            profiled,
        ))
    }
}

/// Keeps the values of the parameters which `kept` flags, one flag per value.
fn retain_kept<T>(values: &mut Vec<T>, kept: &[bool]) {
    let mut flags = kept.iter();
    values.retain(|_| *flags.next().expect("one flag per value"));
}

/// Adds a point of a measurement to the curve of least squares of a column of the inner
/// problem (`(scale, simulation, column)`), which reads the column itself: values of zero, a
/// noise of one and a weight of one. Gives the curve and the point.
fn raw_point(
    curves: &mut Vec<Curve>,
    raw_of: &mut HashMap<(bool, usize, String), usize>,
    key: (bool, usize, String),
    m: &crate::PlannedMeasurement,
) -> (usize, usize) {
    let column = key.2.clone();
    let at = *raw_of.entry(key).or_insert_with(|| {
        curves.push(Curve {
            condition: m.simulation,
            column,
            times: Vec::new(),
            values: Vec::new(),
            noise: None,
            weight: 1.0,
            negated: false,
            after_change: Some(Vec::new()),
            likelihood: None,
            reduction: None,
            baseline: false,
            skip: Vec::new(),
            dimension: None,
        });
        curves.len() - 1
    });
    let curve = &mut curves[at];
    curve.times.push(m.time);
    curve.values.push(0.0);
    if let Some(after) = curve.after_change.as_mut() {
        after.push(m.after);
    }
    (at, curve.values.len() - 1)
}

#[cfg(feature = "native")]
impl Executor {
    /// The problem of `sbmlsim-fit` of the problem, whose optimizers fit its estimated
    /// parameters, starting at their nominal values.
    ///
    /// Every measurement is a curve of a likelihood, so half the sum of the squares of the
    /// residuals of the problem is the negative log posterior of PEtab plus a constant of the
    /// data and the priors, [`Executor::cost_offset`].
    ///
    /// A parameter is searched between its bounds, within the support of its prior, outside
    /// which its posterior is zero (a uniform prior narrower than the bounds), and a bound may
    /// be infinite. It is searched on the scale of the extension `sbmlsim`
    /// ([`crate::PlanParameter::scale`]), else on the scale `log10` when the bounds of its box
    /// are positive and finite and on the linear scale otherwise.
    ///
    /// # Errors
    ///
    /// As [`Executor::definition`], and the refusals of the fit of the engine, e.g. an
    /// estimated parameter without a nominal value, where the fit starts, or a logarithmic
    /// scale of the extension of a parameter whose lower bound is negative.
    pub fn problem(&self, threads: usize) -> Result<Problem, PetabError> {
        self.problem_of(self.plan.definition(&self.plan.nominal())?, threads)
    }

    /// The problem of `sbmlsim-fit` of a definition of [`Executor::definition`] which a caller
    /// changed, e.g. its start or the jacobian it takes, on the models of the plan.
    ///
    /// # Errors
    ///
    /// The refusals of the fit of the engine.
    pub fn problem_of(
        &self,
        definition: Definition,
        threads: usize,
    ) -> Result<Problem, PetabError> {
        let models = self
            .plan
            .models
            .iter()
            .zip(&self.models)
            .map(|(model, loaded)| (model.id.clone(), Arc::clone(loaded)))
            .collect();
        Problem::of_models(definition, models, threads)
            .map_err(|err| PetabError::Engine(err.to_string()))
    }

    /// The offset of the cost of [`Executor::problem`], [`Plan::cost_offset`].
    ///
    /// # Errors
    ///
    /// As [`Plan::definition`].
    pub fn cost_offset(&self) -> Result<f64, PetabError> {
        self.plan.cost_offset()
    }
}

impl Plan {
    /// What the cost of [`Executor::problem`] carries on top of the negative log posterior:
    /// the offsets of the rows of the scale of every measurement and of every prior, and the
    /// log density of the uniform priors PEtab gives a parameter without one when another
    /// parameter has one, which no row carries.
    ///
    /// The uniform prior of a parameter whose bounds are not finite has no density, so PEtab's
    /// log posterior of such a problem is `-inf` everywhere: its constant is left out, and the
    /// objective of a fit is the negative log posterior of the other priors and the data, the
    /// improper flat prior being a density of one.
    ///
    /// # Errors
    ///
    /// As [`Plan::definition`].
    pub fn cost_offset(&self) -> Result<f64, PetabError> {
        let definition = self.definition(&self.nominal())?;
        let mut offset = 0.0;
        for curve in &definition.curves {
            let log = curve.likelihood.as_ref().is_some_and(|l| {
                matches!(l.distribution, NoiseKind::LogNormal | NoiseKind::LogLaplace)
            });
            for value in &curve.values {
                offset += 0.5
                    * (sbmlsim_fit::LIKELIHOOD_OFFSET
                        + if log { (-2.0 * value).max(0.0) } else { 0.0 });
            }
        }
        for prior in &definition.priors {
            offset += 0.5 * prior.offset;
        }
        let estimated = self.estimated();
        if estimated
            .iter()
            .any(|&k| self.parameters[k].prior.is_some())
        {
            for &k in &estimated {
                let parameter = &self.parameters[k];
                if parameter.prior.is_none() && (parameter.upper - parameter.lower).is_finite() {
                    // the cost lacks the negative log density of the uniform prior
                    offset -= libm::log(parameter.upper - parameter.lower);
                }
            }
        }
        Ok(offset)
    }

    /// The tolerance a fit of the plan tests its scaled gradient, its step and the change of
    /// its cost at when its settings give none: the relative tolerance of the integrator of
    /// its simulations, at least `1e-8`, as sbmlsim's `default_tolerance` gives its fits and
    /// the points of its profiles.
    ///
    /// A simulation is exact only to the relative tolerance of its integrator, so the cost of
    /// a fit has a noise of about that size: a fit which tests neither its step nor the change
    /// of its cost spends its last iterations chasing that noise instead of ending at a
    /// tolerance, and a tolerance below `1e-8`, the
    /// `ftol`, `xtol` and `gtol` of `scipy.optimize.least_squares`, only adds such steps.
    #[must_use]
    pub fn fit_tolerance(&self) -> f64 {
        self.simulations
            .iter()
            .map(|simulation| simulation.request.settings.relative_tolerance)
            .fold(FIT_TOLERANCE_FLOOR, f64::max)
    }

    /// The settings of a fit of the plan: `settings`, with [`Plan::fit_tolerance`] for each of
    /// `gradient_tolerance`, `step_tolerance` and `cost_tolerance` they do not give and its
    /// optimizer reads ([`sbmlsim_fit::METHODS`]).
    ///
    /// Every fit of a plan takes them: [`Executor::fit`] (the command line and python) and the
    /// fit a host of JavaScript drives ask/tell (`compiler.wasm`).
    #[must_use]
    pub fn fit_settings(&self, settings: &Settings) -> Settings {
        let tolerance = self.fit_tolerance();
        let reads = settings.algorithm.method().settings;
        let mut settings = settings.clone();
        for (field, value) in [
            ("gradient_tolerance", &mut settings.gradient_tolerance),
            ("step_tolerance", &mut settings.step_tolerance),
            ("cost_tolerance", &mut settings.cost_tolerance),
        ] {
            // an optimizer without such a test would refuse it
            if reads.contains(&field) {
                value.get_or_insert(tolerance);
            }
        }
        settings
    }
}

/// The floor of [`Plan::fit_tolerance`], the `ftol`, `xtol` and `gtol` of
/// `scipy.optimize.least_squares` (`LEAST_SQUARES_TOLERANCE` of sbmlsim).
const FIT_TOLERANCE_FLOOR: f64 = 1e-8;

#[cfg(feature = "native")]
impl Executor {
    /// Fits the estimated parameters with an optimizer of `sbmlsim-fit` from their nominal
    /// values, with the tolerances of [`Plan::fit_settings`] where `settings` gives none.
    ///
    /// # Errors
    ///
    /// As [`Executor::problem`], and a failure of the optimizer.
    pub fn fit(&self, settings: &Settings, threads: usize) -> Result<FitAnswer, PetabError> {
        let problem = self.problem(threads)?;
        let offset = self.plan.cost_offset()?;
        let fit = problem
            .optimize(&self.plan.fit_settings(settings))
            .map_err(|err| PetabError::Engine(err.to_string()))?;
        Ok(FitAnswer {
            x: fit.values.clone(),
            objective: fit.cost - offset,
            fit,
            inner_parameters: Vec::new(),
        })
    }

    /// The problem of `sbmlsim-fit` of the hierarchical fit of the problem, starting at the
    /// values of the estimated parameters `start`, with the jacobian of `jacobian`: the
    /// definition of [`Plan::hierarchical_definition`] with its inner problem.
    ///
    /// # Errors
    ///
    /// As [`Plan::hierarchical_definition`] and [`Executor::problem_of`].
    pub fn hierarchical_problem(
        &self,
        start: &[f64],
        jacobian: JacobianChoice,
        threads: usize,
    ) -> Result<Problem, PetabError> {
        let (mut definition, inner) = self.plan.hierarchical_definition(start)?;
        definition.jacobian = jacobian;
        self.problem_of(definition, threads)?
            .with_inner(inner)
            .map_err(|err| PetabError::Engine(err.to_string()))
    }

    /// Fits the problem hierarchically from the nominal values of its parameters: the offsets,
    /// scalings and sigmas it marks are solved in closed form at every evaluation, and the
    /// optimizer searches the other estimated parameters, see [`crate::hierarchical`]. The
    /// answer is the one of [`Executor::fit`]: `x` every estimated parameter, the inner ones at
    /// their optimum at the outer ones of the fit (the ones of the evaluation whose cost the
    /// fit ended at, [`Problem::inner_optimum`]), and `objective` PEtab's objective there.
    ///
    /// # Errors
    ///
    /// As [`Executor::hierarchical_problem`], a failure of the optimizer, and an optimum where
    /// a condition of an inner measurement fails to integrate, whose inner parameters have no
    /// optimum.
    pub fn fit_hierarchical(
        &self,
        settings: &Settings,
        threads: usize,
    ) -> Result<FitAnswer, PetabError> {
        let start = self.plan.nominal();
        let problem = self.hierarchical_problem(&start, JacobianChoice::Auto, threads)?;
        let offset = self.plan.cost_offset()?;
        let fit = problem
            .optimize(&self.plan.fit_settings(settings))
            .map_err(|err| PetabError::Engine(err.to_string()))?;
        // the inner parameters of the evaluation of the optimum, which its cost is of; a run
        // which failed keeps them at their start, and an optimum where a condition of an inner
        // measurement fails has none
        let inner = if fit.status == sbmlsim_fit::FAILED_RUN {
            self.plan.inner_start(&start)?
        } else {
            problem.inner_optimum(&fit.x).map_err(|err| {
                PetabError::Engine(format!(
                    "the hierarchical fit ended at {:?}, where {err}",
                    fit.values
                ))
            })?
        };
        Ok(FitAnswer {
            x: self.plan.hierarchical_point(&fit.values, &inner)?,
            objective: fit.cost - offset,
            fit,
            inner_parameters: problem.inner_ids(),
        })
    }
}

impl Plan {
    /// The values of the inner parameters of a hierarchical fit at a point of every estimated
    /// parameter, each in its bounds: where a run which fails leaves them.
    ///
    /// # Errors
    ///
    /// A plan of no hierarchical fit.
    pub fn inner_start(&self, start: &[f64]) -> Result<Vec<f64>, PetabError> {
        let values = self.values(start);
        Ok(self
            .inner_plan()?
            .parameters
            .iter()
            .map(|&(k, kind)| {
                let parameter = &self.parameters[k];
                let value = if values[k].is_finite() {
                    values[k]
                } else {
                    // the value which says nothing, pyPESTO's `DUMMY_INNER_VALUE`
                    match kind {
                        sbmlsim_fit::InnerKind::Offset => 0.0,
                        _ => 1.0,
                    }
                };
                value.max(parameter.lower).min(parameter.upper)
            })
            .collect())
    }
}

/// The kind of the likelihood of `sbmlsim-fit` of a noise distribution.
fn noise_kind(distribution: NoiseDistribution) -> NoiseKind {
    match distribution {
        NoiseDistribution::Normal => NoiseKind::Normal,
        NoiseDistribution::LogNormal => NoiseKind::LogNormal,
        NoiseDistribution::Laplace => NoiseKind::Laplace,
        NoiseDistribution::LogLaplace => NoiseKind::LogLaplace,
    }
}

/// The offset of the row of a prior: twice its largest truncated log density in the box
/// `[lower, upper]` it is searched in, so the row is real wherever the parameter goes.
///
/// Every kind is unimodal, so the largest density is at its mode, or at the bound of the box
/// next to it; `None` for a density which is not bounded in the box: at a lower bound of zero,
/// the density of a gamma kind of a shape below one, of a chi-squared kind of fewer than two
/// degrees of freedom and of a log-Laplace kind of a scale above one grows without a bound
/// (`x^(1/b - 1)` of the log-Laplace one), so the posterior has no largest value and a fit no
/// optimum.
fn prior_offset(prior: &crate::Prior, lower: f64, upper: f64) -> Option<f64> {
    let p = &prior.parameters;
    let unbounded = lower <= 0.0
        && match prior.kind {
            PriorKind::Gamma => p[0] < 1.0,
            PriorKind::ChiSquare => p[0] < 2.0,
            PriorKind::LogLaplace => p[1] > 1.0,
            _ => false,
        };
    if unbounded {
        return None;
    }
    let mode = match prior.kind {
        PriorKind::Normal | PriorKind::Laplace | PriorKind::Cauchy => p[0],
        PriorKind::LogNormal => libm::exp(p[0] - p[1] * p[1]),
        PriorKind::LogLaplace => libm::exp(p[0]),
        PriorKind::Gamma => ((p[0] - 1.0) * p[1]).max(0.0),
        PriorKind::ChiSquare => (p[0] - 2.0).max(0.0),
        PriorKind::Rayleigh => p[0],
        PriorKind::Exponential | PriorKind::Uniform | PriorKind::LogUniform => lower,
    };
    let candidates = [lower, upper, mode.max(lower).min(upper)];
    let largest = candidates
        .into_iter()
        .filter(|x| x.is_finite())
        .map(|x| prior.log_density(x))
        .filter(|density| !density.is_nan())
        .fold(f64::NEG_INFINITY, f64::max);
    largest.is_finite().then_some(2.0 * largest)
}

/// What a symbol of the formula of a value of a first period reads.
#[derive(Debug, Clone, Copy)]
enum Read {
    /// The estimated parameter of this position in the fit.
    Estimated(usize),
    /// A parameter which is not estimated, at its value.
    Fixed(f64),
}

/// A value of a first period which is no linear form of the estimated parameters, e.g. their
/// product, as the [`Form`] of a derived value of the fit: its formula at the values the
/// optimizer is at, which is the number an evaluation of the problem sets, and its partial
/// derivatives, the formulas of the derivatives of its operators, which every function of
/// the math of PEtab has.
#[derive(Debug)]
struct InitialForm {
    /// The formula of the value, over its symbols.
    formula: Formula,
    /// What every symbol of the formula reads.
    reads: Vec<Read>,
    /// The time the formula is evaluated at, the start of the simulation.
    time: f64,
    /// The positions of the estimated parameters the formula reads.
    parameters: Vec<usize>,
    /// The partial derivative of the formula in each of them.
    derivatives: Vec<Formula>,
}

impl InitialForm {
    /// The form of a formula whose symbols read what `reads` says, at a time.
    ///
    /// # Errors
    ///
    /// An operator of the formula which has no derivative, which no function of PEtab is.
    fn new(formula: &Formula, reads: Vec<Read>, time: f64) -> Result<InitialForm, String> {
        let (symbols, parameters): (Vec<usize>, Vec<usize>) = reads
            .iter()
            .enumerate()
            .filter_map(|(symbol, read)| match read {
                Read::Estimated(at) => Some((symbol, *at)),
                Read::Fixed(_) => None,
            })
            .unzip();
        let derivatives = symbols
            .iter()
            .map(|symbol| formula.derivative(*symbol))
            .collect::<Result<_, _>>()?;
        Ok(InitialForm {
            formula: formula.clone(),
            reads,
            time,
            parameters,
            derivatives,
        })
    }

    /// The values of the symbols at the values of the parameters of the fit.
    fn read(&self, parameters: &[f64]) -> Vec<f64> {
        self.reads
            .iter()
            .map(|read| match read {
                Read::Estimated(at) => parameters[*at],
                Read::Fixed(value) => *value,
            })
            .collect()
    }
}

impl Form for InitialForm {
    fn parameters(&self) -> &[usize] {
        &self.parameters
    }

    fn value(&self, parameters: &[f64]) -> f64 {
        self.formula.evaluate(&self.read(parameters), self.time)
    }

    fn gradient(&self, parameters: &[f64]) -> Vec<f64> {
        let read = self.read(parameters);
        self.derivatives
            .iter()
            .map(|derivative| derivative.evaluate(&read, self.time))
            .collect()
    }
}

/// The linear form of an expression in the estimated parameters, `constant + Σ factor * p`:
/// `None` for an expression which is not linear in them.
fn linear_form(
    node: &Node,
    estimated: &dyn Fn(&str) -> Option<usize>,
    fixed: &dyn Fn(&str) -> f64,
) -> Option<(f64, Vec<(usize, f64)>)> {
    let reads_estimated = |node: &Node| {
        math::symbols(node)
            .iter()
            .any(|symbol| estimated(symbol).is_some())
    };
    if !reads_estimated(node) {
        let formula = Formula::new(node).ok()?;
        let read: Vec<f64> = formula.symbols().iter().map(|s| fixed(s)).collect();
        return Some((formula.evaluate(&read, 0.0), Vec::new()));
    }
    let scale = |(constant, terms): (f64, Vec<(usize, f64)>), by: f64| {
        (
            constant * by,
            terms.into_iter().map(|(k, f)| (k, f * by)).collect(),
        )
    };
    let add = |(c1, mut t1): (f64, Vec<(usize, f64)>), (c2, t2): (f64, Vec<(usize, f64)>)| {
        for (k, f) in t2 {
            match t1.iter_mut().find(|(j, _)| *j == k) {
                Some(term) => term.1 += f,
                None => t1.push((k, f)),
            }
        }
        (c1 + c2, t1)
    };
    match node {
        Node::Symbol(symbol) => estimated(symbol).map(|k| (0.0, vec![(k, 1.0)])),
        Node::Apply { op, args } => match (op, args.as_slice()) {
            (Op::Plus, _) => args.iter().try_fold((0.0, Vec::new()), |sum, arg| {
                Some(add(sum, linear_form(arg, estimated, fixed)?))
            }),
            (Op::Minus, [a]) => Some(scale(linear_form(a, estimated, fixed)?, -1.0)),
            (Op::Minus, [a, b]) => Some(add(
                linear_form(a, estimated, fixed)?,
                scale(linear_form(b, estimated, fixed)?, -1.0),
            )),
            (Op::Times, _) => {
                let mut form = (1.0, Vec::new());
                let mut variable = false;
                for arg in args {
                    let factor = linear_form(arg, estimated, fixed)?;
                    if factor.1.is_empty() {
                        form = scale(form, factor.0);
                    } else if variable {
                        return None;
                    } else {
                        variable = true;
                        form = scale(factor, form.0);
                    }
                }
                Some(form)
            }
            (Op::Divide, [a, b]) if !reads_estimated(b) => {
                let (denominator, _) = linear_form(b, estimated, fixed)?;
                Some(scale(linear_form(a, estimated, fixed)?, 1.0 / denominator))
            }
            _ => None,
        },
        _ => None,
    }
}

#[cfg(all(test, feature = "native"))]
mod execution_tests {
    use super::*;
    use crate::{InMemory, Options, PetabProblem};

    fn executor(points: usize) -> Executor {
        let files: InMemory = [
            ("problem.yaml", "format_version: 2.0.0\nparameter_files: [parameters.tsv]\nmodel_files:\n  model: {location: model.xml, language: sbml}\nobservable_files: [observables.tsv]\nmeasurement_files: [measurements.tsv]\n"),
            ("model.xml", r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="model"><listOfParameters><parameter id="k" value="1" constant="true"/></listOfParameters></model></sbml>"#),
            ("parameters.tsv", "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\nk\t0\t10\t1\ttrue\n"),
            ("observables.tsv", "observableId\tobservableFormula\tnoiseFormula\nobs\tk\t1\n"),
            ("measurements.tsv", "observableId\ttime\tmeasurement\nobs\t0\t1\n"),
        ].into_iter().map(|(name, text)| (name.to_string(), text.as_bytes().to_vec())).collect();
        let problem = PetabProblem::read("problem.yaml", &files).unwrap();
        let mut plan = Plan::new(&problem, &Options::default()).unwrap();
        let simulation = plan.simulations[0].clone();
        plan.simulations.resize(points, simulation);
        Executor::new(plan).unwrap()
    }

    #[test]
    fn a_single_experiment_keeps_one_native_instance() {
        let executor = executor(1);
        assert!(executor.workers.lock().unwrap().is_none());
        for value in [1.0, 2.0, 1.0] {
            let evaluation = executor.evaluate(&[value]);
            assert!(evaluation.failures.is_empty(), "{:?}", evaluation.failures);
            assert_eq!(evaluation.simulated, [value]);
        }
        let workers = executor.workers(1).unwrap();
        assert_eq!(workers.threads(), 1);
        assert_eq!(workers.instances_made(), 1);
        assert_eq!(workers.instances_held(), 1);
    }

    #[test]
    fn concurrent_first_use_binds_only_valid_points_and_keeps_one_off_requests_separate() {
        let executor = executor(1);
        let invalid = executor.simulate(&[f64::NAN]);
        assert!(invalid[0].as_ref().unwrap_err().contains("NaN of k"));
        assert!(executor.prepared[0].get().is_none());

        std::thread::scope(|scope| {
            let start = Arc::new(std::sync::Barrier::new(4));
            for k in 1..=4 {
                let (start, executor) = (Arc::clone(&start), &executor);
                scope.spawn(move || {
                    start.wait();
                    let value = f64::from(k);
                    assert_eq!(executor.evaluate(&[value]).simulated, [value]);
                });
            }
        });
        let Some(Some(handle)) = executor.prepared[0].get() else {
            panic!("expected the worker to retain a prepared request");
        };
        assert_eq!(handle.n_values(), 1);
        let request = executor.plan.request(0, &[7.0]);
        let result = executor.run_requests(&[request]);
        assert_eq!(executor.plan.evaluate(&[7.0], &result).simulated, [7.0]);
        assert_eq!(executor.evaluate(&[3.0]).simulated, [3.0]);
    }

    #[test]
    fn evaluations_respect_the_callers_thread_limit() {
        let executor = executor(8);
        let caller = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap();
        assert_eq!(caller.install(|| executor.workers(8).unwrap().threads()), 1);
    }

    #[test]
    fn a_small_first_batch_does_not_limit_the_batches_after_it() {
        let executor = executor(2);
        let evaluation = executor.evaluate(&[1.0]);
        assert!(evaluation.failures.is_empty(), "{:?}", evaluation.failures);
        assert_eq!(executor.workers(1).unwrap().threads(), 2);
        let points: Vec<Vec<f64>> = (0..64).map(|k| vec![f64::from(k) / 8.0]).collect();
        for evaluation in executor.evaluate_many(&points) {
            assert!(evaluation.failures.is_empty(), "{:?}", evaluation.failures);
        }
        let limit = std::env::var("RAYON_NUM_THREADS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(usize::MAX);
        let full = sbmlsim_batch::thread_count(None)
            .unwrap()
            .min(limit)
            .min(128);
        assert_eq!(executor.workers(1).unwrap().threads(), full);
    }

    #[test]
    fn failed_worker_creation_is_retried() {
        let mut executor = executor(1);
        let models = std::mem::take(&mut executor.models);
        assert!(executor.workers(1).is_err());
        assert!(executor.workers.lock().unwrap().is_none());
        executor.models = models;
        assert!(executor.workers(1).is_ok());
    }
}
