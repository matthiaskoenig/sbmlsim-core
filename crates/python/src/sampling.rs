//! The sampling (`sbmlsim-sampling`): the designs of a scan (`design/1`), the distributions of
//! the designs, the grammar of the distrib formulas and the domains of the quantities of a model;
//! `sbmlsim_core.sampling` names them.
//!
//! A distribution is the dictionary of its `to_dict` of sbmlsim, a domain the dictionary
//! `{"lower", "upper", "values"}`, a number of either a float, an int or a quantity
//! `{"value", "unit"}`. An array of probabilities or values of any shape is read in the order
//! numpy ravels it and the values come back in its shape. An error is the exception of the
//! python function the binding replaces, its class the kind of the error of the crate (a
//! `ValueError` mostly, a `TypeError` of a field a distribution does not have).

use numpy::ndarray::{ArrayD, IxDyn};
use numpy::{
    AllowTypeChange, PyArray1, PyArray2, PyArrayDyn, PyArrayLike1, PyArrayLikeDyn,
    PyUntypedArrayMethods,
};
use pyo3::exceptions::{PyOverflowError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyDict;
use sbmlsim_sampling::design::{
    CUBE_METHODS, DESIGN_CONTRACT, DesignOutput, GENERATOR, METHODS, design, unit_cube,
};
use sbmlsim_sampling::distrib::{self, ARGUMENTS, MAX_SIGMA, UNCERTAINTY_DIMENSION};
use sbmlsim_sampling::distributions::Quantity;
use sbmlsim_sampling::distributions::TYPES;
use sbmlsim_sampling::domains::{self, DOMAIN, Domain, Values};
use sbmlsim_sampling::fit::{TAIL_POINTS, TAIL_RISE, draw_profile, profile_density};
use sbmlsim_sampling::iman_conover::MAX_REDRAWS;
use sbmlsim_sampling::local::{REFERENCE, local_index};
use sbmlsim_sampling::units::{Units, units_of, with_units};
use sbmlsim_sampling::{Datum, Distribution, EPS, ErrorKind, Number, SamplingError};

/// The array of values of numpy the functions take, of any shape.
type Array<'py> = PyArrayLikeDyn<'py, f64, AllowTypeChange>;

/// The error of a function as the exception sbmlsim raised, by its kind.
fn sampling_error(error: SamplingError) -> PyErr {
    match error.kind {
        ErrorKind::Value => PyValueError::new_err(error.message),
        ErrorKind::Type => PyTypeError::new_err(error.message),
        ErrorKind::Overflow => PyOverflowError::new_err(error.message),
    }
}

/// A value of python as a [`Datum`]: a dict, a list or a tuple, a str, a float, an int, a bool
/// or `None`.
fn datum(object: &Bound<'_, PyAny>) -> PyResult<Datum> {
    pythonize::depythonize(object).map_err(|error| PyTypeError::new_err(error.to_string()))
}

/// The reference of a target, a number or a quantity, `None` without one.
fn reference(object: Option<&Bound<'_, PyAny>>) -> PyResult<Option<Number>> {
    match object {
        None => Ok(None),
        Some(object) => Number::from_datum(&datum(object)?).map_err(sampling_error),
    }
}

/// The units of the host of a call, a dict of names to expressions in the order of their
/// definitions, `None` without.
fn host_units(object: Option<&Bound<'_, PyAny>>) -> PyResult<Units> {
    match object {
        None => Ok(Vec::new()),
        Some(object) => units_of(Some(&datum(object)?)).map_err(sampling_error),
    }
}

/// A [`Datum`] as a value of python.
fn to_python<'py>(py: Python<'py>, datum: &Datum) -> PyResult<Bound<'py, PyAny>> {
    pythonize::pythonize(py, datum).map_err(|error| PyValueError::new_err(error.to_string()))
}

/// The values of an array in the order numpy ravels it and its shape.
fn values_and_shape(array: &Array<'_>) -> (Vec<f64>, Vec<usize>) {
    let view = array.as_array();
    (view.iter().copied().collect(), array.shape().to_vec())
}

