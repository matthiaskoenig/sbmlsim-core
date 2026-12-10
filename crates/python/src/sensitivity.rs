//! The global sensitivity analysis (`sbmlsim-sensitivity`): the designs of Saltelli, the
//! extended FAST and Morris on the unit cube and the estimators of their indices, on arrays of
//! numpy; `sbmlsim_core.sensitivity` names them.

use std::borrow::Cow;

use crate::errors::batch_error;
use numpy::ndarray::{Array2, Array3};
use numpy::{
    AllowTypeChange, PyArray2, PyArray3, PyArrayLike2, PyArrayLikeDyn, PyUntypedArrayMethods,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use sbmlsim_batch::thread_count;
use sbmlsim_sensitivity::binding::{self, BootstrapArguments};
use sbmlsim_sensitivity::{Classification, Matrix, SensitivityError, classify};

/// The error of the arguments of a design or an estimator.
fn sensitivity_error(error: SensitivityError) -> PyErr {
    PyValueError::new_err(error.to_string())
}

/// A seed of python: an integer of `[0, 2^64)`.
pub(crate) fn seed_of(seed: &Bound<'_, PyAny>) -> PyResult<u64> {
    seed.extract::<u64>().map_err(|_| {
        PyValueError::new_err(format!(
            "A seed is an integer of [0, 2^64), not {}.",
            seed.repr()
                .map_or_else(|_| "?".to_owned(), |r| r.to_string())
        ))
    })
}

/// A matrix of numpy as a matrix of the estimators, borrowed where it is contiguous.
fn matrix<'a>(array: &'a PyArrayLike2<'_, f64, AllowTypeChange>) -> (Cow<'a, [f64]>, [usize; 2]) {
    let [rows, columns] = *array.shape() else {
        unreachable!("a two-dimensional array has two dimensions")
    };
    let view = array.as_array();
    let data = match view.to_slice() {
        Some(slice) => Cow::Borrowed(slice),
        None => Cow::Owned(view.iter().copied().collect()),
    };
    (data, [rows, columns])
}

/// A matrix of the designs as an array of numpy.
fn array<'py>(py: Python<'py>, matrix: Matrix) -> Bound<'py, PyArray2<f64>> {
    let rows = Array2::from_shape_vec((matrix.rows, matrix.columns), matrix.data)
        .expect("a matrix has its rows of its columns");
    PyArray2::from_owned_array(py, rows)
}

/// The given resamples of numpy, their values in C order and their shape.
fn resamples_of(
    resamples: Option<&PyArrayLikeDyn<'_, i64, AllowTypeChange>>,
) -> Option<(Vec<i64>, Vec<usize>)> {
    resamples.map(|r| (r.as_array().iter().copied().collect(), r.shape().to_vec()))
}

/// The points `skip..skip + n` of the Sobol' sequence of `d` dimensions, a row per point,
/// scrambled with the stream of `seed` or not scrambled for `None`.
#[pyfunction]
#[pyo3(signature = (d, n, *, seed, skip=0))]
pub(crate) fn sensitivity_sobol_sequence<'py>(
    py: Python<'py>,
    d: i64,
    n: i64,
    seed: Option<Bound<'py, PyAny>>,
    skip: u64,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let seed = seed.as_ref().map(seed_of).transpose()?;
    let points = py
        .detach(|| binding::sobol_sequence(d, n, seed, skip))
        .map_err(sensitivity_error)?;
    Ok(array(py, points))
}

/// The matrix of Saltelli of `d` parameters on the Sobol' sequence of `2 d` dimensions.
#[pyfunction]
#[pyo3(signature = (d, n, *, seed, second_order=false, skip=0))]
pub(crate) fn sensitivity_saltelli<'py>(
    py: Python<'py>,
    d: i64,
    n: i64,
    seed: Option<Bound<'py, PyAny>>,
    second_order: bool,
    skip: u64,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let seed = seed.as_ref().map(seed_of).transpose()?;
    let points = py
        .detach(|| binding::saltelli(d, n, second_order, seed, skip))
        .map_err(sensitivity_error)?;
    Ok(array(py, points))
}

/// The design of the extended FAST of `d` parameters, `n` points per parameter, with the
/// phases of the stream of `seed` or the given ones.
#[pyfunction]
#[pyo3(signature = (d, n, *, m=4, seed=None, phases=None))]
pub(crate) fn sensitivity_fast_sample<'py>(
    py: Python<'py>,
    d: i64,
    n: i64,
    m: i64,
    seed: Option<Bound<'py, PyAny>>,
    phases: Option<Vec<f64>>,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let seed = seed.as_ref().map(seed_of).transpose()?;
    let points = py
        .detach(|| binding::fast_sample(d, n, m, seed, phases.as_deref()))
        .map_err(sensitivity_error)?;
    Ok(array(py, points))
}

