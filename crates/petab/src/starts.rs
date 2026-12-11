//! The starts of a fit of several starts and its runs.
//!
//! A fit of `n` starts starts at the nominal values and at `n - 1` points drawn with a seed
//! ([`Plan::fit_starts`]); [`Plan::draw_starts`] draws them alone. A start is drawn in one of two
//! ways ([`StartSampling`]):
//!
//! - `uniform`: every estimated parameter uniformly in the space the fit searches it
//!   ([`Plan::search_space`]), the `log10` of a parameter of positive bounds;
//! - `prior`: every estimated parameter with a prior from its prior truncated at its bounds
//!   ([`crate::Prior::draw`]), every other one uniformly as above.
//!
//! The draws are the stream of the seed (`sbmlsim_sensitivity::random::Stream`, xoshiro256++)
//! one parameter after the other, a point after the other, each mapped by the functions of
//! libm: one seed gives the same starts to the bit natively, in python and in a page, on any
//! number of threads, and the first `k` of `n` drawn points are the `k` points of the same seed.
//! A parameter is drawn from one number of the stream whichever way it is drawn, so the
//! parameters without a prior take the same values under both samplings.

use serde::{Deserialize, Serialize};

use sbmlsim_sensitivity::random::Stream;

use crate::PetabError;
#[cfg(feature = "native")]
use crate::execute::Executor;
use crate::plan::Plan;

/// How the starts of a fit are drawn, see the module.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartSampling {
    /// Uniformly in the space of the fit.
    #[default]
    Uniform,
    /// From the priors, uniformly in the space of the fit without one.
    Prior,
}

impl StartSampling {
    /// The names of the samplings.
    pub const NAMES: [&'static str; 2] = ["uniform", "prior"];

    /// The sampling of a name of [`StartSampling::NAMES`].
    #[must_use]
    pub fn from_name(name: &str) -> Option<StartSampling> {
        match name {
            "uniform" => Some(StartSampling::Uniform),
            "prior" => Some(StartSampling::Prior),
            _ => None,
        }
    }

    /// The name of the sampling.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            StartSampling::Uniform => "uniform",
            StartSampling::Prior => "prior",
        }
    }
}

/// A uniform number of the open interval `(0, 1)`: the upper 53 bits of the next draw of the
/// stream and one half, times `2^-53`, so the quantile of a prior is never the one of 0 or 1.
pub(crate) fn open_uniform(stream: &mut Stream) -> f64 {
    ((stream.next_u64() >> 11) as f64 + 0.5) * (1.0 / (1u64 << 53) as f64)
}

/// How a start of the estimated parameters of a plan is drawn from uniform numbers of `(0, 1)`,
/// one per estimated parameter: from the prior of the parameter, or uniformly in the space the
/// fit searches it, see the module. [`Plan::draw_starts`] takes the numbers of a stream one
/// after the other, and a model selection the number of every parameter of the table, so a
/// parameter starts at the same values in every candidate which estimates it.
pub(crate) struct StartDraw {
    /// The indices of the estimated parameters in the parameter table, in their order.
    estimated: Vec<usize>,
    space: crate::SearchSpace,
    scaled_lower: Vec<f64>,
    scaled_upper: Vec<f64>,
    priors: Vec<Option<crate::Prior>>,
}

impl StartDraw {
    /// A start: `u(k)` is the uniform number of the parameter `k` of the parameter table.
    pub(crate) fn point(&self, mut u: impl FnMut(usize) -> f64) -> Vec<f64> {
        let space = &self.space;
        self.estimated
            .iter()
            .enumerate()
            .map(|(j, &k)| {
                let u = u(k);
                match &self.priors[j] {
                    Some(prior) => prior.draw(u),
                    None => {
                        let scaled = self.scaled_lower[j]
                            + u * (self.scaled_upper[j] - self.scaled_lower[j]);
                        // the functions of libm, the same bits on every target
                        let value = match space.scales[j] {
                            sbmlsim_fit::Scale::Lin => scaled,
                            sbmlsim_fit::Scale::Log => libm::exp(scaled),
                            sbmlsim_fit::Scale::Log10 => libm::pow(10.0, scaled),
                        };
                        value.clamp(space.lower[j], space.upper[j])
                    }
                }
            })
            .collect()
    }
}

impl Plan {
    /// `count` points drawn with a seed, the values of the estimated parameters in the units of
    /// the model, see the module.
    ///
    /// # Errors
    ///
    /// A parameter drawn uniformly whose bounds are not finite: its starts are given, or drawn
    /// from its prior.
    pub fn draw_starts(
        &self,
        count: usize,
        seed: u64,
        sampling: StartSampling,
    ) -> Result<Vec<Vec<f64>>, PetabError> {
        if count == 0 {
            // no draw, so no bound to draw within: the fit of the nominal values alone
            return Ok(Vec::new());
        }
        let draw = self.start_draw(sampling)?;
        let mut stream = Stream::new(seed);
        Ok((0..count)
            .map(|_| draw.point(|_| open_uniform(&mut stream)))
            .collect())
    }

