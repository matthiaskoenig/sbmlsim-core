//! The trust region reflective of `scipy.optimize.least_squares` (`method="trf"`,
//! `tr_solver="exact"`), the least squares optimizer of a fit.
//!
//! This is scipy's `trf_bounds` and `trf_no_bounds` (`scipy/optimize/_lsq/trf.py` and
//! `common.py`, BSD-3-Clause) step for step: the scaling of Coleman and Li, the variables in the
//! hat space of the `x_scale`, the subproblem of Moré on one singular value decomposition of the
//! augmented jacobian, the choice between the step, its reflection at the bound it hits and the
//! scaled gradient, the update of the radius, the robust loss of the residuals and the
//! termination by `ftol`, `xtol` and `gtol` as scipy defines them:
//!
//! - `gtol`: `||g * v||_inf < gtol` at the top of an iteration (`||g||_inf` without bounds),
//!   with `g = J^T f` and `v` the scaling vector of Coleman and Li;
//! - `ftol`: `dF < ftol * F` with a ratio of the actual and the predicted reduction above 0.25,
//!   `F` the cost before the step and `dF` its reduction; `F` is the misfit, the cost of the
//!   rows of the data alone, for a problem whose other rows carry the constants of a
//!   likelihood or of priors ([`Rows::data`]), where scipy's `F` would be inflated by them;
//! - `xtol`: `||dx|| < xtol * (xtol + ||x||)`, of every trial step, an accepted one or not;
//! - `max_nfev`: the evaluations of the residuals, 100 per variable when it is not given, the
//!   points of a difference quotient not counted.
//!
//! The jacobian is the one of the engine where the objective has one, else the forward
//! differences of `approx_derivative` with the relative step `diff_step`
//! ([`crate::scaling::forward_steps`]). The trajectory is scipy's but not its bits: the singular
//! value decomposition is the Jacobi one of [`crate::svd`] and not the one of LAPACK.
//!
//! The model of a step is scipy's Gauss-Newton one, `|f + J s|^2 / 2`, or, with the `hessian`
//! `"bfgs"` of the settings ([`Hessian`]), `g's + s'Bs/2` of a BFGS approximation `B` of the
//! Hessian of the cost, the model of the trust region of fides (Fröhlich and Sorger 2022) with
//! its BFGS update, from the Gauss-Newton matrix of the start and a radius of one (`J'J` carries
//! the scale of the problem, which the identity of fides' default does not). The subproblem
//! stays the one of scipy: the rows of the model are the factor `R` of `B = R'R` and the
//! residuals `R^-T g`, whose `J'f` is the gradient and whose `J'J` is `B`, so the scaling of
//! Coleman and Li, the reflections, the update of the radius and the tests of convergence are
//! the same.
//!
//! The subproblem of a step is scipy's exact one, or with the `subproblem` `"two_dimensional"`
//! of the settings ([`Subproblem`]) the one of fides in the subspace of the Newton step and
//! the gradient ([`crate::subspace`]), the default of the Gauss-Newton model. Either step goes
//! through the same choice of the reflection, the update of the radius and the tests.
//!
//! One rule is not scipy's, kept from the optimizer of basin before: the initial radius of a
//! start whose norm is at most `1e-6` of the box of the finite bounds is one, the radius scipy
//! takes for a start of zero, where scipy takes the scaled norm of the start, which collapses
//! the radius of a start next to zero (`x = 1e-16` of a parameter which is 1 on a logarithmic
//! scale) to below its rounding, see `optimize::radius`. Every other start takes scipy's radius.
//!
//! An iteration is one call of [`Trf::step`], which changes the optimizer only when it
//! completes: an evaluation which a host has not given yet ends the call with the error of the
//! objective and the next call runs the iteration again from where it began, so a host which
//! is asked for its evaluations (`crate::Asking`) drives the same arithmetic as the batch.

use serde::{Deserialize, Serialize};

use crate::loss::{Loss, dot, robust_scaling};
use crate::objective::Objective;
use crate::problem::FitError;
use crate::scaling::{forward_steps, jacobian_scale};
use crate::svd::svd;

/// The machine epsilon.
const EPS: f64 = f64::EPSILON;

/// Why a least squares optimizer stopped, scipy's `status` and the ones of the engine.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Status {
    /// `gtol`, scipy's status 1.
    Gradient,
    /// `ftol`, scipy's status 2.
    Cost,
    /// `xtol`, scipy's status 3.
    Step,
    /// `ftol` and `xtol` at once, scipy's status 4.
    CostAndStep,
    /// The evaluations of `max_nfev`, scipy's status 0.
    MaxEvaluations,
    /// The iterations of the settings of the engine.
    MaxIterations,
    /// The time of the settings of the engine.
    MaxTime,
    /// The caller stopped the fit.
    Stopped,
    /// The subproblem could not be solved: the jacobian is not finite, or the singular value
    /// decomposition of the augmented jacobian did not converge in its sweeps
    /// ([`crate::svd`]).
    Failed,
}

/// The status of a run of a fit which failed with an error of its own (of its optimizer, of a
/// simulation which failed otherwise than its integration, of a function of the host), see
/// `fit_reporting_runs` and [`crate::Asking::messages`]: a status which is no convergence, whose
/// run carries the error as its message.
pub const FAILED_RUN: &str = "Failed";

/// The statuses of a fit whose optimizer converged, scipy's `success`: the trust region at its
/// `gtol`, `ftol`, `xtol` or both of the latter, a differential evolution whose population
/// converged, and the convergence tests of the optimizers of basin. The status of a run is always one name, of an evolution the one of its
/// population, and the status of its polish a field of its own (`polish_status`). The one
/// vocabulary of the statuses a host reads, the `CONVERGED` of sbmlsim's `fit_core` among
/// them.
pub const CONVERGED: [&str; 14] = [
    "SolverConverged",
    "RelativeCostTolerance",
    "RelativeParamTolerance",
    "RelativeCostAndParamTolerance",
    "PopulationConverged",
    // the convergences of the optimizers of basin ([`crate::solvers`])
    "GradientTolerance",
    "RelativeGradientTolerance",
    "ProjectedGradientTolerance",
    "ParamTolerance",
    "CostTolerance",
    "SimplexTolerance",
    "CmaEsTolerance",
    "RhoTolerance",
    "MeshTolerance",
];

impl Status {
    /// The name of the status in a fit.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Status::Gradient => "SolverConverged",
            Status::Cost => "RelativeCostTolerance",
            Status::Step => "RelativeParamTolerance",
            Status::CostAndStep => "RelativeCostAndParamTolerance",
            Status::MaxEvaluations => "MaxEvaluations",
            Status::MaxIterations => "MaxIter",
            Status::MaxTime => "MaxTime",
            Status::Stopped => "UserRequested",
            Status::Failed => "SolverFailed",
        }
    }

    /// Whether the optimizer converged, scipy's `success` (`status > 0`), which the test of
    /// [`CONVERGED`] checks against; a fit reads the names of the statuses.
    #[cfg(test)]
    fn success(&self) -> bool {
        matches!(
            self,
            Status::Gradient | Status::Cost | Status::Step | Status::CostAndStep
        )
    }
}

