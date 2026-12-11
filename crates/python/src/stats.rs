//! The statistics of the analyses (`sbmlsim-stats`), the kernels of numpy and scipy in
//! sbmlsim, on arrays of numpy; `sbmlsim_core.stats` names them.
//!
//! An array of any shape and of any type numpy converts to doubles is read as its values in
//! the order numpy ravels it (C order), borrowed where it is contiguous and copied where it is
//! not, as `np.asarray(values, dtype=float).ravel()` of the python. An error of the arguments
//! is the exception of the python function the binding replaces, its class the kind of the
//! error of the crate (a `ValueError` mostly) and its message the python's. A kernel on
//! arrays runs with the GIL released (`py.detach`, as the sensitivity analysis does), so other
//! threads of python run meanwhile; a `KeyboardInterrupt` is raised when it returns.

use std::borrow::Cow;

use numpy::ndarray::{Array2, ArrayD, IxDyn};
use numpy::{
    AllowTypeChange, PyArray1, PyArray2, PyArrayDyn, PyArrayLikeDyn, PyUntypedArrayMethods,
};
use pyo3::exceptions::{PyIndexError, PyOverflowError, PyValueError, PyZeroDivisionError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyFloat, PyString};
use sbmlsim_stats::correlation::{self, Marginal};
use sbmlsim_stats::draws::{self, Design};
use sbmlsim_stats::testing::{self, Side};
use sbmlsim_stats::uncertainty;
use sbmlsim_stats::{ErrorKind, Scale, StatsError, binding, fisher, metrics, posterior};

/// The array of values of numpy the functions take, of any shape.
type Values<'py> = PyArrayLikeDyn<'py, f64, AllowTypeChange>;

/// The array of booleans of numpy the functions take, of any shape, as `np.asarray(values,
/// dtype=bool)` converts it: a value which is not zero, a not a number included, is true.
type Booleans<'py> = PyArrayLikeDyn<'py, bool, AllowTypeChange>;

/// The eigenvalues and the pseudo-inverse of a Fisher information.
type Decomposition<'py> = (Bound<'py, PyArray1<f64>>, Bound<'py, PyArray2<f64>>);

/// The lower and the upper bounds of intervals.
type Bounds<'py> = (Bound<'py, PyArray1<f64>>, Bound<'py, PyArray1<f64>>);

/// The error of a function as the exception the python raised, by its kind: a `ValueError`,
/// an `OverflowError`, a `ZeroDivisionError` or an `IndexError`.
fn stats_error(error: StatsError) -> PyErr {
    match error.kind {
        ErrorKind::Value => PyValueError::new_err(error.message),
        ErrorKind::Overflow => PyOverflowError::new_err(error.message),
        ErrorKind::ZeroDivision => PyZeroDivisionError::new_err(error.message),
        ErrorKind::Index => PyIndexError::new_err(error.message),
    }
}

/// A number of python as a double, with the text python writes it with.
///
/// The crate writes the double into a message as python writes a float, where the python
/// function wrote the number it was given: `'1.0'` for the int `1`, which python writes
/// `'1'`. The error of a number is the crate's with the number written as python writes the
/// object it was given (`str`, as an f-string does). Extracting it refuses what `float`
/// refuses, `None` included, with a `TypeError`.
pub(crate) struct Number {
    value: f64,
    /// The text of the double, as the crate writes it, and of the object given, where the
    /// two differ.
    written: Option<(String, String)>,
}

impl Number {
    /// The fold factor of a criterion without one, twofold.
    const TWOFOLD: Self = Self {
        value: 2.0,
        written: None,
    };

    /// The level of an interval without one, 95 %.
    const LEVEL_95: Self = Self {
        value: 0.95,
        written: None,
    };

    /// The message with the number as python writes the object given, where the crate wrote
    /// the double between `before` and `after`.
    fn written_in(&self, message: String, before: &str, after: &str) -> String {
        match &self.written {
            Some((double, original)) => message.replacen(
                &format!("{before}{double}{after}"),
                &format!("{before}{original}{after}"),
                1,
            ),
            None => message,
        }
    }

    /// The error of the crate with the number as python writes the object given.
    fn error(&self, error: StatsError) -> PyErr {
        match &self.written {
            Some((double, original)) => stats_error(StatsError::new(
                error.kind,
                error
                    .message
                    .replacen(&format!("'{double}'"), &format!("'{original}'"), 1),
            )),
            None => stats_error(error),
        }
    }
}

impl<'a, 'py> FromPyObject<'a, 'py> for Number {
    type Error = PyErr;

    fn extract(object: Borrowed<'a, 'py, PyAny>) -> PyResult<Self> {
        let value: f64 = object.extract()?;
        let double = PyFloat::new(object.py(), value).str()?.to_string();
        let original = object.str()?.to_string();
        Ok(Self {
            value,
            written: (double != original).then_some((double, original)),
        })
    }
}

/// The values of an array in the order numpy ravels it, borrowed where it is contiguous.
fn values<'a>(array: &'a Values<'_>) -> Cow<'a, [f64]> {
    let view = array.as_array();
    match view.to_slice() {
        Some(slice) => Cow::Borrowed(slice),
        None => Cow::Owned(view.iter().copied().collect()),
    }
}

/// Sum of Squared Errors (SSE) of the residuals, 0 of none.
#[pyfunction]
pub(crate) fn stats_sse(py: Python<'_>, residuals: Values<'_>) -> f64 {
    let residuals = values(&residuals);
    py.detach(|| metrics::sse(&residuals))
}

/// Mean Squared Error (MSE) of the residuals.
#[pyfunction]
pub(crate) fn stats_mse(py: Python<'_>, residuals: Values<'_>) -> PyResult<f64> {
    let residuals = values(&residuals);
    py.detach(|| metrics::mse(&residuals)).map_err(stats_error)
}

/// Root Mean Squared Error (RMSE) from the mean squared error.
#[pyfunction]
pub(crate) fn stats_rmse_from_mse(mse: Number) -> PyResult<f64> {
    metrics::rmse_from_mse(mse.value).map_err(|error| mse.error(error))
}

/// Akaike Information Criterion (AIC) of a least squares fit from its mean squared error,
/// `n ln(MSE) + 2 k`, `-inf` for an MSE of 0.
#[pyfunction]
pub(crate) fn stats_aic_from_mse(mse: Number, n: i64, k: i64) -> PyResult<f64> {
    metrics::aic_from_mse(mse.value, n, k).map_err(|error| mse.error(error))
}

