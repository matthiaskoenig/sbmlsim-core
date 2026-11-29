//! The Laplace approximation of the posterior of the parameters of a fit at a parameter set,
//! sbmlsim's `posterior.posterior_laplace`.
//!
//! The posterior is the normal in the space of the optimizer whose precision is the curvature
//! of the cost there: `J'J / sigma2` of the Fisher information and, for a fit of the objective
//! `posterior`, the Hessian of the negative log density of the priors (central differences of
//! the relative step `1e-4`, a stencil which would leave the bounds moved inside them). A
//! direction neither the data nor the priors constrain has no normal and is refused; a
//! parameter at a bound or a 95 % interval which reaches past one is reported in `problems`.

use serde::{Deserialize, Serialize};

use sbmlsim_fit::numbers;
use sbmlsim_stats::fisher::DEFAULT_RANK_TOLERANCE;

use super::fisher::rows;
use super::{
    Analyses, FisherInformation, FisherOptions, Miss, ParameterSet, Source, fisher_information,
    repr,
};
use crate::FitProblemError;
use crate::document::Objective;

/// The relative step of the central differences of the Hessian of the priors, sbmlsim's
/// `PRIOR_STEP`.
pub const PRIOR_STEP: f64 = 1e-4;

/// A parameter closer to a bound than this fraction of the width of its bounds is at the
/// bound, sbmlsim's `posterior.BOUND_TOLERANCE`.
pub const BOUND_TOLERANCE: f64 = 1e-3;

/// The settings of a Laplace approximation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PosteriorOptions {
    /// The relative step of the jacobian of the data, see [`FisherOptions::step`], when the
    /// Fisher information is computed.
    pub step: Option<f64>,
    /// A precision whose smallest eigenvalue is below this fraction of its largest one
    /// constrains a direction too little for a normal.
    pub rank_tolerance: f64,
    /// The Fisher information of the parameter set, `FisherInformation.to_dict()`, whose
    /// curvature of the data is reused; it is computed without.
    pub fisher: Option<Box<FisherInformation>>,
}

impl Default for PosteriorOptions {
    fn default() -> PosteriorOptions {
        PosteriorOptions {
            step: None,
            rank_tolerance: DEFAULT_RANK_TOLERANCE,
            fisher: None,
        }
    }
}

/// The Laplace approximation of the posterior, `ParameterPosterior.to_dict()`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParameterPosterior {
    /// The id of the problem.
    pub opid: String,
    /// The id of the parameter set.
    pub sid: String,
    /// `laplace`.
    pub method: String,
    /// The objective of the fit.
    pub objective: Objective,
    /// The ids of the parameters.
    pub pids: Vec<String>,
    /// Their targets.
    pub targets: Vec<String>,
    /// The values of the parameter set, the center of the posterior, in their units.
    #[serde(with = "numbers::many")]
    pub values: Vec<f64>,
    /// The units of the parameters.
    pub units: Vec<String>,
    /// The scale of every parameter.
    pub scales: Vec<String>,
    /// The covariance in the space of the optimizer, rows.
    #[serde(with = "rows")]
    pub covariance: Vec<Vec<f64>>,
    /// The lower bounds of the parameters.
    #[serde(with = "numbers::many")]
    pub lower_bounds: Vec<f64>,
    /// The upper bounds.
    #[serde(with = "numbers::many")]
    pub upper_bounds: Vec<f64>,
    /// The data points of the Fisher information.
    pub n: u64,
    /// The variance of the residuals the curvature of the data is divided by.
    #[serde(with = "numbers::one")]
    pub sigma2: f64,
    /// The step of the jacobian of the Fisher information.
    pub step: f64,
    /// What keeps the posterior from a normal.
    pub problems: Vec<String>,
}