/// The Hessian of the model of a step of the trust region.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Hessian {
    /// `J'J` of the jacobian of the residuals, the Gauss-Newton model of scipy.
    GaussNewton,
    /// The BFGS approximation of the Hessian of the cost from the gradients `J'f` of the
    /// points the trust region moves to, the model of fides: it starts at the Gauss-Newton
    /// matrix of the start and a radius of one. The model of a hierarchical fit, whose
    /// profiled residuals have a Gauss-Newton matrix far from the Hessian of their cost.
    Bfgs,
}

impl Hessian {
    /// The Hessian of the settings, else the one of a fit whose problem is `profiled` over an
    /// inner problem or not: BFGS for a hierarchical fit, Gauss-Newton for any other.
    pub(crate) fn of(settings: Option<Hessian>, profiled: bool) -> Hessian {
        settings.unwrap_or(if profiled {
            Hessian::Bfgs
        } else {
            Hessian::GaussNewton
        })
    }
}

/// How the trust region solves the subproblem of a step, `min g's + s'Bs/2` within its
/// radius in the space of the scaling of Coleman and Li.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Subproblem {
    /// Exactly, scipy's `tr_solver="exact"`: the subproblem of Moré on one singular value
    /// decomposition of the augmented rows of the model.
    Exact,
    /// In the subspace of the Newton step and the gradient (of the direction of negative
    /// curvature and the scaled signs of the gradient for an indefinite model), the default of
    /// fides, see [`crate::subspace`].
    TwoDimensional,
}

impl Subproblem {
    /// The subproblem of the settings, else the one of the model of the Hessian: the subspace
    /// for the Gauss-Newton model (the default of a fit of every parameter), the exact one for
    /// the BFGS model (the default of a hierarchical fit). Measured on the PEtab benchmark
    /// problems, the subspace reaches the optimum from more starts with the Gauss-Newton model
    /// and from fewer with the BFGS one, see `docs/fitting.md`.
    pub(crate) fn of(settings: Option<Subproblem>, hessian: Hessian) -> Subproblem {
        settings.unwrap_or(match hessian {
            Hessian::GaussNewton => Subproblem::TwoDimensional,
            Hessian::Bfgs => Subproblem::Exact,
        })
    }
}

/// What a trust region knows of the residuals of the problem it fits besides their values.
#[derive(Clone, Debug, Default)]
pub(crate) struct Rows {
    /// Whether they are profiled over an inner problem, which chooses the Hessian of the
    /// model where the settings do not, see [`Hessian::of`].
    pub profiled: bool,
    /// Which rows are the ones of the data, whose cost (the misfit) the cost tolerance is
    /// relative to, see [`crate::Problem::data_rows`]; `None` for every row, scipy's test.
    pub data: Option<Vec<bool>>,
}

impl Rows {
    /// The rows of the residuals of a problem.
    pub(crate) fn of(problem: &crate::Problem) -> Rows {
        Rows {
            profiled: problem.profiled(),
            data: problem.data_rows(),
        }
    }
}

/// What a least squares optimizer runs with, its settings resolved for a problem.
#[derive(Clone, Debug)]
pub(crate) struct Config {
    pub lower: Vec<f64>,
    pub upper: Vec<f64>,
    /// `ftol`, zero for none.
    pub ftol: f64,
    /// `xtol`, zero for none.
    pub xtol: f64,
    /// `gtol`, zero for none.
    pub gtol: f64,
    pub loss: Loss,
    pub f_scale: f64,
    /// The scale of the variables, `None` for `"jac"`.
    pub x_scale: Option<Vec<f64>>,
    pub max_nfev: u64,
    pub max_iterations: u64,
    /// The relative step of the forward differences, `None` for the rule of no `diff_step`
    /// with [`crate::DIFF_STEP`], see [`forward_steps`].
    pub diff_step: Option<f64>,
    pub default_step: f64,
    /// The Hessian of the model of a step.
    pub hessian: Hessian,
    /// How the subproblem of a step is solved.
    pub subproblem: Subproblem,
    /// The rows of the data, whose cost the cost tolerance is relative to; `None` for every
    /// row.
    pub data_rows: Option<Vec<bool>>,
}

impl Config {
    /// Checks the settings of the optimizer for `n` variables, of a fit whose residuals are
    /// `rows`: profiled over an inner problem or not, which chooses the Hessian of its model
    /// where the settings do not, and the rows of their data.
    pub(crate) fn of(
        settings: &crate::Settings,
        lower: &[f64],
        upper: &[f64],
        rows: &Rows,
    ) -> Result<Config, FitError> {
        let n = lower.len();
        let x_scale = settings.x_scale.values(n).map_err(FitError::Optimizer)?;
        if !settings.f_scale.is_finite() || settings.f_scale <= 0.0 {
            return Err(FitError::Optimizer(format!(
                "has the f_scale {}, and a scale of the residuals is positive and finite",
                settings.f_scale
            )));
        }
        let diff_step = settings.diff_step;
        if let Some(step) = diff_step
            && (!step.is_finite() || step < 0.0)
        {
            return Err(FitError::Optimizer(format!(
                "has the diff_step {step}, and a relative step is finite and not negative"
            )));
        }
        let default_step = match settings.automatic_diff_step {
            Some(step) if diff_step.is_some() || !step.is_finite() || step <= 0.0 => {
                return Err(FitError::Optimizer(
                    "automatic_diff_step must be positive, finite, and used without diff_step"
                        .into(),
                ));
            }
            Some(step) => step,
            None => default_step(diff_step),
        };
        let tolerance =
            |value: Option<f64>, default: f64, name: &str| match value.unwrap_or(default) {
                value if value.is_nan() || value < 0.0 => Err(FitError::Optimizer(format!(
                    "has the {name} {value}, and a tolerance is not negative"
                ))),
                value => Ok(value),
            };
        Ok(Config {
            lower: lower.to_vec(),
            upper: upper.to_vec(),
            ftol: tolerance(settings.cost_tolerance, 0.0, "cost_tolerance")?,
            xtol: tolerance(settings.step_tolerance, 0.0, "step_tolerance")?,
            gtol: tolerance(settings.gradient_tolerance, 1e-8, "gradient_tolerance")?,
            loss: settings.loss,
            f_scale: settings.f_scale,
            x_scale,
            max_nfev: settings.max_evaluations.unwrap_or(100 * n as u64).max(1),
            max_iterations: settings.max_iterations,
            diff_step,
            default_step,
            hessian: Hessian::of(settings.hessian, rows.profiled),
            subproblem: Subproblem::of(
                settings.subproblem,
                Hessian::of(settings.hessian, rows.profiled),
            ),
            data_rows: rows.data.clone(),
        })
    }

    /// The misfit of residuals of the objective whose cost is `cost`: the cost of the rows of
    /// the data, the cost itself where every row is one of them.
    fn misfit(&self, f: &[f64], cost: f64) -> f64 {
        match &self.data_rows {
            None => cost,
            Some(rows) => {
                let data: Vec<f64> = f
                    .iter()
                    .zip(rows)
                    .filter_map(|(value, data)| data.then_some(*value))
                    .collect();
                self.loss.cost(&data, self.f_scale)
            }
        }
    }

    /// Whether every bound is infinite, scipy's `trf_no_bounds`.
    fn unbounded(&self) -> bool {
        self.lower.iter().all(|l| *l == f64::NEG_INFINITY)
            && self.upper.iter().all(|u| *u == f64::INFINITY)
    }
}