/// Bayesian Information Criterion (BIC) of a least squares fit from its mean squared error,
/// `n ln(MSE) + k ln(n)`, `-inf` for an MSE of 0.
#[pyfunction]
pub(crate) fn stats_bic_from_mse(mse: Number, n: i64, k: i64) -> PyResult<f64> {
    metrics::bic_from_mse(mse.value, n, k).map_err(|error| mse.error(error))
}

/// Coefficient of determination (R²) of a prediction, `nan` for fewer than two data points
/// and for data without variance.
#[pyfunction]
pub(crate) fn stats_r_squared(
    py: Python<'_>,
    y_observed: Values<'_>,
    y_predicted: Values<'_>,
) -> PyResult<f64> {
    let (y, f) = (values(&y_observed), values(&y_predicted));
    py.detach(|| metrics::r_squared(&y, &f))
        .map_err(stats_error)
}

/// The number of data points whose prediction is within the fold factor and the number of
/// the points with a ratio, a positive and finite value and prediction.
#[pyfunction]
#[pyo3(signature = (y_observed, y_predicted, fold = Number::TWOFOLD))]
#[pyo3(text_signature = "(y_observed, y_predicted, fold=2.0)")]
pub(crate) fn stats_fold_counts(
    py: Python<'_>,
    y_observed: Values<'_>,
    y_predicted: Values<'_>,
    fold: Number,
) -> PyResult<(usize, usize)> {
    let (y, f, factor) = (values(&y_observed), values(&y_predicted), fold.value);
    py.detach(|| metrics::fold_counts(&y, &f, factor))
        .map_err(|error| fold.error(error))
}

/// The fold criterion of every data point: 1 within the fold factor, 0 outside and `nan`
/// without a ratio.
#[pyfunction]
#[pyo3(signature = (y_observed, y_predicted, fold = Number::TWOFOLD))]
#[pyo3(text_signature = "(y_observed, y_predicted, fold=2.0)")]
pub(crate) fn stats_fold_accepted<'py>(
    py: Python<'py>,
    y_observed: Values<'py>,
    y_predicted: Values<'py>,
    fold: Number,
) -> PyResult<Bound<'py, PyArray1<f64>>> {
    let (y, f, factor) = (values(&y_observed), values(&y_predicted), fold.value);
    let accepted = py
        .detach(|| metrics::fold_accepted(&y, &f, factor))
        .map_err(|error| fold.error(error))?;
    Ok(PyArray1::from_vec(py, accepted))
}

/// The uncertainty criterion of every data point: 1 within `k` standard deviations, 0
/// outside and `nan` without a positive and finite standard deviation or with a value or
/// prediction which is not finite.
#[pyfunction]
#[pyo3(signature = (y_observed, y_predicted, y_sd, k = 2.0))]
pub(crate) fn stats_sd_accepted<'py>(
    py: Python<'py>,
    y_observed: Values<'py>,
    y_predicted: Values<'py>,
    y_sd: Values<'py>,
    k: f64,
) -> PyResult<Bound<'py, PyArray1<f64>>> {
    let (y, f, sd) = (values(&y_observed), values(&y_predicted), values(&y_sd));
    let accepted = py
        .detach(|| metrics::sd_accepted(&y, &f, &sd, k))
        .map_err(stats_error)?;
    Ok(PyArray1::from_vec(py, accepted))
}

/// The geometric mean fold error `10**mean(|log10(f/y)|)` of the points with a ratio, `nan`
/// without one.
#[pyfunction]
pub(crate) fn stats_gmfe(
    py: Python<'_>,
    y_observed: Values<'_>,
    y_predicted: Values<'_>,
) -> PyResult<f64> {
    let (y, f) = (values(&y_observed), values(&y_predicted));
    py.detach(|| metrics::gmfe(&y, &f)).map_err(stats_error)
}

/// The average fold error `10**mean(log10(f/y))` of the points with a ratio, `nan` without
/// one.
#[pyfunction]
pub(crate) fn stats_afe(
    py: Python<'_>,
    y_observed: Values<'_>,
    y_predicted: Values<'_>,
) -> PyResult<f64> {
    let (y, f) = (values(&y_observed), values(&y_predicted));
    py.detach(|| metrics::afe(&y, &f)).map_err(stats_error)
}

/// The root mean square of the normalized residuals, `nan` without one or with one which is
/// not finite.
#[pyfunction]
pub(crate) fn stats_nrmse(py: Python<'_>, nres: Values<'_>) -> f64 {
    let nres = values(&nres);
    py.detach(|| metrics::nrmse(&nres))
}

/// The lower and the upper limits of the predicted ratios of the observed ratios of the
/// criterion of Guest et al., arrays of the shape of the observed ratios.
#[pyfunction]
pub(crate) fn stats_guest_limits<'py>(
    py: Python<'py>,
    observed: Values<'py>,
) -> (Bound<'py, PyArrayDyn<f64>>, Bound<'py, PyArrayDyn<f64>>) {
    let ratios = values(&observed);
    let (low, high): (Vec<f64>, Vec<f64>) = py.detach(|| {
        ratios
            .iter()
            .map(|&ratio| metrics::guest_limits(ratio))
            .unzip()
    });
    let shape = IxDyn(observed.shape());
    let array = |limits: Vec<f64>| {
        let limits =
            ArrayD::from_shape_vec(shape.clone(), limits).expect("a limit per observed ratio");
        PyArrayDyn::from_owned_array(py, limits)
    };
    (array(low), array(high))
}

/// The percentage (0 to 100) of the finite predicted ratios within the limits of Guest et al.,
/// `nan` without one.
#[pyfunction]
pub(crate) fn stats_within_guest(
    py: Python<'_>,
    observed: Values<'_>,
    predicted: Values<'_>,
) -> PyResult<f64> {
    let (ratios, predictions) = (values(&observed), values(&predicted));
    let (observed_shape, predicted_shape) = (observed.shape(), predicted.shape());
    py.detach(|| binding::within_guest(&ratios, observed_shape, &predictions, predicted_shape))
        .map_err(stats_error)
}