    /// How a start of the estimated parameters is drawn from uniform numbers, see
    /// [`StartDraw`].
    ///
    /// # Errors
    ///
    /// As [`Plan::draw_starts`].
    pub(crate) fn start_draw(&self, sampling: StartSampling) -> Result<StartDraw, PetabError> {
        let space = self.search_space();
        let estimated = self.estimated();
        let scaled_lower = space.to_search(&space.lower);
        let scaled_upper = space.to_search(&space.upper);
        let mut priors = Vec::with_capacity(estimated.len());
        for (j, &k) in estimated.iter().enumerate() {
            let parameter = &self.parameters[k];
            let prior = match sampling {
                StartSampling::Prior => parameter.prior.clone(),
                StartSampling::Uniform => None,
            };
            if prior.is_none() && !(scaled_lower[j].is_finite() && scaled_upper[j].is_finite()) {
                return Err(PetabError::Invalid(format!(
                    "the parameter {} has a bound which is not finite: give the starts of its \
                     fits{}",
                    parameter.id,
                    if parameter.prior.is_some() {
                        ", or draw them from its prior"
                    } else {
                        ""
                    }
                )));
            }
            priors.push(prior);
        }
        Ok(StartDraw {
            estimated,
            space,
            scaled_lower,
            scaled_upper,
            priors,
        })
    }

    /// The starts of a fit of `count` starts: the nominal values, then `count - 1` points of
    /// [`Plan::draw_starts`].
    ///
    /// # Errors
    ///
    /// No start, and as [`Plan::draw_starts`].
    pub fn fit_starts(
        &self,
        count: usize,
        seed: u64,
        sampling: StartSampling,
    ) -> Result<Vec<Vec<f64>>, PetabError> {
        if count == 0 {
            return Err(PetabError::Invalid(
                "a fit has at least one start".to_string(),
            ));
        }
        let mut starts = vec![self.nominal()];
        starts.extend(self.draw_starts(count - 1, seed, sampling)?);
        Ok(starts)
    }
}

/// One run of a fit of several starts: the answer of [`crate::Executor::fit`] from its start,
/// the run of `PetabProblem.fit` of python and of JavaScript.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FitRun {
    /// The start, the values of the estimated parameters.
    pub start: Vec<f64>,
    /// The values at the optimum, the start of a run which failed.
    pub x: Vec<f64>,
    /// PEtab's objective there, the negative log posterior (the negative log-likelihood of a
    /// problem without priors), infinite for a run which failed.
    pub objective: f64,
    /// The cost of `sbmlsim-fit`, the objective and the offsets of its rows.
    pub cost: f64,
    /// Why the optimizer stopped, `Failed` for a run which failed.
    pub status: String,
    /// Why the polish of an evolution stopped, `None` without one.
    pub polish_status: Option<String>,
    /// The iterations of the optimizer.
    pub iterations: u64,
    /// The evaluations of the cost it took.
    pub evaluations: u64,
    /// The jacobians it took.
    pub jacobians: u64,
    /// The time the run took, `None` where the host measures only the fit (a page).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// The simulations of the run, of a host which counts them (a page).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulations: Option<u64>,
    /// What the cost carries on top of the objective, of a host which gives it (a page).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<f64>,
    /// The cost of `sbmlsim-fit` at the start and after every iteration, empty for a run which
    /// failed.
    pub trace: Vec<f64>,
    /// Why a run failed, `None` for every other one.
    pub error: Option<String>,
}

/// A fit of several starts: every run in the order of the starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FitRuns {
    /// The runs.
    pub runs: Vec<FitRun>,
    /// The time the fit took.
    pub seconds: f64,
    /// The ids of the inner parameters of a hierarchical fit, whose values in the `x` of a run
    /// are their optimum at its outer ones; empty for a fit of every parameter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inner_parameters: Vec<String>,
}

impl FitRuns {
    /// The best run, the one of the lowest objective (the first of equal ones).
    #[must_use]
    pub fn best(&self) -> Option<&FitRun> {
        self.runs.iter().reduce(|best, run| {
            if run.objective < best.objective || best.objective.is_nan() {
                run
            } else {
                best
            }
        })
    }
}

