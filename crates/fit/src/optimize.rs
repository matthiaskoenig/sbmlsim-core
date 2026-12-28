//! The optimizers of a fit over its objective: the trust region reflective of scipy
//! ([`crate::trf`]), the differential evolution of scipy with the least squares polish of its
//! best member ([`crate::evolution`]) and the bounded Levenberg-Marquardt of [basin].
//!
//! An optimizer asks for the residuals of points of the search space and, where the engine has
//! one, for their jacobian, which is what [`Problem`] answers out of one batch of the engine;
//! [`minimize`] runs the same optimizers over any [`Objective`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "native")]
use std::time::{Duration, Instant};

#[cfg(feature = "native")]
use basin::{
    ApplicationStop, BoxBounds, ConstraintDescription, ConstraintSet, ConstraintSolveError,
    Constraints, CostFunction, DenseMatrix, Executor, Jacobian, PointState, Residual, State,
};

use serde::{Deserialize, Serialize};

use crate::loss::Loss;
use crate::objective::Objective;
use crate::problem::FitError;
#[cfg(feature = "native")]
use crate::problem::Problem;
use crate::scaling::XScale;
use crate::solvers::{
    Bobyqa, CmaEs, Cobyla, Direct, Gbnm, Lbfgsb, Mads, Marquardt, NelderMead, ParticleSwarm, Slsqp,
    Tnc,
};

/// The initial radius of the scaled trust region of a fit, `None` for the one the optimizer
/// takes by itself.
///
/// scipy takes `||x / sqrt(v)||` for it, and one where that is zero. A start which is not zero
/// but next to it collapses the radius instead: the optimum of a parameter which is 1 on a
/// logarithmic scale is `x = 1e-16`, the first step of a fit which starts there is 1e-16 of the
/// parameter, which is below the rounding of the start, and the fit ends where it began. A
/// profile of another parameter re-fits exactly such a start, so its points next to the optimum
/// would carry the cost of the optimum and the interval of the profile would be too narrow by a
/// quarter.
///
/// A start whose norm is 1e-6 of the box of the parameters or less takes the radius a start of
/// zero takes, which is one: the radius is the one of the space the bounds scale, where one is
/// about half of the box, whatever the parameters measure. A bound which is not finite spans
/// nothing a start can be measured against, so the box is the one of the finite bounds.
pub(crate) fn radius(start: &[f64], lower: &[f64], upper: &[f64]) -> Option<f64> {
    let norm = start.iter().map(|value| value * value).sum::<f64>().sqrt();
    let span = lower
        .iter()
        .chain(upper)
        .filter(|bound| bound.is_finite())
        .fold(1.0_f64, |most, bound| most.max(bound.abs()));
    (norm <= 1e-6 * span).then_some(1.0)
}

/// The bounded Levenberg-Marquardt of the settings, the optimizer of
/// [`Algorithm::LevenbergMarquardt`].
macro_rules! levenberg_marquardt {
    ($settings:expr) => {{
        let settings: &$crate::Settings = $settings;
        let mut solver = basin::BoundedLevenbergMarquardt::new();
        if let $crate::Algorithm::LevenbergMarquardt(options) = settings.algorithm {
            if let Some(tau) = options.tau {
                solver = solver.with_tau(tau);
            }
            if let Some(rstep) = options.rstep {
                solver = solver.with_rstep(rstep);
            }
            if let Some(theta) = options.theta {
                solver = solver.with_theta(theta);
            }
        }
        if let Some(tolerance) = settings.gradient_tolerance {
            solver = solver.with_absolute_scaled_gradient_tolerance(tolerance);
        }
        solver
            .with_relative_iterate_change_tolerance::<Vec<f64>, f64>(settings.step_tolerance)
            .with_relative_cost_change_tolerance(settings.cost_tolerance)
    }};
}
pub(crate) use levenberg_marquardt;

/// A flag which stops a fit at its next iteration.
///
/// A fit of a large model runs for minutes, and a caller which cannot wait for it (the Ctrl-C
/// of a notebook, the budget of a web request) sets the flag instead of killing the thread:
/// the optimizer stops where it is and the fit answers with the best point it reached.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    /// A flag which is not set.
    #[must_use]
    pub fn new() -> Stop {
        Stop::default()
    }

    /// Stops the fits which hold the flag at their next iteration.
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether the flag is set.
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Which optimizer runs a fit: its name, or a block of its name with its options.
///
/// In the settings an optimizer is its name, `"lbfgsb"`, which takes the defaults of its
/// options, or a block of one field, its name, with its options, `{"lbfgsb": {"memory": 20}}`.
/// [`crate::METHODS`] lists the fields of the settings every one reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Algorithm {
    /// Trust region reflective, the `trf` of `scipy.optimize.least_squares`,
    /// which keeps its steps inside the bounds by reflecting them; its model is the
    /// Gauss-Newton one of scipy or a BFGS one ([`Settings::hessian`]).
    #[default]
    TrustRegion,
    /// The Levenberg-Marquardt of a box of basin, which solves a damped normal equation per
    /// step. It reads the tolerances, the iterations and the time alone, and settings of the
    /// trust region (`loss`, `f_scale`, `x_scale`, `diff_step`, `max_evaluations`) are refused.
    LevenbergMarquardt(Marquardt),
    /// The differential evolution of `scipy.optimize.differential_evolution` (`best1bin`,
    /// `updating="deferred"`), the global search of a fit whose optimum
    /// is unknown: a generation of its population is one batch of the engine, and none of its
    /// members needs a derivative. It minimizes the least squares of its members, so a robust
    /// `loss` is refused.
    DifferentialEvolution(Evolution),
    /// L-BFGS-B of basin, [`crate::solvers::Lbfgsb`].
    Lbfgsb(Lbfgsb),
    /// The truncated Newton method of basin, [`crate::solvers::Tnc`].
    Tnc(Tnc),
    /// SLSQP of basin, [`crate::solvers::Slsqp`].
    Slsqp(Slsqp),
    /// BOBYQA of basin, [`crate::solvers::Bobyqa`].
    Bobyqa(Bobyqa),
    /// COBYLA of basin, [`crate::solvers::Cobyla`].
    Cobyla(Cobyla),
    /// The Nelder-Mead of basin, [`crate::solvers::NelderMead`].
    NelderMead(NelderMead),
    /// MADS of basin, [`crate::solvers::Mads`].
    Mads(Mads),
    /// The CMA-ES for a box of basin, [`crate::solvers::CmaEs`].
    CmaEs(CmaEs),
    /// The particle swarm of basin, [`crate::solvers::ParticleSwarm`].
    ParticleSwarm(ParticleSwarm),
    /// DIRECT of basin, [`crate::solvers::Direct`].
    Direct(Direct),
    /// The globalized bounded Nelder-Mead of basin, [`crate::solvers::Gbnm`].
    Gbnm(Gbnm),
}

/// The options of an optimizer without any, `{"trust_region": {}}`.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct NoOptions {}

