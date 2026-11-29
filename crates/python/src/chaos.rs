//! The polynomial chaos expansion (`sbmlsim-chaos`): its multi-indices, its design matrix, the
//! surrogate an expansion is and its fit, on arrays of numpy; `sbmlsim_core.chaos` names them.

use numpy::ndarray::{ArrayD, IxDyn};
use numpy::{
    AllowTypeChange, PyArray1, PyArray2, PyArrayDyn, PyArrayLikeDyn, PyUntypedArrayMethods,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use sbmlsim_batch::thread_count;
use sbmlsim_chaos::{ChaosError, FitOptions, binding};

use crate::errors::batch_error;

/// The error of a basis, of points or of coefficients which do not fit it.
fn chaos_error(error: ChaosError) -> PyErr {
    PyValueError::new_err(error.to_string())
}

/// The values of an array of numpy in C order and its shape.
fn flat<T: numpy::Element + Copy>(
    array: &PyArrayLikeDyn<'_, T, AllowTypeChange>,
) -> (Vec<T>, Vec<usize>) {
    (
        array.as_array().iter().copied().collect(),
        array.shape().to_vec(),
    )
}

/// Values of the crate as an array of numpy of their shape.
fn shaped<'py, T: numpy::Element>(
    py: Python<'py>,
    values: Vec<T>,
    shape: &[usize],
) -> Bound<'py, PyArrayDyn<T>> {
    let array = ArrayD::from_shape_vec(IxDyn(shape), values).expect("values of their shape");
    PyArrayDyn::from_owned_array(py, array)
}

/// Whether `n` points support a basis of `terms` terms: `POINTS_PER_TERM` points per term and a
/// degree of freedom for the correction of the leave-one-out error, `supported` of
/// `sbmlsim.sensitivity.chaos`.
#[pyfunction]
pub(crate) fn chaos_supported(n: i64, terms: i64) -> bool {
    binding::supported(n, terms)
}

/// The multi-indices of a truncated basis of a polynomial chaos expansion, a row per term and
/// a column per input, ordered by their total degree and then by the inputs they read; the
/// first row is the constant term. The ones of `sbmlsim.sensitivity.chaos.expansion`.
#[pyfunction]
#[pyo3(signature = (d, degree, *, q=1.0, max_interaction=None))]
pub(crate) fn chaos_expansion(
    py: Python<'_>,
    d: i64,
    degree: i64,
    q: f64,
    max_interaction: Option<i64>,
) -> PyResult<Bound<'_, PyArray2<i64>>> {
    let basis = py
        .detach(|| binding::expansion(d, degree, q, max_interaction))
        .map_err(chaos_error)?;
    let dense = basis.multi_indices().into_iter().map(i64::from).collect();
    shaped(py, dense, &[basis.len(), basis.inputs()])
        .cast_into::<PyArray2<i64>>()
        .map_err(|error| PyValueError::new_err(error.to_string()))
}

/// The design matrix of a basis at points of the unit cube: a row per point and a column per
/// term, bitwise the one of `sbmlsim.sensitivity.chaos.design_matrix`.
#[pyfunction]
#[pyo3(signature = (u, multi_indices, *, threads=None))]
pub(crate) fn chaos_design_matrix<'py>(
    py: Python<'py>,
    u: PyArrayLikeDyn<'py, f64, AllowTypeChange>,
    multi_indices: PyArrayLikeDyn<'py, i64, AllowTypeChange>,
    threads: Option<i64>,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let threads = thread_count(threads).map_err(batch_error)?;
    let ((points, u_shape), (multi, multi_shape)) = (flat(&u), flat(&multi_indices));
    let (matrix, shape) = py
        .detach(|| binding::design_matrix(&points, &u_shape, &multi, &multi_shape, threads))
        .map_err(chaos_error)?;
    shaped(py, matrix, &shape)
        .cast_into::<PyArray2<f64>>()
        .map_err(|error| PyValueError::new_err(error.to_string()))
}

