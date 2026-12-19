//! Identical Python API in the lightweight wheel and the simulation wheel.
use crate::{self as core, Error};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};
use std::collections::HashMap;

fn failure(error: Error) -> PyErr {
    PyValueError::new_err(error.to_string())
}

fn xml<'a>(source: &'a Bound<'_, PyAny>) -> PyResult<&'a str> {
    if let Ok(bytes) = source.cast::<PyBytes>() {
        return std::str::from_utf8(bytes.as_bytes())
            .map_err(|e| PyValueError::new_err(e.to_string()));
    }
    source.extract()
}

// Keep the Python JSON contract, including rejecting NaN and infinity before
// serde_json can turn them into an absent optional field.
fn encode(obj: &Bound<'_, PyAny>) -> PyResult<String> {
    let py = obj.py();
    let kw = PyDict::new(py);
    kw.set_item("ensure_ascii", false)?;
    kw.set_item("allow_nan", false)?;
    kw.set_item("separators", (",", ":"))?;
    py.import("json")?
        .getattr("dumps")?
        .call((obj,), Some(&kw))?
        .extract()
}

fn decode_json(py: Python<'_>, data: Vec<u8>) -> PyResult<Bound<'_, PyAny>> {
    py.import("json")?
        .call_method1("loads", (PyBytes::new(py, &data),))
}

/// Write a Level 3 Core model as XML.
#[pyfunction]
fn build(py: Python<'_>, model: &Bound<'_, PyAny>) -> PyResult<String> {
    let data = encode(model)?;
    py.detach(|| core::build_json(data.as_bytes()))
        .map_err(failure)
}

/// Combine plain definitions in order and write one SBML document.
#[pyfunction]
fn merge(py: Python<'_>, models: &Bound<'_, PyAny>) -> PyResult<String> {
    let data = encode(models)?;
    py.detach(|| core::merge_json(data.as_bytes()))
        .map_err(failure)
}

/// Preserve factory equation syntax and diagnostics separately from strict authoring.
#[pyfunction]
fn parse_factory_equation<'py>(
    py: Python<'py>,
    text: &Bound<'_, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    query(py, "parse_factory_equation", text)
}

/// Format SBML unit factors as text or LaTeX.
#[pyfunction(signature=(factors,format="str"))]
fn format_unit(py: Python<'_>, factors: &Bound<'_, PyAny>, format: &str) -> PyResult<String> {
    let data = encode(factors)?;
    py.detach(|| {
        if data.len() > core::MAX_INPUT {
            return Err(core::Error::Limit("unit factors exceed input limit".into()));
        }
        let factors: Vec<core::build::Factor> =
            serde_json::from_str(&data).map_err(core::request_error)?;
        core::unit_expression::format(&factors, format)
    })
    .map_err(failure)
}

/// Apply a batch of edits to one XML string or UTF-8 byte buffer.
#[pyfunction]
fn edit(py: Python<'_>, source: &Bound<'_, PyAny>, edits: &Bound<'_, PyAny>) -> PyResult<String> {
    let text = xml(source)?;
    let data = encode(edits)?;
    py.detach(|| core::edit_json(text, data.as_bytes()))
        .map_err(failure)
}

fn query<'py>(py: Python<'py>, op: &str, source: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let text = xml(source)?;
    decode_json(py, py.detach(|| core::query(op, text)).map_err(failure)?)
}

/// Read the supported authoring subset or raise ValueError for host fallback.
#[pyfunction]
fn decode<'py>(py: Python<'py>, source: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    query(py, "decode", source)
}

/// Decode a buildable definition including packages and SBase metadata.
#[pyfunction]
fn decode_document<'py>(py: Python<'py>, source: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    query(py, "decode_document", source)
}

/// Decode a document, converting plain FBC v1 bounds to v2 parameters.
#[pyfunction]
fn decode_fbc_v2<'py>(py: Python<'py>, source: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    query(py, "decode_fbc_v2", source)
}

/// Parse reaction participants, modifiers and reversibility.
#[pyfunction]
fn parse_equation<'py>(py: Python<'py>, text: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    query(py, "parse_equation", text)
}

/// Expand a unit expression to SBML unit factors.
#[pyfunction]
fn parse_unit<'py>(py: Python<'py>, text: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    query(py, "parse_unit", text)
}

/// Convert Level 3 infix notation to MathML, resolving named model symbols first.
#[pyfunction(signature=(text, *, symbols=None))]
fn formula_mathml(py: Python<'_>, text: &str, symbols: Option<Vec<String>>) -> PyResult<String> {
    py.detach(|| core::formula::mathml(text, symbols.as_deref().unwrap_or_default()))
        .map_err(failure)
}

/// Project the owned Rust document into queryable fields.
#[pyfunction]
fn inspect<'py>(py: Python<'py>, source: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    query(py, "inspect", source)
}

/// Return model identity, packages and top-level element counts.
#[pyfunction]
fn summary<'py>(py: Python<'py>, source: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    query(py, "summary", source)
}

/// Render Content MathML using the shared document formatter.
#[pyfunction]
fn mathml_formula(py: Python<'_>, xml: &str) -> PyResult<String> {
    py.detach(|| core::formula::infix(xml)).map_err(failure)
}