/// The design of Morris of `d` parameters: `trajectories` trajectories of `d + 1` points on
/// the grid of `levels` levels of `[0, 1]`.
#[pyfunction]
#[pyo3(signature = (d, trajectories, *, levels=4, seed))]
pub(crate) fn sensitivity_morris_sample<'py>(
    py: Python<'py>,
    d: i64,
    trajectories: i64,
    levels: i64,
    seed: Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let seed = seed_of(&seed)?;
    let points = py
        .detach(|| binding::morris_sample(d, trajectories, levels, seed))
        .map_err(sensitivity_error)?;
    Ok(array(py, points))
}

/// The indices of a row per parameter and a column per element into a dictionary.
fn put<'py>(found: &Bound<'py, PyDict>, key: &str, matrix: Matrix) -> PyResult<()> {
    found.set_item(key, array(found.py(), matrix))
}

/// The Sobol indices of the values of the points of a matrix of Saltelli, every column at once:
/// `S1`, `S1_conf`, `ST`, `ST_conf` of the shape `(d, elements)` and with the second order
/// `S2`, `S2_conf` of the shape `(d, d, elements)`.
#[pyfunction]
#[pyo3(signature = (
    y,
    d,
    *,
    second_order=false,
    conf_level=0.95,
    num_resamples=None,
    seed=None,
    resamples=None,
    threads=None
))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn sensitivity_sobol_indices<'py>(
    py: Python<'py>,
    y: PyArrayLike2<'py, f64, AllowTypeChange>,
    d: i64,
    second_order: bool,
    conf_level: f64,
    num_resamples: Option<i64>,
    seed: Option<Bound<'py, PyAny>>,
    resamples: Option<PyArrayLikeDyn<'py, i64, AllowTypeChange>>,
    threads: Option<i64>,
) -> PyResult<Bound<'py, PyDict>> {
    let threads = thread_count(threads).map_err(batch_error)?;
    let (data, shape) = matrix(&y);
    let given = resamples_of(resamples.as_ref());
    let bootstrap = BootstrapArguments {
        conf_level,
        num_resamples,
        seed: seed.as_ref().map(seed_of).transpose()?,
        resamples: given.as_ref().map(|(v, s)| (v.as_slice(), s.as_slice())),
    };
    let indices = py
        .detach(|| binding::sobol_indices(&data, &shape, d, second_order, &bootstrap, threads))
        .map_err(sensitivity_error)?;
    let found = PyDict::new(py);
    put(&found, "S1", indices.s1)?;
    put(&found, "S1_conf", indices.s1_conf)?;
    put(&found, "ST", indices.st)?;
    put(&found, "ST_conf", indices.st_conf)?;
    if let (Some(s2), Some(s2_conf)) = (indices.s2, indices.s2_conf) {
        let d = s2.rows.isqrt();
        for (key, values) in [("S2", s2), ("S2_conf", s2_conf)] {
            let values = Array3::from_shape_vec((d, d, values.columns), values.data)
                .expect("the second order is a matrix per element");
            found.set_item(key, PyArray3::from_owned_array(py, values))?;
        }
    }
    Ok(found)
}

/// The indices of the extended FAST of the values of the points of a FAST design, every column
/// at once: `S1`, `S1_conf`, `ST`, `ST_conf` of the shape `(d, elements)`.
#[pyfunction]
#[pyo3(signature = (
    y, d, *, m=4, conf_level=0.95, num_resamples=None, seed=None, resamples=None, threads=None
))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn sensitivity_fast_indices<'py>(
    py: Python<'py>,
    y: PyArrayLike2<'py, f64, AllowTypeChange>,
    d: i64,
    m: i64,
    conf_level: f64,
    num_resamples: Option<i64>,
    seed: Option<Bound<'py, PyAny>>,
    resamples: Option<PyArrayLikeDyn<'py, i64, AllowTypeChange>>,
    threads: Option<i64>,
) -> PyResult<Bound<'py, PyDict>> {
    let threads = thread_count(threads).map_err(batch_error)?;
    let (data, shape) = matrix(&y);
    let given = resamples_of(resamples.as_ref());
    let bootstrap = BootstrapArguments {
        conf_level,
        num_resamples,
        seed: seed.as_ref().map(seed_of).transpose()?,
        resamples: given.as_ref().map(|(v, s)| (v.as_slice(), s.as_slice())),
    };
    let indices = py
        .detach(|| binding::fast_indices(&data, &shape, d, m, &bootstrap, threads))
        .map_err(sensitivity_error)?;
    let found = PyDict::new(py);
    put(&found, "S1", indices.s1)?;
    put(&found, "S1_conf", indices.s1_conf)?;
    put(&found, "ST", indices.st)?;
    put(&found, "ST_conf", indices.st_conf)?;
    Ok(found)
}