impl Algorithm {
    /// The name of the optimizer in the settings.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Algorithm::TrustRegion => "trust_region",
            Algorithm::LevenbergMarquardt(_) => "levenberg_marquardt",
            Algorithm::DifferentialEvolution(_) => "differential_evolution",
            Algorithm::Lbfgsb(_) => "lbfgsb",
            Algorithm::Tnc(_) => "tnc",
            Algorithm::Slsqp(_) => "slsqp",
            Algorithm::Bobyqa(_) => "bobyqa",
            Algorithm::Cobyla(_) => "cobyla",
            Algorithm::NelderMead(_) => "nelder_mead",
            Algorithm::Mads(_) => "mads",
            Algorithm::CmaEs(_) => "cma_es",
            Algorithm::ParticleSwarm(_) => "particle_swarm",
            Algorithm::Direct(_) => "direct",
            Algorithm::Gbnm(_) => "gbnm",
        }
    }

    /// What the optimizer is, its entry of [`crate::METHODS`].
    #[must_use]
    pub fn method(&self) -> &'static crate::solvers::Method {
        crate::solvers::method(self.name()).expect("every algorithm is a method")
    }

    /// Whether the optimizer is one of basin which [`crate::solvers`] runs, and not the trust
    /// region, the differential evolution or the Levenberg-Marquardt.
    #[must_use]
    pub(crate) fn of_solvers(&self) -> bool {
        !matches!(
            self,
            Algorithm::TrustRegion
                | Algorithm::LevenbergMarquardt(_)
                | Algorithm::DifferentialEvolution(_)
        )
    }

    /// Refuses options out of their range.
    pub(crate) fn check(&self) -> Result<(), FitError> {
        match self {
            Algorithm::TrustRegion | Algorithm::DifferentialEvolution(_) => Ok(()),
            Algorithm::LevenbergMarquardt(options) => options.check(),
            Algorithm::Lbfgsb(options) => options.check(),
            Algorithm::Tnc(options) => options.check(),
            Algorithm::Slsqp(options) => options.check(),
            Algorithm::Bobyqa(options) => options.check(),
            Algorithm::Cobyla(options) => options.check(),
            Algorithm::NelderMead(options) => options.check(),
            Algorithm::Mads(options) => options.check(),
            Algorithm::CmaEs(options) => options.check(),
            Algorithm::ParticleSwarm(options) => options.check(),
            Algorithm::Direct(options) => options.check(),
            Algorithm::Gbnm(options) => options.check(),
        }
    }
}

impl Serialize for Algorithm {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        /// The name of an optimizer of default options, else a block of its options.
        fn block<S: serde::Serializer, T: Serialize + Default + PartialEq>(
            serializer: S,
            name: &'static str,
            options: &T,
        ) -> Result<S::Ok, S::Error> {
            if *options == T::default() {
                serializer.serialize_str(name)
            } else {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry(name, options)?;
                map.end()
            }
        }
        let name = self.name();
        match self {
            Algorithm::TrustRegion => serializer.serialize_str(name),
            Algorithm::LevenbergMarquardt(o) => block(serializer, name, o),
            // an evolution has always been a block
            Algorithm::DifferentialEvolution(o) => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry(name, o)?;
                map.end()
            }
            Algorithm::Lbfgsb(o) => block(serializer, name, o),
            Algorithm::Tnc(o) => block(serializer, name, o),
            Algorithm::Slsqp(o) => block(serializer, name, o),
            Algorithm::Bobyqa(o) => block(serializer, name, o),
            Algorithm::Cobyla(o) => block(serializer, name, o),
            Algorithm::NelderMead(o) => block(serializer, name, o),
            Algorithm::Mads(o) => block(serializer, name, o),
            Algorithm::CmaEs(o) => block(serializer, name, o),
            Algorithm::ParticleSwarm(o) => block(serializer, name, o),
            Algorithm::Direct(o) => block(serializer, name, o),
            Algorithm::Gbnm(o) => block(serializer, name, o),
        }
    }
}

impl<'de> Deserialize<'de> for Algorithm {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Algorithm, D::Error> {
        struct Visitor;

        /// The names of the optimizers, which an unknown one lists.
        const NAMES: [&str; 14] = [
            "trust_region",
            "levenberg_marquardt",
            "differential_evolution",
            "lbfgsb",
            "tnc",
            "slsqp",
            "bobyqa",
            "cobyla",
            "nelder_mead",
            "mads",
            "cma_es",
            "particle_swarm",
            "direct",
            "gbnm",
        ];

        /// The optimizer of a name with the options `next` reads.
        fn named<E: serde::de::Error>(
            name: &str,
            next: impl FnOnce(&'static str) -> Result<Algorithm, E>,
        ) -> Result<Algorithm, E> {
            match NAMES.iter().find(|known| **known == name) {
                Some(known) => next(known),
                None => Err(E::unknown_variant(name, &NAMES)),
            }
        }

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Algorithm;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter
                    .write_str("the name of an optimizer, or a block of its name with its options")
            }

            fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<Algorithm, E> {
                named(name, |name| {
                    Ok(match name {
                        "trust_region" => Algorithm::TrustRegion,
                        "levenberg_marquardt" => {
                            Algorithm::LevenbergMarquardt(Marquardt::default())
                        }
                        "differential_evolution" => {
                            Algorithm::DifferentialEvolution(Evolution::default())
                        }
                        "lbfgsb" => Algorithm::Lbfgsb(Lbfgsb::default()),
                        "tnc" => Algorithm::Tnc(Tnc::default()),
                        "slsqp" => Algorithm::Slsqp(Slsqp::default()),
                        "bobyqa" => Algorithm::Bobyqa(Bobyqa::default()),
                        "cobyla" => Algorithm::Cobyla(Cobyla::default()),
                        "nelder_mead" => Algorithm::NelderMead(NelderMead::default()),
                        "mads" => Algorithm::Mads(Mads::default()),
                        "cma_es" => Algorithm::CmaEs(CmaEs::default()),
                        "particle_swarm" => Algorithm::ParticleSwarm(ParticleSwarm::default()),
                        "direct" => Algorithm::Direct(Direct::default()),
                        _ => Algorithm::Gbnm(Gbnm::default()),
                    })
                })
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Algorithm, A::Error> {
                use serde::de::Error;
                let Some(name) = map.next_key::<String>()? else {
                    return Err(A::Error::custom("the block of an optimizer names it"));
                };
                let algorithm = named(&name, |name| {
                    Ok(match name {
                        "trust_region" => {
                            map.next_value::<NoOptions>()?;
                            Algorithm::TrustRegion
                        }
                        "levenberg_marquardt" => Algorithm::LevenbergMarquardt(map.next_value()?),
                        "differential_evolution" => {
                            Algorithm::DifferentialEvolution(map.next_value()?)
                        }
                        "lbfgsb" => Algorithm::Lbfgsb(map.next_value()?),
                        "tnc" => Algorithm::Tnc(map.next_value()?),
                        "slsqp" => Algorithm::Slsqp(map.next_value()?),
                        "bobyqa" => Algorithm::Bobyqa(map.next_value()?),
                        "cobyla" => Algorithm::Cobyla(map.next_value()?),
                        "nelder_mead" => Algorithm::NelderMead(map.next_value()?),
                        "mads" => Algorithm::Mads(map.next_value()?),
                        "cma_es" => Algorithm::CmaEs(map.next_value()?),
                        "particle_swarm" => Algorithm::ParticleSwarm(map.next_value()?),
                        "direct" => Algorithm::Direct(map.next_value()?),
                        _ => Algorithm::Gbnm(map.next_value()?),
                    })
                })?;
                if map.next_key::<String>()?.is_some() {
                    return Err(A::Error::custom(
                        "the block of an optimizer has one field, its name",
                    ));
                }
                Ok(algorithm)
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

/// The range of the factor of the mutation of scipy, which a generation draws its factor from.
fn dither() -> [f64; 2] {
    [0.5, 1.0]
}

/// The `tol` of scipy's differential evolution.
fn tol() -> f64 {
    0.01
}

/// The population of a differential evolution and how it is drawn and stops.
///
/// The defaults are the ones of `scipy.optimize.differential_evolution`: a population of
/// `max(5, 15 * parameters)` members (`popsize` 15), the factor of the mutation dithered
/// between 0.5 and 1.0 per generation, a crossover of 0.7 and the convergence of the standard
/// deviation of the costs within `atol + tol * |mean|` of `tol` 0.01 and `atol` 0.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Evolution {
    /// The seed of the population, which repeats a run bit for bit; the run `k` of a fit of
    /// several runs draws from the stream of the seed advanced by `k * 2^96` draws.
    pub seed: u64,
    /// The members of the population, at least four; `max(5, 15 * parameters)` when it is
    /// absent.
    pub population: Option<usize>,
    /// The factor of the mutation, which fixes it instead of dithering it, in scipy's
    /// `[0, 2)`.
    pub f: Option<f64>,
    /// The range a dithered factor of the mutation is drawn from per generation, `[0.5, 1]`
    /// by default, the `mutation=(0.5, 1)` of scipy, both ends in `[0, 2)`.
    #[serde(skip_serializing_if = "is_default_dither")]
    pub dither: [f64; 2],
    /// The probability of the crossover, 0.7 when it is absent, the `recombination` of scipy.
    pub cr: Option<f64>,
    /// The relative tolerance of the convergence of the population, the `tol` of scipy.
    #[serde(skip_serializing_if = "is_default_tol")]
    pub tol: f64,
    /// The absolute tolerance of the convergence of the population, the `atol` of scipy.
    #[serde(skip_serializing_if = "is_zero")]
    pub atol: f64,
    /// Whether a least squares optimizer sharpens the best member at the end, the
    /// `polish="least_squares"` of sbmlsim: the trust region of [`Settings`] from the best
    /// member, whose point replaces it when its cost is lower, whether the trust region
    /// converged or stopped (its status is the `polish_status` of the fit).
    pub polish: bool,
}

fn is_default_dither(dither: &[f64; 2]) -> bool {
    *dither == self::dither()
}

fn is_default_tol(value: &f64) -> bool {
    *value == tol()
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

impl Default for Evolution {
    fn default() -> Evolution {
        Evolution {
            seed: 0,
            population: None,
            f: None,
            dither: dither(),
            cr: None,
            tol: tol(),
            atol: 0.0,
            polish: true,
        }
    }
}

/// The `f_scale` of scipy, one.
fn one() -> f64 {
    1.0
}

fn is_one(value: &f64) -> bool {
    *value == 1.0
}

fn is_linear(loss: &Loss) -> bool {
    *loss == Loss::Linear
}

fn is_unscaled(scale: &XScale) -> bool {
    scale.is_one()
}

/// What an optimizer may spend and when it stops.
///
/// The fields of the least squares are the arguments of `scipy.optimize.least_squares` of the
/// same meaning, which the trust region reflective and the polish of an evolution read.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// The optimizer of the fit.
    pub algorithm: Algorithm,
    /// The largest number of iterations: of the trust region and of the Levenberg-Marquardt,
    /// and the generations of an evolution, the `maxiter` of scipy.
    pub max_iterations: u64,
    /// The time the fit may take, after which the optimizer stops at its best point; not
    /// negative, and an infinite time is no limit.
    pub max_seconds: Option<f64>,
    /// The tolerance of the scaled gradient a step converges at, the `gtol` of scipy,
    /// `||g * v||_inf < gtol`; 1e-8 when it is absent, zero for no test of the gradient.
    pub gradient_tolerance: Option<f64>,
    /// The tolerance of the step a least squares run converges at, the `xtol` of scipy,
    /// `||dx|| < xtol * (xtol + ||x||)`; no test of the step when it is absent, which is the
    /// default of the optimizers.
    ///
    /// A simulation is exact only to the relative tolerance of its integrator, so the cost
    /// of a fit has a noise of about that size and a run without this tolerance spends its
    /// last iterations chasing that noise instead of ending at a step it calls small enough.
    pub step_tolerance: Option<f64>,
    /// The tolerance of the change of the cost a least squares run converges at, the `ftol`
    /// of scipy, `dF < ftol * F` with a ratio of the reductions above 0.25; no test of the cost
    /// when it is absent, which is the default of the optimizers. See
    /// [`Settings::step_tolerance`] for what a run without either of them costs.
    ///
    /// The trust region takes for `F` the misfit of the point, the cost of the rows of its
    /// data ([`crate::Problem::data_rows`]), which is the cost of a weighted least squares:
    /// the rows of the scales of a likelihood and of the priors carry constants (the offset of
    /// every such row, the normalisation of a density), which a relative tolerance of the
    /// whole cost would be loosened by. The Levenberg-Marquardt and L-BFGS-B of basin take the
    /// misfit in their own tests of the cost in the same way, and so does the population of a
    /// differential evolution.
    pub cost_tolerance: Option<f64>,
    /// The largest number of evaluations of the residuals of a trust region, the `max_nfev`
    /// of scipy: 100 per parameter when it is absent; the points of a difference quotient are
    /// not counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_evaluations: Option<u64>,
    /// The robust loss of the trust region, the `loss` of scipy, which changes its steps and
    /// not the residuals of the fit: the residuals and the cost a fit answers are its own.
    /// The loss of the residuals themselves, sbmlsim's `loss_function`, is the `loss` of the
    /// request.
    #[serde(skip_serializing_if = "is_linear")]
    pub loss: Loss,
    /// The scale of the residuals of the robust loss, the `f_scale` of scipy.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub f_scale: f64,
    /// The scale of the parameters of the trust region, the `x_scale` of scipy: a number, one
    /// per parameter or `"jac"`; one when it is absent.
    #[serde(skip_serializing_if = "is_unscaled")]
    pub x_scale: XScale,
    /// The relative step of the forward differences of the jacobian of the residuals, the
    /// `diff_step` of scipy: the step of a parameter is `diff_step * sign(x) * |x|` (the sign
    /// of zero is one), `sqrt(eps) * sign(x) * max(1, |x|)` where that is no step in floating
    /// point, and reversed only where it would cross a bound it fits inside of; without it every
    /// step is [`crate::DIFF_STEP`]` * sign(x) * max(1, |x|)`, see `scaling::forward_steps`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_step: Option<f64>,
    /// Base step of automatic forward differences, multiplied by `max(1, |x|)`
    /// in optimizer coordinates. Fits of simulation residuals supply `sqrt(rtol)`.
    /// Mutually exclusive with the explicit relative `diff_step`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automatic_diff_step: Option<f64>,
    /// The Hessian of the model of a step of the trust region (and of the polish of an
    /// evolution): `"gauss_newton"`, the `J'J` of scipy, or `"bfgs"`, a BFGS approximation of
    /// the Hessian of the cost from its gradients ([`crate::Hessian`]). When it is absent the
    /// Gauss-Newton one, and the BFGS one for a hierarchical fit, whose residuals are profiled
    /// over its inner parameters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hessian: Option<crate::Hessian>,
    /// How the trust region (and the polish of an evolution) solves the subproblem of a
    /// step: `"exact"`, scipy's, or `"two_dimensional"`, in the subspace of the Newton step and
    /// the gradient, fides' default ([`crate::Subproblem`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subproblem: Option<crate::Subproblem>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            algorithm: Algorithm::default(),
            max_iterations: 100,
            max_seconds: None,
            gradient_tolerance: None,
            step_tolerance: None,
            cost_tolerance: None,
            max_evaluations: None,
            loss: Loss::Linear,
            f_scale: 1.0,
            x_scale: XScale::default(),
            diff_step: None,
            automatic_diff_step: None,
            hessian: None,
            subproblem: None,
        }
    }
}

/// Where an optimizer ended over an [`Objective`], [`minimize`].
#[derive(Clone, Debug)]
pub struct Minimum {
    /// The optimum in the space the optimizer searched.
    pub x: Vec<f64>,
    /// The residuals of the optimum.
    pub residuals: Vec<f64>,
    /// Half the sum of the squares of the residuals of the optimum.
    pub cost: f64,
    /// The iterations the optimizer took, the generations of an evolution and the
    /// iterations of its polish.
    pub iterations: u64,
    /// The evaluations of the residuals it took.
    pub evaluations: u64,
    /// The jacobians it took.
    pub jacobians: u64,
    /// Why it stopped: one name of the statuses of the optimizer, of an evolution the one of
    /// its population, which decides whether it converged (scipy's `success`).
    pub status: String,
    /// Why the polish of an evolution stopped, a status of the trust region; `None` without a
    /// polish.
    pub polish_status: Option<String>,
    /// The cost at the start and after every iteration, see [`Fit::trace`].
    pub trace: Vec<f64>,
}

/// What a fit found.
#[derive(Clone, Debug)]
pub struct Fit {
    /// The values of the parameters the optimizer searched, on the linear scale, in the
    /// order of [`Problem::parameters`]; a parameter a profile holds at a value is none of
    /// them.
    pub values: Vec<f64>,
    /// The optimum in the space the optimizer searched.
    pub x: Vec<f64>,
    /// Half the sum of the squares of the residuals of the optimum.
    pub cost: f64,
    /// The residuals of the optimum.
    pub residuals: Vec<f64>,
    /// The iterations the optimizer took.
    pub iterations: u64,
    /// The evaluations of the residuals it took.
    pub evaluations: u64,
    /// The jacobians it took.
    pub jacobians: u64,
    /// Why the optimizer stopped, one name of its statuses: of an evolution the one of its
    /// population (see [`crate::CONVERGED`]).
    pub status: String,
    /// Why the polish of an evolution stopped, a status of the trust region; `None` without a
    /// polish.
    pub polish_status: Option<String>,
    /// The time the fit took.
    pub seconds: f64,
    /// The cost of the point of the optimizer at its start and after every iteration (of an
    /// evolution its best member after every generation, then the iterations of its polish):
    /// `iterations + 1` costs, the last the `cost` of the fit; empty for a run which failed.
    pub trace: Vec<f64>,
}

/// Notes the cost of the point of an optimizer at an iteration in its trace: the trace holds
/// one cost per iteration, so a cost of an iteration it holds replaces it and the ones after.
pub(crate) fn record(trace: &mut Vec<f64>, iteration: u64, cost: f64) {
    let at = usize::try_from(iteration).unwrap_or(usize::MAX);
    if at < trace.len() {
        trace.truncate(at);
    }
    trace.push(cost);
}

/// The cost of the point of a state of basin, infinite before the optimizer evaluated it.
pub(crate) fn current_cost<S: basin::State<Float = f64>>(state: &S) -> f64 {
    state
        .current_record()
        .and_then(|record| record.cost)
        .unwrap_or(f64::INFINITY)
}

/// The cost of the best point of a state of basin, infinite before it selected one.
pub(crate) fn best_cost<S: basin::State<Float = f64>>(state: &S) -> f64 {
    state
        .selected_record()
        .and_then(|record| record.cost)
        .unwrap_or(f64::INFINITY)
}

/// The best point of a state of basin, its point before it selected one.
pub(crate) fn best_param<S: basin::State<Param = Vec<f64>, Float = f64>>(state: &S) -> &Vec<f64> {
    state
        .selected_record()
        .map_or_else(|| state.param(), |record| record.param)
}

/// A [`Problem`] as a least squares problem of basin, which its Levenberg-Marquardt fits.
///
/// The residuals and their jacobian are the ones of the problem, so an evaluation of the
/// optimizer is one batch of the engine and the jacobian of a step is one batch of
/// `(parameters + 1) * conditions` points.
#[cfg(feature = "native")]
struct LeastSquares<'a> {
    problem: &'a Problem,
    lower: Vec<f64>,
    upper: Vec<f64>,
    /// The misfits of the points it evaluated, which the test of the cost reads.
    misfits: crate::misfit::Misfits,
}