#[cfg(feature = "native")]
impl Executor {
    /// Fits the estimated parameters from every one of `starts` (the values of the estimated
    /// parameters), the runs next to each other on `threads` threads, with the tolerances of
    /// [`Plan::fit_settings`] where `settings` gives none. The run `k` is the run `k` of an
    /// evolution, as the start `k` of a fit of a page. A run whose optimizer or evaluations
    /// failed fails alone: it stays at its start with an infinite objective, the status
    /// `Failed`, an empty trace and its error.
    ///
    /// `hierarchical` fits hierarchically as [`Executor::fit_hierarchical`]: the optimizer
    /// searches the outer parameters from the outer values of every start, and the `x` of a run
    /// holds every estimated parameter, the inner ones at their optimum; the run of the
    /// nominal values is the fit of [`Executor::fit_hierarchical`].
    ///
    /// # Errors
    ///
    /// No start, a start which is not one value per estimated parameter inside the bounds, the
    /// refusals of [`Executor::problem`] (and of [`Executor::hierarchical_problem`]), and a fit
    /// whose every run failed, with the error of the first.
    pub fn fit_runs(
        &self,
        starts: &[Vec<f64>],
        settings: &sbmlsim_fit::Settings,
        threads: usize,
        hierarchical: bool,
    ) -> Result<FitRuns, PetabError> {
        let began = std::time::Instant::now();
        let Some(first) = starts.first() else {
            return Err(PetabError::Invalid(
                "a fit has at least one start".to_string(),
            ));
        };
        let plan = self.plan();
        let (problem, outer) = if hierarchical {
            // the optimizer searches the outer parameters, from the outer values of every start
            let problem =
                self.hierarchical_problem(first, sbmlsim_fit::JacobianChoice::Auto, threads)?;
            let inner: Vec<usize> = plan.inner_plan()?.parameters.iter().map(|p| p.0).collect();
            let estimated = plan.estimated();
            let outer: Vec<Vec<f64>> = starts
                .iter()
                .map(|start| {
                    estimated
                        .iter()
                        .zip(start)
                        .filter(|(k, _)| !inner.contains(k))
                        .map(|(_, value)| *value)
                        .collect()
                })
                .collect();
            (problem, outer)
        } else {
            (
                self.problem_of(plan.definition(first)?, threads)?,
                starts.to_vec(),
            )
        };
        let offset = plan.cost_offset()?;
        // the first start is the one of the definition, which the optimizer takes as it is (a
        // nominal value outside its bounds as `Executor::fit` does), every other one is checked
        let points = outer
            .iter()
            .enumerate()
            .map(|(k, start)| match start == &outer[0] {
                true => Ok(problem.start()),
                false => problem
                    .start_points(std::slice::from_ref(start))
                    .map(|mut points| points.remove(0))
                    .map_err(|err| {
                        let message = err.to_string();
                        PetabError::Invalid(format!(
                            "the fit {}",
                            message.replacen("the start 0", &format!("the start {k}"), 1)
                        ))
                    }),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let settings = plan.fit_settings(settings);
        let answers = problem.optimize_starts(&settings, &points);
        // every estimated parameter at the end of a run: a hierarchical one with the inner
        // parameters at their optimum at its outer ones, or at its start where it failed
        let point = |start: &[f64], fit: &sbmlsim_fit::Fit| -> Result<Vec<f64>, PetabError> {
            if !hierarchical {
                return Ok(fit.values.clone());
            }
            let inner = match fit.status == sbmlsim_fit::FAILED_RUN {
                true => None,
                false => problem.inner_at(&fit.x).ok(),
            };
            let inner = match inner {
                Some(values) => values,
                None => plan.inner_start(start)?,
            };
            plan.hierarchical_point(&fit.values, &inner)
        };
        let runs: Vec<FitRun> = starts
            .iter()
            .zip(answers)
            .map(|(start, answer)| {
                match answer.map_err(|e| e.to_string()).and_then(|(_, fit)| {
                    point(start, &fit)
                        .map(|x| (x, fit))
                        .map_err(|e| e.to_string())
                }) {
                    Ok((x, fit)) => FitRun {
                        start: start.clone(),
                        x,
                        objective: fit.cost - offset,
                        cost: fit.cost,
                        status: fit.status.clone(),
                        polish_status: fit.polish_status.clone(),
                        iterations: fit.iterations,
                        evaluations: fit.evaluations,
                        jacobians: fit.jacobians,
                        seconds: Some(fit.seconds),
                        simulations: None,
                        offset: None,
                        trace: fit.trace.clone(),
                        error: None,
                    },
                    Err(err) => FitRun {
                        start: start.clone(),
                        x: start.clone(),
                        objective: f64::INFINITY,
                        cost: f64::INFINITY,
                        status: sbmlsim_fit::FAILED_RUN.to_string(),
                        polish_status: None,
                        iterations: 0,
                        evaluations: 0,
                        jacobians: 0,
                        seconds: None,
                        simulations: None,
                        offset: None,
                        trace: Vec::new(),
                        error: Some(err),
                    },
                }
            })
            .collect();
        if let Some(error) = runs
            .iter()
            .all(|run| run.error.is_some())
            .then(|| runs[0].error.clone())
            .flatten()
        {
            return Err(PetabError::Engine(error));
        }
        Ok(FitRuns {
            runs,
            seconds: began.elapsed().as_secs_f64(),
            inner_parameters: problem.inner_ids(),
        })
    }
}