/// The agreement of a subset of the data points of the points with a ratio (Bland and Altman
/// 1999): the bias, the half width of the limits of agreement and the half widths of the 95%
/// confidence intervals of the bias and of a limit, in decades; `None` for fewer than
/// `MIN_POINTS_SUBSET_AGREEMENT` points with a ratio.
#[pyfunction]
pub(crate) fn stats_subset_agreement(
    py: Python<'_>,
    y_observed: Values<'_>,
    y_predicted: Values<'_>,
) -> PyResult<Option<(f64, f64, f64, f64)>> {
    let (y, f) = (values(&y_observed), values(&y_predicted));
    py.detach(|| metrics::subset_agreement(&y, &f))
        .map_err(stats_error)
}

/// The `k x k` matrix of row-major values as an array of numpy.
fn matrix(py: Python<'_>, values: Vec<f64>, k: usize) -> Bound<'_, PyArray2<f64>> {
    let matrix = Array2::from_shape_vec((k, k), values).expect("k * k values of a matrix");
    PyArray2::from_owned_array(py, matrix)
}

/// A scale of a parameter: a name of `sbmlsim.fit.options.ParameterScaleType` (`LINEAR`,
/// `LOG`, `LOG10`), of PEtab (`lin`, `log`, `log10`) or a member of an enum of these names.
pub(crate) struct ScaleArg(Scale);

impl<'a, 'py> FromPyObject<'a, 'py> for ScaleArg {
    type Error = PyErr;

    fn extract(object: Borrowed<'a, 'py, PyAny>) -> PyResult<Self> {
        let name: Option<String> = if object.is_instance_of::<PyString>() {
            object.extract().ok()
        } else {
            object
                .getattr("name")
                .ok()
                .and_then(|name| name.extract().ok())
        };
        // the repr of the object only for its error
        match name.as_deref().and_then(Scale::from_name) {
            Some(scale) => Ok(Self(scale)),
            None => Err(stats_error(binding::unknown_scale(
                &object.repr()?.to_string(),
            ))),
        }
    }
}

/// The values, the standard errors and the scales of the parameters, which the crate checks
/// to be as many.
fn parameters(
    values: &Values<'_>,
    standard_errors: &Values<'_>,
    scales: Vec<ScaleArg>,
) -> (Vec<f64>, Vec<f64>, Vec<Scale>) {
    let (values, se) = (
        self::values(values).into_owned(),
        self::values(standard_errors).into_owned(),
    );
    let scales: Vec<Scale> = scales.into_iter().map(|ScaleArg(scale)| scale).collect();
    (values, se, scales)
}

/// The Fisher information `JᵀJ` of a jacobian of the residuals by the parameters.
#[pyfunction]
pub(crate) fn stats_gram<'py>(
    py: Python<'py>,
    jacobian: Values<'py>,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let (shape, jacobian) = (jacobian.shape(), values(&jacobian));
    let (gram, k) = py
        .detach(|| binding::gram(&jacobian, shape))
        .map_err(stats_error)?;
    Ok(matrix(py, gram, k))
}

/// The statistics of a Fisher information as `FisherInformation`: the variance of the
/// residuals, the eigenvalues, the rank, the condition number, the covariance, the standard
/// errors and the correlation.
#[pyfunction]
#[pyo3(signature = (information, cost, n, likelihood = false, rank_tolerance = fisher::DEFAULT_RANK_TOLERANCE))]
pub(crate) fn stats_fisher_statistics<'py>(
    py: Python<'py>,
    information: Values<'py>,
    cost: f64,
    n: i64,
    likelihood: bool,
    rank_tolerance: f64,
) -> PyResult<Bound<'py, PyDict>> {
    // the python takes any integer, a negative number of points has no degrees of freedom
    // as zero has (`n <= k`)
    let (shape, information) = (information.shape(), values(&information));
    let (s, k) = py
        .detach(|| {
            binding::fisher_statistics(&information, shape, cost, n, likelihood, rank_tolerance)
        })
        .map_err(stats_error)?;
    fisher_dict(py, s, k)
}

/// The statistics of a Fisher information of `k` parameters as the dictionary of
/// `fisher_statistics`.
fn fisher_dict(
    py: Python<'_>,
    s: fisher::FisherStatistics,
    k: usize,
) -> PyResult<Bound<'_, PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("sigma2", s.sigma2)?;
    dict.set_item("spectrum", PyArray1::from_vec(py, s.spectrum))?;
    dict.set_item("rank", s.rank)?;
    dict.set_item("condition", s.condition)?;
    dict.set_item("covariance", matrix(py, s.covariance, k))?;
    dict.set_item("standard_errors", PyArray1::from_vec(py, s.standard_errors))?;
    dict.set_item("correlation", matrix(py, s.correlation, k))?;
    Ok(dict)
}

/// The decomposition of a Fisher information the statistics come from: its eigenvalues,
/// largest first, and its pseudo-inverse, of one eigendecomposition.
#[pyfunction]
pub(crate) fn stats_fisher_decomposition<'py>(
    py: Python<'py>,
    information: Values<'py>,
) -> PyResult<Decomposition<'py>> {
    let (shape, information) = (information.shape(), values(&information));
    let (spectrum, inverse, k) = py
        .detach(|| binding::fisher_decomposition(&information, shape))
        .map_err(stats_error)?;
    Ok((PyArray1::from_vec(py, spectrum), matrix(py, inverse, k)))
}

/// The statistics of a Fisher information from its eigenvalues, largest first, and its
/// pseudo-inverse, as `FisherInformation` derives them from a record which stores them.
#[pyfunction]
#[pyo3(signature = (spectrum, inverse, cost, n, likelihood = false, rank_tolerance = fisher::DEFAULT_RANK_TOLERANCE))]
pub(crate) fn stats_fisher_statistics_of_decomposition<'py>(
    py: Python<'py>,
    spectrum: Values<'py>,
    inverse: Values<'py>,
    cost: f64,
    n: i64,
    likelihood: bool,
    rank_tolerance: f64,
) -> PyResult<Bound<'py, PyDict>> {
    let (spectrum_shape, spectrum) = (spectrum.shape(), values(&spectrum));
    let (inverse_shape, inverse) = (inverse.shape(), values(&inverse));
    let (s, k) = py
        .detach(|| {
            binding::fisher_statistics_of_decomposition(
                &spectrum,
                spectrum_shape,
                &inverse,
                inverse_shape,
                cost,
                n,
                likelihood,
                rank_tolerance,
            )
        })
        .map_err(stats_error)?;
    fisher_dict(py, s, k)
}