#[cfg(feature = "native")]
impl Residual for LeastSquares<'_> {
    type Param = Vec<f64>;
    type Output = Vec<f64>;
    type Error = FitError;

    fn residual(&self, x: &Vec<f64>) -> Result<Vec<f64>, FitError> {
        let residuals = self.problem.residuals(x)?;
        self.misfits.note(x, &residuals);
        Ok(residuals)
    }
}

#[cfg(feature = "native")]
impl Jacobian for LeastSquares<'_> {
    type Jacobian = DenseMatrix;

    fn jacobian(&self, x: &Vec<f64>) -> Result<DenseMatrix, FitError> {
        let values = self.problem.optimizer_jacobian(x)?;
        Ok(DenseMatrix::from_row_slice(
            self.problem.n_residuals(),
            self.problem.parameters().len(),
            &values,
        ))
    }
}

#[cfg(feature = "native")]
impl CostFunction for LeastSquares<'_> {
    type Param = Vec<f64>;
    type Output = f64;
    type Error = FitError;

    fn cost(&self, x: &Vec<f64>) -> Result<f64, FitError> {
        // [`Problem::cost`], of the residuals whose misfit it notes
        let residuals = self.residual(x)?;
        Ok(0.5 * residuals.iter().map(|value| value * value).sum::<f64>())
    }
}

