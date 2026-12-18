//! Numeric SciML operations, independent of the optional Burn backend.
use std::collections::BTreeMap;

use numpy::{
    AllowTypeChange, PyArrayDyn, PyArrayLikeDyn, PyUntypedArrayMethods,
    ndarray::{ArrayD, IxDyn},
};
use pyo3::{exceptions::PyValueError, prelude::*};
use sbmlsim_sciml::{Array, apply_layer, predict, read_arrays};

type Input<'py> = PyArrayLikeDyn<'py, f64, AllowTypeChange>;
type Output<'py> = Bound<'py, PyArrayDyn<f64>>;

fn array(input: Input<'_>) -> Array {
    Array {
        shape: input.shape().to_vec(),
        data: input.as_array().iter().copied().collect(),
    }
}
fn output(py: Python<'_>, value: Array) -> PyResult<Output<'_>> {
    let a = ArrayD::from_shape_vec(IxDyn(&value.shape), value.data)
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    Ok(PyArrayDyn::from_owned_array(py, a))
}

/// Evaluate an NN YAML graph with HDF5 weights on native Rust kernels.
#[pyfunction]
#[pyo3(signature=(yaml,inputs,weights=None,*,dropout_mean=false))]
pub fn sciml_predict<'py>(
    py: Python<'py>,
    yaml: &[u8],
    inputs: Vec<Input<'py>>,
    weights: Option<&[u8]>,
    dropout_mean: bool,
) -> PyResult<Vec<Output<'py>>> {
    let inputs: Vec<_> = inputs.into_iter().map(array).collect();
    let outputs = py
        .detach(|| {
            let arrays = weights.map(read_arrays).transpose()?.unwrap_or_default();
            predict(yaml, &arrays, &inputs, dropout_mean)
        })
        .map_err(PyValueError::new_err)?;
    outputs.into_iter().map(|value| output(py, value)).collect()
}

/// Apply one numerical layer to an in-memory array.
#[pyfunction]
pub fn sciml_layer<'py>(
    py: Python<'py>,
    kind: &str,
    args: &Bound<'py, PyAny>,
    arrays: BTreeMap<String, Input<'py>>,
    input: Input<'py>,
) -> PyResult<Output<'py>> {
    let input = array(input);
    let params = arrays
        .into_iter()
        .map(|(name, v)| (name, array(v)))
        .collect();
    let options = pythonize::depythonize(args)?;
    let result = py
        .detach(|| apply_layer(kind, &options, &params, &input))
        .map_err(PyValueError::new_err)?;
    output(py, result)
}

/// Scalars from the PEtab parameter table take precedence over HDF5 defaults.
#[pyfunction]
pub fn sciml_nominal(
    py: Python<'_>,
    path: std::path::PathBuf,
) -> PyResult<BTreeMap<String, Output<'_>>> {
    let arrays = py
        .detach(|| sbmlsim_petab::problem::nominal_arrays(&path))
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    arrays
        .into_iter()
        .map(|(key, v)| Ok((key, output(py, v)?)))
        .collect()
}
