//! Native model compilation and explicit browser export.

use std::path::PathBuf;

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;
use sbmlsim_abi::JacobianChoice;
use sbmlsim_compiler::{CompileOptions, CompiledModel as Compiled};

use crate::errors::CompileError;

/// A compiled model: its C, and the document and options the JIT compiles it from; browser
/// bytecode is generated only on explicit export.
#[pyclass(frozen, module = "sbmlsim_core")]
pub(crate) struct CompiledModel {
    pub(crate) source: sbmlsim_c::CSource,
    pub(crate) document: sbmlsim_sbml::Document,
    pub(crate) options: CompileOptions,
    browser: std::sync::OnceLock<Compiled>,
    browser_cache: Option<(String, PathBuf)>,
}

impl CompiledModel {
    pub(crate) fn from_document(
        document: sbmlsim_sbml::Document,
        options: CompileOptions,
    ) -> PyResult<Self> {
        let source = sbmlsim_c::generate_document_with_options(
            &document,
            &options.driven,
            options.optimize,
            options.jacobian,
            options.parameter_jacobian,
        )
        .map_err(|e| crate::runtime::native_error(e.into()))?;
        Ok(Self {
            source,
            document,
            options,
            browser: Default::default(),
            browser_cache: None,
        })
    }

    pub(crate) fn model_description(&self) -> &sbmlsim_abi::ModelDescription {
        &self.source.description
    }

    fn browser_model(&self) -> PyResult<&Compiled> {
        if let Some(model) = self.browser.get() {
            return Ok(model);
        }
        let compiled = match &self.browser_cache {
            Some((sbml, path)) => {
                sbmlsim_host::ArtifactCache::new(path.clone()).compile(sbml, &self.options)
            }
            None => sbmlsim_compiler::compile_document(&self.document, &self.options),
        }
        .map_err(|e| CompileError::new_err(e.to_string()))?;
        Ok(self.browser.get_or_init(|| compiled))
    }
}

#[pymethods]
impl CompiledModel {
    /// Explicit browser export, cached on first access.
    #[getter]
    fn wasm<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        let model = py.detach(|| self.browser_model())?;
        Ok(PyBytes::new(py, &model.wasm))
    }

    /// The matching model description for the browser WebAssembly export.
    #[getter]
    fn wasm_description<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let model = py.detach(|| self.browser_model())?;
        pythonize::pythonize(py, &model.description).map_err(Into::into)
    }

    /// Description of the native model.
    #[getter]
    fn description<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        pythonize::pythonize(py, self.model_description()).map_err(Into::into)
    }
}

/// The source of the Jacobian named by the python argument.
fn jacobian_choice(name: &str) -> PyResult<JacobianChoice> {
    match name {
        "auto" => Ok(JacobianChoice::Auto),
        "analytic" => Ok(JacobianChoice::Analytic),
        "difference_quotient" => Ok(JacobianChoice::DifferenceQuotient),
        other => Err(PyValueError::new_err(format!(
            "jacobian must be 'auto', 'analytic' or 'difference_quotient', not '{other}'"
        ))),
    }
}

/// Generate native model code and its description from an SBML Level 3 document.
///
/// `optimize` runs the optimizer of the compiler, whose results are bitwise those without it.
/// `jacobian` is `"auto"`, `"analytic"` or `"difference_quotient"`. Raises `CompileError` for
/// a model which cannot be compiled and `ValueError` for another `jacobian`.
/// `parameter_jacobian=False` omits analytic parameter derivatives and their constants;
/// forward sensitivities then use the numerical parameter-derivative fallback. `driven` are
/// the SBML ids of the species to drive, in this order: each follows the path
/// `X__value + X__slope * (time - driven__t_ref)` of three parameters instead of its rate, the
/// state `X__exchange` accumulates the amount the model exchanged with it, and the description
/// lists them (`driven`, `t_ref`).
/// `cache_dir` caches explicit browser exports. Native libraries use the runtime cache.
#[pyfunction]
#[pyo3(signature = (sbml, *, optimize=true, jacobian="auto", parameter_jacobian=true, driven=Vec::new(), cache_dir=None))]
pub(crate) fn compile_sbml(
    py: Python<'_>,
    sbml: &str,
    optimize: bool,
    jacobian: &str,
    parameter_jacobian: bool,
    driven: Vec<String>,
    cache_dir: Option<PathBuf>,
) -> PyResult<CompiledModel> {
    let options = CompileOptions {
        optimize,
        jacobian: jacobian_choice(jacobian)?,
        parameter_jacobian,
        driven,
    };
    py.detach(|| {
        let document =
            sbmlsim_sbml::read(sbml).map_err(|e| CompileError::new_err(e.to_string()))?;
        let mut compiled = CompiledModel::from_document(document, options)?;
        compiled.browser_cache = cache_dir.map(|dir| (sbml.to_owned(), dir));
        Ok(compiled)
    })
}
