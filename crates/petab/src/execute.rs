//! The execution of a plan on the engine: its simulations, its evaluation and its fit.
//!
//! The definition of the fit of a plan in `sbmlsim-fit` ([`Plan::definition`]) is pure, so a
//! host of JavaScript which simulates the fit itself (`sbmlsim_fit::Asking`) takes it as well;
//! the rest is the feature `native`.

use std::collections::HashMap;
use std::sync::Arc;

#[cfg(feature = "native")]
use sbmlsim_abi::{SimulationRequest, SimulationResult};
#[cfg(feature = "native")]
use sbmlsim_batch::Workers;
use sbmlsim_fit::{
    Condition, Curve, Definition, Derived, Form, JacobianChoice, Likelihood, NoiseKind, Parameter,
    Scale, Settings, Term,
};
#[cfg(feature = "native")]
use sbmlsim_fit::{Fit, Problem};
#[cfg(feature = "native")]
use sbmlsim_host::LoadedModel;
#[cfg(feature = "wasm-runtime")]
use sbmlsim_host::Runtime;
use sbmlsim_sbml::math::{Node, Op};
#[cfg(feature = "native")]
use std::sync::{Mutex, PoisonError};

use crate::PetabError;
use crate::likelihood::{NoiseDistribution, PriorKind};
use crate::math::{self, Formula};
#[cfg(feature = "native")]
use crate::plan::Evaluation;
use crate::plan::{Noise, ParameterScale, Plan};

/// A plan whose models are compiled and loaded into the engine.
#[cfg(feature = "native")]
pub struct Executor {
    plan: Plan,
    models: Vec<Arc<LoadedModel>>,
    workers: Mutex<Option<Arc<Workers>>>,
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
    /// The fit of `sbmlsim-fit`, whose cost carries the offsets of its rows.
    pub fit: Fit,
}

#[cfg(feature = "native")]
impl Executor {
    /// Compiles the models of a plan and loads them into the embedded engine.
    ///
    /// # Errors
    ///
    /// A model which does not compile and an engine which cannot be loaded.
    pub fn new(plan: Plan) -> Result<Executor, PetabError> {
        let runtime = sbmlsim_host::NativeCRuntime::new(None, sbmlsim_host::ModuleCache::Default)
            .map_err(|err| PetabError::Engine(err.to_string()))?;
        Executor::with_native_c_runtime(plan, &runtime)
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

    /// Load the edited PEtab model documents directly into a native-C runtime.
    ///
    /// # Errors
    ///
    /// A model or toolchain the native compiler cannot load.
    pub fn with_native_c_runtime(
        plan: Plan,
        runtime: &sbmlsim_host::NativeCRuntime,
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
        self.run(&self.plan.requests(x))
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
            let requests: Vec<SimulationRequest> =
                part.iter().flat_map(|x| self.plan.requests(x)).collect();
            let results = self.run_requests(&requests);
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

    /// Runs one request per simulation of the plan, next to each other.
    fn run(&self, requests: &[SimulationRequest]) -> Vec<Result<SimulationResult, String>> {
        if requests.is_empty() {
            return Vec::new();
        }
        let workers = match self.workers(requests.len()) {
            Ok(workers) => workers,
            Err(message) => return vec![Err(message.clone()); requests.len()],
        };
        let items: Vec<_> = requests.iter().zip(&self.plan.simulations).collect();
        let results = if items.len() == 1 {
            workers.map_at_serial(
                &items,
                |(_, simulation)| simulation.model,
                |instance, (request, _)| instance.simulate(request),
            )
        } else {
            workers.map_at(
                &items,
                |(_, simulation)| simulation.model,
                |instance, (request, _)| instance.simulate(request),
            )
        };
        results
            .into_iter()
            .map(|result| result.map_err(|err| err.to_string()))
            .collect()
    }

    /// Keeps only successfully created workers, so a temporary failure to start threads can
    /// recover at the next evaluation. No lock is held while a simulation runs.
    fn workers(&self, points: usize) -> Result<Arc<Workers>, String> {
        let mut cached = self.workers.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(workers) = cached.as_ref() {
            return Ok(Arc::clone(workers));
        }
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
        let workers = Arc::new(
            Workers::of_models(self.models.clone(), points.min(available).min(limit))
                .map_err(|err| err.to_string())?,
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
    /// # Errors
    ///
    /// As [`Plan::sensitivity_request`].
    pub fn evaluate_sensitivities(&self, x: &[f64]) -> Result<(Evaluation, Vec<f64>), PetabError> {
        let (requests, links): (Vec<_>, Vec<_>) = (0..self.plan.simulations.len())
            .map(|simulation| self.plan.sensitivity_request(simulation, x))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .unzip();
        let results = self.run(&requests);
        let sensitivities = self.plan.simulated_sensitivities(&results, &links);
        Ok((self.plan.evaluate(x, &results), sensitivities))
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
            .map(|(&value, scale)| match scale {
                Scale::Lin => value,
                Scale::Log => libm::exp(value),
                Scale::Log10 => libm::pow(10.0, value),
            })
            .collect()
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
    #[allow(clippy::too_many_lines)]
    pub fn definition(&self, start: &[f64]) -> Result<Definition, PetabError> {
        let plan = self;
        let estimated = plan.estimated();
        let values = plan.values(start);
        let position: HashMap<usize, usize> = estimated
            .iter()
            .enumerate()
            .map(|(k, &parameter)| (parameter, k))
            .collect();
        let gap = |message: String| PetabError::Unsupported(format!("in a fit: {message}"));

        let space = plan.search_space();
        let boxes: Vec<(f64, f64)> = space
            .lower
            .iter()
            .copied()
            .zip(space.upper.iter().copied())
            .collect();
        let parameters = estimated
            .iter()
            .zip(start)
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
        for m in plan.measurements.iter().filter(|m| m.enters) {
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

        let mut priors = Vec::new();
        for (position, (&k, &(lower, upper))) in estimated.iter().zip(&boxes).enumerate() {
            let parameter = &plan.parameters[k];
            let Some(prior) = &parameter.prior else {
                continue;
            };
            let kind = match prior.kind {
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
            };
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

        Ok(Definition {
            parameters,
            conditions,
            curves,
            jacobian: JacobianChoice::Auto,
            priors,
            prior_correlation: None,
            loss: None,
        })
    }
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
        })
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
    fn evaluations_respect_the_callers_thread_limit() {
        let executor = executor(8);
        let caller = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap();
        assert_eq!(caller.install(|| executor.workers(8).unwrap().threads()), 1);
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
