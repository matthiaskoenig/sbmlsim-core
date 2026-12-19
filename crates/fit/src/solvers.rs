//! The optimizers of [basin] which a fit runs besides its own trust region and differential
//! evolution: the Levenberg-Marquardt for a box, the gradient based L-BFGS-B, TNC and SLSQP,
//! the derivative free BOBYQA, COBYLA, Nelder-Mead and MADS, and the global CMA-ES, particle
//! swarm, DIRECT and globalized bounded Nelder-Mead.
//!
//! Every one of them minimizes the cost of the fit, half the sum of the squares of its
//! residuals, within the bounds of its parameters, and reads the settings of its block
//! ([`Algorithm`](crate::Algorithm)) and the fields of [`Settings`](crate::Settings) its entry of [`METHODS`]
//! names; a field it would ignore is refused. A gradient is `Jᵀ r` of the jacobian of the
//! engine at the point (its sensitivities, or the difference quotients of the problem), with
//! the residuals and the jacobian out of one batch. On the batch the members of a generation of
//! the particle swarm and the probes of a step of DIRECT are evaluated next to each other on the
//! threads of the problem; CMA-ES evaluates its members one after the other, as basin's bounded
//! CMA-ES does.
//!
//! They run a fit on the batch of the engine (python, rust, the command line) and the fit of a
//! host which simulates itself ([`crate::Asking`]), the same optimizer of `basin_solver!` on
//! either; a function of a test ([`crate::minimize`]) runs the optimizers of the crate alone.

use serde::{Deserialize, Serialize};

use crate::problem::FitError;

/// A field of [`Settings`](crate::Settings) and whether a method reads it.
pub(crate) const FIELDS: [&str; 13] = [
    "max_iterations",
    "max_seconds",
    "gradient_tolerance",
    "step_tolerance",
    "cost_tolerance",
    "max_evaluations",
    "loss",
    "f_scale",
    "x_scale",
    "diff_step",
    "automatic_diff_step",
    "hessian",
    "subproblem",
];

/// The fields of the settings every optimizer of basin reads: its iterations, its time and its
/// evaluations of the cost.
const LIMITS: &[&str] = &["max_iterations", "max_seconds", "max_evaluations"];

/// What an optimizer of a fit is: its name in the settings, its kind, the fields of
/// [`Settings`](crate::Settings) it reads, the fields of its own block and whether it starts at
/// the start of a run.
#[derive(Clone, Copy, Debug)]
pub struct Method {
    /// The name of the optimizer in the settings, `"algorithm": "<name>"` or
    /// `{"<name>": {...}}`.
    pub name: &'static str,
    /// What it is: `"least_squares"`, `"gradient"`, `"derivative_free"` or `"global"`.
    pub kind: &'static str,
    /// The fields of the settings it reads; any other one it is given is refused.
    pub settings: &'static [&'static str],
    /// The fields of its own block.
    pub options: &'static [&'static str],
    /// Whether it starts from the start of a run; a global optimizer which draws its
    /// population or divides the box of the bounds does not.
    pub uses_start: bool,
    /// Whether it needs finite bounds of every parameter in the space it searches.
    pub finite_bounds: bool,
}