/// Values as an array of numpy of a shape.
fn shaped<'py>(
    py: Python<'py>,
    values: Vec<f64>,
    shape: &[usize],
) -> PyResult<Bound<'py, PyArrayDyn<f64>>> {
    let array = ArrayD::from_shape_vec(IxDyn(shape), values)
        .map_err(|error| PyValueError::new_err(error.to_string()))?;
    Ok(PyArrayDyn::from_owned_array(py, array))
}

/// The values of a distribution at probabilities of the unit interval, in the shape of `u`,
/// and their unit (`None` for plain numbers): `Distribution.ppf` of sbmlsim.
#[pyfunction]
#[pyo3(signature = (distribution, u, reference=None, *, units=None))]
pub(crate) fn sampling_ppf<'py>(
    py: Python<'py>,
    distribution: &Bound<'py, PyAny>,
    u: Array<'py>,
    reference: Option<&Bound<'py, PyAny>>,
    units: Option<&Bound<'py, PyAny>>,
) -> PyResult<(Bound<'py, PyArrayDyn<f64>>, Option<String>)> {
    let d = datum(distribution)?;
    let reference = self::reference(reference)?;
    let units = host_units(units)?;
    let (u, shape) = values_and_shape(&u);
    let quantity = py
        .detach(|| {
            with_units(&units, || {
                Distribution::from_datum(&d)?.ppf(&u, reference.as_ref())
            })
        })
        .map_err(sampling_error)?;
    Ok((shaped(py, quantity.values, &shape)?, quantity.unit))
}

/// The probabilities of values of a distribution, numbers in its unit, in the shape of `x`:
/// `Distribution.cdf` of sbmlsim.
#[pyfunction]
#[pyo3(signature = (distribution, x, reference=None, *, units=None))]
pub(crate) fn sampling_cdf<'py>(
    py: Python<'py>,
    distribution: &Bound<'py, PyAny>,
    x: Array<'py>,
    reference: Option<&Bound<'py, PyAny>>,
    units: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyArrayDyn<f64>>> {
    let d = datum(distribution)?;
    let reference = self::reference(reference)?;
    let units = host_units(units)?;
    let (x, shape) = values_and_shape(&x);
    let p = py
        .detach(|| {
            with_units(&units, || {
                Distribution::from_datum(&d)?.cdf(&x, reference.as_ref())
            })
        })
        .map_err(sampling_error)?;
    shaped(py, p, &shape)
}

/// The unit of the values of a distribution, `None` without one.
#[pyfunction]
#[pyo3(signature = (distribution, reference=None, *, units=None))]
pub(crate) fn sampling_unit(
    distribution: &Bound<'_, PyAny>,
    reference: Option<&Bound<'_, PyAny>>,
    units: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<String>> {
    let d = datum(distribution)?;
    let reference = self::reference(reference)?;
    with_units(&host_units(units)?, || {
        Distribution::from_datum(&d)?.unit(reference.as_ref())
    })
    .map_err(sampling_error)
}

/// A distribution of its dictionary, checked with the units of the host.
fn checked(
    distribution: &Bound<'_, PyAny>,
    units: Option<&Bound<'_, PyAny>>,
) -> PyResult<Distribution> {
    let d = datum(distribution)?;
    with_units(&host_units(units)?, || Distribution::from_datum(&d)).map_err(sampling_error)
}

/// Whether the location of a distribution is the reference of its target.
#[pyfunction]
#[pyo3(signature = (distribution, *, units=None))]
pub(crate) fn sampling_is_relative(
    distribution: &Bound<'_, PyAny>,
    units: Option<&Bound<'_, PyAny>>,
) -> PyResult<bool> {
    Ok(checked(distribution, units)?.is_relative())
}

/// The dictionary of a distribution checked as sbmlsim checks it when it is created: its
/// `to_dict`, the values of an empirical distribution sorted.
#[pyfunction]
#[pyo3(signature = (distribution, *, units=None))]
pub(crate) fn sampling_normalize<'py>(
    py: Python<'py>,
    distribution: &Bound<'py, PyAny>,
    units: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    to_python(py, &checked(distribution, units)?.to_datum())
}

