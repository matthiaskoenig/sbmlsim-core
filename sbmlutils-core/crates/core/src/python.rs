//! Identical Python API in the lightweight wheel and the simulation wheel.
use crate::{self as core, Error};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyDict, PyFloat, PyInt, PyList, PyString};
use std::collections::HashMap;

mod comp;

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

fn validation_options(
    options: Option<HashMap<String, bool>>,
) -> PyResult<core::validate::ValidationOptions> {
    let options = options
        .map(|settings| serde_json::from_value(serde_json::to_value(settings)?))
        .transpose()
        .map_err(|e| PyValueError::new_err(e.to_string()))?
        .unwrap_or_default();
    Ok(options)
}

// Preserve the JSON schema's distinction between booleans and numbers. Direct
// extraction into a Rust bool would accept any truthy Python object. For other
// Python types (e.g. tuples), defer to the established JSON encoder.
fn model_value(
    value: &Bound<'_, PyAny>,
    depth: u8,
    budget: &mut usize,
) -> PyResult<Option<serde_json::Value>> {
    use serde_json::{Map, Number, Value};
    if depth == 0 {
        return Err(PyValueError::new_err("model exceeds nesting limit"));
    }
    // Bound the compact JSON size conservatively (one separator, up to 24
    // characters per number and up to six per escaped byte). Near the cap
    // fall back to the encoder to measure the exact size before accepting.
    if *budget < 25 {
        return Ok(None);
    }
    *budget -= 25;
    let result = if value.is_none() {
        Value::Null
    } else if let Ok(s) = value.cast_exact::<PyString>() {
        let s = s.to_str()?;
        let Some(left) = budget.checked_sub(s.len().saturating_mul(6)) else {
            return Ok(None);
        };
        *budget = left;
        Value::String(s.to_owned())
    } else if let Ok(b) = value.cast_exact::<PyBool>() {
        Value::Bool(b.is_true())
    } else if let Ok(i) = value.cast_exact::<PyInt>() {
        if let Ok(n) = i.extract::<i64>() {
            Value::from(n)
        } else {
            return Ok(None);
        }
    } else if let Ok(f) = value.cast_exact::<PyFloat>() {
        Value::Number(Number::from_f64(f.value()).ok_or_else(|| {
            PyValueError::new_err("use explicit SBML strings for nonfinite values")
        })?)
    } else if let Ok(d) = value.cast_exact::<PyDict>() {
        let mut map = Map::new();
        for (k, v) in d {
            let Ok(key) = k.cast_exact::<PyString>() else {
                return Ok(None);
            };
            let key = key.to_str()?;
            let Some(left) = budget.checked_sub(key.len().saturating_mul(6) + 3) else {
                return Ok(None);
            };
            *budget = left;
            let Some(v) = model_value(&v, depth - 1, budget)? else {
                return Ok(None);
            };
            map.insert(key.to_owned(), v);
        }
        Value::Object(map)
    } else if let Ok(seq) = value.cast_exact::<PyList>() {
        let mut list = Vec::with_capacity(seq.len().min(16384));
        for v in seq {
            let Some(v) = model_value(&v, depth - 1, budget)? else {
                return Ok(None);
            };
            list.push(v);
        }
        Value::Array(list)
    } else {
        return Ok(None);
    };
    Ok(Some(result))
}

/// An immutable SBML snapshot. Edits produce a new document.
#[pyclass(name = "Document", frozen)]
struct PyDocument(core::Document);

#[pymethods]
impl PyDocument {
    #[new]
    fn new(py: Python<'_>, source: &Bound<'_, PyAny>) -> PyResult<Self> {
        let input = xml(source)?;
        if input.len() > core::MAX_INPUT {
            return Err(PyValueError::new_err("XML exceeds 64 MiB"));
        }
        py.detach(|| core::Document::parse(input.to_owned()))
            .map(Self)
            .map_err(failure)
    }

    /// Convert a typed factory definition without an intermediate JSON string.
    #[staticmethod]
    fn from_model(py: Python<'_>, model: &Bound<'_, PyAny>) -> PyResult<Self> {
        let mut budget = core::MAX_INPUT;
        let document = if let Some(value) = model_value(model, 128, &mut budget)? {
            py.detach(move || {
                let definition = serde_json::from_value(value).map_err(core::request_error)?;
                core::Document::from_model(&definition)
            })
        } else {
            let data = encode(model)?;
            py.detach(|| core::Document::from_model(&core::parse_model(data.as_bytes())?))
        };
        document.map(Self).map_err(failure)
    }