/// The values of a distribution or a special function of the shape `shape`: a float of no
/// dimension, as scipy's scalar, an array of numpy of another shape.
fn distribution_values<'py>(
    py: Python<'py>,
    values: Vec<f64>,
    shape: &[usize],
) -> PyResult<Bound<'py, PyAny>> {
    if shape.is_empty() {
        return Ok(PyFloat::new(py, values[0]).into_any());
    }
    let array = ArrayD::from_shape_vec(IxDyn(shape), values)
        .map_err(|error| PyValueError::new_err(error.to_string()))?;
    Ok(PyArrayDyn::from_owned_array(py, array).into_any())
}

/// A function of one argument of any shape, value by value.
fn unary<'py>(
    py: Python<'py>,
    function: binding::Unary,
    x: &Values<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    let (shape, x) = (x.shape().to_vec(), values(x));
    let result = py
        .detach(|| binding::unary(function, &x))
        .map_err(stats_error)?;
    distribution_values(py, result, &shape)
}

/// A function of a value and the degrees of freedom, broadcast as scipy broadcasts them.
fn binary<'py>(
    py: Python<'py>,
    function: binding::Binary,
    x: &Values<'py>,
    df: &Values<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    let (x_shape, x) = (x.shape(), values(x));
    let (df_shape, df) = (df.shape(), values(df));
    let (result, shape) = py
        .detach(|| binding::binary(function, &x, x_shape, &df, df_shape))
        .map_err(stats_error)?;
    distribution_values(py, result, &shape)
}

/// The distribution function of the standard normal distribution, `scipy.stats.norm.cdf`.
#[pyfunction]
pub(crate) fn stats_norm_cdf<'py>(py: Python<'py>, x: Values<'py>) -> PyResult<Bound<'py, PyAny>> {
    unary(py, binding::Unary::NormCdf, &x)
}

/// The quantile of the standard normal distribution, `scipy.stats.norm.ppf`.
#[pyfunction]
pub(crate) fn stats_norm_ppf<'py>(py: Python<'py>, q: Values<'py>) -> PyResult<Bound<'py, PyAny>> {
    unary(py, binding::Unary::NormPpf, &q)
}

/// The error function, `scipy.special.erf`.
#[pyfunction]
pub(crate) fn stats_erf<'py>(py: Python<'py>, x: Values<'py>) -> PyResult<Bound<'py, PyAny>> {
    unary(py, binding::Unary::Erf, &x)
}

/// The gamma function, `scipy.special.gamma`.
#[pyfunction]
pub(crate) fn stats_gamma<'py>(py: Python<'py>, x: Values<'py>) -> PyResult<Bound<'py, PyAny>> {
    unary(py, binding::Unary::Gamma, &x)
}

/// The distribution function of the Student t distribution, `scipy.stats.t.cdf`.
#[pyfunction]
pub(crate) fn stats_t_cdf<'py>(
    py: Python<'py>,
    x: Values<'py>,
    df: Values<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    binary(py, binding::Binary::TCdf, &x, &df)
}

/// The quantile of the Student t distribution, `scipy.stats.t.ppf`.
#[pyfunction]
pub(crate) fn stats_t_ppf<'py>(
    py: Python<'py>,
    q: Values<'py>,
    df: Values<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    binary(py, binding::Binary::TPpf, &q, &df)
}

/// The distribution function of the chi-squared distribution, `scipy.stats.chi2.cdf`.
#[pyfunction]
pub(crate) fn stats_chi2_cdf<'py>(
    py: Python<'py>,
    x: Values<'py>,
    df: Values<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    binary(py, binding::Binary::Chi2Cdf, &x, &df)
}

/// The quantile of the chi-squared distribution, `scipy.stats.chi2.ppf`.
#[pyfunction]
pub(crate) fn stats_chi2_ppf<'py>(
    py: Python<'py>,
    q: Values<'py>,
    df: Values<'py>,
) -> PyResult<Bound<'py, PyAny>> {
    binary(py, binding::Binary::Chi2Ppf, &q, &df)
}

/// The lower and the upper bounds of the confidence intervals of the parameters in the units
/// of the model, of the t distribution of `dof` degrees of freedom, of the normal one without.
#[pyfunction]
#[pyo3(signature = (values, standard_errors, scales, level = 0.95, dof = None))]
pub(crate) fn stats_fisher_intervals<'py>(
    py: Python<'py>,
    values: Values<'py>,
    standard_errors: Values<'py>,
    scales: Vec<ScaleArg>,
    level: f64,
    dof: Option<f64>,
) -> PyResult<Bounds<'py>> {
    let (values, se, scales) = parameters(&values, &standard_errors, scales);
    let (lower, upper): (Vec<f64>, Vec<f64>) = py
        .detach(|| fisher::intervals(&values, &se, &scales, level, dof))
        .map_err(stats_error)?
        .into_iter()
        .unzip();
    Ok((PyArray1::from_vec(py, lower), PyArray1::from_vec(py, upper)))
}

/// The standard error of every parameter relative to its value, as `FisherInformation`.
#[pyfunction]
pub(crate) fn stats_fisher_relative_errors<'py>(
    py: Python<'py>,
    values: Values<'py>,
    standard_errors: Values<'py>,
    scales: Vec<ScaleArg>,
) -> PyResult<Bound<'py, PyArray1<f64>>> {
    let (values, se, scales) = parameters(&values, &standard_errors, scales);
    let relative = py
        .detach(|| fisher::relative_errors(&values, &se, &scales))
        .map_err(stats_error)?;
    Ok(PyArray1::from_vec(py, relative))
}

/// The covariance of the Laplace approximation of the posterior of a precision; the error of
/// `posterior_laplace` names the parameters of a weak direction by their pids, by their
/// indices without.
#[pyfunction]
#[pyo3(signature = (precision, pids = None, opid = None, rank_tolerance = fisher::DEFAULT_RANK_TOLERANCE))]
pub(crate) fn stats_posterior_laplace<'py>(
    py: Python<'py>,
    precision: Values<'py>,
    pids: Option<Vec<Bound<'py, PyAny>>>,
    opid: Option<String>,
    rank_tolerance: f64,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    // a pid as python writes it in a list, its repr
    let names = pids
        .map(|pids| {
            pids.iter()
                .map(|pid| Ok(pid.repr()?.to_string()))
                .collect::<PyResult<Vec<String>>>()
        })
        .transpose()?;
    let (shape, precision) = (precision.shape(), values(&precision));
    let (covariance, k) = py
        .detach(|| {
            binding::posterior_laplace(&precision, shape, names, opid.as_deref(), rank_tolerance)
        })
        .map_err(stats_error)?;
    Ok(matrix(py, covariance, k))
}