#[cfg(feature = "native")]
impl Constraints for LeastSquares<'_> {
    type Set = ConstraintSet<BoxBounds<Vec<f64>>>;

    fn constraints(&self) -> <Self::Set as ConstraintDescription>::Borrowed<'_> {
        ConstraintSet::new().with_bounds(BoxBounds::new(Some(&self.lower), Some(&self.upper)))
    }
}

/// The error of the optimizer, which carries the one of an evaluation.
#[cfg(feature = "native")]
pub(crate) fn fault(error: ConstraintSolveError<FitError>) -> FitError {
    match error {
        ConstraintSolveError::Evaluation(error) => error,
        ConstraintSolveError::InvalidConstraints(error) => {
            FitError::Optimizer(format!("refused the bounds of the fit: {error}"))
        }
        other => FitError::Optimizer(format!("failed: {other}")),
    }
}

/// Why a driver of an optimizer halts it before its end: the caller stopped it, or its time
/// ran out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Halt {
    Stopped,
    // the clock of a fit on the batch, which a module of a page has not
    #[cfg_attr(not(feature = "native"), allow(dead_code))]
    OutOfTime,
}

/// The status of a halted trust region.
fn halted(halt: Halt) -> crate::trf::Status {
    match halt {
        Halt::Stopped => crate::trf::Status::Stopped,
        Halt::OutOfTime => crate::trf::Status::MaxTime,
    }
}

/// The trust region of the settings over the problem of its bounds, of a fit whose residuals
/// are `rows`, see [`crate::trf::Rows`].
///
/// # Errors
///
/// Settings the trust region refuses.
fn trust_region(
    settings: &Settings,
    start: &[f64],
    lower: &[f64],
    upper: &[f64],
    rows: &crate::trf::Rows,
) -> Result<crate::trf::Trf, FitError> {
    if start.len() != lower.len() {
        return Err(FitError::Optimizer(format!(
            "was started at {} values of the {} parameters of the fit",
            start.len(),
            lower.len()
        )));
    }
    let config = crate::trf::Config::of(settings, lower, upper, rows)?;
    Ok(crate::trf::Trf::new(config, start))
}

/// The differential evolution of the settings over the box of the bounds, the run `run` of a
/// fit whose rows of the data are `data` (see [`crate::evolution::Config::data`]); `names` are
/// the parameters a refusal of a bound names.
///
/// # Errors
///
/// A population the evolution refuses, and a bound which is not finite.
fn evolution(
    evolution: &Evolution,
    settings: &Settings,
    names: &[String],
    (lower, upper): (&[f64], &[f64]),
    data: Option<Vec<bool>>,
    run: u64,
) -> Result<crate::evolution::Evolution, FitError> {
    finite_box("differential_evolution", names, lower, upper)?;
    let config = crate::evolution::Config::of(
        evolution,
        settings.max_iterations,
        (lower, upper),
        data,
        run,
    )?;
    Ok(crate::evolution::Evolution::new(config))
}

/// Refuses a bound which is not finite in the search space, which the box of a global optimizer
/// (the population of an evolution or of a swarm, the rectangles of DIRECT) needs, naming the
/// parameter.
///
/// # Errors
///
/// The first parameter of a bound which is not finite.
pub(crate) fn finite_box(
    method: &str,
    names: &[String],
    lower: &[f64],
    upper: &[f64],
) -> Result<(), FitError> {
    if let Some((name, (low, high))) = names
        .iter()
        .zip(lower.iter().zip(upper))
        .find(|(_, (low, high))| !low.is_finite() || !high.is_finite())
    {
        return Err(FitError::Parameter {
            id: name.clone(),
            message: format!(
                "is searched between {low} and {high}, and {} in a box whose bounds are finite",
                if method == "differential_evolution" {
                    "a differential evolution draws its population".to_string()
                } else {
                    format!("the {method} searches")
                }
            ),
        });
    }
    Ok(())
}

/// The least squares of the settings with the trust region, the polish of an evolution: its
/// iterations are not the generations of the evolution, the evaluations of least squares
/// ([`Settings::max_evaluations`]) are its limit, as scipy's polish has.
fn least_squares_of(settings: &Settings) -> Settings {
    Settings {
        algorithm: Algorithm::TrustRegion,
        max_iterations: u64::MAX,
        ..settings.clone()
    }
}

/// The minimum of a trust region which ended.
fn minimum_of(ended: crate::trf::Ended) -> Minimum {
    Minimum {
        cost: 0.5 * crate::loss::dot(&ended.residuals, &ended.residuals),
        x: ended.x,
        residuals: ended.residuals,
        iterations: ended.iterations,
        evaluations: ended.evaluations,
        jacobians: ended.jacobians,
        status: ended.status.name().to_string(),
        polish_status: None,
        trace: Vec::new(),
    }
}

/// Where a driver is.
#[derive(Clone, Debug)]
enum Phase {
    /// A trust region runs, of a fit or of the polish of an evolution.
    Trust(crate::trf::Trf),
    /// An evolution runs, which a trust region polishes when it ends.
    Evolving {
        evolution: crate::evolution::Evolution,
        polish: bool,
    },
    /// The trust region of the polish of the evolution which ended.
    Polishing {
        evolved: crate::evolution::Ended,
        trf: crate::trf::Trf,
    },
    /// An evolution which ended without a polish, or whose polish was not kept, waits for the
    /// residuals of its best member.
    Residuals(Minimum),
}

/// The trust region or the differential evolution of a fit with its polish, run step by step.
///
/// [`Driver::advance`] runs the optimizer to its end, and an error of the objective (an
/// evaluation a host has not given yet) leaves it after its last completed step: the next call
/// runs that step again, which is how the fit on the batch and the fit of a host asked for its
/// evaluations ([`crate::Asking`]) run the same arithmetic.
#[derive(Clone, Debug)]
pub(crate) struct Driver {
    settings: Settings,
    lower: Vec<f64>,
    upper: Vec<f64>,
    phase: Phase,
    /// What the trust region of a polish knows of the residuals of the problem of the fit,
    /// see [`crate::trf::Rows`].
    rows: crate::trf::Rows,
    /// Whether the driver evaluated its first point, before which it does not halt.
    started: bool,
    /// The cost of its point at its start and after every completed step, see [`Fit::trace`].
    trace: Vec<f64>,
}

