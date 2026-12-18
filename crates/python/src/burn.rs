//! Optional Python interface to the dense Burn executor.
use numpy::{PyArray1, PyReadonlyArray1};
use pyo3::{exceptions::PyValueError, prelude::*};
use sbmlsim_burn::{Activation, Device, Layer, Network};
use sbmlsim_petab::{
    PetabProblem,
    burn::{Dense, Objective},
};

type Array<'py> = Bound<'py, PyArray1<f64>>;
type Gradients<'py> = (Array<'py>, Array<'py>, Array<'py>);
type Architecture = (usize, Vec<(usize, &'static str)>, Vec<f64>);

fn invalid(e: impl ToString) -> PyErr {
    PyValueError::new_err(e.to_string())
}

// Burn requires 64-byte alignment, which CPython object storage does not guarantee.
#[pyclass(frozen, module = "sbmlsim_core._core")]
pub struct BurnNetwork(Box<Network>);

#[pymethods]
impl BurnNetwork {
    #[new]
    fn new(width: usize, layers: Vec<(usize, String)>, cuda: Option<usize>) -> PyResult<Self> {
        let layers = layers
            .into_iter()
            .map(|(output_size, name)| {
                let activation = match name.as_str() {
                    "linear" => Activation::Linear,
                    "tanh" => Activation::Tanh,
                    "relu" => Activation::Relu,
                    "sigmoid" => Activation::Sigmoid,
                    _ => return Err(invalid(format!("unsupported activation {name}"))),
                };
                Ok(Layer {
                    output_size,
                    activation,
                })
            })
            .collect::<PyResult<_>>()?;
        Network::new(width, layers, cuda.map_or(Device::Cpu, Device::Cuda))
            .map(Box::new)
            .map(Self)
            .map_err(invalid)
    }

    #[getter]
    fn weight_count(&self) -> usize {
        self.0.weight_count()
    }

    #[staticmethod]
    fn read(yaml: &[u8], weights: &[u8]) -> PyResult<Architecture> {
        let net = sbmlsim_sciml::read_network(yaml, weights).map_err(invalid)?;
        let d = Dense::from_graph(net).map_err(invalid)?;
        let layers = d
            .layers
            .iter()
            .map(|l| {
                (
                    l.output_size,
                    match l.activation {
                        Activation::Linear => "linear",
                        Activation::Relu => "relu",
                        Activation::Tanh => "tanh",
                        Activation::Sigmoid => "sigmoid",
                    },
                )
            })
            .collect();
        Ok((d.input_size, layers, d.weights))
    }

    fn forward<'py>(
        &self,
        py: Python<'py>,
        inputs: PyReadonlyArray1<'py, f64>,
        weights: PyReadonlyArray1<'py, f64>,
    ) -> PyResult<Array<'py>> {
        let x = inputs.as_slice()?.to_vec();
        let w = weights.as_slice()?.to_vec();
        let y = py.detach(|| self.0.forward(&x, &w)).map_err(invalid)?;
        Ok(PyArray1::from_vec(py, y))
    }

    fn integrate<'py>(
        &self,
        py: Python<'py>,
        initial: PyReadonlyArray1<'py, f64>,
        times: PyReadonlyArray1<'py, f64>,
        weights: PyReadonlyArray1<'py, f64>,
        substeps: usize,
    ) -> PyResult<Array<'py>> {
        let x = initial.as_slice()?.to_vec();
        let t = times.as_slice()?.to_vec();
        let w = weights.as_slice()?.to_vec();
        let trajectory = py
            .detach(|| self.0.integrate(&x, &t, &w, substeps))
            .map_err(invalid)?;
        Ok(PyArray1::from_vec(py, trajectory))
    }

    fn ode_loss_and_grad<'py>(
        &self,
        py: Python<'py>,
        initial: PyReadonlyArray1<'py, f64>,
        times: PyReadonlyArray1<'py, f64>,
        targets: PyReadonlyArray1<'py, f64>,
        weights: PyReadonlyArray1<'py, f64>,
        substeps: usize,
    ) -> PyResult<(f64, Array<'py>, Array<'py>)> {
        let x = initial.as_slice()?.to_vec();
        let t = times.as_slice()?.to_vec();
        let y = targets.as_slice()?.to_vec();
        let w = weights.as_slice()?.to_vec();
        let result = py
            .detach(|| self.0.ode_loss_and_grad(&x, &t, &y, &w, substeps))
            .map_err(invalid)?;
        Ok((
            result.loss,
            PyArray1::from_vec(py, result.initial),
            PyArray1::from_vec(py, result.weights),
        ))
    }

    fn vjp<'py>(
        &self,
        py: Python<'py>,
        inputs: PyReadonlyArray1<'py, f64>,
        weights: PyReadonlyArray1<'py, f64>,
        cotangent: PyReadonlyArray1<'py, f64>,
    ) -> PyResult<Gradients<'py>> {
        let x = inputs.as_slice()?.to_vec();
        let w = weights.as_slice()?.to_vec();
        let c = cotangent.as_slice()?.to_vec();
        let v = py.detach(|| self.0.vjp(&x, &w, &c)).map_err(invalid)?;
        Ok((
            PyArray1::from_vec(py, v.outputs),
            PyArray1::from_vec(py, v.inputs),
            PyArray1::from_vec(py, v.weights),
        ))
    }
}

#[pyclass(frozen, module = "sbmlsim_core._core")]
pub struct BurnObjective(Box<Objective>);

#[pymethods]
impl BurnObjective {
    #[new]
    fn new(py: Python<'_>, path: std::path::PathBuf, cuda: Option<usize>) -> PyResult<Self> {
        py.detach(move || {
            Objective::new(
                PetabProblem::from_path(path)?,
                cuda.map_or(Device::Cpu, Device::Cuda),
            )
        })
        .map(Box::new)
        .map(Self)
        .map_err(invalid)
    }

    #[getter]
    fn has_priors(&self) -> bool {
        self.0.has_priors()
    }

    fn bounds(&self) -> Vec<(f64, f64)> {
        self.0.bounds()
    }

    fn parameters(&self) -> Vec<(&str, f64, f64, f64)> {
        self.0
            .parameters()
            .iter()
            .map(|p| {
                (
                    p.id.as_str(),
                    p.nominal.unwrap_or(f64::NAN),
                    p.lower,
                    p.upper,
                )
            })
            .collect()
    }

    #[pyo3(signature=(x, include_priors=true))]
    fn value_and_grad<'py>(
        &self,
        py: Python<'py>,
        x: PyReadonlyArray1<'py, f64>,
        include_priors: bool,
    ) -> PyResult<(f64, Array<'py>)> {
        let x = x.as_slice()?.to_vec();
        let (value, gradient) = py
            .detach(|| {
                if include_priors {
                    self.0.value_and_grad(&x)
                } else {
                    self.0.likelihood_and_grad(&x)
                }
            })
            .map_err(invalid)?;
        Ok((value, PyArray1::from_vec(py, gradient)))
    }
}