/// The Spearman rank correlation of the normal of a correlation, `6 / π asin(r / 2)`.
#[pyfunction]
pub(crate) fn stats_rank_correlation<'py>(
    py: Python<'py>,
    r: Values<'py>,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let (shape, r) = (r.shape(), values(&r));
    let (rank, k) = py
        .detach(|| binding::rank_correlation(&r, shape))
        .map_err(stats_error)?;
    Ok(matrix(py, rank, k))
}

/// The correlation of the normal scores of a posterior: the symmetric part, the diagonal 1.
#[pyfunction]
pub(crate) fn stats_normal_correlation<'py>(
    py: Python<'py>,
    r: Values<'py>,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let (shape, r) = (r.shape(), values(&r));
    let (normal, k) = py
        .detach(|| binding::normal_correlation(&r, shape))
        .map_err(stats_error)?;
    Ok(matrix(py, normal, k))
}

/// The standard deviation of the natural logarithm of a standard deviation on a scale.
#[pyfunction]
pub(crate) fn stats_log_sd(scale: ScaleArg, sd: f64) -> f64 {
    posterior::log_sd(scale.0, sd)
}

/// The coefficient of variation of the log-normal of a standard deviation of the logarithm.
#[pyfunction]
pub(crate) fn stats_lognormal_cv(sigma: f64) -> f64 {
    posterior::lognormal_cv(sigma)
}

/// The mean, its standard error and the number of draws which are not `NaN`.
#[pyfunction]
pub(crate) fn stats_mean_se(py: Python<'_>, x: Values<'_>) -> (f64, f64, usize) {
    let x = values(&x);
    py.detach(|| uncertainty::mean_se(&x))
}

/// The standard deviation, its standard error by the delta method and the number of draws
/// which are not `NaN`.
#[pyfunction]
pub(crate) fn stats_sd_se(py: Python<'_>, x: Values<'_>) -> PyResult<(f64, f64, usize)> {
    let x = values(&x);
    py.detach(|| uncertainty::sd_se(&x)).map_err(stats_error)
}

/// The quantile of the draws which are not `NaN`, numpy's linear one.
#[pyfunction]
pub(crate) fn stats_quantile(py: Python<'_>, x: Values<'_>, q: f64) -> PyResult<f64> {
    let x = values(&x);
    py.detach(|| uncertainty::quantile(&x, q))
        .map_err(stats_error)
}

/// The quantiles of the draws which are not `NaN`, numpy's linear ones.
#[pyfunction]
pub(crate) fn stats_quantiles<'py>(
    py: Python<'py>,
    x: Values<'py>,
    qs: Values<'py>,
) -> PyResult<Bound<'py, PyArray1<f64>>> {
    let (x, qs) = (values(&x), values(&qs));
    let found = py
        .detach(|| uncertainty::quantiles(&x, &qs))
        .map_err(stats_error)?;
    Ok(PyArray1::from_vec(py, found))
}

/// The prediction band of the observations of draws `(draws, times)` under an error model,
/// the quantiles of the mixture of their noise `(probabilities, times)`.
#[pyfunction]
#[pyo3(signature = (values, kind, probabilities, a = 0.0, b = 0.0, s = 0.0))]
pub(crate) fn stats_prediction_band<'py>(
    py: Python<'py>,
    values: Values<'py>,
    kind: &str,
    probabilities: Values<'py>,
    a: f64,
    b: f64,
    s: f64,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let shape = values.shape().to_vec();
    let (values, probabilities) = (self::values(&values), self::values(&probabilities));
    let (band, times) = py
        .detach(|| binding::prediction_band(&values, &shape, kind, &probabilities, (a, b, s)))
        .map_err(stats_error)?;
    let band = Array2::from_shape_vec((probabilities.len(), times), band)
        .expect("the quantiles of every probability at every time");
    Ok(PyArray2::from_owned_array(py, band))
}

/// A quantile, the ends of its distribution-free interval and the number of draws which are
/// not `NaN`.
#[pyfunction]
#[pyo3(signature = (x, q, level = 0.95))]
pub(crate) fn stats_quantile_ci(
    py: Python<'_>,
    x: Values<'_>,
    q: f64,
    level: f64,
) -> PyResult<(f64, f64, f64, usize)> {
    let x = values(&x);
    py.detach(|| uncertainty::quantile_ci(&x, q, level))
        .map_err(stats_error)
}

/// The first-order index of an input from given draws, by binning.
#[pyfunction]
#[pyo3(signature = (x, y, n_bins = None))]
pub(crate) fn stats_first_order_given_data(
    py: Python<'_>,
    x: Values<'_>,
    y: Values<'_>,
    n_bins: Option<i64>,
) -> PyResult<f64> {
    let (x, y) = (values(&x), values(&y));
    py.detach(|| binding::first_order_given_data(&x, &y, n_bins))
        .map_err(stats_error)
}

/// Whether the statistics of the draws of an output are precise enough, and the largest half
/// width relative to the standard deviation.
#[pyfunction]
pub(crate) fn stats_precise(
    py: Python<'_>,
    values: Values<'_>,
    rel_tol: f64,
) -> PyResult<(bool, f64)> {
    let values = self::values(&values);
    py.detach(|| uncertainty::precise(&values, rel_tol))
        .map_err(stats_error)
}

/// The parameters of the distribution of a reported interval: the median and the coefficient
/// of variation of a log-normal, the mean and the standard deviation of a normal.
#[pyfunction]
#[pyo3(signature = (low, high, level = Number::LEVEL_95, *, lognormal))]
#[pyo3(text_signature = "(low, high, level=0.95, *, lognormal)")]
pub(crate) fn stats_interval_parameters(
    low: Number,
    high: Number,
    level: Number,
    lognormal: bool,
) -> PyResult<(f64, f64)> {
    uncertainty::interval_parameters(low.value, high.value, level.value, lognormal).map_err(
        |error| {
            let message = low.written_in(error.message, "[", ",");
            let message = high.written_in(message, ", ", "]");
            let message = level.written_in(message, "The level ", " of");
            stats_error(StatsError::new(error.kind, message))
        },
    )
}