/// The optimizers of a fit, the one of every [`Algorithm`](crate::Algorithm).
pub const METHODS: [Method; 14] = [
    Method {
        name: "trust_region",
        kind: "least_squares",
        settings: &FIELDS,
        options: &[],
        uses_start: true,
        finite_bounds: false,
    },
    Method {
        name: "levenberg_marquardt",
        kind: "least_squares",
        settings: &[
            "max_iterations",
            "max_seconds",
            "gradient_tolerance",
            "step_tolerance",
            "cost_tolerance",
        ],
        options: &["tau", "rstep", "theta"],
        uses_start: true,
        finite_bounds: false,
    },
    Method {
        name: "differential_evolution",
        kind: "global",
        settings: &[
            "max_iterations",
            "max_seconds",
            "gradient_tolerance",
            "step_tolerance",
            "cost_tolerance",
            "max_evaluations",
            "x_scale",
            "diff_step",
            "automatic_diff_step",
            "hessian",
            "subproblem",
        ],
        options: &[
            "seed",
            "population",
            "f",
            "dither",
            "cr",
            "tol",
            "atol",
            "polish",
        ],
        uses_start: false,
        finite_bounds: true,
    },
    Method {
        name: "lbfgsb",
        kind: "gradient",
        settings: &[
            "max_iterations",
            "max_seconds",
            "max_evaluations",
            "gradient_tolerance",
            "cost_tolerance",
        ],
        options: &["memory"],
        uses_start: true,
        finite_bounds: false,
    },
    Method {
        name: "tnc",
        kind: "gradient",
        settings: &[
            "max_iterations",
            "max_seconds",
            "max_evaluations",
            "gradient_tolerance",
        ],
        options: &[
            "memory",
            "max_cg_iterations",
            "cg_tolerance",
            "difference_step",
        ],
        uses_start: true,
        finite_bounds: false,
    },
    Method {
        name: "slsqp",
        kind: "gradient",
        settings: LIMITS,
        options: &["accuracy", "max_subproblem_iterations"],
        uses_start: true,
        finite_bounds: false,
    },
    Method {
        name: "bobyqa",
        kind: "derivative_free",
        settings: LIMITS,
        options: &["initial_radius", "final_radius", "interpolation_points"],
        uses_start: true,
        finite_bounds: false,
    },
    Method {
        name: "cobyla",
        kind: "derivative_free",
        settings: LIMITS,
        options: &["initial_radius", "final_radius"],
        uses_start: true,
        finite_bounds: false,
    },
    Method {
        name: "nelder_mead",
        kind: "derivative_free",
        settings: LIMITS,
        options: &[
            "adaptive",
            "simplex_size_tolerance",
            "simplex_cost_tolerance",
        ],
        uses_start: true,
        finite_bounds: false,
    },
    Method {
        name: "mads",
        kind: "derivative_free",
        settings: LIMITS,
        options: &["initial_poll_size", "minimum_poll_size"],
        uses_start: true,
        finite_bounds: false,
    },
    Method {
        name: "cma_es",
        kind: "global",
        settings: LIMITS,
        options: &["seed", "sigma", "population", "distribution_tolerance"],
        uses_start: true,
        finite_bounds: false,
    },
    Method {
        name: "particle_swarm",
        kind: "global",
        settings: LIMITS,
        options: &["seed", "swarm_size", "inertia", "cognitive", "social"],
        uses_start: false,
        finite_bounds: true,
    },
    Method {
        name: "direct",
        kind: "global",
        settings: LIMITS,
        options: &["epsilon", "radius_tolerance", "volume_tolerance"],
        uses_start: false,
        finite_bounds: true,
    },
    Method {
        name: "gbnm",
        kind: "global",
        settings: LIMITS,
        options: &["seed", "restart_candidates", "initial_simplex_fraction"],
        uses_start: true,
        finite_bounds: true,
    },
];

/// The method of a name, [`METHODS`].
#[must_use]
pub fn method(name: &str) -> Option<&'static Method> {
    METHODS.iter().find(|method| method.name == name)
}

/// Refuses a value of an option of a method which is not finite and positive.
fn positive(method: &str, field: &str, value: Option<f64>) -> Result<(), FitError> {
    match value {
        Some(value) if !(value.is_finite() && value > 0.0) => Err(FitError::Optimizer(format!(
            "has the {field} {value} of the {method}, which is finite and positive"
        ))),
        _ => Ok(()),
    }
}

/// Refuses a value of an option of a method which is not finite and not negative.
fn not_negative(method: &str, field: &str, value: Option<f64>) -> Result<(), FitError> {
    match value {
        Some(value) if !(value.is_finite() && value >= 0.0) => Err(FitError::Optimizer(format!(
            "has the {field} {value} of the {method}, which is finite and not negative"
        ))),
        _ => Ok(()),
    }
}

/// Refuses a value of an option of a method which is not in the open interval `(0, 1)`.
fn fraction(method: &str, field: &str, value: Option<f64>) -> Result<(), FitError> {
    match value {
        Some(value) if !(value > 0.0 && value < 1.0) => Err(FitError::Optimizer(format!(
            "has the {field} {value} of the {method}, which is between 0 and 1"
        ))),
        _ => Ok(()),
    }
}

/// Refuses a count of an option of a method below its least.
fn at_least(method: &str, field: &str, value: Option<usize>, least: usize) -> Result<(), FitError> {
    match value {
        Some(value) if value < least => Err(FitError::Optimizer(format!(
            "has the {field} {value} of the {method}, which is at least {least}"
        ))),
        _ => Ok(()),
    }
}

