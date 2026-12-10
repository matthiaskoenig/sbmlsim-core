//! The figures of a fit (`sbmlsim-fitplots`): the `figure/1` spec of a plot for its input, on
//! JSON text, which `sbmlsim_core.fitplots` gives as a chart.

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

/// The JSON text of the `figure/1` spec of the plot `plot` (one of `FIT_PLOTS`) for the JSON
/// text of its input.
///
/// Raises `ValueError` for a plot which is not known and an input which is refused, with the
/// path of the field and what is wrong.
#[pyfunction]
pub(crate) fn fitplot(py: Python<'_>, plot: &str, input: &str) -> PyResult<String> {
    py.detach(|| sbmlsim_fitplots::build(plot, input))
        .map_err(|e| PyValueError::new_err(e.to_string()))
}