/// The `rows x columns` matrix of row-major values as an array of numpy.
fn rectangle(
    py: Python<'_>,
    values: Vec<f64>,
    rows: usize,
    columns: usize,
) -> Bound<'_, PyArray2<f64>> {
    let matrix =
        Array2::from_shape_vec((rows, columns), values).expect("rows * columns values of a matrix");
    PyArray2::from_owned_array(py, matrix)
}

/// The seed of a stream: a non-negative integer, a negative one refused with the ValueError of
/// numpy.
pub(crate) struct Seed(u64);

impl<'a, 'py> FromPyObject<'a, 'py> for Seed {
    type Error = PyErr;

    fn extract(object: Borrowed<'a, 'py, PyAny>) -> PyResult<Self> {
        match object.extract::<u64>() {
            Ok(seed) => Ok(Self(seed)),
            Err(error) => match object.extract::<i64>() {
                Ok(seed) if seed < 0 => Err(PyValueError::new_err("expected non-negative integer")),
                _ => Err(error),
            },
        }
    }
}

/// A design of the points of the unit cube: `sobol`, `lhs` or `random`; any other object is
/// the ValueError of the python, raised when the points are drawn, so an explicit `None` is
/// refused as the python refuses it.
pub(crate) struct DesignArg(sbmlsim_stats::Result<Design>);

impl DesignArg {
    /// The design without one, the scrambled Sobol' sequence.
    const SOBOL: Self = Self(Ok(Design::Sobol));
}

impl<'a, 'py> FromPyObject<'a, 'py> for DesignArg {
    type Error = PyErr;

    fn extract(object: Borrowed<'a, 'py, PyAny>) -> PyResult<Self> {
        match object
            .extract::<String>()
            .ok()
            .as_deref()
            .and_then(Design::from_name)
        {
            Some(design) => Ok(Self(Ok(design))),
            None => Ok(Self(Err(binding::unknown_design(
                &object.repr()?.to_string(),
            )))),
        }
    }
}

/// `n` points of the unit cube of `d` dimensions, `n` rows of `d` columns, of the design
/// `sobol` (the scrambled Sobol' sequence, from the point `start`), `lhs` (a Latin hypercube,
/// without a continuation) or `random` (from the point `start`).
#[pyfunction]
#[pyo3(signature = (d, n, *, design = DesignArg::SOBOL, seed, start = 0))]
#[pyo3(text_signature = "(d, n, *, design='sobol', seed, start=0)")]
pub(crate) fn stats_unit_points(
    py: Python<'_>,
    d: i64,
    n: i64,
    design: DesignArg,
    seed: Seed,
    start: i64,
) -> PyResult<Bound<'_, PyArray2<f64>>> {
    let design = design.0.map_err(stats_error)?;
    let (points, n, d) = py
        .detach(|| binding::unit_points(d, n, design, seed.0, start))
        .map_err(stats_error)?;
    Ok(rectangle(py, points, n, d))
}

/// The Gaussian copula of the correlation `r` of the normal scores on the points `u` of the
/// unit cube, `n` rows of `d` columns: `Φ(Φ⁻¹(clip(u, EPS, 1 - EPS)) Fᵀ)` with the factor `F`
/// of `r`, the points themselves for a correlation which is the identity (`np.allclose`).
#[pyfunction]
pub(crate) fn stats_copula<'py>(
    py: Python<'py>,
    u: Values<'py>,
    r: Values<'py>,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let (u_shape, r_shape) = (u.shape(), r.shape());
    let (mut points, r) = (values(&u).into_owned(), values(&r));
    let (n, d) = py
        .detach(|| binding::copula(&mut points, u_shape, &r, r_shape))
        .map_err(stats_error)?;
    Ok(rectangle(py, points, n, d))
}

/// A marginal of a covariance as `_moments` of `sbmlsim.uncertainty.draws` gives it: its
/// family (`normal` or `log-normal`), its mean and its standard deviation (of the logarithm of
/// a log-normal).
pub(crate) struct Moments(String, f64, f64);

impl<'a, 'py> FromPyObject<'a, 'py> for Moments {
    type Error = PyErr;

    fn extract(object: Borrowed<'a, 'py, PyAny>) -> PyResult<Self> {
        let (family, mean, sd): (String, f64, f64) = object.extract()?;
        Ok(Self(family, mean, sd))
    }
}

impl Moments {
    /// The marginal of the crate on the scale of the covariance.
    fn marginal(&self, scale: &str) -> PyResult<Marginal> {
        let Self(family, mean, sd) = self;
        binding::marginal(family, *mean, *sd, scale).map_err(stats_error)
    }
}

/// The coefficient of the normal scores of the covariance `m` of the marginals `a` and `b`
/// (`(family, mean, sd)` of `_moments`) on the scale `linear` or `log`.
#[pyfunction]
#[pyo3(signature = (m, a, b, scale = "linear"))]
pub(crate) fn stats_normal_score_rho(m: f64, a: Moments, b: Moments, scale: &str) -> PyResult<f64> {
    correlation::normal_score_rho(m, a.marginal(scale)?, b.marginal(scale)?).map_err(stats_error)
}

/// The nearest correlation matrix in the Frobenius norm (Higham 2002), as
/// `sbmlsim.uncertainty.covariance.nearest_correlation`.
#[pyfunction]
#[pyo3(signature = (matrix, max_iterations = correlation::NEAREST_MAX_ITERATIONS as i64, tol = correlation::NEAREST_TOL))]
#[pyo3(text_signature = "(matrix, max_iterations=100, tol=1e-10)")]
pub(crate) fn stats_nearest_correlation<'py>(
    py: Python<'py>,
    matrix: Values<'py>,
    max_iterations: i64,
    tol: f64,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let (shape, m) = (matrix.shape(), values(&matrix));
    let (nearest, k) = py
        .detach(|| binding::nearest_correlation(&m, shape, max_iterations, tol))
        .map_err(stats_error)?;
    Ok(self::matrix(py, nearest, k))
}

