//! Native network edits on SBML documents.
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

/// Apply a batch of network parameters, assignment rules and a derivation record.
#[pyfunction]
fn network_edit(xml: &str, plan: &Bound<'_, PyAny>) -> PyResult<String> {
    let edit = serde_path_to_error::deserialize(&mut pythonize::Depythonizer::from_object(plan))
        .map_err(|error| PyValueError::new_err(format!("network edit: {error}")))?;
    sbmlsim_utils::symbols::network_edit(xml, &edit)
        .map_err(|error| PyValueError::new_err(error.to_string()))
}

/// Replace a named child of the model annotation, preserving all other metadata.
#[pyfunction]
#[pyo3(signature=(xml,name,namespaces,fragment))]
fn replace_annotation(
    xml: &str,
    name: &str,
    namespaces: Vec<String>,
    fragment: Option<&str>,
) -> PyResult<String> {
    sbmlsim_utils::symbols::replace_annotation(xml, name, &namespaces, fragment)
        .map_err(|error| PyValueError::new_err(error.to_string()))
}

pub fn register(sbml: &Bound<'_, PyModule>) -> PyResult<()> {
    sbml.add_function(wrap_pyfunction!(replace_annotation, sbml)?)?;
    sbml.add_function(wrap_pyfunction!(network_edit, sbml)?)
}
