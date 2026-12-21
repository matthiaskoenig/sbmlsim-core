//! NumPy bindings for the plot and interpolation kernels.

use std::borrow::Cow;

use numpy::ndarray::{Array2, ArrayView, Dimension};
use numpy::{
    AllowTypeChange, PyArray1, PyArray2, PyArrayLike1, PyArrayLike2, PyUntypedArrayMethods,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use sbmlsim_stats::analysis_math;

type Vector<'py> = PyArrayLike1<'py, f64, AllowTypeChange>;
type Matrix<'py> = PyArrayLike2<'py, f64, AllowTypeChange>;
type Output<'py> = Bound<'py, PyArray2<f64>>;

/// Preserve logical row-major order, borrowing contiguous NumPy buffers.
fn flat<D: Dimension>(view: ArrayView<'_, f64, D>) -> Cow<'_, [f64]> {
    match view.to_slice() {
        Some(slice) => Cow::Borrowed(slice),
        None => Cow::Owned(view.iter().copied().collect()),
    }
}

#[pyfunction]
fn gaussian_kde_1d<'py>(
    py: Python<'py>,
    sample: Vector<'_>,
    points: Vector<'_>,
) -> PyResult<Bound<'py, PyArray1<f64>>> {
    let x = flat(sample.as_array());
    let at = flat(points.as_array());
    let density = py
        .detach(|| analysis_math::gaussian_kde_1d(&x, &at))
        .map_err(|e| PyValueError::new_err(e.message))?;
    Ok(PyArray1::from_vec(py, density))
}

#[pyfunction]
fn single_linkage_order<'py>(
    py: Python<'py>,
    values: Matrix<'_>,
) -> PyResult<Bound<'py, PyArray1<i32>>> {
    let (rows, cols) = values.as_array().dim();
    let matrix = flat(values.as_array());
    let order = py
        .detach(|| analysis_math::single_linkage_order(&matrix, rows, cols))
        .map_err(|e| PyValueError::new_err(e.message))?;
    Ok(PyArray1::from_vec(py, order))
}

#[pyfunction]
fn interpolation_envelope<'py>(
    py: Python<'py>,
    times: Vector<'_>,
    values: Matrix<'_>,
    at: Vector<'_>,
) -> PyResult<(Output<'py>, Output<'py>, Output<'py>)> {
    let cols = values.shape()[1];
    if values.shape()[0] != times.shape()[0] {
        return Err(PyValueError::new_err("Expected a row per time"));
    }
    let times = flat(times.as_array());
    let data = flat(values.as_array());
    let at = flat(at.as_array());
    let result = py
        .detach(|| analysis_math::interpolation_envelope(&times, &data, cols, &at))
        .map_err(|e| PyValueError::new_err(e.message))?;
    let array = |data| {
        let matrix =
            Array2::from_shape_vec((at.len(), cols), data).expect("one value per query and column");
        PyArray2::from_owned_array(py, matrix)
    };
    Ok((array(result.low), array(result.high), array(result.spread)))
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(gaussian_kde_1d, m)?)?;
    m.add_function(wrap_pyfunction!(single_linkage_order, m)?)?;
    m.add_function(wrap_pyfunction!(interpolation_envelope, m)?)?;
    Ok(())
}
