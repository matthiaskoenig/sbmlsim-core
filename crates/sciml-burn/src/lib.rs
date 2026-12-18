//! Dense networks with row-major batches and double-precision derivatives.
//! Each layer consumes a row-major [output, input] matrix followed by its bias.

use burn_core::tensor::{DType, Device as BurnDevice, Tensor, TensorData, activation};
use std::sync::Mutex;

mod ode;
pub use ode::OdeLoss;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activation {
    Linear,
    Tanh,
    Relu,
    Sigmoid,
}

#[derive(Debug, Clone, Copy)]
pub struct Layer {
    pub output_size: usize,
    pub activation: Activation,
}

#[derive(Debug, Clone, Copy)]
pub enum Device {
    Cpu,
    Cuda(usize),
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("a network needs at least one layer and nonzero, representable dimensions")]
    Dimensions,
    #[error("a neural ODE must have equal input and output widths")]
    StateWidth,
    #[error("expected at least two finite increasing times and a positive substep count")]
    TimeGrid,
    #[error("expected a nonempty batch of rows of width {0}")]
    Batch(usize),
    #[error("expected {expected} {field} values, got {actual}")]
    Length {
        field: &'static str,
        expected: usize,
        actual: usize,
    },
    #[error("CUDA support is disabled")]
    NoCuda,
    #[error("Burn failed to return a double-precision tensor")]
    Data,
    #[error("missing gradient from Burn")]
    Gradient,
}

#[derive(Debug)]
pub struct Vjp {
    pub outputs: Vec<f64>,
    /// Gradient with respect to the input batch.
    pub inputs: Vec<f64>,
    /// Gradient accumulated over all rows.
    pub weights: Vec<f64>,
}

pub struct Network {
    width: usize,
    layers: Vec<Layer>,
    count: usize,
    device: BurnDevice,
    cache: Mutex<(Vec<f64>, Vec<Tensor<2>>)>,
}

impl Network {
    pub fn new(input_size: usize, layers: Vec<Layer>, device: Device) -> Result<Self, Error> {
        if input_size == 0 || layers.is_empty() || layers.iter().any(|l| l.output_size == 0) {
            return Err(Error::Dimensions);
        }
        let mut width = input_size;
        let mut count = 0usize;
        for layer in &layers {
            count = width
                .checked_add(1)
                .and_then(|n| n.checked_mul(layer.output_size))
                .and_then(|n| count.checked_add(n))
                .ok_or(Error::Dimensions)?;
            width = layer.output_size;
        }
        let device = match device {
            Device::Cpu => BurnDevice::flex(),
            #[cfg(feature = "cuda")]
            Device::Cuda(index) => BurnDevice::cuda(index),
            #[cfg(not(feature = "cuda"))]
            Device::Cuda(_) => return Err(Error::NoCuda),
        };
        Ok(Self {
            width: input_size,
            layers,
            count,
            device,
            cache: Mutex::default(),
        })
    }

    pub fn weight_count(&self) -> usize {
        self.count
    }

    fn validate(&self, inputs: &[f64], weights: &[f64]) -> Result<usize, Error> {
        if inputs.is_empty() || !inputs.len().is_multiple_of(self.width) {
            return Err(Error::Batch(self.width));
        }
        if weights.len() != self.count {
            return Err(Error::Length {
                field: "weight",
                expected: self.count,
                actual: weights.len(),
            });
        }
        Ok(inputs.len() / self.width)
    }

    pub fn forward(&self, inputs: &[f64], weights: &[f64]) -> Result<Vec<f64>, Error> {
        let rows = self.validate(inputs, weights)?;
        let x = self.tensor(inputs, rows);
        read(self.evaluate(x, &prepared(&self.parameters(weights))))
    }

    /// Differentiate the inner product of the output batch and the supplied cotangent.
    pub fn vjp(&self, inputs: &[f64], weights: &[f64], cotangent: &[f64]) -> Result<Vjp, Error> {
        self.track(inputs, weights)?.backward(cotangent)
    }