/// Whether a symmetric matrix is positive semi-definite, `_is_psd`: its smallest eigenvalue at
/// least `-rtol` times its largest one.
#[pyfunction]
#[pyo3(signature = (matrix, rtol = correlation::PSD_RTOL))]
pub(crate) fn stats_is_psd(py: Python<'_>, matrix: Values<'_>, rtol: f64) -> PyResult<bool> {
    let (shape, m) = (matrix.shape(), values(&matrix));
    py.detach(|| binding::is_psd(&m, shape, rtol))
        .map_err(stats_error)
}

/// Checks the matrix of a `Covariance` of the targets (`kind` `covariance` or `correlation`,
/// `units` the units of the targets of a covariance), as `Covariance._validate`.
#[pyfunction]
#[pyo3(signature = (targets, matrix, *, kind = "covariance", units = None))]
pub(crate) fn stats_validate_covariance(
    py: Python<'_>,
    targets: Vec<Bound<'_, PyAny>>,
    matrix: Values<'_>,
    kind: &str,
    units: Option<Bound<'_, PyAny>>,
) -> PyResult<()> {
    let targets = targets
        .iter()
        .map(|target| Ok(target.str()?.to_string()))
        .collect::<PyResult<Vec<String>>>()?;
    let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
    // `tuple(units)` of the python, of any iterable, whose number the validation compares
    // with the targets only for a covariance
    let units = units
        .map(|units| {
            units
                .try_iter()?
                .try_fold(0usize, |count, item| item.map(|_| count + 1))
        })
        .transpose()?;
    let (m, shape) = (values(&matrix), matrix.shape().to_vec());
    let is_correlation = kind == "correlation";
    py.detach(|| correlation::validate(&m, &shape, &targets, is_correlation, units))
        .map_err(stats_error)
}

/// The booleans of an array in the order numpy ravels it, `np.asarray(x, dtype=bool).ravel()`.
fn booleans<'a>(array: &'a Booleans<'_>) -> Cow<'a, [bool]> {
    let view = array.as_array();
    match view.to_slice() {
        Some(slice) => Cow::Borrowed(slice),
        None => Cow::Owned(view.iter().copied().collect()),
    }
}

/// The alternative of a p-value: `greater`, `less` or `equivalent`.
pub(crate) struct SideArg(Side);

impl<'a, 'py> FromPyObject<'a, 'py> for SideArg {
    type Error = PyErr;

    fn extract(object: Borrowed<'a, 'py, PyAny>) -> PyResult<Self> {
        match object
            .extract::<String>()
            .ok()
            .as_deref()
            .and_then(Side::from_name)
        {
            Some(side) => Ok(Self(side)),
            None => Err(stats_error(binding::unknown_side(
                &object.repr()?.to_string(),
            ))),
        }
    }
}

/// The anytime-valid p-values of the side `greater` (`P > p0`), `less` (`P < p0`) or
/// `equivalent` (`|P - p0| < margin`) of a probability after every number of draws, from
/// whether every draw satisfies the hypothesis, `_Prefixes.p_values` and `_p_values`.
#[pyfunction]
#[pyo3(signature = (satisfied, p0, side, margin = testing::MARGIN))]
pub(crate) fn stats_p_values<'py>(
    py: Python<'py>,
    satisfied: Booleans<'py>,
    p0: f64,
    side: SideArg,
    margin: f64,
) -> Bound<'py, PyArray1<f64>> {
    let satisfied = booleans(&satisfied);
    let p_values = py.detach(|| testing::p_values(&satisfied, p0, side.0, margin));
    PyArray1::from_vec(py, p_values)
}

/// The confidence sequence of a probability after the draws at the level, its lower and its
/// upper end, `confidence_sequence`.
#[pyfunction]
#[pyo3(signature = (satisfied, level = 0.95))]
pub(crate) fn stats_confidence_sequence(
    py: Python<'_>,
    satisfied: Booleans<'_>,
    level: f64,
) -> PyResult<(f64, f64)> {
    let satisfied = booleans(&satisfied);
    py.detach(|| testing::confidence_sequence(&satisfied, 1.0 - level))
        .map_err(stats_error)
}

/// The number of draws at which a p-value first is at most `alpha`, `None` if it never is.
#[pyfunction]
pub(crate) fn stats_decide(py: Python<'_>, p_values: Values<'_>, alpha: f64) -> Option<usize> {
    let p_values = values(&p_values);
    py.detach(|| testing::decide(&p_values, alpha))
}

/// The decision of a statement from its p-values after every number of draws and the draws at
/// which it was first shown, `_decide`: `accepted`, `rejected`, `equivalent` or `undecided`
/// (without a number of draws).
#[pyfunction]
pub(crate) fn stats_decision(
    py: Python<'_>,
    p_greater: Values<'_>,
    p_less: Values<'_>,
    p_equivalent: Values<'_>,
    alpha: f64,
) -> (&'static str, Option<usize>) {
    let (greater, less, equivalent) = (values(&p_greater), values(&p_less), values(&p_equivalent));
    let (decision, n) = py.detach(|| testing::decision(&greater, &less, &equivalent, alpha));
    (decision.name(), n)
}

/// The draws which decide a statement at its estimate, `_needed`: `None` beyond `MAX_NEEDED`.
#[pyfunction]
pub(crate) fn stats_needed(
    estimate: f64,
    n: i64,
    p0: f64,
    margin: f64,
    alpha: f64,
) -> PyResult<Option<u64>> {
    // the python loops without an end on a negative number of draws
    binding::needed(estimate, n, p0, margin, alpha).map_err(stats_error)
}

/// The level of a statement with a threshold in a report of `m` of them (Bonferroni),
/// `family_level`.
#[pyfunction]
pub(crate) fn stats_family_level(level: f64, m: i64) -> f64 {
    testing::family_level(level, m)
}

/// The statistic of virtual groups of `size` subjects of the predictions (a row per subject, a
/// column per data point), `_group_means`: the finite subjects themselves for groups of one,
/// else `groups` groups resampled with replacement from the stream of the seed, their mean or
/// their geometric mean.
#[pyfunction]
#[pyo3(signature = (values, size, groups, *, geometric = false, seed))]
pub(crate) fn stats_group_means<'py>(
    py: Python<'py>,
    values: Values<'py>,
    size: i64,
    groups: i64,
    geometric: bool,
    seed: Seed,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let (shape, predictions) = (values.shape(), self::values(&values));
    let (statistics, rows, points) = py
        .detach(|| binding::group_means(&predictions, shape, size, groups, geometric, seed.0))
        .map_err(stats_error)?;
    Ok(rectangle(py, statistics, rows, points))
}