/// The bounded Levenberg-Marquardt of basin, which solves a damped normal equation per step.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Marquardt {
    /// The initial damping `τ`, `μ₀ = τ max diag(JᵀJ)`: smaller (`1e-6`) for a start next to
    /// the optimum, larger (`1`) for one far from it; `1e-3` when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tau: Option<f64>,
    /// How far a start next to a finite bound is moved inside, `rstep * max(1, |bound|)`;
    /// `1e-10` when it is absent, scipy's `make_strictly_feasible`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rstep: Option<f64>,
    /// The share of a step to a bound which is taken, in `(0, 1)`; `0.99995` when it is
    /// absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theta: Option<f64>,
}

impl Marquardt {
    pub(crate) fn check(&self) -> Result<(), FitError> {
        positive("levenberg_marquardt", "tau", self.tau)?;
        positive("levenberg_marquardt", "rstep", self.rstep)?;
        fraction("levenberg_marquardt", "theta", self.theta)
    }
}

/// L-BFGS-B, the limited memory BFGS for a box of Byrd, Lu, Nocedal and Zhu, the `L-BFGS-B` of
/// `scipy.optimize.minimize`: the gradient of the cost, a Cauchy point and a subspace
/// minimization within the bounds. It converges at the projected gradient
/// (`gradient_tolerance`, scipy's `pgtol`) or the relative reduction of the cost
/// (`cost_tolerance`, scipy's `ftol`).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Lbfgsb {
    /// The corrections of the limited memory, scipy's `maxcor`; 10 when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<usize>,
}

impl Lbfgsb {
    pub(crate) fn check(&self) -> Result<(), FitError> {
        at_least("lbfgsb", "memory", self.memory, 1)
    }
}

/// The truncated Newton method for a box of Nash, the `TNC` of `scipy.optimize.minimize`: a
/// conjugate gradient solves the Newton equation of a step, with the products of the Hessian
/// from differences of the gradient. It converges at the projected gradient
/// (`gradient_tolerance`).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tnc {
    /// The pairs of the limited memory preconditioner; 10 when it is absent, 0 for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<usize>,
    /// The iterations of the conjugate gradient of a step, at least 1; 50 when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_cg_iterations: Option<usize>,
    /// The residual of the conjugate gradient relative to the gradient, in `(0, 1)`; 0.5 when
    /// it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cg_tolerance: Option<f64>,
    /// The relative step of the differences of the gradient, in `[√ε, 0.1]`; `√ε` when it is
    /// absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub difference_step: Option<f64>,
}

impl Tnc {
    pub(crate) fn check(&self) -> Result<(), FitError> {
        at_least("tnc", "max_cg_iterations", self.max_cg_iterations, 1)?;
        fraction("tnc", "cg_tolerance", self.cg_tolerance)?;
        match self.difference_step {
            Some(step) if !(step >= f64::EPSILON.sqrt() && step <= 0.1) => {
                Err(FitError::Optimizer(format!(
                    "has the difference_step {step} of the tnc, which is between √ε and 0.1"
                )))
            }
            _ => Ok(()),
        }
    }
}

/// The sequential least squares programming of Kraft, the `SLSQP` of `scipy.optimize.minimize`:
/// a quadratic program of a quasi-Newton model per step, for few parameters.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Slsqp {
    /// The accuracy of the optimum, scipy's `ftol`; `1e-6` when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accuracy: Option<f64>,
    /// The iterations of the quadratic program of a step; basin's when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_subproblem_iterations: Option<usize>,
}

impl Slsqp {
    pub(crate) fn check(&self) -> Result<(), FitError> {
        not_negative("slsqp", "accuracy", self.accuracy)?;
        at_least(
            "slsqp",
            "max_subproblem_iterations",
            self.max_subproblem_iterations,
            1,
        )
    }
}

/// BOBYQA of Powell, the bounded optimization by quadratic approximation: a quadratic model of
/// the cost interpolated in a trust region, without derivatives. The radius shrinks from
/// `initial_radius` to `final_radius`, where it converges (`RhoTolerance`).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bobyqa {
    /// The initial radius of the trust region in the search space; 1 when it is absent, and
    /// at most a quarter of the narrowest box.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_radius: Option<f64>,
    /// The final radius, the accuracy of the optimum; `1e-6` when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_radius: Option<f64>,
    /// The points of the interpolation, between `n + 2` and `(n + 1)(n + 2) / 2`; `2n + 1`
    /// when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interpolation_points: Option<usize>,
}

impl Bobyqa {
    pub(crate) fn check(&self) -> Result<(), FitError> {
        radii("bobyqa", self.initial_radius, self.final_radius)
    }
}

