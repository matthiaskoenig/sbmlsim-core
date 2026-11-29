//! The propagation of uncertainty (`propagation/1`, `sbmlsim_sampling::propagation`) and the
//! moments of the distribution of an uncertain value (`sbmlsim_sampling::uncertain`);
//! `sbmlsim_core.uncertainty` names them.
//!
//! A request, a distribution, a record and a row are dictionaries of python, a block of draws an
//! array of numpy per variable. An error is the exception of the python of sbmlsim the binding
//! replaces, its class the kind of the error of the crate.

use numpy::{AllowTypeChange, PyArray1, PyArrayLike1};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyMapping};
use sbmlsim_sampling::propagation::{
    Ask, DESIGNS, MARGIN, N_MAX, N_START, PROPAGATION_CONTRACT, Propagation, QUANTILES, REL_TOL,
    Told,
};
use sbmlsim_sampling::uncertain::{MAX_INTERVALS, RTOL, WARN_TOLERANCE, moments};
use sbmlsim_sampling::units::{units_of, with_units};
use sbmlsim_sampling::{Datum, Distribution, SamplingError};

/// The error of the crate as the exception sbmlsim raised, by its kind.
fn error(error: SamplingError) -> PyErr {
    crate::sampling::sampling_error(error)
}

/// A value of python as a [`Datum`].
fn datum(object: &Bound<'_, PyAny>) -> PyResult<Datum> {
    pythonize::depythonize(object).map_err(|e| PyTypeError::new_err(e.to_string()))
}

/// A [`Datum`] as a value of python.
fn to_python<'py>(py: Python<'py>, datum: &Datum) -> PyResult<Bound<'py, PyAny>> {
    pythonize::pythonize(py, datum).map_err(|e| PyValueError::new_err(e.to_string()))
}

/// The outputs of a block of python: scenario to output to its values, in the order of the
/// mappings.
fn outputs(object: &Bound<'_, PyAny>) -> PyResult<Told> {
    let scenarios = object
        .cast::<PyMapping>()
        .map_err(|_| PyTypeError::new_err("The outputs are a mapping of the scenarios."))?;
    let mut told = Vec::new();
    for item in scenarios.items()?.iter() {
        let (scenario, by_output): (String, Bound<'_, PyAny>) = item.extract()?;
        let by_output = by_output.cast::<PyMapping>().map_err(|_| {
            PyTypeError::new_err(format!(
                "The outputs of the scenario '{scenario}' are a mapping of the outputs."
            ))
        })?;
        let mut values = Vec::new();
        for entry in by_output.items()?.iter() {
            let (output, array): (String, PyArrayLike1<'_, f64, AllowTypeChange>) =
                entry.extract()?;
            values.push((output, array.as_array().iter().copied().collect()));
        }
        told.push((scenario, values));
    }
    Ok(told)
}

/// A propagation of `propagation/1`, driven by its asks and tells (`Propagation` of
/// `sbmlsim_core.uncertainty`).
#[pyclass(module = "sbmlsim_core._core", name = "UncertaintyPropagation")]
pub(crate) struct UncertaintyPropagation {
    inner: Propagation,
}

#[pymethods]
impl UncertaintyPropagation {
    /// The propagation of a request, checked as sbmlsim checks it.
    #[new]
    fn new(py: Python<'_>, request: &Bound<'_, PyAny>) -> PyResult<Self> {
        let request = datum(request)?;
        let inner = py.detach(|| Propagation::open(&request)).map_err(error)?;
        Ok(Self { inner })
    }

    /// The next ask: `{"kind": "draws", "scenario", "start", "stop", "values"}` with the values
    /// of every variable as `{"values": array, "unit": str | None}`, `{"kind": "pending",
    /// "blocks": [(start, stop), ...]}` or `{"kind": "done"}`.
    fn ask<'py>(&mut self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let ask = py.detach(|| self.inner.ask()).map_err(error)?;
        let answer = PyDict::new(py);
        match ask {
            Ask::Draws(draws) => {
                answer.set_item("kind", "draws")?;
                answer.set_item("scenario", draws.scenario)?;
                answer.set_item("start", draws.start)?;
                answer.set_item("stop", draws.stop)?;
                let values = PyDict::new(py);
                for (key, quantity) in draws.values {
                    let entry = PyDict::new(py);
                    entry.set_item("values", PyArray1::from_vec(py, quantity.values))?;
                    entry.set_item("unit", quantity.unit)?;
                    values.set_item(key, entry)?;
                }
                answer.set_item("values", values)?;
            }
            Ask::Pending(blocks) => {
                answer.set_item("kind", "pending")?;
                answer.set_item("blocks", blocks)?;
            }
            Ask::Done => answer.set_item("kind", "done")?,
        }
        Ok(answer)
    }

    /// Tells the outputs of the draws `start..stop` in every scenario.
    fn tell(
        &mut self,
        py: Python<'_>,
        start: i64,
        stop: i64,
        outputs: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        // the refusal of `tell` of JavaScript, `js/uncertainty.mjs`
        let (Ok(start), Ok(stop)) = (usize::try_from(start), usize::try_from(stop)) else {
            return Err(PyTypeError::new_err(
                "tell(): start and stop are draws, integers which are not negative",
            ));
        };
        let told = self::outputs(outputs)?;
        py.detach(|| self.inner.tell(start, stop, &told))
            .map_err(error)
    }

    /// The summaries of the outputs with their Monte Carlo errors, a dict per row.
    #[pyo3(signature = (outputs = None, quantiles = None, level = 0.95))]
    fn summary<'py>(
        &self,
        py: Python<'py>,
        outputs: Option<Vec<String>>,
        quantiles: Option<Vec<f64>>,
        level: f64,
    ) -> PyResult<Bound<'py, PyList>> {
        let quantiles = quantiles.unwrap_or_else(|| QUANTILES.to_vec());
        let rows = py
            .detach(|| self.inner.summary(outputs.as_deref(), &quantiles, level))
            .map_err(error)?;
        let list = PyList::empty(py);
        for row in rows {
            list.append(to_python(py, &row.to_datum())?)?;
        }
        Ok(list)
    }

    /// The report of the hypotheses, a dict per row.
    fn report<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let rows = py.detach(|| self.inner.report()).map_err(error)?;
        let list = PyList::empty(py);
        for row in rows {
            list.append(to_python(py, &row.to_datum())?)?;
        }
        Ok(list)
    }

    /// The record of the propagation.
    fn record<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        to_python(py, &self.inner.record())
    }

    /// The rounds of the adaptive number of draws, a dict per round.
    fn rounds<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let list = PyList::empty(py);
        for round in self.inner.rounds() {
            list.append(to_python(py, &round.to_datum())?)?;
        }
        Ok(list)
    }

    /// The warnings, which sbmlsim logs.
    #[getter]
    fn warnings(&self) -> Vec<String> {
        self.inner.warnings().to_vec()
    }

    /// The number of draws.
    #[getter]
    fn n(&self) -> usize {
        self.inner.n()
    }

    /// The outputs told, in the order of the first tell.
    #[getter]
    fn outputs(&self) -> Vec<String> {
        self.inner.outputs().to_vec()
    }
}