/// The text python writes a distribution with, `repr` of its dataclass in sbmlsim.
#[pyfunction]
#[pyo3(signature = (distribution, *, units=None))]
pub(crate) fn sampling_distribution_text(
    distribution: &Bound<'_, PyAny>,
    units: Option<&Bound<'_, PyAny>>,
) -> PyResult<String> {
    Ok(checked(distribution, units)?.to_string())
}

/// A formula of distrib parsed: `{"name", "args", "bounds"}`, the arguments a tuple and the
/// bounds a pair or `None`.
#[pyfunction]
pub(crate) fn sampling_parse_distrib<'py>(
    py: Python<'py>,
    formula: &str,
) -> PyResult<Bound<'py, PyDict>> {
    let parsed = distrib::parse(formula).map_err(sampling_error)?;
    let dict = PyDict::new(py);
    dict.set_item("name", &parsed.name)?;
    dict.set_item("args", pyo3::types::PyTuple::new(py, &parsed.args)?)?;
    dict.set_item("bounds", parsed.bounds())?;
    Ok(dict)
}

/// The support of a formula of distrib, the values its draws can take.
#[pyfunction]
pub(crate) fn sampling_support(formula: &str) -> (f64, f64) {
    distrib::support(formula)
}

/// The dictionary of the distribution of a formula of distrib, truncated where it has bounds.
#[pyfunction]
pub(crate) fn sampling_distribution_from_formula<'py>(
    py: Python<'py>,
    formula: &str,
) -> PyResult<Bound<'py, PyAny>> {
    let d = distrib::distribution(formula).map_err(sampling_error)?;
    to_python(py, &d.to_datum())
}

/// A domain of its dictionary `{"lower", "upper", "values"}`, `values` continuous without.
fn domain(object: &Bound<'_, PyAny>) -> PyResult<Domain> {
    let datum = datum(object)?;
    let bound = |key: &str| -> PyResult<f64> {
        datum.get(key).and_then(Datum::as_f64).ok_or_else(|| {
            PyTypeError::new_err(format!(
                "a domain is a dictionary of the numbers lower and upper and the name of its \
                 values, not {}",
                datum.repr()
            ))
        })
    };
    let values = match datum.get("values") {
        None | Some(Datum::Null) => Values::Continuous,
        Some(Datum::Text(name)) => Values::from_name(name).map_err(sampling_error)?,
        Some(other) => {
            return Err(PyTypeError::new_err(format!(
                "the values of a domain are a name, not {}",
                other.repr()
            )));
        }
    };
    Domain::new(bound("lower")?, bound("upper")?, values).map_err(sampling_error)
}

/// A domain as its dictionary.
fn domain_dict<'py>(py: Python<'py>, domain: &Domain) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("lower", domain.lower())?;
    dict.set_item("upper", domain.upper())?;
    dict.set_item("values", domain.values().name())?;
    Ok(dict)
}

/// The dictionary of a domain checked as sbmlsim checks it when it is created.
#[pyfunction]
#[pyo3(signature = (lower, upper, values="continuous"))]
pub(crate) fn sampling_domain<'py>(
    py: Python<'py>,
    lower: f64,
    upper: f64,
    values: &str,
) -> PyResult<Bound<'py, PyDict>> {
    let values = Values::from_name(values).map_err(sampling_error)?;
    let domain = Domain::new(lower, upper, values).map_err(sampling_error)?;
    domain_dict(py, &domain)
}

/// The domains of the parameters, compartments and species of the SBML of a model, by their
/// ids in the order of sbmlsim.
#[pyfunction]
pub(crate) fn sampling_domains<'py>(py: Python<'py>, sbml: &str) -> PyResult<Bound<'py, PyDict>> {
    let domains = py
        .detach(|| domains::domains_of(sbml))
        .map_err(sampling_error)?;
    let dict = PyDict::new(py);
    for (id, domain) in &domains {
        dict.set_item(id, domain_dict(py, domain)?)?;
    }
    Ok(dict)
}

/// A value clipped to a domain.
#[pyfunction]
pub(crate) fn sampling_clip_value(domain: &Bound<'_, PyAny>, value: f64) -> PyResult<f64> {
    self::domain(domain)?
        .clip_value(value)
        .map_err(sampling_error)
}