/// The state of the optimizer between two iterations.
#[derive(Clone, Debug)]
struct State {
    x: Vec<f64>,
    /// The residuals, scaled by the robust loss.
    f: Vec<f64>,
    /// The residuals of the objective.
    f_true: Vec<f64>,
    /// The jacobian, row major, scaled by the robust loss.
    jacobian: Vec<f64>,
    cost: f64,
    /// The cost of the rows of the data, which the cost tolerance is relative to
    /// ([`Config::misfit`]).
    misfit: f64,
    g: Vec<f64>,
    scale: Vec<f64>,
    scale_inv: Vec<f64>,
    delta: f64,
    alpha: f64,
    /// The BFGS approximation of the Hessian of the cost, row major, of a model of
    /// [`Hessian::Bfgs`]; `None` for the Gauss-Newton one.
    bfgs: Option<Vec<f64>>,
    nfev: u64,
    njev: u64,
    iteration: u64,
    status: Option<Status>,
}

/// Where a least squares optimizer ended.
#[derive(Clone, Debug)]
pub(crate) struct Ended {
    pub x: Vec<f64>,
    /// The residuals of the objective at `x`.
    pub residuals: Vec<f64>,
    pub iterations: u64,
    pub evaluations: u64,
    pub jacobians: u64,
    pub status: Status,
}

/// The solver of the subproblem of an iteration, made once for the radii it tries.
enum Solver {
    /// The singular value decomposition of the augmented rows of the model and `U'f`.
    Exact {
        decomposition: crate::svd::Svd,
        uf: Vec<f64>,
    },
    /// The eigendecomposition of the matrix of the model.
    Subspace(crate::subspace::Model),
}

/// The trust region reflective, one iteration per [`Trf::step`].
#[derive(Clone, Debug)]
pub(crate) struct Trf {
    config: Config,
    start: Vec<f64>,
    state: Option<State>,
}

impl Trf {
    /// The optimizer from a point of the search space.
    pub(crate) fn new(config: Config, start: &[f64]) -> Trf {
        Trf {
            config,
            start: start.to_vec(),
            state: None,
        }
    }

    /// Where the optimizer ends when it is stopped now, `None` before its first evaluation.
    pub(crate) fn stopped(&self, status: Status) -> Option<Ended> {
        self.state.as_ref().map(|state| ended(state, status))
    }

    /// The iteration the optimizer is at and the cost of its point there, half the sum of the
    /// squares of the residuals of the objective; `None` before its first evaluation.
    pub(crate) fn position(&self) -> Option<(u64, f64)> {
        self.state.as_ref().map(|state| {
            (
                state.iteration,
                0.5 * crate::loss::dot(&state.f_true, &state.f_true),
            )
        })
    }

    /// Runs the next iteration: the evaluation of the start, then one step of the trust
    /// region. Gives where the optimizer ended once it ends.
    ///
    /// # Errors
    ///
    /// The errors of the objective, after which the optimizer is where it was before the call,
    /// and residuals of the start which are not finite.
    pub(crate) fn step<O: Objective>(
        &mut self,
        objective: &mut O,
    ) -> Result<Option<Ended>, O::Error> {
        let Some(state) = &self.state else {
            self.state = Some(self.initial(objective)?);
            return Ok(None);
        };
        let mut state = state.clone();
        let config = &self.config;
        let unbounded = config.unbounded();
        let n = state.x.len();
        let (mut v, dv) =
            scaling_vector(&state.x, &state.g, &config.lower, &config.upper, unbounded);
        let g_norm = if unbounded {
            norm_inf(&state.g)
        } else {
            norm_inf(
                &state
                    .g
                    .iter()
                    .zip(&v)
                    .map(|(g, v)| g * v)
                    .collect::<Vec<_>>(),
            )
        };
        if g_norm < config.gtol {
            state.status = Some(Status::Gradient);
        }
        if let Some(status) = &state.status {
            return Ok(Some(ended(&state, status.clone())));
        }
        if state.nfev >= config.max_nfev {
            return Ok(Some(ended(&state, Status::MaxEvaluations)));
        }
        if state.iteration >= config.max_iterations {
            return Ok(Some(ended(&state, Status::MaxIterations)));
        }
        // the variables of the hat space: the `x_scale` first, then Coleman and Li in them
        let (d, diag_h) = if unbounded {
            (state.scale.clone(), vec![0.0; n])
        } else {
            for k in 0..n {
                if dv[k] != 0.0 {
                    v[k] *= state.scale_inv[k];
                }
            }
            let d: Vec<f64> = (0..n).map(|k| libm::sqrt(v[k]) * state.scale[k]).collect();
            let diag_h: Vec<f64> = (0..n)
                .map(|k| state.g[k] * dv[k] * state.scale[k])
                .collect();
            (d, diag_h)
        };
        let g_h: Vec<f64> = (0..n).map(|k| d[k] * state.g[k]).collect();
        // the rows of the model: the jacobian and the residuals, or the factor of the BFGS
        // matrix and the residuals of the gradient there
        let factored = state.bfgs.as_ref().map(|b| model_rows(b, &state.g, n));
        let (rows_of_model, f_of_model) = match &factored {
            Some((r, f)) => (r.as_slice(), f.as_slice()),
            None => (state.jacobian.as_slice(), state.f.as_slice()),
        };
        let m = f_of_model.len();
        let j_h: Vec<f64> = rows_of_model
            .chunks(n)
            .flat_map(|row| row.iter().zip(&d).map(|(j, d)| j * d))
            .collect();
        let rows = if unbounded { m } else { m + n };
        let mut augmented = j_h.clone();
        if !unbounded {
            for k in 0..n {
                let mut row = vec![0.0; n];
                row[k] = libm::sqrt(diag_h[k]);
                augmented.extend(row);
            }
        }
        let Some(decomposition) = svd(&augmented, rows, n) else {
            return Ok(Some(ended(&state, Status::Failed)));
        };
        // `U^T f` of the residuals, the rows of the diagonal adding nothing
        let uf: Vec<f64> = (0..n)
            .map(|k| {
                (0..m)
                    .map(|i| decomposition.u[i * n + k] * f_of_model[i])
                    .sum()
            })
            .collect();
        let solver = match config.subproblem {
            Subproblem::Exact => Solver::Exact { decomposition, uf },
            // the matrix of the model in the hat space, `A'A` of the augmented rows
            Subproblem::TwoDimensional => Solver::Subspace(crate::subspace::Model::of_rows(
                augmented,
                rows,
                n,
                &decomposition.s,
                &decomposition.v,
                &uf,
            )),
        };
        let theta = if unbounded {
            0.0
        } else {
            0.995_f64.max(1.0 - g_norm)
        };
        let mut actual_reduction = -1.0;
        let mut accepted: Option<(Vec<f64>, Vec<f64>, f64)> = None;
        let mut termination: Option<Status> = None;
        while actual_reduction <= 0.0 && state.nfev < config.max_nfev {
            let p_h = match &solver {
                Solver::Exact { decomposition, uf } => {
                    let (p_h, alpha) = solve_lsq_trust_region(
                        n,
                        m,
                        uf,
                        &decomposition.s,
                        &decomposition.v,
                        state.delta,
                        state.alpha,
                    );
                    state.alpha = alpha;
                    p_h
                }
                Solver::Subspace(model) => model.step(&g_h, &d, state.delta),
            };
            let (step, step_h, predicted_reduction) = if unbounded {
                let predicted = -evaluate_quadratic(&j_h, &g_h, &p_h, None);
                let step: Vec<f64> = (0..n).map(|k| d[k] * p_h[k]).collect();
                (step, p_h, predicted)
            } else {
                let p: Vec<f64> = (0..n).map(|k| d[k] * p_h[k]).collect();
                select_step(
                    &state.x,
                    &j_h,
                    &diag_h,
                    &g_h,
                    p,
                    p_h,
                    &d,
                    state.delta,
                    &config.lower,
                    &config.upper,
                    theta,
                )?
            };
            let moved: Vec<f64> = state.x.iter().zip(&step).map(|(x, s)| x + s).collect();
            let x_new = if unbounded {
                moved
            } else {
                strictly_feasible(&moved, &config.lower, &config.upper, 0.0)
            };
            let f_new = objective.residuals(std::slice::from_ref(&x_new))?.remove(0);
            state.nfev += 1;
            let step_h_norm = norm(&step_h);
            if !f_new.iter().all(|r| r.is_finite()) {
                state.delta = 0.25 * step_h_norm;
                continue;
            }
            let cost_new = config.loss.cost(&f_new, config.f_scale);
            actual_reduction = state.cost - cost_new;
            let (delta_new, ratio) = update_radius(
                state.delta,
                actual_reduction,
                predicted_reduction,
                step_h_norm,
                step_h_norm > 0.95 * state.delta,
            );
            let step_norm = norm(&step);
            termination = check_termination(
                actual_reduction,
                state.misfit,
                step_norm,
                norm(&state.x),
                ratio,
                config.ftol,
                config.xtol,
            );
            accepted = Some((x_new, f_new, cost_new));
            if termination.is_some() {
                break;
            }
            state.alpha *= state.delta / delta_new;
            state.delta = delta_new;
        }
        state.status = termination;
        if actual_reduction > 0.0
            && let Some((x_new, f_new, cost_new)) = accepted
        {
            let jacobian = self.jacobian(objective, &x_new, &f_new)?;
            state.njev += 1;
            // the step the point took, which a BFGS update reads
            let moved: Vec<f64> = x_new.iter().zip(&state.x).map(|(a, b)| a - b).collect();
            state.x = x_new;
            state.misfit = config.misfit(&f_new, cost_new);
            state.f_true = f_new.clone();
            state.cost = cost_new;
            let (f, jacobian) = scaled(&config.loss, config.f_scale, f_new, jacobian);
            let g = gradient(&jacobian, &f, n);
            if let Some(b) = &mut state.bfgs {
                let y: Vec<f64> = g.iter().zip(&state.g).map(|(a, b)| a - b).collect();
                bfgs_update(b, &moved, &y);
            }
            state.g = g;
            state.f = f;
            state.jacobian = jacobian;
            if config.x_scale.is_none() {
                let (scale, scale_inv) = jacobian_scale(&state.jacobian, n, Some(&state.scale_inv));
                state.scale = scale;
                state.scale_inv = scale_inv;
            }
        }
        state.iteration += 1;
        self.state = Some(state);
        Ok(None)
    }