/// Refuses radii which are not positive or whose final one is larger than the initial one.
fn radii(method: &str, initial: Option<f64>, last: Option<f64>) -> Result<(), FitError> {
    positive(method, "initial_radius", initial)?;
    positive(method, "final_radius", last)?;
    let initial = initial.unwrap_or(1.0);
    let last = last.unwrap_or(1e-6);
    if last > initial {
        return Err(FitError::Optimizer(format!(
            "has the final_radius {last} of the {method} above its initial_radius {initial}"
        )));
    }
    Ok(())
}

/// COBYLA of Powell, the constrained optimization by linear approximation: a linear model of
/// the cost in a trust region, without derivatives, with the bounds as constraints.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cobyla {
    /// The initial radius of the trust region; 1 when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_radius: Option<f64>,
    /// The final radius, the accuracy of the optimum; `1e-6` when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_radius: Option<f64>,
}

impl Cobyla {
    pub(crate) fn check(&self) -> Result<(), FitError> {
        radii("cobyla", self.initial_radius, self.final_radius)
    }
}

/// The simplex of Nelder and Mead, without derivatives, whose trial points are projected into
/// the bounds.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct NelderMead {
    /// The coefficients of Gao and Han, which adapt to the dimension, scipy's `adaptive`;
    /// the standard ones when false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub adaptive: bool,
    /// The size of the simplex it converges at, scipy's `xatol`; basin's when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub simplex_size_tolerance: Option<f64>,
    /// The spread of the costs of the simplex it converges at, scipy's `fatol`; basin's when
    /// it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub simplex_cost_tolerance: Option<f64>,
}

impl NelderMead {
    pub(crate) fn check(&self) -> Result<(), FitError> {
        not_negative(
            "nelder_mead",
            "simplex_size_tolerance",
            self.simplex_size_tolerance,
        )?;
        not_negative(
            "nelder_mead",
            "simplex_cost_tolerance",
            self.simplex_cost_tolerance,
        )
    }
}

/// The mesh adaptive direct search (OrthoMADS) of Audet and Dennis, without derivatives, which
/// polls the cost on a mesh that it refines until its poll size reaches `minimum_poll_size`
/// (`MeshTolerance`).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mads {
    /// The initial poll size in the search space; 1 when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_poll_size: Option<f64>,
    /// The poll size it converges at; `1e-6` when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_poll_size: Option<f64>,
}

impl Mads {
    pub(crate) fn check(&self) -> Result<(), FitError> {
        positive("mads", "initial_poll_size", self.initial_poll_size)?;
        positive("mads", "minimum_poll_size", self.minimum_poll_size)
    }
}

/// The covariance matrix adaptation evolution strategy of Hansen for a box (an adaptive
/// quadratic penalty of the bounds), the global search of `pycma`: a generation of `population`
/// members around the mean, which starts at the start of the run, is evaluated next to each
/// other on the threads of the problem.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CmaEs {
    /// The seed of the draws; the run `k` of a fit of several draws from the child seed `k`
    /// of it.
    pub seed: u64,
    /// The initial step size in the search space; a quarter of the narrowest finite box, or 1
    /// without a finite one, when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sigma: Option<f64>,
    /// The members of a generation, `λ`, at least 4; `4 + ⌊3 ln n⌋` when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub population: Option<usize>,
    /// The size of the distribution it converges at, `σ max dᵢ` (`TolX`); no test when it is
    /// absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distribution_tolerance: Option<f64>,
}

impl CmaEs {
    pub(crate) fn check(&self) -> Result<(), FitError> {
        positive("cma_es", "sigma", self.sigma)?;
        at_least("cma_es", "population", self.population, 4)?;
        not_negative(
            "cma_es",
            "distribution_tolerance",
            self.distribution_tolerance,
        )
    }
}

/// The global best particle swarm of Standard PSO 2006, whose particles start uniform in the
/// box of the bounds: the particles of an iteration are evaluated next to each other on the
/// threads of the problem.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParticleSwarm {
    /// The seed of the draws; the run `k` of a fit of several draws from the child seed `k`
    /// of it.
    pub seed: u64,
    /// The particles; `10 + ⌊2 √n⌋` when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swarm_size: Option<usize>,
    /// The inertia of a velocity; `1 / (2 ln 2)` when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inertia: Option<f64>,
    /// The pull to the best point of a particle; `0.5 + ln 2` when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cognitive: Option<f64>,
    /// The pull to the best point of the swarm; `0.5 + ln 2` when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub social: Option<f64>,
}

