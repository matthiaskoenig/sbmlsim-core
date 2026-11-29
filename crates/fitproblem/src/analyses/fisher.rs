//! The Fisher information of a parameter set, sbmlsim's `fisher.fisher_information`.
//!
//! The information is `J'J` of the jacobian `J` of the residuals of the data (the residuals of
//! the priors of a posterior are no part of it) in the space the optimizer searches. The
//! jacobian is the forward sensitivities of the engine where the problem and its conditions
//! carry them, and else the central differences of the residuals with the step of the
//! tolerance of the integrator, `cbrt(rtol)` relative to the parameter (`default_step`), never
//! the fixed step `1e-3` of the differences of an optimizer, which does not follow the
//! tolerance.
//!
//! An evaluation which fails in the engine (an integration of a condition, at the parameter set
//! or at a point of the differences) is refused: sbmlsim computes the information of the
//! residuals of a failure of its python, which are no residuals of the engine.

use serde::{Deserialize, Serialize};

use sbmlsim_fit::numbers;
use sbmlsim_stats::fisher::{DEFAULT_RANK_TOLERANCE, decomposition};
use sbmlsim_stats::linalg::gram;

use super::{Analyses, Miss, ParameterSet, Source};
use crate::FitProblemError;
use crate::document::Objective;

/// Where the jacobian of an information comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JacobianOf {
    /// The forward sensitivities of the engine where the problem has them, else the central
    /// differences, sbmlsim's `engine_jacobian=None`.
    #[default]
    Auto,
    /// The forward sensitivities of the engine, refused naming what keeps the problem from
    /// them (`engine_jacobian=True`).
    Sensitivities,
    /// The central differences of the residuals (`engine_jacobian=False`).
    CentralDifferences,
}

/// The settings of a Fisher information.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FisherOptions {
    /// The confidence level of the intervals.
    pub alpha: f64,
    /// The relative step of the central differences, the cube root of the relative tolerance
    /// of the settings when it is absent; a given step asks for the differences, unless the
    /// jacobian is required to be the sensitivities.
    pub step: Option<f64>,
    /// An eigenvalue at most this fraction of the largest one is a direction the data does not
    /// constrain.
    pub rank_tolerance: f64,
    /// Where the jacobian comes from.
    pub jacobian: JacobianOf,
}

impl Default for FisherOptions {
    fn default() -> FisherOptions {
        FisherOptions {
            alpha: 0.95,
            step: None,
            rank_tolerance: DEFAULT_RANK_TOLERANCE,
            jacobian: JacobianOf::Auto,
        }
    }
}

/// The Fisher information of a parameter set, `FisherInformation.to_dict()`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FisherInformation {
    /// The id of the problem.
    pub opid: String,
    /// The id of the parameter set.
    pub sid: String,
    /// The ids of the parameters, in the order of the rows and the columns.
    pub pids: Vec<String>,
    /// The values of the parameters, in their units.
    #[serde(with = "numbers::many")]
    pub values: Vec<f64>,
    /// The default scale of the settings.
    pub scale: String,
    /// The scale of every parameter.
    pub scales: Vec<String>,
    /// `J'J`, rows.
    #[serde(with = "rows")]
    pub matrix: Vec<Vec<f64>>,
    /// The cost of the data, half the sum of the squares of its residuals less the offset of
    /// a likelihood, its negative log-likelihood.
    #[serde(with = "numbers::one")]
    pub cost: f64,
    /// The data points, a residual per point of least squares, two of a likelihood.
    pub n: u64,
    /// The confidence level of the intervals.
    pub alpha: f64,
    /// The rank tolerance.
    pub rank_tolerance: f64,
    /// The relative step of the central differences, zero for the sensitivities.
    pub step: f64,
    /// `sensitivities` or `central_differences`.
    pub jacobian_of: String,
    /// The units of the parameters.
    pub units: Vec<String>,
    /// The targets of the parameters.
    pub targets: Vec<String>,
    /// The objective of the fit.
    pub objective: Objective,
    /// The pseudo-inverse of the matrix, numpy's, of its eigendecomposition.
    #[serde(with = "rows")]
    pub inverse: Vec<Vec<f64>>,
    /// The eigenvalues of the matrix, the largest first.
    #[serde(with = "numbers::many")]
    pub spectrum: Vec<f64>,
}