/// The objective an optimizer steps on: every residual which is not finite is
/// [`crate::FAILED_RESIDUAL`], a failed evaluation of its point, as a failed integration is.
///
/// A prediction which has no value, e.g. the half-life of a `PK` analysis without a terminal
/// phase or an observable of the host which answers `NaN`, is no residual an optimizer can step
/// from: sbmlsim scores it as the failure of its point (`_sanitized` of
/// `sbmlsim.fit.optimization`), so a run which starts there, or a member of a population which
/// lands there, continues where scipy would refuse the start of the run.
struct Finite<'a, O>(&'a mut O);

fn sanitize(row: &mut [f64]) {
    for value in row {
        if !value.is_finite() {
            *value = crate::FAILED_RESIDUAL;
        }
    }
}

impl<O: Objective> Objective for Finite<'_, O> {
    type Error = O::Error;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, Self::Error> {
        let mut residuals = self.0.residuals(points)?;
        for row in &mut residuals {
            sanitize(row);
        }
        Ok(residuals)
    }

    fn trial(&mut self, x: &[f64]) -> Result<Vec<f64>, Self::Error> {
        let mut row = self.0.trial(x)?;
        sanitize(&mut row);
        Ok(row)
    }

    fn sensitive(&self) -> bool {
        self.0.sensitive()
    }

    fn jacobian(&mut self, x: &[f64]) -> Result<Vec<f64>, Self::Error> {
        self.0.jacobian(x)
    }

    fn completed(&mut self) {
        self.0.completed();
    }
}

impl Driver {
    /// The optimizer of the settings from a point of the search space, the run `run` of a fit
    /// whose residuals are `rows` (profiled over an inner problem or not, and the rows of
    /// their data); `names` are the parameters a refusal of a bound names.
    ///
    /// # Errors
    ///
    /// Settings the optimizer refuses, and the Levenberg-Marquardt, which is no optimizer of a
    /// driver.
    pub(crate) fn new(
        settings: &Settings,
        start: &[f64],
        lower: &[f64],
        upper: &[f64],
        names: &[String],
        run: u64,
        rows: crate::trf::Rows,
    ) -> Result<Driver, FitError> {
        refuse_ignored(settings)?;
        let phase = match settings.algorithm {
            Algorithm::TrustRegion => {
                Phase::Trust(trust_region(settings, start, lower, upper, &rows)?)
            }
            Algorithm::DifferentialEvolution(evolution) => Phase::Evolving {
                evolution: self::evolution(
                    &evolution,
                    settings,
                    names,
                    (lower, upper),
                    rows.data.clone(),
                    run,
                )?,
                polish: evolution.polish,
            },
            Algorithm::LevenbergMarquardt(_) => {
                return Err(FitError::Optimizer(
                    "is the Levenberg-Marquardt of basin, which runs over a problem of a fit \
                     only"
                        .to_string(),
                ));
            }
            algorithm => {
                return Err(FitError::Optimizer(format!(
                    "is the {} of basin, which runs the fit of a problem, on the batch of the \
                     engine or on a host which simulates itself, not a function of a test",
                    algorithm.name()
                )));
            }
        };
        Ok(Driver {
            settings: settings.clone(),
            lower: lower.to_vec(),
            upper: upper.to_vec(),
            rows,
            phase,
            started: false,
            trace: Vec::new(),
        })
    }

    /// Runs the optimizer to its end, halted where `halt` says so at the boundary of a step
    /// after the first evaluation; [`Objective::completed`] is called after every completed
    /// step.
    ///
    /// # Errors
    ///
    /// The errors of the objective, after which the driver is after its last completed step.
    pub(crate) fn advance<O: Objective>(
        &mut self,
        objective: &mut O,
        halt: &mut dyn FnMut() -> Option<Halt>,
    ) -> Result<Minimum, O::Error> {
        // a residual which is not finite is a failed evaluation of the point, see `Finite`
        let objective = &mut Finite(objective);
        loop {
            if self.started
                && let Some(halt) = halt()
                && let Some(minimum) = self.halt(halt)
            {
                return Ok(minimum);
            }
            let next = match &mut self.phase {
                Phase::Trust(trf) => match trf.step(objective)? {
                    None => None,
                    Some(ended) => return Ok(self.traced(minimum_of(ended))),
                },
                Phase::Evolving { evolution, polish } => match evolution.step(objective)? {
                    None => None,
                    Some(evolved) if *polish => {
                        let trf = trust_region(
                            &least_squares_of(&self.settings),
                            &evolved.x,
                            &self.lower,
                            &self.upper,
                            &self.rows,
                        )?;
                        Some(Phase::Polishing { evolved, trf })
                    }
                    Some(evolved) => Some(Phase::Residuals(Minimum {
                        status: evolved.status.name().to_string(),
                        polish_status: None,
                        x: evolved.x,
                        residuals: Vec::new(),
                        cost: evolved.cost,
                        iterations: evolved.generations,
                        evaluations: evolved.evaluations,
                        jacobians: 0,
                        trace: Vec::new(),
                    })),
                },
                Phase::Polishing { evolved, trf } => match trf.step(objective)? {
                    None => None,
                    Some(polished) => {
                        let minimum = polished_minimum(evolved, polished);
                        if minimum.residuals.is_empty() {
                            Some(Phase::Residuals(minimum))
                        } else {
                            return Ok(self.traced(minimum));
                        }
                    }
                },
                Phase::Residuals(minimum) => {
                    let residuals = objective
                        .residuals(std::slice::from_ref(&minimum.x))?
                        .remove(0);
                    let mut minimum = minimum.clone();
                    minimum.cost = 0.5 * crate::loss::dot(&residuals, &residuals);
                    minimum.residuals = residuals;
                    return Ok(self.traced(minimum));
                }
            };
            if let Some(next) = next {
                self.phase = next;
            }
            self.started = true;
            if let Some((iteration, cost)) = self.position() {
                record(&mut self.trace, iteration, cost);
            }
            objective.completed();
        }
    }

    /// The iteration the optimizer is at and the cost of its point there: of an evolution its
    /// best member, of its polish the lower of that member and the point of the polish.
    fn position(&self) -> Option<(u64, f64)> {
        match &self.phase {
            Phase::Trust(trf) => trf.position(),
            Phase::Evolving { evolution, .. } => evolution.position(),
            Phase::Polishing { evolved, trf } => trf
                .position()
                .map(|(iteration, cost)| (evolved.generations + iteration, cost.min(evolved.cost))),
            Phase::Residuals(minimum) => Some((minimum.iterations, minimum.cost)),
        }
    }

    /// The cost at the start and after every completed step, see [`Fit::trace`].
    pub(crate) fn trace(&self) -> &[f64] {
        &self.trace
    }

    /// A minimum the driver ended at with its trace, the last cost the one of the minimum.
    fn traced(&self, mut minimum: Minimum) -> Minimum {
        let mut trace = self.trace.clone();
        record(&mut trace, minimum.iterations, minimum.cost);
        minimum.trace = trace;
        minimum
    }