impl ParticleSwarm {
    pub(crate) fn check(&self) -> Result<(), FitError> {
        at_least("particle_swarm", "swarm_size", self.swarm_size, 1)?;
        not_negative("particle_swarm", "inertia", self.inertia)?;
        not_negative("particle_swarm", "cognitive", self.cognitive)?;
        not_negative("particle_swarm", "social", self.social)
    }
}

/// DIRECT of Jones, Perttunen and Stuckman, the division of rectangles: a deterministic global
/// search of the box of the bounds, which divides the rectangles which may hold the optimum.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Direct {
    /// The factor of a potential improvement; `1e-4` when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub epsilon: Option<f64>,
    /// The radius of the best rectangle in the unit box it converges at; `1e-6` when it is
    /// absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius_tolerance: Option<f64>,
    /// The volume of the best rectangle relative to the box it converges at; no test when it
    /// is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_tolerance: Option<f64>,
}

impl Direct {
    pub(crate) fn check(&self) -> Result<(), FitError> {
        not_negative("direct", "epsilon", self.epsilon)?;
        not_negative("direct", "radius_tolerance", self.radius_tolerance)?;
        not_negative("direct", "volume_tolerance", self.volume_tolerance)
    }
}

/// The globalized bounded Nelder-Mead of Luersen and Le Riche: restarts of a bounded
/// Nelder-Mead from points away from the earlier ones, the first from the start of the run.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Gbnm {
    /// The seed of the draws; the run `k` of a fit of several draws from the child seed `k`
    /// of it.
    pub seed: u64,
    /// The candidates a restart chooses its start from, at least 1; 10 when it is absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restart_candidates: Option<usize>,
    /// The size of the initial simplex relative to the box, in `(0, 1)`; 0.05 when it is
    /// absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_simplex_fraction: Option<f64>,
}

impl Gbnm {
    pub(crate) fn check(&self) -> Result<(), FitError> {
        at_least("gbnm", "restart_candidates", self.restart_candidates, 1)?;
        fraction(
            "gbnm",
            "initial_simplex_fraction",
            self.initial_simplex_fraction,
        )
    }
}

/// The seed of the run `run` of a fit of several, the child seed of [`sbmlsim_abi::draws`]: the
/// seed itself for the first run.
pub(crate) fn seed_of(seed: u64, run: u64) -> u64 {
    sbmlsim_abi::draws::child_seed(seed, run)
}

/// The initial step size of a CMA-ES without one: a quarter of the narrowest finite box, one
/// without a finite box.
pub(crate) fn sigma_of(lower: &[f64], upper: &[f64]) -> f64 {
    lower
        .iter()
        .zip(upper)
        .map(|(low, high)| high - low)
        .filter(|width| width.is_finite() && *width > 0.0)
        .fold(None, |least: Option<f64>, width| {
            Some(least.map_or(width, |l| l.min(width)))
        })
        .map_or(1.0, |width| 0.25 * width)
}

/// The residuals of a point as the optimizers see them: one which is not finite is
/// [`crate::FAILED_RESIDUAL`], the failure of the point.
pub(crate) fn finite(mut residuals: Vec<f64>) -> Vec<f64> {
    for value in &mut residuals {
        if !value.is_finite() {
            *value = crate::FAILED_RESIDUAL;
        }
    }
    residuals
}

/// The gradient `Jᵀ r` of the cost of residuals whose jacobian is `jacobian`, row major, the
/// rows of failed residuals taken as zero.
pub(crate) fn gradient_of(jacobian: Vec<f64>, residuals: &[f64], n: usize) -> Vec<f64> {
    let jacobian = crate::trf::without_failed_rows(jacobian, residuals);
    let mut gradient = vec![0.0; n];
    for (row, residual) in jacobian.chunks(n).zip(residuals) {
        for (g, value) in gradient.iter_mut().zip(row) {
            *g += value * residual;
        }
    }
    gradient
}

