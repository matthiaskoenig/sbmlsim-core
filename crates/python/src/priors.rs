//! Priors shared with PEtab evaluations and the native fit engine.
use numpy::{IntoPyArray, PyArrayDyn, PyReadonlyArrayDyn};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use sbmlsim_petab::{Prior, PriorKind};

#[pyclass(frozen, module = "sbmlsim_core._core")]
struct PriorDensity(Prior);

#[pymethods]
impl PriorDensity {
    #[new]
    fn new(distribution: &str, parameters: Vec<f64>, lower: f64, upper: f64) -> PyResult<Self> {
        let kind = PriorKind::from_name(distribution)
            .ok_or_else(|| PyValueError::new_err(format!("Unknown prior '{distribution}'")))?;
        Prior::new(kind, parameters, lower, upper)
            .map(Self)
            .map_err(|e| PyValueError::new_err(e.to_string()))
    }

    fn __call__<'py>(
        &self,
        py: Python<'py>,
        values: PyReadonlyArrayDyn<'py, f64>,
    ) -> Bound<'py, PyArrayDyn<f64>> {
        values
            .as_array()
            .mapv(|v| {
                if v.is_nan() {
                    f64::NEG_INFINITY
                } else {
                    self.0.log_density(v)
                }
            })
            .into_pyarray(py)
    }
}

#[pyfunction]
fn prior_whitening(matrix: Vec<Vec<f64>>) -> PyResult<(Vec<Vec<f64>>, f64)> {
    sbmlsim_fitproblem::prior_whitening(&matrix)
        .ok_or_else(|| PyValueError::new_err("Expected a positive definite correlation matrix"))
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PriorDensity>()?;
    m.add_function(wrap_pyfunction!(prior_whitening, m)?)
}