    /// Halts the optimizer where it is: the minimum it reached, or `None` before its first
    /// evaluation and where the residuals of its end are still to be evaluated, which the next
    /// [`Driver::advance`] evaluates (an evolution which is halted is not polished, and its
    /// best member keeps no residuals of its own).
    pub(crate) fn halt(&mut self, halt: Halt) -> Option<Minimum> {
        let status = halted(halt);
        let minimum = match &self.phase {
            Phase::Trust(trf) => trf.stopped(status.clone()).map(minimum_of),
            Phase::Evolving { evolution, .. } => evolution.stopped().map(|evolved| Minimum {
                status: status.name().to_string(),
                polish_status: None,
                x: evolved.x,
                residuals: Vec::new(),
                cost: evolved.cost,
                iterations: evolved.generations,
                evaluations: evolved.evaluations,
                jacobians: 0,
                trace: Vec::new(),
            }),
            Phase::Polishing { evolved, trf } => trf
                .stopped(status)
                .map(|polished| polished_minimum(evolved, polished)),
            Phase::Residuals(_) => None,
        }?;
        if minimum.residuals.is_empty() {
            self.phase = Phase::Residuals(minimum);
            return None;
        }
        Some(self.traced(minimum))
    }
}

/// The end of an evolution and its polish: the point of the polish where its cost is lower than
/// the one of the best member, else the best member, whose residuals are still to be evaluated.
/// Its status is the one of the population, which decides whether it converged as scipy's
/// `success` does, and the one of the polish is a field of its own.
///
/// The point of the polish is kept whether its trust region converged or stopped (at its
/// evaluations, its time, a cancel): the trust region moves only to points of a lower cost
/// within the bounds, so its point is the lowest the run found, and the trace of the run, which
/// follows the polish down, ends at the cost of the run. scipy keeps a polish only where it
/// converged, since its L-BFGS-B may end anywhere when it fails, and would end such a run
/// above the costs its polish reached.
fn polished_minimum(evolved: &crate::evolution::Ended, polished: crate::trf::Ended) -> Minimum {
    let cost = 0.5 * crate::loss::dot(&polished.residuals, &polished.residuals);
    let kept = cost < evolved.cost;
    Minimum {
        x: if kept { polished.x } else { evolved.x.clone() },
        residuals: if kept { polished.residuals } else { Vec::new() },
        cost: if kept { cost } else { evolved.cost },
        iterations: evolved.generations + polished.iterations,
        evaluations: evolved.evaluations + polished.evaluations,
        jacobians: polished.jacobians,
        status: evolved.status.name().to_string(),
        polish_status: Some(polished.status.name().to_string()),
        trace: Vec::new(),
    }
}

/// Runs the optimizer of the settings over an objective from a point of the search space, in
/// the box of `lower` and `upper` (a bound may be infinite but for an evolution): the trust
/// region reflective of scipy, or the differential evolution with its polish. The run `run`
/// of a fit of several runs draws the population of an evolution from its own stream.
///
/// The optimizers are the ones of a fit on the batch and of a fit asked for its evaluations,
/// so an objective of a test runs the arithmetic of a fit without a model; the time of the
/// settings is no limit here.
///
/// # Errors
///
/// The errors of the objective, settings the optimizer refuses, and the Levenberg-Marquardt,
/// which is a fit of a [`Problem`] only.
pub fn minimize<O: Objective>(
    objective: &mut O,
    settings: &Settings,
    start: &[f64],
    lower: &[f64],
    upper: &[f64],
    run: u64,
) -> Result<Minimum, O::Error> {
    minimize_data(objective, settings, (start, lower, upper), run, None)
}

/// [`minimize`] over residuals whose rows of the data are `data` (see
/// [`Problem::data_rows`]), whose misfit the tests of the cost are relative to; `None` for
/// residuals which are all data.
///
/// # Errors
///
/// As [`minimize`].
pub(crate) fn minimize_data<O: Objective>(
    objective: &mut O,
    settings: &Settings,
    (start, lower, upper): (&[f64], &[f64], &[f64]),
    run: u64,
    data: Option<Vec<bool>>,
) -> Result<Minimum, O::Error> {
    let names: Vec<String> = (0..lower.len()).map(|k| format!("x{k}")).collect();
    let rows = crate::trf::Rows {
        profiled: false,
        data,
    };
    let mut driver = Driver::new(settings, start, lower, upper, &names, run, rows)?;
    driver.advance(objective, &mut || None)
}

/// The time a fit may take, `None` for a fit of no limit (an infinite time among them).
#[cfg(feature = "native")]
pub(crate) fn budget_of(settings: &Settings) -> Option<Duration> {
    settings
        .max_seconds
        .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
}

/// The fields of the settings which are set, by their names in [`crate::solvers::FIELDS`]: a
/// field at its default is no setting an optimizer could ignore.
fn set_fields(settings: &Settings) -> Vec<&'static str> {
    let set = [
        false,
        settings.max_seconds.is_some(),
        settings.gradient_tolerance.is_some(),
        settings.step_tolerance.is_some(),
        settings.cost_tolerance.is_some(),
        settings.max_evaluations.is_some(),
        settings.loss != Loss::Linear,
        settings.f_scale != 1.0,
        !settings.x_scale.is_one(),
        settings.diff_step.is_some(),
        settings.automatic_diff_step.is_some(),
        settings.hessian.is_some(),
        settings.subproblem.is_some(),
    ];
    crate::solvers::FIELDS
        .iter()
        .zip(set)
        .filter_map(|(field, set)| set.then_some(*field))
        .collect()
}

/// Refuses the settings an optimizer would ignore, naming the field: every optimizer reads the
/// fields of the settings its entry of [`crate::METHODS`] lists, so a robust `loss` of the
/// Levenberg-Marquardt, which reads the tolerances, the iterations and the time alone, or a
/// `step_tolerance` of L-BFGS-B, which has no test of the step, would be accepted and do
/// nothing; a differential evolution minimizes the least squares of its members, so a robust
/// `loss` would be minimized by its polish alone, which would compare a robust cost with the
/// linear costs of the population. Options of the block of the optimizer out of their range are
/// refused as well.
///
/// # Errors
///
/// The first such field of the settings.
fn refuse_ignored(settings: &Settings) -> Result<(), FitError> {
    let method = settings.algorithm.method();
    if let Some(field) = set_fields(settings)
        .into_iter()
        .find(|field| !method.settings.contains(field))
    {
        return Err(FitError::Optimizer(format!(
            "has a {field}, which the optimizer {} would ignore: it reads {}",
            method.name,
            method.settings.join(", ")
        )));
    }
    settings.algorithm.check()
}