/// Builds the optimizer of basin of the settings, the run `$run` of a fit of several, and
/// hands it to the macro `$go` with where it starts: `$go!(solver, from start)` for one which
/// starts at the start of the run, `$go!(solver, state state)` for one which starts from a
/// state of its own (the particle swarm, DIRECT). The batch ([`run`]) and a host
/// ([`crate::Asking`]) run the same optimizer; `$population` is the macro which gives the
/// optimizer of a population (the particle swarm, DIRECT) its evaluation of the members of a
/// generation, next to each other on the pool of the batch or one after the other for a host,
/// which asks for them in their order. Either gives the same trajectory.
macro_rules! basin_solver {
    ($settings:expr, $run:expr, $sigma:expr, $from:expr, $go:ident, $population:ident) => {{
        let settings: &$crate::Settings = $settings;
        match settings.algorithm {
                $crate::Algorithm::Lbfgsb(options) => {
                    let mut solver = ::basin::Lbfgsb::new()
                        .with_absolute_projected_gradient_tolerance(settings.gradient_tolerance)
                        .with_relative_cost_reduction_tolerance(settings.cost_tolerance);
                    if let Some(memory) = options.memory {
                        solver = solver.with_m_capacity(memory);
                    }
                    $go!(solver, from $from)
                }
                $crate::Algorithm::Tnc(options) => {
                    let mut solver = ::basin::Tnc::new()
                        .with_absolute_projected_gradient_tolerance(settings.gradient_tolerance);
                    if let Some(memory) = options.memory {
                        solver = solver.with_memory(memory);
                    }
                    if let Some(limit) = options.max_cg_iterations {
                        solver = solver.with_max_cg_iterations(limit);
                    }
                    if let Some(tolerance) = options.cg_tolerance {
                        solver = solver.with_relative_cg_residual_tolerance(tolerance);
                    }
                    if let Some(step) = options.difference_step {
                        solver = solver.with_difference_step(step);
                    }
                    $go!(solver, from $from)
                }
                $crate::Algorithm::Slsqp(options) => {
                    let mut solver = ::basin::Slsqp::new();
                    if let Some(accuracy) = options.accuracy {
                        solver = solver.with_absolute_accuracy_tolerance(accuracy);
                    }
                    if let Some(limit) = options.max_subproblem_iterations {
                        solver = solver.with_max_subproblem_iterations(limit);
                    }
                    $go!(solver, from $from)
                }
                $crate::Algorithm::Bobyqa(options) => {
                    let mut solver = ::basin::Bobyqa::new();
                    if let Some(radius) = options.initial_radius {
                        solver = solver.with_initial_radius(radius);
                    }
                    if let Some(radius) = options.final_radius {
                        solver = solver.with_final_radius(radius);
                    }
                    if let Some(points) = options.interpolation_points {
                        solver = solver.with_npt(points);
                    }
                    $go!(solver, from $from)
                }
                $crate::Algorithm::Cobyla(options) => {
                    let mut solver = ::basin::Cobyla::new();
                    if let Some(radius) = options.initial_radius {
                        solver = solver.with_initial_radius(radius);
                    }
                    if let Some(radius) = options.final_radius {
                        solver = solver.with_final_radius(radius);
                    }
                    $go!(solver, from $from)
                }
                $crate::Algorithm::NelderMead(options) => {
                    let solver = if options.adaptive {
                        ::basin::NelderMead::adaptive()
                    } else {
                        ::basin::NelderMead::new()
                    };
                    let mut solver = solver.projected();
                    if let Some(tolerance) = options.simplex_size_tolerance {
                        solver = solver.with_absolute_simplex_size_tolerance(tolerance);
                    }
                    if let Some(tolerance) = options.simplex_cost_tolerance {
                        solver = solver.with_absolute_simplex_cost_tolerance(tolerance);
                    }
                    $go!(solver, from $from)
                }
                $crate::Algorithm::Mads(options) => {
                    let mut solver = ::basin::Mads::new();
                    if let Some(size) = options.initial_poll_size {
                        solver = solver.with_initial_poll_size(size);
                    }
                    if let Some(size) = options.minimum_poll_size {
                        solver = solver.with_minimum_poll_size(size);
                    }
                    $go!(solver.bounded(), from $from)
                }
                $crate::Algorithm::CmaEs(options) => {
                    let mut solver = ::basin::BoundedCmaEs::<Vec<f64>, ::basin::DenseMatrix>::new(
                        $crate::solvers::seed_of(options.seed, $run),
                        options.sigma.unwrap_or($sigma),
                    )
                    .with_absolute_distribution_size_tolerance(options.distribution_tolerance);
                    if let Some(population) = options.population {
                        solver = solver.with_lambda(population);
                    }
                    $go!(solver, from $from)
                }
                $crate::Algorithm::ParticleSwarm(options) => {
                    let mut solver = ::basin::GlobalBestPso::new($crate::solvers::seed_of(options.seed, $run));
                    if let Some(size) = options.swarm_size {
                        solver = solver.with_swarm_size(size);
                    }
                    if let Some(inertia) = options.inertia {
                        solver = solver.with_inertia(inertia);
                    }
                    if let Some(cognitive) = options.cognitive {
                        solver = solver.with_cognitive(cognitive);
                    }
                    if let Some(social) = options.social {
                        solver = solver.with_social(social);
                    }
                    $go!($population!(solver), state ::basin::PopulationProgress::<Vec<f64>>::empty())
                }
                $crate::Algorithm::Direct(options) => {
                    let mut solver = ::basin::Direct::new();
                    if let Some(epsilon) = options.epsilon {
                        solver = solver.with_epsilon(epsilon);
                    }
                    if let Some(tolerance) = options.radius_tolerance {
                        solver = solver.with_absolute_radius_tolerance(tolerance);
                    }
                    if let Some(tolerance) = options.volume_tolerance {
                        solver = solver.with_relative_volume_tolerance(tolerance);
                    }
                    // DIRECT starts at the center of the box, whatever the start of the run
                    $go!($population!(solver), state ::basin::PointState::new($from.to_vec()))
                }
                $crate::Algorithm::Gbnm(options) => {
                    let mut solver = ::basin::Gbnm::new($crate::solvers::seed_of(options.seed, $run));
                    if let Some(count) = options.restart_candidates {
                        solver = solver.with_restart_candidates(count);
                    }
                    if let Some(fraction) = options.initial_simplex_fraction {
                        solver = solver.with_initial_simplex_fraction(fraction);
                    }
                    $go!(solver, from $from)
                }
                $crate::Algorithm::TrustRegion
                | $crate::Algorithm::LevenbergMarquardt(_)
                | $crate::Algorithm::DifferentialEvolution(_) => {
                    unreachable!("the optimizers of the crate run in `optimize::run`")
                }
        }
    }};
}
pub(crate) use basin_solver;