    /// The evaluation of the start: its residuals and its jacobian, asked for together where
    /// the jacobian is the one of the differences.
    fn initial<O: Objective>(&self, objective: &mut O) -> Result<State, O::Error> {
        let config = &self.config;
        let unbounded = config.unbounded();
        let n = self.start.len();
        let x = if unbounded {
            self.start.clone()
        } else {
            strictly_feasible(&self.start, &config.lower, &config.upper, 1e-10)
        };
        let (f, jacobian) = if objective.sensitive() {
            let f = objective.residuals(std::slice::from_ref(&x))?.remove(0);
            let jacobian = without_failed_rows(objective.jacobian(&x)?, &f);
            (f, jacobian)
        } else {
            let steps = forward_steps(
                &x,
                config.diff_step,
                config.default_step,
                &config.lower,
                &config.upper,
            );
            let mut points = vec![x.clone()];
            points.extend(shifted(&x, &steps));
            let mut residuals = objective.residuals(&points)?;
            let f = residuals.remove(0);
            let jacobian = quotient(&x, &steps, &f, &residuals);
            (f, jacobian)
        };
        if !f.iter().all(|r| r.is_finite()) {
            return Err(FitError::Optimizer(
                "has residuals which are not finite at its start".to_string(),
            )
            .into());
        }
        let cost = config.loss.cost(&f, config.f_scale);
        let misfit = config.misfit(&f, cost);
        let f_true = f.clone();
        let (f, jacobian) = scaled(&config.loss, config.f_scale, f, jacobian);
        let g = gradient(&jacobian, &f, n);
        let (scale, scale_inv) = match &config.x_scale {
            None => jacobian_scale(&jacobian, n, None),
            Some(scale) => (scale.clone(), scale.iter().map(|s| 1.0 / s).collect()),
        };
        // a BFGS model starts at the Gauss-Newton matrix of the start, which carries the scale
        // of the problem (fides' `init_with_hess`), and its radius at one, as fides does
        let bfgs = (config.hessian == Hessian::Bfgs).then(|| gauss_newton_matrix(&jacobian, n));
        let delta = if bfgs.is_some()
            || crate::optimize::radius(&x, &config.lower, &config.upper).is_some()
        {
            1.0
        } else {
            let values: Vec<f64> = if unbounded {
                (0..n).map(|k| x[k] * scale_inv[k]).collect()
            } else {
                let (mut v, dv) = scaling_vector(&x, &g, &config.lower, &config.upper, false);
                for k in 0..n {
                    if dv[k] != 0.0 {
                        v[k] *= scale_inv[k];
                    }
                }
                (0..n)
                    .map(|k| x[k] * scale_inv[k] / libm::sqrt(v[k]))
                    .collect()
            };
            match norm(&values) {
                0.0 => 1.0,
                delta => delta,
            }
        };
        Ok(State {
            x,
            f,
            f_true,
            jacobian,
            cost,
            misfit,
            g,
            scale,
            scale_inv,
            delta,
            alpha: 0.0,
            bfgs,
            nfev: 1,
            njev: 1,
            iteration: 0,
            status: None,
        })
    }

    /// The jacobian of a point whose residuals are `f`: the one of the engine, or the forward
    /// differences.
    fn jacobian<O: Objective>(
        &self,
        objective: &mut O,
        x: &[f64],
        f: &[f64],
    ) -> Result<Vec<f64>, O::Error> {
        if objective.sensitive() {
            return Ok(without_failed_rows(objective.jacobian(x)?, f));
        }
        let config = &self.config;
        let steps = forward_steps(
            x,
            config.diff_step,
            config.default_step,
            &config.lower,
            &config.upper,
        );
        let residuals = objective.residuals(&shifted(x, &steps))?;
        Ok(quotient(x, &steps, f, &residuals))
    }
}

/// The step a forward difference falls back to: the square root of the machine epsilon of
/// scipy for a given relative step, [`crate::DIFF_STEP`] without one.
fn default_step(diff_step: Option<f64>) -> f64 {
    match diff_step {
        Some(_) => libm::sqrt(EPS),
        None => crate::DIFF_STEP,
    }
}

/// The end of the optimizer at a state.
fn ended(state: &State, status: Status) -> Ended {
    Ended {
        x: state.x.clone(),
        residuals: state.f_true.clone(),
        iterations: state.iteration,
        evaluations: state.nfev,
        jacobians: state.njev,
        status,
    }
}

/// The point moved by the step of every column.
pub(crate) fn shifted(x: &[f64], steps: &[f64]) -> Vec<Vec<f64>> {
    steps
        .iter()
        .enumerate()
        .map(|(k, step)| {
            let mut ahead = x.to_vec();
            ahead[k] += step;
            ahead
        })
        .collect()
}