impl FisherInformation {
    /// The variance of the residuals, `FisherInformation.sigma2`: 1 for a likelihood, else
    /// `2 cost / (n - k)`, not a number without degrees of freedom.
    #[must_use]
    pub fn sigma2(&self) -> f64 {
        sbmlsim_stats::fisher::sigma2(
            self.cost,
            self.n,
            self.pids.len(),
            self.objective != Objective::LeastSquares,
        )
    }

    /// The standard errors of the parameters in the space of the optimizer, `NaN` of a
    /// variance which is not positive.
    ///
    /// # Errors
    ///
    /// The errors of the statistics of the decomposition.
    pub fn standard_errors(&self) -> Result<Vec<f64>, FitProblemError> {
        let k = self.pids.len();
        let inverse: Vec<f64> = self.inverse.iter().flatten().copied().collect();
        let statistics = sbmlsim_stats::fisher::statistics_of_decomposition(
            &self.spectrum,
            &inverse,
            k,
            self.cost,
            self.n,
            self.objective != Objective::LeastSquares,
            self.rank_tolerance,
        )
        .map_err(|e| FitProblemError::analysis(e.message))?;
        Ok(statistics.standard_errors)
    }
}

/// The JSON of the rows of a matrix, every number as [`numbers::many`] writes it.
pub(crate) mod rows {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct Row(#[serde(with = "sbmlsim_fit::numbers::many")] Vec<f64>);

    pub fn serialize<S: Serializer>(rows: &[Vec<f64>], serializer: S) -> Result<S::Ok, S::Error> {
        let rows: Vec<Row> = rows.iter().map(|r| Row(r.clone())).collect();
        rows.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<Vec<f64>>, D::Error> {
        let rows: Vec<Row> = Vec::deserialize(deserializer)?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    }
}

/// The jacobian of the residuals of the data at a point and where it comes from: its rows,
/// whether it is the one of the sensitivities and its step.
pub(crate) struct Jacobian {
    /// Row major, a column per parameter.
    pub values: Vec<f64>,
    pub rows: usize,
    pub sensitivities: bool,
    pub step: f64,
}

/// The jacobian of the residuals of the data, sbmlsim's `_jacobian_of`.
pub(crate) fn jacobian_of(
    analyses: &Analyses,
    source: &mut dyn Source,
    x: &[f64],
    rows: usize,
    step: Option<f64>,
    of: JacobianOf,
) -> Result<Jacobian, Miss> {
    let document = analyses.document();
    let asked = of == JacobianOf::Sensitivities || (of == JacobianOf::Auto && step.is_none());
    if asked {
        match analyses.sensitivity_jacobian(source, x) {
            Ok(values) => {
                return Ok(Jacobian {
                    values,
                    rows,
                    sensitivities: true,
                    step: 0.0,
                });
            }
            Err(Miss::Pending) => return Err(Miss::Pending),
            Err(Miss::Failed(error)) => {
                if of == JacobianOf::Sensitivities {
                    return Err(Miss::Failed(FitProblemError::unsupported(format!(
                        "'{}': the jacobian of the Fisher information cannot come from the \
                         engine: {}.",
                        document.id, error.message
                    ))));
                }
            }
        }
    }
    let step = step.unwrap_or_else(|| default_step(document.settings.relative_tolerance));
    let values = central_differences(analyses, source, x, step, rows)?;
    Ok(Jacobian {
        values,
        rows,
        sensitivities: false,
        step,
    })
}

/// The relative step of the central differences of the jacobian of a relative tolerance of
/// the integrator, sbmlsim's `fisher.default_step`: its cube root, which balances the noise of
/// the integrator over the step against the truncation of the differences.
#[must_use]
pub fn default_step(relative_tolerance: f64) -> f64 {
    libm::cbrt(relative_tolerance)
}

/// The central differences of the residual vector, cut to its first `rows`, sbmlsim's
/// `fisher.jacobian`: the points `x + h` and `x - h` of every parameter as one call of the
/// source, `h = step * max(|x|, 1)`.
pub(crate) fn central_differences(
    analyses: &Analyses,
    source: &mut dyn Source,
    x: &[f64],
    step: f64,
    rows: usize,
) -> Result<Vec<f64>, Miss> {
    let k = x.len();
    let mut points = Vec::with_capacity(2 * k);
    let mut steps = Vec::with_capacity(k);
    for c in 0..k {
        let h = step * x[c].abs().max(1.0);
        let mut plus = x.to_vec();
        let mut minus = x.to_vec();
        plus[c] += h;
        minus[c] -= h;
        points.push(plus);
        points.push(minus);
        steps.push(h);
    }
    let evaluated = analyses.residual_vectors(source, &points)?;
    if let Some(at) = evaluated.iter().position(|rows| rows.failed) {
        let document = analyses.document();
        return Err(Miss::Failed(FitProblemError::analysis(format!(
            "'{}': the simulations of the point {} of the central differences of the jacobian \
             failed (an integration of a condition failed), whose residuals are no residuals of \
             the data.",
            document.id,
            at + 1
        ))));
    }
    let evaluated: Vec<Vec<f64>> = evaluated.into_iter().map(|rows| rows.values).collect();
    let mut jacobian = vec![0.0; rows * k];
    for c in 0..k {
        let (plus, minus) = (&evaluated[2 * c], &evaluated[2 * c + 1]);
        for r in 0..rows {
            jacobian[r * k + c] = (plus[r] - minus[r]) / (2.0 * steps[c]);
        }
    }
    Ok(jacobian)
}

/// The Fisher information of a parameter set of a document, see the module.
///
/// # Errors
///
/// [`Miss::Pending`] for an evaluation a host has not told; a parameter set without a value of
/// a parameter, a jacobian of the sensitivities which is required and which the engine has not
/// (kind `unsupported`, naming why), and the errors of the engine.
pub fn fisher_information(
    analyses: &Analyses,
    source: &mut dyn Source,
    set: &ParameterSet,
    options: &FisherOptions,
) -> Result<FisherInformation, Miss> {
    let document = analyses.document();
    let values = analyses.values_of(set)?;
    let x = analyses.to_scale(&values);
    let (residuals, cost, n, failed) = analyses.data_residuals(source, &x)?;
    if failed {
        return Err(analyses.failed_evaluation("Fisher information", &set.sid));
    }
    let k = values.len();
    let jacobian = jacobian_of(
        analyses,
        source,
        &x,
        residuals.len(),
        options.step,
        options.jacobian,
    )?;
    let analysis = |e: sbmlsim_stats::StatsError| {
        Miss::Failed(FitProblemError::analysis(format!(
            "'{}': {}",
            document.id, e.message
        )))
    };
    let matrix = gram(&jacobian.values, jacobian.rows, k).map_err(analysis)?;
    let (spectrum, inverse) = decomposition(&matrix, k).map_err(analysis)?;
    let square = |m: &[f64]| -> Vec<Vec<f64>> { m.chunks(k).map(<[f64]>::to_vec).collect() };
    Ok(FisherInformation {
        opid: document.id.clone(),
        sid: set.sid.clone(),
        pids: document.parameters.iter().map(|p| p.id.clone()).collect(),
        values,
        scale: document.settings.parameter_scale.name().to_string(),
        scales: analyses.scale_names(),
        matrix: square(&matrix),
        cost,
        n,
        alpha: options.alpha,
        rank_tolerance: options.rank_tolerance,
        step: jacobian.step,
        jacobian_of: if jacobian.sensitivities {
            "sensitivities"
        } else {
            "central_differences"
        }
        .to_string(),
        units: analyses.units(),
        targets: document
            .parameters
            .iter()
            .map(|p| p.target.clone())
            .collect(),
        objective: document.settings.objective,
        inverse: square(&inverse),
        spectrum,
    })
}