/// An interval clipped to a domain and the warning sbmlsim logs where it was widened onto the
/// values of an integer or boolean domain, `None` where it was not.
#[pyfunction]
pub(crate) fn sampling_clip_interval(
    domain: &Bound<'_, PyAny>,
    lower: f64,
    upper: f64,
) -> PyResult<(f64, f64, Option<String>)> {
    let clipped = self::domain(domain)?.clip_interval(lower, upper);
    Ok((clipped.lower, clipped.upper, clipped.warning))
}

/// Whether a domain accepts a value.
#[pyfunction]
pub(crate) fn sampling_contains(domain: &Bound<'_, PyAny>, value: f64) -> PyResult<bool> {
    Ok(self::domain(domain)?.contains(value))
}

/// The interval notation of a domain, `str` of the domain of sbmlsim: `[0, 3] integer`.
#[pyfunction]
pub(crate) fn sampling_domain_text(domain: &Bound<'_, PyAny>) -> PyResult<String> {
    Ok(self::domain(domain)?.to_string())
}

/// The quantities of an answer of a design as a dict of python: target to
/// `{"values": array, "unit": str | None}`.
fn quantities<'py>(
    py: Python<'py>,
    entries: Vec<(String, Quantity)>,
) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    for (target, quantity) in entries {
        let entry = PyDict::new(py);
        entry.set_item("values", PyArray1::from_vec(py, quantity.values))?;
        entry.set_item("unit", quantity.unit)?;
        dict.set_item(target, entry)?;
    }
    Ok(dict)
}

/// The design of a request of `design/1` (a dict, see the crate): `{"values", "labels",
/// "coordinates", "record", "warnings"}`, the values of every target and the coordinates as
/// `{"values": array, "unit": str | None}`.
#[pyfunction]
pub(crate) fn sampling_design<'py>(
    py: Python<'py>,
    request: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyDict>> {
    let request = datum(request)?;
    let output: DesignOutput = py.detach(|| design(&request)).map_err(sampling_error)?;
    let answer = PyDict::new(py);
    answer.set_item("values", quantities(py, output.values)?)?;
    answer.set_item("labels", output.labels)?;
    answer.set_item("coordinates", quantities(py, output.coordinates)?)?;
    answer.set_item("record", to_python(py, &output.record)?)?;
    answer.set_item("warnings", output.warnings)?;
    Ok(answer)
}

/// The points of the unit cube of a recorded design of `d` targets, `(n, d)`: `unit_cube` of
/// sbmlsim.
#[pyfunction]
pub(crate) fn sampling_unit_cube<'py>(
    py: Python<'py>,
    record: &Bound<'py, PyAny>,
    d: usize,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    let record = datum(record)?;
    let points = py
        .detach(|| unit_cube(&record, d))
        .map_err(sampling_error)?;
    let n = points.len().checked_div(d).unwrap_or(0);
    shaped(py, points, &[n, d])?
        .cast_into::<PyArray2<f64>>()
        .map_err(|error| PyValueError::new_err(error.to_string()))
}

/// Two vectors of numpy.
type Pair<'py> = (Bound<'py, PyArray1<f64>>, Bound<'py, PyArray1<f64>>);

/// The points and the density of the profile of a parameter in the space of its scale, the
/// entry of a profile of `profile_parameters`: `_density` of sbmlsim.
#[pyfunction]
pub(crate) fn sampling_profile_density<'py>(
    py: Python<'py>,
    profile: &Bound<'py, PyAny>,
) -> PyResult<Pair<'py>> {
    let profile = datum(profile)?;
    let (x, density) = profile_density(&profile).map_err(sampling_error)?;
    Ok((PyArray1::from_vec(py, x), PyArray1::from_vec(py, density)))
}