    /// Retain the graph while an external solver computes the output cotangent.
    pub fn track(&self, inputs: &[f64], weights: &[f64]) -> Result<Forward<'_>, Error> {
        let rows = self.validate(inputs, weights)?;
        let x = self.tensor(inputs, rows).autodiff().require_grad();
        let params: Vec<_> = self
            .parameters(weights)
            .into_iter()
            .map(|p| p.autodiff().require_grad())
            .collect();
        let y = self.evaluate(x.clone(), &prepared(&params));
        let outputs = read(y.clone().inner())?;
        Ok(Forward {
            network: self,
            rows,
            x,
            params,
            y,
            outputs,
        })
    }

    fn tensor(&self, values: &[f64], rows: usize) -> Tensor<2> {
        Tensor::from_data(
            TensorData::new(values.to_vec(), [rows, values.len() / rows]),
            (&self.device, DType::F64),
        )
    }

    // Only the immutable leaf tensors are shared. Each VJP creates its own tape.
    fn parameters(&self, weights: &[f64]) -> Vec<Tensor<2>> {
        let mut cache = self.cache.lock().unwrap();
        if cache.0 != weights {
            let mut params = Vec::with_capacity(2 * self.layers.len());
            let mut width = self.width;
            let mut rest = weights;
            for layer in &self.layers {
                let (matrix, tail) = rest.split_at(width * layer.output_size);
                let (bias, tail) = tail.split_at(layer.output_size);
                params.push(self.tensor(matrix, layer.output_size));
                params.push(self.tensor(bias, 1));
                rest = tail;
                width = layer.output_size;
            }
            *cache = (weights.to_vec(), params);
        }
        cache.1.clone()
    }

    fn evaluate(&self, mut x: Tensor<2>, parameters: &[(Tensor<2>, Tensor<2>)]) -> Tensor<2> {
        for (layer, (matrix, bias)) in self.layers.iter().zip(parameters) {
            x = x.matmul(matrix.clone()) + bias.clone();
            x = match layer.activation {
                Activation::Linear => x,
                Activation::Tanh => x.tanh(),
                Activation::Relu => activation::relu(x),
                Activation::Sigmoid => activation::sigmoid(x),
            };
        }
        x
    }
}

// Transpose each matrix only once, including when a trajectory reuses it at every stage.
fn prepared(params: &[Tensor<2>]) -> Vec<(Tensor<2>, Tensor<2>)> {
    params
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| (p[0].clone().transpose(), p[1].clone()))
        .collect()
}

fn read<const D: usize>(t: Tensor<D>) -> Result<Vec<f64>, Error> {
    t.try_into_data()
        .map_err(|_| Error::Data)?
        .try_into_vec::<f64>()
        .map_err(|_| Error::Data)
}

/// A single-use reverse-mode tape for one batch.
pub struct Forward<'a> {
    network: &'a Network,
    rows: usize,
    x: Tensor<2>,
    params: Vec<Tensor<2>>,
    y: Tensor<2>,
    outputs: Vec<f64>,
}

impl Forward<'_> {
    pub fn outputs(&self) -> &[f64] {
        &self.outputs
    }

    pub fn backward(self, cotangent: &[f64]) -> Result<Vjp, Error> {
        if cotangent.len() != self.outputs.len() {
            return Err(Error::Length {
                field: "cotangent",
                expected: self.outputs.len(),
                actual: cotangent.len(),
            });
        }
        let loss = (self.y * self.network.tensor(cotangent, self.rows).autodiff()).sum();
        let (inputs, weights) = gradients(loss, self.x, self.params, self.network.count)?;
        Ok(Vjp {
            outputs: self.outputs,
            inputs,
            weights,
        })
    }
}

fn gradients(
    loss: Tensor<1>,
    x: Tensor<2>,
    params: Vec<Tensor<2>>,
    count: usize,
) -> Result<(Vec<f64>, Vec<f64>), Error> {
    let mut grads = loss.backward();
    let mut gradient = |p: Tensor<2>| read(p.grad_remove(&mut grads).ok_or(Error::Gradient)?);
    let mut dw = Vec::with_capacity(count);
    for p in params {
        dw.extend(gradient(p)?);
    }
    Ok((gradient(x)?, dw))
}