/// The bands of a distribution of groups (a row per group, a column per data point): the
/// quantiles `qs` of the finite values of every data point, numpy's linear ones, a row per
/// data point.
#[pyfunction]
pub(crate) fn stats_bands<'py>(
    py: Python<'py>,
    distribution: Values<'py>,
    qs: Values<'py>,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let qs = values(&qs);
    let (shape, distribution) = (distribution.shape(), values(&distribution));
    let (bands, rows, columns) = py
        .detach(|| binding::bands(&distribution, shape, &qs))
        .map_err(stats_error)?;
    Ok(rectangle(py, bands, rows, columns))
}

/// Adds the functions and the constants of the statistics to the module, by the names
/// `stats_<name>` and `STATS_<NAME>`.
pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add(
        "STATS_MIN_POINTS_SUBSET_AGREEMENT",
        metrics::MIN_POINTS_SUBSET_AGREEMENT,
    )?;
    m.add(
        "STATS_DEFAULT_RANK_TOLERANCE",
        fisher::DEFAULT_RANK_TOLERANCE,
    )?;
    m.add("STATS_PSD_RTOL", correlation::PSD_RTOL)?;
    m.add("STATS_EPS", draws::EPS)?;
    m.add("STATS_MARGIN", testing::MARGIN)?;
    m.add("STATS_MAX_NEEDED", testing::MAX_NEEDED)?;
    m.add("STATS_BISECTIONS", testing::BISECTIONS)?;
    m.add("STATS_MIXTURE", testing::MIXTURE)?;
    m.add_function(wrap_pyfunction!(stats_p_values, m)?)?;
    m.add_function(wrap_pyfunction!(stats_confidence_sequence, m)?)?;
    m.add_function(wrap_pyfunction!(stats_decide, m)?)?;
    m.add_function(wrap_pyfunction!(stats_decision, m)?)?;
    m.add_function(wrap_pyfunction!(stats_needed, m)?)?;
    m.add_function(wrap_pyfunction!(stats_family_level, m)?)?;
    m.add_function(wrap_pyfunction!(stats_group_means, m)?)?;
    m.add_function(wrap_pyfunction!(stats_bands, m)?)?;
    m.add_function(wrap_pyfunction!(stats_unit_points, m)?)?;
    m.add_function(wrap_pyfunction!(stats_copula, m)?)?;
    m.add_function(wrap_pyfunction!(stats_normal_score_rho, m)?)?;
    m.add_function(wrap_pyfunction!(stats_nearest_correlation, m)?)?;
    m.add_function(wrap_pyfunction!(stats_is_psd, m)?)?;
    m.add_function(wrap_pyfunction!(stats_validate_covariance, m)?)?;
    m.add_function(wrap_pyfunction!(stats_gram, m)?)?;
    m.add_function(wrap_pyfunction!(stats_fisher_statistics, m)?)?;
    m.add_function(wrap_pyfunction!(stats_fisher_decomposition, m)?)?;
    m.add_function(wrap_pyfunction!(
        stats_fisher_statistics_of_decomposition,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(stats_norm_cdf, m)?)?;
    m.add_function(wrap_pyfunction!(stats_norm_ppf, m)?)?;
    m.add_function(wrap_pyfunction!(stats_t_cdf, m)?)?;
    m.add_function(wrap_pyfunction!(stats_t_ppf, m)?)?;
    m.add_function(wrap_pyfunction!(stats_chi2_cdf, m)?)?;
    m.add_function(wrap_pyfunction!(stats_chi2_ppf, m)?)?;
    m.add_function(wrap_pyfunction!(stats_erf, m)?)?;
    m.add_function(wrap_pyfunction!(stats_gamma, m)?)?;
    m.add_function(wrap_pyfunction!(stats_fisher_intervals, m)?)?;
    m.add_function(wrap_pyfunction!(stats_fisher_relative_errors, m)?)?;
    m.add_function(wrap_pyfunction!(stats_posterior_laplace, m)?)?;
    m.add_function(wrap_pyfunction!(stats_rank_correlation, m)?)?;
    m.add_function(wrap_pyfunction!(stats_normal_correlation, m)?)?;
    m.add_function(wrap_pyfunction!(stats_log_sd, m)?)?;
    m.add_function(wrap_pyfunction!(stats_lognormal_cv, m)?)?;
    m.add_function(wrap_pyfunction!(stats_sse, m)?)?;
    m.add_function(wrap_pyfunction!(stats_mse, m)?)?;
    m.add_function(wrap_pyfunction!(stats_rmse_from_mse, m)?)?;
    m.add_function(wrap_pyfunction!(stats_aic_from_mse, m)?)?;
    m.add_function(wrap_pyfunction!(stats_bic_from_mse, m)?)?;
    m.add_function(wrap_pyfunction!(stats_r_squared, m)?)?;
    m.add_function(wrap_pyfunction!(stats_fold_counts, m)?)?;
    m.add_function(wrap_pyfunction!(stats_fold_accepted, m)?)?;
    m.add_function(wrap_pyfunction!(stats_sd_accepted, m)?)?;
    m.add_function(wrap_pyfunction!(stats_gmfe, m)?)?;
    m.add_function(wrap_pyfunction!(stats_afe, m)?)?;
    m.add_function(wrap_pyfunction!(stats_nrmse, m)?)?;
    m.add_function(wrap_pyfunction!(stats_guest_limits, m)?)?;
    m.add_function(wrap_pyfunction!(stats_within_guest, m)?)?;
    m.add_function(wrap_pyfunction!(stats_subset_agreement, m)?)?;
    m.add_function(wrap_pyfunction!(stats_mean_se, m)?)?;
    m.add_function(wrap_pyfunction!(stats_sd_se, m)?)?;
    m.add_function(wrap_pyfunction!(stats_quantile, m)?)?;
    m.add_function(wrap_pyfunction!(stats_quantiles, m)?)?;
    m.add_function(wrap_pyfunction!(stats_prediction_band, m)?)?;
    m.add_function(wrap_pyfunction!(stats_quantile_ci, m)?)?;
    m.add_function(wrap_pyfunction!(stats_first_order_given_data, m)?)?;
    m.add_function(wrap_pyfunction!(stats_precise, m)?)?;
    m.add_function(wrap_pyfunction!(stats_interval_parameters, m)?)?;
    Ok(())
}