/// The difference quotient of the residuals of the shifted points, row major, over the step
/// the point really took, `(x + h) - x`.
pub(crate) fn quotient(x: &[f64], steps: &[f64], f: &[f64], residuals: &[Vec<f64>]) -> Vec<f64> {
    let n = steps.len();
    let mut jacobian = vec![0.0; f.len() * n];
    for (k, (step, ahead)) in steps.iter().zip(residuals).enumerate() {
        let dx = (x[k] + step) - x[k];
        for (row, (a, b)) in ahead.iter().zip(f).enumerate() {
            jacobian[row * n + k] = (a - b) / dx;
        }
    }
    jacobian
}

/// The residuals and the jacobian of the robust loss, as they are for the linear one.
fn scaled(
    loss: &Loss,
    f_scale: f64,
    mut f: Vec<f64>,
    mut jacobian: Vec<f64>,
) -> (Vec<f64>, Vec<f64>) {
    if *loss != Loss::Linear {
        robust_scaling(*loss, f_scale, &mut f, &mut jacobian);
    }
    (f, jacobian)
}

/// `J^T f`.
fn gradient(jacobian: &[f64], f: &[f64], n: usize) -> Vec<f64> {
    let mut g = vec![0.0; n];
    for (row, value) in jacobian.chunks(n).zip(f) {
        for (g, j) in g.iter_mut().zip(row) {
            *g += j * value;
        }
    }
    g
}

/// The identity of `n` variables, row major.
fn identity(n: usize) -> Vec<f64> {
    let mut b = vec![0.0; n * n];
    for k in 0..n {
        b[k * n + k] = 1.0;
    }
    b
}

/// The relative ridge of the Gauss-Newton matrix a BFGS model starts at, which keeps it
/// positive definite where the jacobian is singular.
const RIDGE: f64 = 1e-8;

/// `J'J` of a jacobian, row major, with a ridge of [`RIDGE`] times its largest diagonal entry
/// (at least one): the start of a BFGS model, positive definite.
fn gauss_newton_matrix(jacobian: &[f64], n: usize) -> Vec<f64> {
    let mut b = vec![0.0; n * n];
    for row in jacobian.chunks(n) {
        for i in 0..n {
            if row[i] == 0.0 {
                continue;
            }
            for j in 0..n {
                b[i * n + j] += row[i] * row[j];
            }
        }
    }
    let largest = (0..n).fold(1.0_f64, |most, k| most.max(b[k * n + k]));
    let ridge = if largest.is_finite() {
        RIDGE * largest
    } else {
        1.0
    };
    for k in 0..n {
        b[k * n + k] += ridge;
    }
    if cholesky(&b, n).is_some() {
        b
    } else {
        identity(n)
    }
}

/// The rows of the model of a BFGS matrix `b` at the gradient `g`: the factor `R` of
/// `b = R'R`, row major, and `R^-T g`, whose least squares model `|f + R s|^2 / 2` is
/// `g's + s'bs/2` up to its constant. [`bfgs_update`] keeps `b` positive definite; were it not,
/// the model would be the one of the identity, the start of the BFGS matrix.
fn model_rows(b: &[f64], g: &[f64], n: usize) -> (Vec<f64>, Vec<f64>) {
    let lower = cholesky(b, n).unwrap_or_else(|| identity(n));
    // `R = L'`, and `R^-T g` solves `L f = g`
    let mut r = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..=i {
            r[j * n + i] = lower[i * n + j];
        }
    }
    let mut f = vec![0.0; n];
    for i in 0..n {
        let mut sum = g[i];
        for j in 0..i {
            sum -= lower[i * n + j] * f[j];
        }
        f[i] = sum / lower[i * n + i];
    }
    (r, f)
}

/// The lower Cholesky factor of a symmetric matrix, row major, `None` for one which is not
/// positive definite in floating point.
fn cholesky(a: &[f64], n: usize) -> Option<Vec<f64>> {
    let mut l = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..=i {
            let mut sum = a[i * n + j];
            for k in 0..j {
                sum -= l[i * n + k] * l[j * n + k];
            }
            if i == j {
                if !(sum > 0.0 && sum.is_finite()) {
                    return None;
                }
                l[i * n + i] = libm::sqrt(sum);
            } else {
                l[i * n + j] = sum / l[j * n + j];
            }
        }
    }
    Some(l)
}

/// The BFGS update of the matrix `b` by the step `s` and the change `y` of the gradient over
/// it, `b + yy'/y's - bss'b/s'bs`, fides' `broyden_class_update` of BFGS: a step against the
/// curvature condition (`y's <= 0`), or of no curvature of `b`, leaves `b` as it is, and so does
/// an update which rounds out of the positive definite matrices, so that `b` stays one.
fn bfgs_update(b: &mut [f64], s: &[f64], y: &[f64]) {
    let n = s.len();
    let bs: Vec<f64> = b.chunks(n).map(|row| dot(row, s)).collect();
    let sbs = dot(s, &bs);
    let ys = dot(y, s);
    if !(ys > 0.0 && sbs > 0.0 && ys.is_finite() && sbs.is_finite()) {
        return;
    }
    let mut updated = b.to_vec();
    for i in 0..n {
        for j in 0..n {
            updated[i * n + j] += y[i] * y[j] / ys - bs[i] * bs[j] / sbs;
        }
    }
    if cholesky(&updated, n).is_some() {
        b.copy_from_slice(&updated);
    }
}

/// The euclidean norm.
pub(crate) fn norm(x: &[f64]) -> f64 {
    libm::sqrt(dot(x, x))
}

/// The largest magnitude.
fn norm_inf(x: &[f64]) -> f64 {
    x.iter().fold(0.0, |most: f64, value| most.max(value.abs()))
}

/// The scaling vector of Coleman and Li, `CL_scaling_vector`: the distance to the bound the
/// gradient points to and its derivative, one and zero where that bound is not finite.
fn scaling_vector(
    x: &[f64],
    g: &[f64],
    lower: &[f64],
    upper: &[f64],
    unbounded: bool,
) -> (Vec<f64>, Vec<f64>) {
    let n = x.len();
    let mut v = vec![1.0; n];
    let mut dv = vec![0.0; n];
    if unbounded {
        return (v, dv);
    }
    for k in 0..n {
        if g[k] < 0.0 && upper[k].is_finite() {
            v[k] = upper[k] - x[k];
            dv[k] = -1.0;
        }
        if g[k] > 0.0 && lower[k].is_finite() {
            v[k] = x[k] - lower[k];
            dv[k] = 1.0;
        }
    }
    (v, dv)
}

