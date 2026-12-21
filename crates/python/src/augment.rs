//! Batch editing for panels and WebAssembly exports.
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

/// Add constant parameters and replace or create initial assignments.
#[pyfunction]
fn augment(xml: &str, plan: &Bound<'_, PyAny>) -> PyResult<String> {
    let edit = serde_path_to_error::deserialize(&mut pythonize::Depythonizer::from_object(plan))
        .map_err(|error| PyValueError::new_err(format!("augmentation: {error}")))?;
    sbmlsim_utils::augment::augment(xml, &edit)
        .map_err(|error| PyValueError::new_err(error.to_string()))
}

/// Remove distrib metadata, refusing draws outside initial assignments.
#[pyfunction]
fn strip_distrib(xml: &str) -> PyResult<String> {
    sbmlsim_utils::augment::strip_distrib(xml)
        .map_err(|error| PyValueError::new_err(error.to_string()))
}

pub fn register(sbml: &Bound<'_, PyModule>) -> PyResult<()> {
    sbml.add_function(wrap_pyfunction!(augment, sbml)?)?;
    sbml.add_function(wrap_pyfunction!(strip_distrib, sbml)?)
}