/// Checks the settings of an optimizer against a problem before a run of it starts: what the
/// trust region or the differential evolution refuse (a bound which is not finite of an
/// evolution, a population, a scale, a tolerance or a time out of its range) and what an
/// optimizer would ignore, so that a fit is refused when it is built and not when its first run
/// starts.
///
/// # Errors
///
/// What [`Driver::new`] refuses.
pub(crate) fn check(
    settings: &Settings,
    problem: &crate::problem::Problem,
) -> Result<(), FitError> {
    let (lower, upper) = problem.bounds();
    let names: Vec<String> = problem.parameters().iter().map(|p| p.id.clone()).collect();
    check_space(settings, &names, &problem.start(), &lower, &upper)
}

/// [`check`] of the parameters of a fit by their names, their start and their bounds, in the
/// space the optimizer searches.
///
/// # Errors
///
/// What [`Driver::new`] refuses.
pub(crate) fn check_space(
    settings: &Settings,
    names: &[String],
    start: &[f64],
    lower: &[f64],
    upper: &[f64],
) -> Result<(), FitError> {
    refuse_ignored(settings)?;
    if let Some(seconds) = settings.max_seconds
        && (seconds.is_nan() || seconds < 0.0)
    {
        return Err(FitError::Optimizer(format!(
            "has the max_seconds {seconds}, and a time is not negative"
        )));
    }
    if settings.algorithm.method().finite_bounds {
        finite_box(settings.algorithm.name(), names, lower, upper)?;
    }
    if matches!(settings.algorithm, Algorithm::LevenbergMarquardt(_))
        || settings.algorithm.of_solvers()
    {
        return Ok(());
    }
    Driver::new(
        settings,
        start,
        lower,
        upper,
        names,
        0,
        crate::trf::Rows::default(),
    )
    .map(|_| ())
}

/// Runs the optimizer of the settings over the problem, from a point of the search space.
///
/// The point is the start of the parameters of the problem for a fit, the best member of a
/// population for the polish of an evolution and the optimum of a fit for a step of a profile.
/// `index` is the run of a fit of several, whose evolution draws from a stream of its own.
#[cfg(feature = "native")]
pub(crate) fn run(
    problem: &Problem,
    settings: &Settings,
    from: &[f64],
    stop: &Stop,
    index: u64,
) -> Result<Fit, FitError> {
    refuse_ignored(settings)?;
    let (lower, upper) = problem.bounds();
    // a parameter of equal bounds is evaluated at its value, which no optimizer searches, as
    // scipy refuses them
    if let Some(parameter) = problem
        .parameters()
        .iter()
        .find(|parameter| parameter.lower == parameter.upper)
    {
        return Err(FitError::Parameter {
            id: parameter.id.clone(),
            message: format!(
                "has the equal bounds [{}, {}], which no optimizer searches",
                parameter.lower, parameter.upper
            ),
        });
    }
    if from.len() != problem.parameters().len() {
        return Err(FitError::Optimizer(format!(
            "was started at {} values of the {} parameters of the fit",
            from.len(),
            problem.parameters().len()
        )));
    }
    let began = Instant::now();
    let budget = budget_of(settings);
    let mut halt = || -> Option<Halt> {
        if stop.stopped() {
            Some(Halt::Stopped)
        } else if budget.is_some_and(|budget| began.elapsed() >= budget) {
            Some(Halt::OutOfTime)
        } else {
            None
        }
    };
    if settings.algorithm.method().finite_bounds {
        let names: Vec<String> = problem.parameters().iter().map(|p| p.id.clone()).collect();
        finite_box(settings.algorithm.name(), &names, &lower, &upper)?;
    }
    let minimum = match settings.algorithm {
        Algorithm::LevenbergMarquardt(_) => levenberg_marquardt_run(problem, settings, from, stop)?,
        algorithm if algorithm.of_solvers() => {
            crate::solvers::run(problem, settings, from, stop, index)?
        }
        _ => {
            let names: Vec<String> = problem.parameters().iter().map(|p| p.id.clone()).collect();
            let mut driver = Driver::new(
                settings,
                from,
                &lower,
                &upper,
                &names,
                index,
                crate::trf::Rows::of(problem),
            )?;
            let mut objective = crate::objective::ProblemObjective {
                problem,
                noise: crate::problem::trial::NoiseTrial::new(problem),
            };
            driver.advance(&mut objective, &mut halt)?
        }
    };
    Ok(Fit {
        values: problem.parameter_values(&minimum.x),
        x: minimum.x,
        cost: minimum.cost,
        residuals: minimum.residuals,
        iterations: minimum.iterations,
        evaluations: minimum.evaluations,
        jacobians: minimum.jacobians,
        status: minimum.status,
        polish_status: minimum.polish_status,
        seconds: began.elapsed().as_secs_f64(),
        trace: minimum.trace,
    })
}

/// The Levenberg-Marquardt of basin over the problem, from a point.
#[cfg(feature = "native")]
fn levenberg_marquardt_run(
    problem: &Problem,
    settings: &Settings,
    from: &[f64],
    stop: &Stop,
) -> Result<Minimum, FitError> {
    let (lower, upper) = problem.bounds();
    let budget = budget_of(settings);
    // the test of the cost relative to the misfit, in place of basin's own where the
    // residuals carry constants
    let mut change = crate::misfit::CostChange::of(settings, problem.data_rows());
    let misfits = crate::misfit::Misfits::of(change.as_ref());
    let solver_settings = crate::misfit::CostChange::basin_settings(settings, change.as_ref());
    // the check of a stop sees the state at the start and at the boundary of every step: its
    // cost is the trace of the run
    let trace = Arc::new(std::sync::Mutex::new(Vec::new()));
    let halt = {
        let stop = stop.clone();
        let trace = Arc::clone(&trace);
        let misfits = misfits.clone();
        move |state: &PointState<Vec<f64>, f64>| -> Option<ApplicationStop> {
            let mut trace = trace
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            record(&mut trace, state.iter(), current_cost(state));
            drop(trace);
            if stop.stopped() {
                return Some(ApplicationStop::new("the fit was stopped"));
            }
            change
                .as_mut()
                .and_then(|change| change.check(state, |x| misfits.at(x)))
        }
    };
    let least_squares = LeastSquares {
        problem,
        lower,
        upper,
        misfits,
    };
    let mut executor = Executor::from_start(
        least_squares,
        levenberg_marquardt!(&solver_settings),
        from.to_vec(),
    )
    .max_iter(settings.max_iterations)
    .stop_when(halt);
    if let Some(budget) = budget {
        executor = executor.max_time(budget);
    }
    let result = executor.run().map_err(fault)?;
    let counts = *result.state.counts();
    let x = result.param().clone();
    let residuals = problem.residuals(&x)?;
    let cost = 0.5 * crate::loss::dot(&residuals, &residuals);
    let mut trace = std::mem::take(
        &mut *trace
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    record(&mut trace, result.iter(), cost);
    Ok(Minimum {
        cost,
        x,
        residuals,
        iterations: result.iter(),
        evaluations: counts.residual_evals.max(counts.cost_evals),
        jacobians: counts.jacobian_evals,
        status: crate::misfit::status(&result.report),
        polish_status: None,
        trace,
    })
}