/// The point moved strictly inside the bounds, `make_strictly_feasible`: a value at a bound
/// (within `rstep` of it relative to the bound) moved `rstep` inside it, to the next double for
/// `rstep` zero, and a value of bounds too tight for that to their midpoint.
fn strictly_feasible(x: &[f64], lower: &[f64], upper: &[f64], rstep: f64) -> Vec<f64> {
    let mut moved = x.to_vec();
    for k in 0..x.len() {
        let (l, u) = (lower[k], upper[k]);
        // `find_active_constraints`: the lower bound first, then the upper one, which wins
        // where both are active
        let (lower_active, upper_active) = if rstep == 0.0 {
            (x[k] <= l, x[k] >= u)
        } else {
            let lower_distance = x[k] - l;
            let upper_distance = u - x[k];
            let lower_threshold = rstep * l.abs().max(1.0);
            let upper_threshold = rstep * u.abs().max(1.0);
            (
                l.is_finite() && lower_distance <= upper_distance.min(lower_threshold),
                u.is_finite() && upper_distance <= lower_distance.min(upper_threshold),
            )
        };
        let active = if upper_active {
            1
        } else if lower_active {
            -1
        } else {
            0
        };
        match (active, rstep == 0.0) {
            (-1, true) => moved[k] = next_toward(l, u),
            (1, true) => moved[k] = next_toward(u, l),
            (-1, false) => moved[k] = l + rstep * l.abs().max(1.0),
            (1, false) => moved[k] = u - rstep * u.abs().max(1.0),
            _ => {}
        }
        if moved[k] < l || moved[k] > u {
            moved[k] = 0.5 * (l + u);
        }
    }
    moved
}

/// The next double after `x` toward `to`, `numpy.nextafter`.
fn next_toward(x: f64, to: f64) -> f64 {
    if x.is_nan() || to.is_nan() {
        return f64::NAN;
    }
    if x == to {
        return to;
    }
    if x == 0.0 {
        let tiny = f64::from_bits(1);
        return if to > 0.0 { tiny } else { -tiny };
    }
    let bits = x.to_bits();
    let up = (to > x) == (x > 0.0);
    f64::from_bits(if up { bits + 1 } else { bits - 1 })
}

/// The step to the first bound along `s`, `step_size_to_bound`, and which bounds it hits: the
/// sign of the step for every variable whose bound is the first one, zero for the others.
fn step_size_to_bound(x: &[f64], s: &[f64], lower: &[f64], upper: &[f64]) -> (f64, Vec<f64>) {
    let steps: Vec<f64> = (0..x.len())
        .map(|k| {
            if s[k] == 0.0 {
                f64::INFINITY
            } else {
                ((lower[k] - x[k]) / s[k]).max((upper[k] - x[k]) / s[k])
            }
        })
        .collect();
    let first = steps.iter().copied().fold(f64::INFINITY, f64::min);
    let hits = steps
        .iter()
        .zip(s)
        .map(|(step, s)| {
            if *step == first {
                s.signum() * f64::from(u8::from(*s != 0.0))
            } else {
                0.0
            }
        })
        .collect();
    (first, hits)
}

/// The roots of `||x + s t|| = delta` in `t`, `intersect_trust_region`, the negative one
/// first; `x` inside the region (a rounding outside it is taken as on it, where scipy raises).
///
/// # Errors
///
/// A direction `s` of zero, which scipy refuses as well.
fn intersect_trust_region(x: &[f64], s: &[f64], delta: f64) -> Result<(f64, f64), FitError> {
    let a = dot(s, s);
    if a == 0.0 {
        return Err(FitError::Optimizer(
            "reflected a step at a bound into a direction of zero, which has no intersection \
             with the trust region"
                .to_string(),
        ));
    }
    let b = dot(x, s);
    let c = (dot(x, x) - delta * delta).min(0.0);
    let d = libm::sqrt(b * b - a * c);
    let q = -(b + d.copysign(b));
    let t1 = q / a;
    let t2 = c / q;
    Ok(if t1 < t2 { (t1, t2) } else { (t2, t1) })
}

/// The trust region subproblem of Moré on the singular value decomposition of the jacobian,
/// `solve_lsq_trust_region` (`rtol` 0.01, ten iterations): the step and the parameter of
/// Levenberg and Marquardt it found.
fn solve_lsq_trust_region(
    n: usize,
    m: usize,
    uf: &[f64],
    s: &[f64],
    v: &[f64],
    delta: f64,
    initial_alpha: f64,
) -> (Vec<f64>, f64) {
    const RTOL: f64 = 0.01;
    const MAX_ITER: usize = 10;
    let suf: Vec<f64> = s.iter().zip(uf).map(|(s, u)| s * u).collect();
    // `V x`, the step of coefficients `x` of the right singular vectors
    let rotate = |coefficients: &[f64]| -> Vec<f64> {
        (0..n)
            .map(|i| (0..n).map(|k| v[i * n + k] * coefficients[k]).sum())
            .collect()
    };
    let phi_and_derivative = |alpha: f64| -> (f64, f64) {
        let denom: Vec<f64> = s.iter().map(|s| s * s + alpha).collect();
        let p_norm = norm(
            &suf.iter()
                .zip(&denom)
                .map(|(a, d)| a / d)
                .collect::<Vec<_>>(),
        );
        let phi = p_norm - delta;
        let phi_prime = -suf
            .iter()
            .zip(&denom)
            .map(|(a, d)| a * a / (d * d * d))
            .sum::<f64>()
            / p_norm;
        (phi, phi_prime)
    };
    let full_rank = m >= n && s[n - 1] > EPS * m as f64 * s[0];
    if full_rank {
        let p: Vec<f64> = rotate(&uf.iter().zip(s).map(|(u, s)| -(u / s)).collect::<Vec<_>>());
        if norm(&p) <= delta {
            return (p, 0.0);
        }
    }
    let mut alpha_upper = norm(&suf) / delta;
    let mut alpha_lower = if full_rank {
        let (phi, phi_prime) = phi_and_derivative(0.0);
        -phi / phi_prime
    } else {
        0.0
    };
    let guess = |lower: f64, upper: f64| (0.001 * upper).max(libm::sqrt(lower * upper));
    let mut alpha = if !full_rank && initial_alpha == 0.0 {
        guess(alpha_lower, alpha_upper)
    } else {
        initial_alpha
    };
    for _ in 0..MAX_ITER {
        if alpha < alpha_lower || alpha > alpha_upper {
            alpha = guess(alpha_lower, alpha_upper);
        }
        let (phi, phi_prime) = phi_and_derivative(alpha);
        if phi < 0.0 {
            alpha_upper = alpha;
        }
        let ratio = phi / phi_prime;
        alpha_lower = alpha_lower.max(alpha - ratio);
        alpha -= (phi + delta) * ratio / delta;
        if phi.abs() < RTOL * delta {
            break;
        }
    }
    let mut p = rotate(
        &suf.iter()
            .zip(s)
            .map(|(a, s)| -(a / (s * s + alpha)))
            .collect::<Vec<_>>(),
    );
    let factor = delta / norm(&p);
    for value in &mut p {
        *value *= factor;
    }
    (p, alpha)
}

/// The jacobian of the engine with the row of every failed residual zero.
///
/// A residual which failed at the point (a failed integration, a reduction or an observable of
/// no value, an x outside of the column of an interpolation) is the constant
/// [`crate::FAILED_RESIDUAL`] for the optimizer, whose derivative is zero: the rows of a failed
/// integration are zero already, and the sensitivities of a curve whose value failed are the
/// derivative of a formula where it has no value, which would make a step of the gradient
/// `J^T f` of the failure residuals. The difference quotients of such a row are zero by
/// themselves. The jacobian a problem answers keeps its rows, so an analysis of a point which
/// failed is refused for them.
pub(crate) fn without_failed_rows(mut jacobian: Vec<f64>, f: &[f64]) -> Vec<f64> {
    if f.is_empty() {
        return jacobian;
    }
    let n = jacobian.len() / f.len();
    for (row, residual) in f.iter().enumerate() {
        if *residual == crate::FAILED_RESIDUAL {
            jacobian[row * n..(row + 1) * n].fill(0.0);
        }
    }
    jacobian
}