/// The Laplace approximation of the posterior of a parameter set of a document, see the
/// module, reusing the Fisher information of the set of its options (`PosteriorOptions::fisher`)
/// or else `fisher`, where one is given.
///
/// # Errors
///
/// [`Miss::Pending`] for an evaluation a host has not told; a Fisher information of another
/// parameter set or objective, a least squares fit without degrees of freedom, a precision
/// which is not finite and a direction neither the data nor the priors constrain (kind
/// `analysis`), and the errors of the Fisher information.
pub fn posterior_laplace(
    analyses: &Analyses,
    source: &mut dyn Source,
    set: &ParameterSet,
    fisher: Option<&FisherInformation>,
    options: &PosteriorOptions,
) -> Result<ParameterPosterior, Miss> {
    let document = analyses.document();
    let id = &document.id;
    let values = analyses.values_of(set)?;
    let pids: Vec<String> = document.parameters.iter().map(|p| p.id.clone()).collect();
    let computed;
    let fisher = match options.fisher.as_deref().or(fisher) {
        Some(fisher) => {
            let same = fisher.pids == pids
                && fisher.objective == document.settings.objective
                && fisher.values.len() == values.len()
                && fisher
                    .values
                    .iter()
                    .zip(&values)
                    .all(|(a, b)| (a - b).abs() <= 1e-12 * b.abs());
            if !same {
                return Err(Miss::Failed(FitProblemError::analysis(format!(
                    "'{id}': the Fisher information of '{}' (objective '{}') is not the one of \
                     the parameter set '{}' (objective '{}').",
                    fisher.sid,
                    objective_name(fisher.objective),
                    set.sid,
                    objective_name(document.settings.objective)
                ))));
            }
            fisher
        }
        None => {
            computed = fisher_information(
                analyses,
                source,
                set,
                &FisherOptions {
                    step: options.step,
                    ..FisherOptions::default()
                },
            )?;
            &computed
        }
    };
    let k = values.len();
    let sigma2 = fisher.sigma2();
    if !sigma2.is_finite() || sigma2 <= 0.0 {
        return Err(Miss::Failed(FitProblemError::analysis(format!(
            "'{id}': the variance of the residuals of the fit of least squares is {} (n={} \
             data points, k={k} parameters); the posterior is not defined.",
            sbmlsim_stats::python::python_repr(sigma2),
            fisher.n
        ))));
    }
    let mut precision: Vec<f64> = fisher
        .matrix
        .iter()
        .flatten()
        .map(|value| value / sigma2)
        .collect();
    let z = analyses.to_scale(&values);
    let (lower, upper) = analyses.scaled_bounds();
    let with_priors = document.parameters.iter().any(|p| p.prior.is_some());
    if document.settings.objective == Objective::Posterior && with_priors {
        let hessian = prior_hessian(analyses, &z, &lower, &upper)?;
        for (p, h) in precision.iter_mut().zip(hessian) {
            *p += h;
        }
    }
    if precision.iter().any(|p| !p.is_finite()) {
        return Err(Miss::Failed(FitProblemError::analysis(format!(
            "'{id}': the precision of the posterior is not finite, the posterior is not \
             defined."
        ))));
    }
    let names: Vec<String> = pids.iter().map(|p| repr(p)).collect();
    let covariance = sbmlsim_stats::posterior::laplace_of(
        &precision,
        k,
        options.rank_tolerance,
        Some(id),
        &names,
    )
    .map_err(|e| Miss::Failed(FitProblemError::analysis(e.message)))?;
    let mut problems = Vec::new();
    for (i, pid) in pids.iter().enumerate() {
        let width = upper[i] - lower[i];
        if !width.is_finite() {
            continue;
        }
        let sd = libm::sqrt(covariance[i * k + i]);
        if (z[i] - lower[i]).min(upper[i] - z[i]) <= BOUND_TOLERANCE * width {
            problems.push(format!(
                "'{pid}' is at a bound, the posterior is cut off there and is no normal"
            ));
        } else if z[i] - 1.96 * sd < lower[i] || z[i] + 1.96 * sd > upper[i] {
            problems.push(format!(
                "the 95 % interval of '{pid}' reaches past a bound, which cuts off the \
                 posterior"
            ));
        }
    }
    Ok(ParameterPosterior {
        opid: id.clone(),
        sid: set.sid.clone(),
        method: "laplace".to_string(),
        objective: document.settings.objective,
        pids,
        targets: document
            .parameters
            .iter()
            .map(|p| p.target.clone())
            .collect(),
        values,
        units: analyses.units(),
        scales: analyses.scale_names(),
        covariance: covariance.chunks(k).map(<[f64]>::to_vec).collect(),
        lower_bounds: document.parameters.iter().map(|p| p.lower).collect(),
        upper_bounds: document.parameters.iter().map(|p| p.upper).collect(),
        n: fisher.n,
        sigma2,
        step: fisher.step,
        problems,
    })
}

/// The name of an objective, as sbmlsim writes it.
fn objective_name(objective: Objective) -> &'static str {
    match objective {
        Objective::LeastSquares => "least_squares",
        Objective::Likelihood => "likelihood",
        Objective::Posterior => "posterior",
    }
}

/// The Hessian of the negative log density of the priors in the space of the optimizer,
/// sbmlsim's `prior_hessian`: central differences of the step `PRIOR_STEP * max(|z|, 1)`, a
/// stencil which would leave the bounds moved inside them, row major.
fn prior_hessian(
    analyses: &Analyses,
    z: &[f64],
    lower: &[f64],
    upper: &[f64],
) -> Result<Vec<f64>, Miss> {
    let document = analyses.document();
    let k = z.len();
    let h: Vec<f64> = z.iter().map(|z| PRIOR_STEP * z.abs().max(1.0)).collect();
    let center: Vec<f64> = (0..k)
        .map(|i| z[i].max(lower[i] + h[i]).min(upper[i] - h[i]))
        .collect();
    let prior = crate::priors::JointPrior::new(document)?;
    let f = |point: &[f64]| -> Result<f64, Miss> {
        let linear = analyses.from_scale(point);
        let value = -prior.log_density(&linear);
        if !value.is_finite() {
            let at: Vec<String> = linear
                .iter()
                .map(|v| sbmlsim_stats::python::python_repr(*v))
                .collect();
            return Err(Miss::Failed(FitProblemError::analysis(format!(
                "The prior is not defined at [{}], its Hessian cannot be computed.",
                at.join(", ")
            ))));
        }
        Ok(value)
    };
    let moved = |steps: &[(usize, f64)]| -> Vec<f64> {
        let mut point = center.clone();
        for &(i, d) in steps {
            point[i] += d;
        }
        point
    };
    let mut hessian = vec![0.0; k * k];
    let f0 = f(&center)?;
    for i in 0..k {
        hessian[i * k + i] =
            (f(&moved(&[(i, h[i])]))? - 2.0 * f0 + f(&moved(&[(i, -h[i])]))?) / (h[i] * h[i]);
        for j in 0..i {
            let value = (f(&moved(&[(i, h[i]), (j, h[j])]))?
                - f(&moved(&[(i, h[i]), (j, -h[j])]))?
                - f(&moved(&[(i, -h[i]), (j, h[j])]))?
                + f(&moved(&[(i, -h[i]), (j, -h[j])]))?)
                / (4.0 * h[i] * h[j]);
            hessian[i * k + j] = value;
            hessian[j * k + i] = value;
        }
    }
    Ok(hessian)
}