    #[getter]
    fn xml(&self) -> &str {
        self.0.xml()
    }

    /// Return a fresh editable definition while retaining this document.
    fn decode<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let value = py.detach(|| self.0.decode()).map_err(failure)?;
        pythonize::pythonize(py, &value).map_err(Into::into)
    }

    /// Project the same tree into the Python factory's input format.
    fn decode_factory<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let value = py.detach(|| self.0.decode_factory()).map_err(failure)?;
        pythonize::pythonize(py, &value).map_err(Into::into)
    }

    fn edit(&self, py: Python<'_>, edits: &Bound<'_, PyAny>) -> PyResult<Self> {
        let changes = encode(edits)?;
        py.detach(|| {
            let changes = core::parse_edits(changes.as_bytes())?;
            self.0.edit(&changes)
        })
        .map(Self)
        .map_err(failure)
    }

    #[pyo3(signature=(*, sources=None, indent=None))]
    fn flatten(
        &self,
        py: Python<'_>,
        sources: Option<HashMap<String, String>>,
        indent: Option<u8>,
    ) -> PyResult<String> {
        py.detach(|| {
            let flat = self.0.flatten(&sources.unwrap_or_default())?;
            laid_out(flat, indent)
        })
        .map_err(failure)
    }

    #[pyo3(signature=(*, sources=None, options=None))]
    fn validate<'py>(
        &self,
        py: Python<'py>,
        sources: Option<HashMap<String, String>>,
        options: Option<HashMap<String, bool>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let mut options = options.unwrap_or_default();
        options.entry("specification".into()).or_insert(true);
        let settings = validation_options(Some(options))?;
        let report = py
            .detach(|| self.0.validate(&sources.unwrap_or_default(), settings))
            .map_err(failure)?;
        pythonize::pythonize(py, &report).map_err(Into::into)
    }
}

/// Decode factory formulas alongside their original MathML.
#[pyfunction]
fn decode_factory<'py>(py: Python<'py>, source: &Bound<'_, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let text = xml(source)?;
    let value = py
        .detach(|| core::decode::factory_document(text))
        .map_err(failure)?;
    pythonize::pythonize(py, &value).map_err(Into::into)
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
    Ok(PyDocument::from_model(py, model)?.0.into_xml())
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

/// Extract the owner and URI of each direct SBML annotation resource.
#[pyfunction]
fn annotation_resources<'py>(
    py: Python<'py>,
    source: &Bound<'_, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    query(py, "annotation_resources", source)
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

/// Flatten a composition using an explicit map of XML sources. With `indent` the text is
/// laid out with this number of spaces per level of nesting, see `pretty_xml`.
#[pyfunction(signature=(source,*,sources=None,indent=None))]
fn flatten(
    py: Python<'_>,
    source: &Bound<'_, PyAny>,
    sources: Option<HashMap<String, String>>,
    indent: Option<u8>,
) -> PyResult<String> {
    let text = xml(source)?;
    py.detach(|| laid_out(core::flatten(text, &sources.unwrap_or_default())?, indent))
        .map_err(failure)
}

/// The text of a flattened model, laid out with `indent`.
fn laid_out(flat: String, indent: Option<u8>) -> core::Result<String> {
    match indent {
        Some(indent) => core::pretty_xml(&flat, indent),
        None => Ok(flat),
    }
}

/// Lay out the text of an XML document with `indent` spaces per level of nesting. Only
/// whitespace without a meaning changes.
#[pyfunction(signature=(source,*,indent=2))]
fn pretty_xml(py: Python<'_>, source: &Bound<'_, PyAny>, indent: u8) -> PyResult<String> {
    let text = xml(source)?;
    py.detach(|| core::pretty_xml(text, indent))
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
    let options = validation_options(options)?;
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
    module.add_class::<PyDocument>()?;
    comp::register(module)?;
    module.add_function(wrap_pyfunction!(decode_factory, module)?)?;
    module.add("VALIDATION_OPTIONS", true)?;
    module.add("VALIDATION_EXTENDED_REPORT", true)?;
    module.add("VALIDATION_PACKAGE_CORE_IDS", true)?;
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
    module.add_function(wrap_pyfunction!(pretty_xml, module)?)?;
    module.add_function(wrap_pyfunction!(mathml_formula, module)?)?;
    module.add_function(wrap_pyfunction!(decode_annotation, module)?)?;
    module.add_function(wrap_pyfunction!(build_annotation, module)?)?;
    module.add_function(wrap_pyfunction!(annotation_resources, module)?)?;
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