/// The radius after a step, `update_tr_radius`, and the ratio of the actual and the predicted
/// reduction.
fn update_radius(
    delta: f64,
    actual_reduction: f64,
    predicted_reduction: f64,
    step_norm: f64,
    bound_hit: bool,
) -> (f64, f64) {
    let ratio = if predicted_reduction > 0.0 {
        actual_reduction / predicted_reduction
    } else if predicted_reduction == actual_reduction && actual_reduction == 0.0 {
        1.0
    } else {
        0.0
    };
    let delta = if ratio < 0.25 {
        0.25 * step_norm
    } else if ratio > 0.75 && bound_hit {
        delta * 2.0
    } else {
        delta
    };
    (delta, ratio)
}

/// The termination of a step, `check_termination`, whose `ftol` is relative to the misfit of
/// the point before the step, scipy's cost where every row is one of the data.
fn check_termination(
    reduction: f64,
    misfit: f64,
    step_norm: f64,
    x_norm: f64,
    ratio: f64,
    ftol: f64,
    xtol: f64,
) -> Option<Status> {
    let ftol_satisfied = reduction < ftol * misfit && ratio > 0.25;
    let xtol_satisfied = step_norm < xtol * (xtol + x_norm);
    match (ftol_satisfied, xtol_satisfied) {
        (true, true) => Some(Status::CostAndStep),
        (true, false) => Some(Status::Cost),
        (false, true) => Some(Status::Step),
        (false, false) => None,
    }
}

/// `J s` of a row major jacobian.
fn times(jacobian: &[f64], s: &[f64]) -> Vec<f64> {
    jacobian.chunks(s.len()).map(|row| dot(row, s)).collect()
}

/// `0.5 s^T (J^T J + diag) s + g^T s`, `evaluate_quadratic`.
fn evaluate_quadratic(jacobian: &[f64], g: &[f64], s: &[f64], diag: Option<&[f64]>) -> f64 {
    let js = times(jacobian, s);
    let mut q = dot(&js, &js);
    if let Some(diag) = diag {
        q += s.iter().zip(diag).map(|(s, d)| s * d * s).sum::<f64>();
    }
    0.5 * q + dot(s, g)
}

/// The coefficients of the quadratic along `s0 + s t`, `build_quadratic_1d`: `a` of `t^2`, `b`
/// of `t` and the constant `c`.
fn build_quadratic_1d(
    jacobian: &[f64],
    g: &[f64],
    s: &[f64],
    diag: &[f64],
    s0: Option<&[f64]>,
) -> (f64, f64, f64) {
    let v = times(jacobian, s);
    let mut a = dot(&v, &v);
    a += s.iter().zip(diag).map(|(s, d)| s * d * s).sum::<f64>();
    a *= 0.5;
    let mut b = dot(g, s);
    let mut c = 0.0;
    if let Some(s0) = s0 {
        let u = times(jacobian, s0);
        b += dot(&u, &v);
        c = 0.5 * dot(&u, &u) + dot(g, s0);
        b += s0
            .iter()
            .zip(diag)
            .zip(s)
            .map(|((s0, d), s)| s0 * d * s)
            .sum::<f64>();
        c += 0.5 * s0.iter().zip(diag).map(|(s0, d)| s0 * d * s0).sum::<f64>();
    }
    (a, b, c)
}

/// The minimum of `a t^2 + b t + c` in `[lower, upper]`, `minimize_quadratic_1d`: the point
/// and its value, the first of the bounds and the extremum on a tie, and the first value
/// which is no number where there is one, as `numpy.argmin` takes it.
fn minimize_quadratic_1d(a: f64, b: f64, lower: f64, upper: f64, c: f64) -> (f64, f64) {
    let mut t = vec![lower, upper];
    if a != 0.0 {
        let extremum = -0.5 * b / a;
        if lower < extremum && extremum < upper {
            t.push(extremum);
        }
    }
    let values: Vec<f64> = t.iter().map(|&point| point * (a * point + b) + c).collect();
    if let Some(at) = values.iter().position(|value| value.is_nan()) {
        return (t[at], values[at]);
    }
    let mut at = 0;
    for (k, value) in values.iter().enumerate() {
        if *value < values[at] {
            at = k;
        }
    }
    (t[at], values[at])
}

/// The step of the trust region reflective, `select_step`: the step itself when it stays in
/// the bounds, else the best of the step cut at the first bound (and backed off by `theta`),
/// its reflection at that bound and the scaled gradient, with the reduction its quadratic
/// predicts.
#[allow(clippy::too_many_arguments)]
fn select_step(
    x: &[f64],
    j_h: &[f64],
    diag_h: &[f64],
    g_h: &[f64],
    mut p: Vec<f64>,
    mut p_h: Vec<f64>,
    d: &[f64],
    delta: f64,
    lower: &[f64],
    upper: &[f64],
    theta: f64,
) -> Result<(Vec<f64>, Vec<f64>, f64), FitError> {
    let n = x.len();
    let inside = (0..n).all(|k| {
        let moved = x[k] + p[k];
        moved >= lower[k] && moved <= upper[k]
    });
    if inside {
        let value = evaluate_quadratic(j_h, g_h, &p_h, Some(diag_h));
        return Ok((p, p_h, -value));
    }
    let (p_stride, hits) = step_size_to_bound(x, &p, lower, upper);
    // the reflected direction
    let mut r_h = p_h.clone();
    for k in 0..n {
        if hits[k] != 0.0 {
            r_h[k] = -r_h[k];
        }
    }
    let r: Vec<f64> = (0..n).map(|k| d[k] * r_h[k]).collect();
    // the step cut at the bound it hits
    for k in 0..n {
        p[k] *= p_stride;
        p_h[k] *= p_stride;
    }
    let on_bound: Vec<f64> = (0..n).map(|k| x[k] + p[k]).collect();
    // the reflected direction crosses the bounds or the trust region first
    let (_, to_tr) = intersect_trust_region(&p_h, &r_h, delta)?;
    let (to_bound, _) = step_size_to_bound(&on_bound, &r, lower, upper);
    let r_stride = to_bound.min(to_tr);
    let (r_stride_l, r_stride_u) = if r_stride > 0.0 {
        let l = (1.0 - theta) * p_stride / r_stride;
        let u = if r_stride == to_bound {
            theta * to_bound
        } else {
            to_tr
        };
        (l, u)
    } else {
        (0.0, -1.0)
    };
    let (r_h, r, r_value) = if r_stride_l <= r_stride_u {
        let (a, b, c) = build_quadratic_1d(j_h, g_h, &r_h, diag_h, Some(&p_h));
        let (stride, value) = minimize_quadratic_1d(a, b, r_stride_l, r_stride_u, c);
        let r_h: Vec<f64> = (0..n).map(|k| r_h[k] * stride + p_h[k]).collect();
        let r: Vec<f64> = (0..n).map(|k| r_h[k] * d[k]).collect();
        (r_h, r, value)
    } else {
        (r_h, r, f64::INFINITY)
    };
    // the step strictly inside the bounds
    for k in 0..n {
        p[k] *= theta;
        p_h[k] *= theta;
    }
    let p_value = evaluate_quadratic(j_h, g_h, &p_h, Some(diag_h));
    let ag_h: Vec<f64> = g_h.iter().map(|g| -g).collect();
    let ag: Vec<f64> = (0..n).map(|k| d[k] * ag_h[k]).collect();
    let to_tr = delta / norm(&ag_h);
    let (to_bound, _) = step_size_to_bound(x, &ag, lower, upper);
    let ag_stride = if to_bound < to_tr {
        theta * to_bound
    } else {
        to_tr
    };
    let (a, b, _) = build_quadratic_1d(j_h, g_h, &ag_h, diag_h, None);
    let (ag_stride, ag_value) = minimize_quadratic_1d(a, b, 0.0, ag_stride, 0.0);
    let ag_h: Vec<f64> = ag_h.iter().map(|value| value * ag_stride).collect();
    let ag: Vec<f64> = ag.iter().map(|value| value * ag_stride).collect();
    Ok(if p_value < r_value && p_value < ag_value {
        (p, p_h, -p_value)
    } else if r_value < p_value && r_value < ag_value {
        (r, r_h, -r_value)
    } else {
        (ag, ag_h, -ag_value)
    })
}

