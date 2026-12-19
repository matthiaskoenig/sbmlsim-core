//! Standalone Python entry point for the shared authoring API.
use pyo3::prelude::*;

#[pymodule]
fn _core(module: &Bound<'_, PyModule>) -> PyResult<()> {
    sbmlutils_core::python::register(module)
}