/// The mean and the standard deviation of the distribution of an uncertain value in its unit,
/// and the warnings of an integral which did not reach the tolerance of `quad`.
#[pyfunction]
#[pyo3(signature = (distribution, unit = None, *, units = None))]
pub(crate) fn uncertainty_moments(
    distribution: &Bound<'_, PyAny>,
    unit: Option<&str>,
    units: Option<&Bound<'_, PyAny>>,
) -> PyResult<(f64, f64, Vec<String>)> {
    let d = datum(distribution)?;
    let units = match units {
        None => Vec::new(),
        Some(units) => units_of(Some(&datum(units)?)).map_err(error)?,
    };
    let found =
        with_units(&units, || moments(&Distribution::from_datum(&d)?, unit)).map_err(error)?;
    Ok((found.mean, found.sd, found.warnings))
}

/// Registers the class, the function and the constants of the uncertainty.
pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<UncertaintyPropagation>()?;
    m.add_function(wrap_pyfunction!(uncertainty_moments, m)?)?;
    m.add("UNCERTAINTY_PROPAGATION_CONTRACT", PROPAGATION_CONTRACT)?;
    m.add("UNCERTAINTY_DESIGNS", DESIGNS.to_vec())?;
    m.add("UNCERTAINTY_QUANTILES", QUANTILES.to_vec())?;
    m.add("UNCERTAINTY_REL_TOL", REL_TOL)?;
    m.add("UNCERTAINTY_N_START", N_START)?;
    m.add("UNCERTAINTY_N_MAX", N_MAX)?;
    m.add("UNCERTAINTY_MARGIN", MARGIN)?;
    m.add("UNCERTAINTY_MOMENTS_RTOL", RTOL)?;
    m.add("UNCERTAINTY_MOMENTS_MAX_INTERVALS", MAX_INTERVALS)?;
    m.add("UNCERTAINTY_MOMENTS_WARN_TOLERANCE", WARN_TOLERANCE)?;
    Ok(())
}