#[cfg(test)]
mod tests {
    use super::{
        CONVERGED, Status, bfgs_update, cholesky, identity, intersect_trust_region,
        minimize_quadratic_1d, model_rows, next_toward, step_size_to_bound, strictly_feasible,
    };

    /// `a b`, row major, `n` by `n`.
    fn product(a: &[f64], b: &[f64], n: usize) -> Vec<f64> {
        let mut c = vec![0.0; n * n];
        for i in 0..n {
            for j in 0..n {
                c[i * n + j] = (0..n).map(|k| a[i * n + k] * b[k * n + j]).sum();
            }
        }
        c
    }

    #[test]
    fn the_bfgs_update_holds_the_secant_equation_and_skips_negative_curvature() {
        let n = 3;
        let mut b = identity(n);
        let (s, y) = ([0.5, -1.0, 0.25], [2.0, -1.5, 0.5]);
        bfgs_update(&mut b, &s, &y);
        // `B s = y`
        for i in 0..n {
            let bs: f64 = (0..n).map(|k| b[i * n + k] * s[k]).sum();
            assert!((bs - y[i]).abs() < 1e-14, "{bs} != {}", y[i]);
        }
        assert!(cholesky(&b, n).is_some());
        // a step against the curvature condition leaves the matrix as it is
        let before = b.clone();
        bfgs_update(&mut b, &[1.0, 0.0, 0.0], &[-1.0, 0.0, 0.0]);
        assert_eq!(b, before);
    }

    #[test]
    fn the_rows_of_a_bfgs_model_are_its_matrix_and_its_gradient() {
        let n = 3;
        let mut b = identity(n);
        bfgs_update(&mut b, &[0.5, -1.0, 0.25], &[2.0, -1.5, 0.5]);
        bfgs_update(&mut b, &[0.1, 0.3, -0.2], &[0.4, 0.2, -0.9]);
        let g = [1.0, -2.0, 0.5];
        let (r, f) = model_rows(&b, &g, n);
        // `R'R = B`
        let mut rt = vec![0.0; n * n];
        for i in 0..n {
            for j in 0..n {
                rt[i * n + j] = r[j * n + i];
            }
        }
        for (a, e) in product(&rt, &r, n).iter().zip(&b) {
            assert!((a - e).abs() < 1e-13, "{a} != {e}");
        }
        // `R'f = g`
        for i in 0..n {
            let value: f64 = (0..n).map(|k| r[k * n + i] * f[k]).sum();
            assert!((value - g[i]).abs() < 1e-13, "{value} != {}", g[i]);
        }
    }

    #[test]
    fn a_point_active_at_both_bounds_is_moved_from_the_upper_one() {
        // within `rstep` of both bounds `find_active_constraints` marks the upper one, which
        // the point moves `rstep` inside of
        let moved = strictly_feasible(&[1e-10], &[0.0], &[2e-10], 1e-10);
        assert_eq!(moved[0], 2e-10 - 1e-10);
        // on two equal bounds of `rstep` zero, the next double from the upper bound toward the
        // lower one, which is the bound itself
        assert_eq!(strictly_feasible(&[2.0], &[2.0], &[2.0], 0.0)[0], 2.0);
        // a point on the upper bound of `rstep` zero is the next double below it
        let moved = strictly_feasible(&[3.0], &[0.0], &[3.0], 0.0);
        assert_eq!(moved[0], next_toward(3.0, 0.0));
    }

    #[test]
    fn a_quadratic_of_a_value_which_is_no_number_has_its_minimum_there() {
        // `numpy.argmin` takes the first `NaN`
        let (t, value) = minimize_quadratic_1d(0.0, f64::NAN, 0.0, 1.0, 0.0);
        assert_eq!(t, 0.0);
        assert!(value.is_nan());
        let (t, value) = minimize_quadratic_1d(1.0, -1.0, 0.0, 2.0, 0.0);
        assert_eq!((t, value), (0.5, -0.25));
        // a tie is the first of the bounds
        assert_eq!(minimize_quadratic_1d(0.0, 0.0, 0.0, 1.0, 3.0), (0.0, 3.0));
    }

    #[test]
    fn a_direction_of_zero_has_no_intersection_with_the_trust_region() {
        assert!(intersect_trust_region(&[0.1, 0.0], &[0.0, 0.0], 1.0).is_err());
        let (negative, positive) = intersect_trust_region(&[0.0, 0.0], &[1.0, 0.0], 2.0).unwrap();
        assert_eq!((negative, positive), (-2.0, 2.0));
    }

    #[test]
    fn every_status_which_converged_is_one_of_the_vocabulary() {
        for status in [
            Status::Gradient,
            Status::Cost,
            Status::Step,
            Status::CostAndStep,
            Status::MaxEvaluations,
            Status::MaxIterations,
            Status::MaxTime,
            Status::Stopped,
            Status::Failed,
        ] {
            assert_eq!(
                status.success(),
                CONVERGED.contains(&status.name()),
                "{status:?}"
            );
        }
        assert!(CONVERGED.contains(&crate::evolution::Status::Converged.name()));
        assert!(!CONVERGED.contains(&crate::evolution::Status::MaxGenerations.name()));
    }

    #[test]
    fn a_point_on_a_bound_is_moved_inside_it() {
        let lower = [0.0, -1.0, 1.0];
        let upper = [1.0, f64::INFINITY, 1.0 + 1e-12];
        let moved = strictly_feasible(&[0.0, 5.0, 1.0], &lower, &upper, 1e-10);
        assert_eq!(moved[0], 1e-10);
        assert_eq!(moved[1], 5.0);
        // bounds too tight for the step: the midpoint
        assert_eq!(moved[2], 0.5 * (1.0 + 1.0 + 1e-12));
        let moved = strictly_feasible(&[1.0, -1.0, 1.0], &lower, &upper, 0.0);
        assert_eq!(moved[0], next_toward(1.0, 0.0));
        assert_eq!(moved[1], next_toward(-1.0, 1.0));
    }

    #[test]
    fn the_first_bound_of_a_step_is_the_one_it_hits() {
        let (step, hits) = step_size_to_bound(&[0.5, 0.5], &[1.0, -0.25], &[0.0, 0.0], &[1.0, 1.0]);
        assert_eq!(step, 0.5);
        assert_eq!(hits, vec![1.0, 0.0]);
        let (step, _) = step_size_to_bound(&[0.5], &[0.0], &[0.0], &[1.0]);
        assert_eq!(step, f64::INFINITY);
    }
}