/// The elementary effects of the values of the trajectories of a Morris design, every column at
/// once: `mu`, `mu_star`, `sigma`, `mu_star_conf` of the shape `(d, elements)`.
#[pyfunction]
#[pyo3(signature = (
    cube,
    y,
    *,
    levels=4,
    conf_level=0.95,
    num_resamples=None,
    seed=None,
    resamples=None,
    threads=None
))]
#[allow(clippy::too_many_arguments)]
pub(crate) fn sensitivity_morris_effects<'py>(
    py: Python<'py>,
    cube: PyArrayLike2<'py, f64, AllowTypeChange>,
    y: PyArrayLike2<'py, f64, AllowTypeChange>,
    levels: i64,
    conf_level: f64,
    num_resamples: Option<i64>,
    seed: Option<Bound<'py, PyAny>>,
    resamples: Option<PyArrayLikeDyn<'py, i64, AllowTypeChange>>,
    threads: Option<i64>,
) -> PyResult<Bound<'py, PyDict>> {
    let threads = thread_count(threads).map_err(batch_error)?;
    let (points, cube_shape) = matrix(&cube);
    let (data, shape) = matrix(&y);
    let given = resamples_of(resamples.as_ref());
    let bootstrap = BootstrapArguments {
        conf_level,
        num_resamples,
        seed: seed.as_ref().map(seed_of).transpose()?,
        resamples: given.as_ref().map(|(v, s)| (v.as_slice(), s.as_slice())),
    };
    let effects = py
        .detach(|| {
            binding::morris_effects(
                &points,
                &cube_shape,
                &data,
                &shape,
                levels,
                &bootstrap,
                threads,
            )
        })
        .map_err(sensitivity_error)?;
    let found = PyDict::new(py);
    put(&found, "mu", effects.mu)?;
    put(&found, "mu_star", effects.mu_star)?;
    put(&found, "sigma", effects.sigma)?;
    put(&found, "mu_star_conf", effects.mu_star_conf)?;
    Ok(found)
}

/// The classification of its name, the `ValueError` of another name.
fn classification_of(kind: &str) -> PyResult<Classification> {
    Classification::parse(kind).map_err(sensitivity_error)
}

/// The class of the IPCS of every value (`sensitivity` or `uncertainty`), `None` of `NaN`, in
/// the order numpy ravels the values.
#[pyfunction]
#[pyo3(signature = (values, kind="sensitivity"))]
pub(crate) fn sensitivity_classify(
    values: PyArrayLikeDyn<'_, f64, AllowTypeChange>,
    kind: &str,
) -> PyResult<Vec<Option<&'static str>>> {
    let classification = classification_of(kind)?;
    let values: Vec<f64> = values.as_array().iter().copied().collect();
    Ok(classify(&values, classification))
}

/// The symbol of the class of the IPCS of every value (`+++`, `<**>`, ...), in the order numpy
/// ravels the values.
#[pyfunction]
#[pyo3(signature = (values, kind="sensitivity"))]
pub(crate) fn sensitivity_classification_symbols(
    values: PyArrayLikeDyn<'_, f64, AllowTypeChange>,
    kind: &str,
) -> PyResult<Vec<String>> {
    let classification = classification_of(kind)?;
    let values: Vec<f64> = values.as_array().iter().copied().collect();
    Ok(sbmlsim_sensitivity::symbols(&values, classification))
}

/// The classes of the IPCS with the lower bounds of their absolute values, the highest first,
/// by the name of the classification.
pub(crate) fn classes(py: Python<'_>) -> PyResult<Bound<'_, PyDict>> {
    let classes = PyDict::new(py);
    for classification in [Classification::Sensitivity, Classification::Uncertainty] {
        classes.set_item(classification.name(), classification.classes().to_vec())?;
    }
    Ok(classes)
}