/// Extract CV terms, creator history, FBC pairs and residual annotation XML.
#[pyfunction(signature=(xml, meta_id=""))]
fn decode_annotation<'py>(
    py: Python<'py>,
    xml: &str,
    meta_id: &str,
) -> PyResult<Bound<'py, PyAny>> {
    let data = py
        .detach(|| {
            let annotation = core::annotation::decode(xml, meta_id)?;
            serde_json::to_vec(&annotation).map_err(core::request_error)
        })
        .map_err(failure)?;
    decode_json(py, data)
}

/// Build one annotation for the given SBML Level 3 version.
#[pyfunction(signature=(annotation,meta_id="",*,version=2))]
fn build_annotation(
    py: Python<'_>,
    annotation: &Bound<'_, PyAny>,
    meta_id: &str,
    version: u8,
) -> PyResult<String> {
    let data = encode(annotation)?;
    py.detach(|| {
        let annotation = serde_json::from_str(&data).map_err(core::request_error)?;
        core::annotation::build(&annotation, meta_id, version)
    })
    .map_err(failure)
}

/// Read flat biological and model qualifiers from a complete annotation.
#[pyfunction]
fn annotation_terms<'py>(py: Python<'py>, xml: &str, meta_id: &str) -> PyResult<Bound<'py, PyAny>> {
    let data = py
        .detach(|| {
            let terms = core::extensions::annotation_terms(xml, meta_id)?;
            serde_json::to_vec(&terms).map_err(core::request_error)
        })
        .map_err(failure)?;
    decode_json(py, data)
}

/// Move local parameters into the model, rewriting each kinetic law in scope.
#[pyfunction(signature=(source,*,suffix="_promoted"))]
fn promote_local_variables(
    py: Python<'_>,
    source: &Bound<'_, PyAny>,
    suffix: &str,
) -> PyResult<String> {
    let text = xml(source)?;
    py.detach(|| core::promote::promote_local_variables(text, suffix))
        .map_err(failure)
}

/// Flatten a composition using an explicit map of XML sources.
#[pyfunction(signature=(source,*,sources=None))]
fn flatten(
    py: Python<'_>,
    source: &Bound<'_, PyAny>,
    sources: Option<HashMap<String, String>>,
) -> PyResult<String> {
    let text = xml(source)?;
    py.detach(|| core::flatten(text, &sources.unwrap_or_default()))
        .map_err(failure)
}

/// Run selected Core checks using only an explicit map of dependencies.
#[pyfunction(signature = (source, *, sources=None, options=None))]
pub fn validate<'py>(
    py: Python<'py>,
    source: &Bound<'_, PyAny>,
    sources: Option<HashMap<String, String>>,
    options: Option<HashMap<String, bool>>,
) -> PyResult<Bound<'py, PyAny>> {
    let text = xml(source)?;
    let options = options
        .map(|settings| serde_json::from_value(serde_json::to_value(settings)?))
        .transpose()
        .map_err(|e| PyValueError::new_err(e.to_string()))?
        .unwrap_or_default();
    let data = py
        .detach(|| {
            let report =
                core::validate::validate_with_options(text, &sources.unwrap_or_default(), options)?;
            serde_json::to_vec(&report).map_err(core::request_error)
        })
        .map_err(failure)?;
    decode_json(py, data)
}

/// Execute a versioned JSON request and return a JSON envelope.
#[pyfunction]
fn run<'py>(py: Python<'py>, request: &Bound<'_, PyBytes>) -> Bound<'py, PyBytes> {
    let input = request.as_bytes();
    PyBytes::new(py, &py.detach(|| core::run(input)))
}

/// Install the same operations in either Python host.
pub fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add("CONTRACT", core::CONTRACT)?;
    module.add("VALIDATION_OPTIONS", true)?;
    module.add("VALIDATION_SPECIFICATION", true)?;
    module.add(
        "VALIDATION_PACKAGES",
        core::validate::PACKAGE_NAMESPACES.to_vec(),
    )?;
    module.add("__version__", env!("CARGO_PKG_VERSION"))?;
    module.add_function(wrap_pyfunction!(build, module)?)?;
    module.add_function(wrap_pyfunction!(merge, module)?)?;
    module.add_function(wrap_pyfunction!(promote_local_variables, module)?)?;
    module.add_function(wrap_pyfunction!(flatten, module)?)?;
    module.add_function(wrap_pyfunction!(mathml_formula, module)?)?;
    module.add_function(wrap_pyfunction!(decode_annotation, module)?)?;
    module.add_function(wrap_pyfunction!(build_annotation, module)?)?;
    module.add_function(wrap_pyfunction!(annotation_terms, module)?)?;
    module.add_function(wrap_pyfunction!(edit, module)?)?;
    module.add_function(wrap_pyfunction!(inspect, module)?)?;
    module.add_function(wrap_pyfunction!(summary, module)?)?;
    module.add_function(wrap_pyfunction!(decode, module)?)?;
    module.add_function(wrap_pyfunction!(decode_fbc_v2, module)?)?;
    module.add_function(wrap_pyfunction!(decode_document, module)?)?;
    module.add_function(wrap_pyfunction!(parse_equation, module)?)?;
    module.add_function(wrap_pyfunction!(parse_factory_equation, module)?)?;
    module.add_function(wrap_pyfunction!(format_unit, module)?)?;
    module.add_function(wrap_pyfunction!(parse_unit, module)?)?;
    module.add_function(wrap_pyfunction!(formula_mathml, module)?)?;
    module.add_function(wrap_pyfunction!(validate, module)?)?;
    module.add_function(wrap_pyfunction!(run, module)?)?;
    Ok(())
}