/// The values of a polynomial chaos expansion at points of the unit cube: a row per point and
/// a column per element for coefficients of a row per term and a column per element, and a
/// value per point for coefficients of a value per term, as the product of the design matrix
/// and the coefficients is (`PolynomialChaos.predict` of sbmlsim), without the design matrix.
#[pyfunction]
#[pyo3(signature = (u, multi_indices, coefficients, *, threads=None))]
pub(crate) fn chaos_predict<'py>(
    py: Python<'py>,
    u: PyArrayLikeDyn<'py, f64, AllowTypeChange>,
    multi_indices: PyArrayLikeDyn<'py, i64, AllowTypeChange>,
    coefficients: PyArrayLikeDyn<'py, f64, AllowTypeChange>,
    threads: Option<i64>,
) -> PyResult<Bound<'py, PyAny>> {
    let threads = thread_count(threads).map_err(batch_error)?;
    let ((points, u_shape), (multi, multi_shape)) = (flat(&u), flat(&multi_indices));
    let (values, values_shape) = flat(&coefficients);
    let (predicted, shape) = py
        .detach(|| {
            binding::predict(
                &points,
                &u_shape,
                &multi,
                &multi_shape,
                &values,
                &values_shape,
                threads,
            )
        })
        .map_err(chaos_error)?;
    Ok(shaped(py, predicted, &shape).into_any())
}

/// The fit of a polynomial chaos expansion of every element of the values `y` (a row per point
/// and a column per element) at the points `u` of the unit cube (a row per point and a column
/// per input), `fit_chaos` of sbmlsim: a dictionary of the `parameters`, the `multi_indices`
/// of the basis, the `counts` of the terms of every candidate degree, the `coefficients`
/// `(terms, elements)`, the corrected leave-one-out error `loo` and the `degree` of every
/// element, the error of every candidate which was fitted `candidate_loo` `(candidates,
/// elements)`, the indices `first_order` and `total_order` `(d, elements)` and `second_order`
/// `(d, d, elements)`, the `mean` and the `variance`.
#[pyfunction]
#[pyo3(signature = (u, y, *, degree=5, q=1.0, max_interaction=None, parameters=None, threads=None))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn chaos_fit<'py>(
    py: Python<'py>,
    u: PyArrayLikeDyn<'py, f64, AllowTypeChange>,
    y: PyArrayLikeDyn<'py, f64, AllowTypeChange>,
    degree: i64,
    q: f64,
    max_interaction: Option<i64>,
    parameters: Option<Vec<String>>,
    threads: Option<i64>,
) -> PyResult<Bound<'py, PyDict>> {
    let threads = thread_count(threads).map_err(batch_error)?;
    let ((points, u_shape), (values, y_shape)) = (flat(&u), flat(&y));
    let options = FitOptions {
        degree,
        q,
        max_interaction,
        parameters,
        threads,
    };
    let chaos = py
        .detach(|| binding::fit(&points, &u_shape, &values, &y_shape, &options))
        .map_err(chaos_error)?;
    let (d, terms, elements) = (chaos.basis.inputs(), chaos.basis.len(), chaos.elements);
    let answer = PyDict::new(py);
    answer.set_item("parameters", &chaos.parameters)?;
    let dense: Vec<i64> = chaos
        .basis
        .multi_indices()
        .into_iter()
        .map(i64::from)
        .collect();
    answer.set_item("multi_indices", shaped(py, dense, &[terms, d]))?;
    answer.set_item("counts", &chaos.counts)?;
    let (first, total, second) = (
        chaos.first_order(),
        chaos.total_order(),
        chaos.second_order(),
    );
    let (mean, variance) = (chaos.mean(), chaos.variance());
    let candidates = chaos.candidates();
    answer.set_item(
        "coefficients",
        shaped(py, chaos.coefficients, &[terms, elements]),
    )?;
    answer.set_item("loo", PyArray1::from_vec(py, chaos.loo))?;
    let degrees: Vec<i64> = chaos.degree.iter().map(|&d| i64::from(d)).collect();
    answer.set_item("degree", PyArray1::from_vec(py, degrees))?;
    answer.set_item(
        "candidate_loo",
        shaped(py, chaos.candidate_loo, &[candidates, elements]),
    )?;
    answer.set_item("first_order", shaped(py, first, &[d, elements]))?;
    answer.set_item("total_order", shaped(py, total, &[d, elements]))?;
    answer.set_item("second_order", shaped(py, second, &[d, d, elements]))?;
    answer.set_item("mean", PyArray1::from_vec(py, mean))?;
    answer.set_item("variance", PyArray1::from_vec(py, variance))?;
    Ok(answer)
}
