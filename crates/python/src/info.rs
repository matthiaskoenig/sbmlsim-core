//! What sbmlsim reads of a model besides its compiled module (`modelinfo/1`), the composed
//! models of the package `comp` flattened and the parameters a caller adds to a model, all from
//! the text of the SBML without libsbml.

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

use crate::errors::CompileError;

/// The documents of the external model definitions of a composed model, from a callable of
/// python which gives the text of a source (`comp:source`, joined with the directory of the
/// document which names it); `None` reads none.
fn sources_of<'py>(
    sources: Option<&'py Bound<'py, PyAny>>,
) -> impl Fn(&str) -> Result<String, String> + 'py {
    move |source: &str| -> Result<String, String> {
        let Some(sources) = sources else {
            return Err(format!(
                "the document '{source}' of an external model definition, which a read without \
                 `sources` cannot read"
            ));
        };
        sources
            .call1((source,))
            .and_then(|text| text.extract::<String>())
            .map_err(|err| err.to_string())
    }
}

/// What sbmlsim reads of the model of an SBML document (any level and version, a composed model
/// flattened), the contract `modelinfo/1` as a dict, see `sbmlsim_core.model_info`. Raises
/// `CompileError` for a document the reader refuses.
#[pyfunction]
#[pyo3(signature = (sbml, *, sources=None))]
pub(crate) fn model_info<'py>(
    py: Python<'py>,
    sbml: &str,
    sources: Option<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let read = sources_of(sources.as_ref());
    let doc = sbmlsim_sbml::read_with(sbml, &read)
        .map_err(|err| CompileError::new_err(err.to_string()))?;
    let info = sbmlsim_ir::info::model_info(&doc);
    pythonize::pythonize(py, &info).map_err(Into::into)
}

/// The text of a composed model (the package `comp`) flattened into SBML core, the text itself
/// for a model which does not use the package, see `sbmlsim_core.flatten_comp`. Raises
/// `CompileError` for a model which cannot be flattened.
#[pyfunction]
#[pyo3(signature = (sbml, *, sources=None))]
pub(crate) fn flatten_comp(sbml: &str, sources: Option<Bound<'_, PyAny>>) -> PyResult<String> {
    let read = sources_of(sources.as_ref());
    sbmlsim_sbml::flatten_comp(sbml, &read).map_err(|err| CompileError::new_err(err.to_string()))
}

/// The text of a model with constant parameters added to it, see
/// `sbmlsim_core.with_parameters`. Raises `ValueError` for a parameter of the id of an entity
/// of the model.
#[pyfunction]
pub(crate) fn with_parameters(sbml: &str, parameters: Vec<(String, f64)>) -> PyResult<String> {
    sbmlsim_sbml::with_parameters(sbml, &parameters)
        .map_err(|err| PyValueError::new_err(err.to_string()))
}

/// Check a subset of Level 3 Core in Rust, using only the supplied source name to XML map.
/// The sbml-core/1 report is always partial, even with no findings. Malformed XML
/// and unsupported documents raise ValueError. Use libSBML for full validation.
#[pyfunction]
#[pyo3(signature = (sbml, *, sources=None, options=None))]
pub(crate) fn validate_sbml<'py>(
    py: Python<'py>,
    sbml: &Bound<'_, PyAny>,
    sources: Option<std::collections::HashMap<String, String>>,
    options: Option<std::collections::HashMap<String, bool>>,
) -> PyResult<Bound<'py, PyAny>> {
    sbmlutils_core::python::validate(py, sbml, sources, options)
}

#[pyfunction]
#[pyo3(signature=(xml, rules, xid, compose, reference=None))]
pub(crate) fn drive(
    xml: &str,
    rules: Vec<(String, String)>,
    xid: &str,
    compose: bool,
    reference: Option<&str>,
) -> PyResult<(String, Vec<String>)> {
    sbmlsim_utils::driving::drive(xml, &rules, xid, compose, reference)
        .map_err(|e| PyValueError::new_err(e.to_string()))
}

/// Add the ideal clamp of species to a model of Level 3: per target `S` (the amount) or
/// `[S]` (the concentration) the switch `S__clamp`, the slope of the target
/// `S__clamp_slope` and the reaction `S__clamp_rate`, whose rate is the infusion which
/// holds the species while the switch is 1. Every other byte of the document is kept.
#[pyfunction]
pub(crate) fn clamp(xml: &str, targets: Vec<String>) -> PyResult<String> {
    sbmlsim_utils::clamp::clamp(xml, &targets).map_err(|e| PyValueError::new_err(e.to_string()))
}

#[pyfunction]
pub(crate) fn selection_math(
    math: &str,
    concentrations: Vec<String>,
    functions: std::collections::HashMap<String, String>,
) -> PyResult<String> {
    sbmlsim_ir::info::selection_math_xml(math, &concentrations, &functions)
        .map_err(PyValueError::new_err)
}