#[cfg(feature = "native")]
pub(crate) use native::run;

#[cfg(feature = "native")]
mod native {
    use basin::{
        ApplicationStop, BoxBounds, ConstraintDescription, ConstraintSet, Constraints,
        CostFunction, EvaluationKind, Executor, Gradient, State,
    };
    use std::sync::{Arc, Mutex, PoisonError};

    use super::{finite, gradient_of, sigma_of};

    use crate::Settings;
    use crate::misfit::{CostChange, Misfits};
    use crate::optimize::{Minimum, Stop, best_cost, best_param, budget_of, fault, record};
    use crate::problem::{FitError, Problem};

    /// A [`Problem`] as a minimization of basin within its bounds: the cost of a point and its
    /// gradient `Jᵀ r`.
    struct Cost<'a> {
        problem: &'a Problem,
        lower: Vec<f64>,
        upper: Vec<f64>,
        /// The misfits of the points it evaluated, which the test of the cost reads.
        misfits: Misfits,
    }

    impl CostFunction for Cost<'_> {
        type Param = Vec<f64>;
        type Output = f64;
        type Error = FitError;

        fn cost(&self, x: &Vec<f64>) -> Result<f64, FitError> {
            let residuals = finite(self.problem.residuals(x)?);
            self.misfits.note(x, &residuals);
            Ok(0.5 * crate::loss::dot(&residuals, &residuals))
        }
    }

    impl Cost<'_> {
        fn linearize(&self, x: &[f64]) -> Result<(Vec<f64>, Vec<f64>), FitError> {
            let linearized = self.problem.linearize(x)?;
            let residuals = finite(linearized.residuals);
            self.misfits.note(x, &residuals);
            let gradient = gradient_of(linearized.jacobian, &residuals, x.len());
            Ok((residuals, gradient))
        }
    }

    impl Gradient for Cost<'_> {
        type Gradient = Vec<f64>;

        fn gradient(&self, x: &Vec<f64>) -> Result<Vec<f64>, FitError> {
            self.linearize(x).map(|(_, gradient)| gradient)
        }

        fn cost_and_gradient(&self, x: &Vec<f64>) -> Result<(f64, Vec<f64>), FitError> {
            // The first trajectory of the differences is the ordinary cost evaluation.
            // A sensitivity solve, however, can take different integration steps. Keep
            // the objective of the original (state-only) solve for that case.
            if self.problem.jacobian_of() == crate::JacobianChoice::Sensitivities {
                return Ok((self.cost(x)?, self.gradient(x)?));
            }
            let (residuals, gradient) = self.linearize(x)?;
            Ok((0.5 * crate::loss::dot(&residuals, &residuals), gradient))
        }
    }

    impl Constraints for Cost<'_> {
        type Set = ConstraintSet<BoxBounds<Vec<f64>>>;

        fn constraints(&self) -> <Self::Set as ConstraintDescription>::Borrowed<'_> {
            ConstraintSet::new().with_bounds(BoxBounds::new(Some(&self.lower), Some(&self.upper)))
        }
    }

    /// Runs a solver of basin over the cost of a problem from a point with the limits of the
    /// settings, and gives its minimum with the residuals of its best point.
    macro_rules! solve {
        ($cost:expr, $solver:expr, $from:expr, $settings:expr, $stop:expr, $trace:expr, $change:expr) => {{
            let executor = Executor::from_start($cost, $solver, $from.to_vec());
            solve!(@limits executor, $settings, $stop, $trace, $change)
        }};
        ($cost:expr, $solver:expr, state $state:expr, $settings:expr, $stop:expr, $trace:expr, $change:expr) => {{
            let executor = Executor::new($cost, $solver, $state);
            solve!(@limits executor, $settings, $stop, $trace, $change)
        }};
        (@limits $executor:expr, $settings:expr, $stop:expr, $trace:expr, $change:expr) => {{
            let settings: &Settings = $settings;
            let stop: Stop = $stop.clone();
            let trace: Arc<Mutex<Vec<f64>>> = Arc::clone($trace);
            let (mut change, misfits): (Option<CostChange>, Misfits) = $change;
            // the check of a stop sees the state at the start and at the boundary of every
            // step: the cost of its best point is the trace of the run, and the test of the
            // cost relative to the misfit runs there in place of basin's own
            let mut executor = $executor.max_iter(settings.max_iterations).stop_when(move |state| {
                record(
                    &mut trace.lock().unwrap_or_else(PoisonError::into_inner),
                    state.iter(),
                    best_cost(state),
                );
                if stop.stopped() {
                    return Some(ApplicationStop::new("the fit was stopped"));
                }
                change
                    .as_mut()
                    .and_then(|change| change.check(state, |x| misfits.at(x)))
            });
            if let Some(budget) = budget_of(settings) {
                executor = executor.max_time(budget);
            }
            if let Some(evaluations) = settings.max_evaluations {
                executor = executor.max_evaluations(EvaluationKind::Cost, evaluations);
            }
            let result = executor.run().map_err(fault)?;
            let counts = result.counts;
            (
                best_param(&result.state).clone(),
                result.iter(),
                counts.cost_evals + counts.residual_evals,
                counts.gradient_evals + counts.jacobian_evals,
                crate::misfit::status(&result.report),
            )
        }};
    }

    /// Runs the optimizer of basin of the settings over the problem from a point, the run
    /// `run` of a fit of several.
    ///
    /// # Errors
    ///
    /// An evaluation which fails, and an optimizer which fails in itself.
    pub(crate) fn run(
        problem: &Problem,
        settings: &Settings,
        from: &[f64],
        stop: &Stop,
        run: u64,
    ) -> Result<Minimum, FitError> {
        let (lower, upper) = problem.bounds();
        let sigma = sigma_of(&lower, &upper);
        // the test of the cost relative to the misfit, in place of basin's own where the
        // residuals carry constants
        let change = CostChange::of(settings, problem.data_rows());
        let misfits = Misfits::of(change.as_ref());
        let solver_settings = CostChange::basin_settings(settings, change.as_ref());
        let cost = Cost {
            problem,
            lower,
            upper,
            misfits: misfits.clone(),
        };
        let trace = Arc::new(Mutex::new(Vec::new()));
        let (x, iterations, evaluations, jacobians, status) = problem.install(|| {
            macro_rules! go {
                ($solver:expr, from $from:expr) => {
                    solve!(cost, $solver, $from, settings, stop, &trace, (change, misfits))
                };
                ($solver:expr, state $state:expr) => {
                    solve!(cost, $solver, state $state, settings, stop, &trace, (change, misfits))
                };
            }
            // the members of a generation are evaluated next to each other on the pool of the
            // batch, which basin opts into per solver
            macro_rules! parallel {
                ($solver:expr) => {
                    $solver.with_parallel_evaluation()
                };
            }
            Ok::<_, FitError>(super::basin_solver!(
                &solver_settings,
                run,
                sigma,
                from,
                go,
                parallel
            ))
        })?;
        let residuals = finite(problem.residuals(&x)?);
        let cost = 0.5 * crate::loss::dot(&residuals, &residuals);
        let mut trace = std::mem::take(&mut *trace.lock().unwrap_or_else(PoisonError::into_inner));
        record(&mut trace, iterations, cost);
        Ok(Minimum {
            cost,
            x,
            residuals,
            iterations,
            evaluations,
            jacobians,
            status,
            polish_status: None,
            trace,
        })
    }
}
