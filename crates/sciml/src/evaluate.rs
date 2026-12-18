//! Single-sample evaluation for fixed, pre-simulation network inputs.
use super::{Array, Network, Node, size};

impl Array {
    pub(super) fn validate(&self) -> Result<(), String> {
        if self.shape.contains(&0) || size(&self.shape)? != self.data.len() {
            return Err(format!("invalid array shape {:?}", self.shape));
        }
        Ok(())
    }

    fn vector(data: Vec<f64>) -> Self {
        Self {
            shape: vec![data.len()],
            data,
        }
    }
}

impl Network {
    /// Evaluate one sample without a batch axis. Images use channel-first order.
    pub fn evaluate(&self, inputs: &[Array]) -> Result<Array, String> {
        if inputs.len() != self.inputs.len() {
            return Err(format!(
                "{}: expected {} inputs",
                self.id,
                self.inputs.len()
            ));
        }
        for x in inputs {
            x.validate()?;
        }
        let mut values: Vec<Array> = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let at = |i: &usize| values.get(*i).ok_or_else(|| format!("unknown node {i}"));
            let result = match node {
                Node::Input(i) => inputs.get(*i).ok_or("missing input")?.clone(),
                Node::Cat(ids) => {
                    let mut data = Vec::new();
                    for id in ids {
                        let x = at(id)?;
                        if x.shape.len() > 1 {
                            return Err("cat requires vectors".into());
                        }
                        data.extend_from_slice(&x.data);
                    }
                    Array::vector(data)
                }
                Node::BatchNorm { input, norm, .. } => {
                    let mut y = at(input)?.clone();
                    let block = norm.channel_size(&y.shape)?;
                    for (i, (channel, (mean, sd))) in y
                        .data
                        .chunks_exact_mut(block)
                        .zip(norm.statistics())
                        .enumerate()
                    {
                        let scale = norm.weight.as_ref().map_or(1., |a| a.data[i]);
                        let shift = norm.bias.as_ref().map_or(0., |a| a.data[i]);
                        for v in channel {
                            *v = (*v - mean) / sd * scale + shift;
                        }
                    }
                    y
                }
                Node::AvgPool2d { input, pool } => {
                    let x = at(input)?;
                    let windows = pool.windows(&x.shape)?;
                    let area = windows.area() as f64;
                    Array {
                        shape: windows.shape().to_vec(),
                        data: windows
                            .offsets()
                            .map(|pixels| pixels.map(|i| x.data[i]).sum::<f64>() / area)
                            .collect(),
                    }
                }
                Node::Flatten(i) => Array::vector(at(i)?.data.clone()),
                Node::Activation { input, kind } => {
                    let mut x = at(input)?.clone();
                    for v in &mut x.data {
                        *v = kind.apply(*v);
                    }
                    x
                }
                Node::Tanh(i) | Node::Relu(i) => {
                    let mut x = at(i)?.clone();
                    for v in &mut x.data {
                        if matches!(node, Node::Tanh(_)) {
                            *v = v.tanh();
                        } else if *v < 0. {
                            *v = 0.;
                        }
                    }
                    x
                }
                Node::Linear {
                    input,
                    weight,
                    bias,
                    ..
                } => {
                    let x = at(input)?;
                    let &[rows, cols] = weight.shape.as_slice() else {
                        return Err("expected matrix".into());
                    };
                    weight.validate()?;
                    if x.data.len() != cols || x.shape.len() > 1 {
                        return Err("linear input shape mismatch".into());
                    }
                    let mut y = offsets(bias, rows)?;
                    for (v, w) in y.iter_mut().zip(weight.data.chunks_exact(cols)) {
                        *v += dot(&x.data, w);
                    }
                    Array::vector(y)
                }
                Node::Conv2d {
                    input,
                    weight,
                    bias,
                    ..
                } => super::spatial::conv2d(at(input)?, weight, bias.as_ref())?,
            };
            values.push(result);
        }
        if self.output >= values.len() {
            return Err("missing network output".into());
        }
        Ok(values.swap_remove(self.output))
    }
}

fn offsets(bias: &Option<Array>, n: usize) -> Result<Vec<f64>, String> {
    match bias {
        None => Ok(vec![0.; n]),
        Some(b) if b.shape == [n] && b.data.len() == n => Ok(b.data.clone()),
        _ => Err("invalid bias shape".into()),
    }
}

pub(super) fn dot(x: &[f64], w: &[f64]) -> f64 {
    x.iter().zip(w).map(|(a, b)| a * b).sum()
}