/// The draws of a piecewise linear density at probabilities of the unit interval: `_draw_profile`
/// of sbmlsim.
#[pyfunction]
pub(crate) fn sampling_draw_profile<'py>(
    py: Python<'py>,
    x: PyArrayLike1<'py, f64, AllowTypeChange>,
    density: PyArrayLike1<'py, f64, AllowTypeChange>,
    u: PyArrayLike1<'py, f64, AllowTypeChange>,
) -> PyResult<Bound<'py, PyArray1<f64>>> {
    let x: Vec<f64> = x.as_array().iter().copied().collect();
    let density: Vec<f64> = density.as_array().iter().copied().collect();
    let u: Vec<f64> = u.as_array().iter().copied().collect();
    let draws = draw_profile(&x, &density, &u).map_err(sampling_error)?;
    Ok(PyArray1::from_vec(py, draws))
}

/// The local index of the values of the points of a local design, the axis of the labels first:
/// `{"parameters", "raw", "normalized", "failed"}`, the indices of the shape `(targets,
/// *values.shape[1:])` (`sbmlsim.sensitivity.indices.local` without its units).
#[pyfunction]
#[pyo3(signature = (record, labels, values, *, dim="local"))]
pub(crate) fn sampling_local_index<'py>(
    py: Python<'py>,
    record: &Bound<'py, PyAny>,
    labels: Vec<String>,
    values: Array<'py>,
    dim: &str,
) -> PyResult<Bound<'py, PyDict>> {
    let record = datum(record)?;
    let (flat, shape) = values_and_shape(&values);
    if shape.first() != Some(&labels.len()) {
        return Err(PyValueError::new_err(format!(
            "The values of the shape {shape:?} have no row per label of the {} labels.",
            labels.len()
        )));
    }
    let index = py
        .detach(|| local_index(&record, &labels, &flat, dim))
        .map_err(sampling_error)?;
    let mut indices_shape = vec![index.parameters.len()];
    indices_shape.extend(&shape[1..]);
    let answer = PyDict::new(py);
    answer.set_item("parameters", &index.parameters)?;
    answer.set_item("raw", shaped(py, index.raw, &indices_shape)?)?;
    answer.set_item("normalized", shaped(py, index.normalized, &indices_shape)?)?;
    answer.set_item("failed", index.failed)?;
    Ok(answer)
}

/// Registers the functions and the constants of the sampling.
pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("SAMPLING_EPS", EPS)?;
    m.add("SAMPLING_MAX_SIGMA", MAX_SIGMA)?;
    m.add("SAMPLING_UNCERTAINTY_DIMENSION", UNCERTAINTY_DIMENSION)?;
    m.add("SAMPLING_DOMAIN", DOMAIN)?;
    m.add("SAMPLING_TYPES", TYPES.to_vec())?;
    let arguments = PyDict::new(m.py());
    for (name, counts) in ARGUMENTS {
        arguments.set_item(name, pyo3::types::PyTuple::new(m.py(), counts)?)?;
    }
    m.add("SAMPLING_ARGUMENTS", arguments)?;
    let urls = PyDict::new(m.py());
    for values in Values::ALL {
        if let Some(url) = values.url() {
            urls.set_item(values.name(), url)?;
        }
    }
    m.add("SAMPLING_VALUE_SET_URL", urls)?;
    m.add("SAMPLING_DESIGN_CONTRACT", DESIGN_CONTRACT)?;
    m.add("SAMPLING_GENERATOR", GENERATOR)?;
    m.add("SAMPLING_METHODS", METHODS.to_vec())?;
    m.add("SAMPLING_CUBE_METHODS", CUBE_METHODS.to_vec())?;
    m.add("SAMPLING_MAX_REDRAWS", MAX_REDRAWS)?;
    m.add("SAMPLING_TAIL_RISE", TAIL_RISE)?;
    m.add("SAMPLING_TAIL_POINTS", TAIL_POINTS)?;
    m.add("SAMPLING_REFERENCE", REFERENCE)?;
    m.add_function(wrap_pyfunction!(sampling_local_index, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_ppf, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_cdf, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_unit, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_is_relative, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_normalize, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_distribution_text, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_parse_distrib, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_support, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_distribution_from_formula, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_domain, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_domains, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_clip_value, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_clip_interval, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_contains, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_domain_text, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_design, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_unit_cube, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_profile_density, m)?)?;
    m.add_function(wrap_pyfunction!(sampling_draw_profile, m)?)?;
    Ok(())
}
