//! Byte-oriented PEtab SciML import shared by native and WebAssembly hosts.
#![forbid(unsafe_code)]

mod evaluate;
mod predict;
mod spatial;
mod writer;
pub use predict::{apply_layer, predict};
pub use writer::write_arrays;

const MAX_VALUES: usize = 32_000_000;
const MAX_OBJECTS: usize = 65_536;
const MAX_DEPTH: usize = 32;
const FORMAT: &str = "metadata/pytorch_format";

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// An HDF5 numeric dataset in row-major order.
#[derive(Clone, Debug, PartialEq)]
pub struct Array {
    pub shape: Vec<usize>,
    pub data: Vec<f64>,
}

/// Return dataset paths relative to the root, including numeric metadata.
pub fn read_arrays(bytes: &[u8]) -> Result<BTreeMap<String, Array>, String> {
    let file = hdf5_pure::File::from_bytes(bytes.to_vec()).map_err(|e| e.to_string())?;
    let mut pending = vec![(String::new(), file.root())];
    let mut arrays = BTreeMap::new();
    // Bound link traversal (including hard-link cycles) and decoded allocations.
    let mut remaining = MAX_VALUES;
    let mut objects = 0;
    while let Some((prefix, group)) = pending.pop() {
        let err = |e: hdf5_pure::Error| format!("HDF5 /{prefix}: {e}");
        let children = group.groups().map_err(err)?;
        let datasets = group.datasets().map_err(err)?;
        objects += children.len() + datasets.len();
        if objects > MAX_OBJECTS || prefix.matches('/').count() > MAX_DEPTH {
            return Err("HDF5 hierarchy exceeds SciML import limits".into());
        }
        for name in children {
            pending.push((format!("{prefix}{name}/"), group.group(&name).map_err(err)?));
        }
        for name in datasets {
            let path = format!("{prefix}{name}");
            let dataset = group.dataset(&name).map_err(err)?;
            let shape = dataset
                .shape()
                .map_err(err)?
                .into_iter()
                .map(usize::try_from)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| format!("dimension too large for {path}"))?;
            let count = size(&shape)?;
            remaining = remaining
                .checked_sub(count)
                .ok_or("HDF5 array limit exceeded")?;
            // Julia stores this boolean as a scalar HDF5 bitfield.
            let data = match dataset.read_f64() {
                Ok(data) => data,
                Err(_) if path == FORMAT && shape.is_empty() => dataset
                    .read_raw()
                    .map_err(err)?
                    .into_iter()
                    .map(f64::from)
                    .collect(),
                Err(e) => return Err(format!("{path}: {e}")),
            };
            if data.len() != count {
                return Err(format!("invalid dataset length for {path}"));
            }
            arrays.insert(path, Array { shape, data });
        }
    }
    Ok(arrays)
}

fn size(shape: &[usize]) -> Result<usize, String> {
    shape
        .iter()
        .copied()
        .try_fold(1usize, usize::checked_mul)
        .ok_or_else(|| format!("array dimensions overflow: {shape:?}"))
}

/// A topologically ordered, single-output vector network.
#[derive(Clone, Debug)]
pub struct Network {
    pub id: String,
    pub inputs: Vec<String>,
    pub nodes: Vec<Node>,
    pub output: usize,
}

/// Input indexes refer to Network::inputs. All operands index earlier nodes.
#[derive(Clone, Debug)]
pub enum Node {
    AvgPool2d {
        input: usize,
        pool: AveragePool,
    },
    BatchNorm {
        input: usize,
        layer: String,
        norm: Box<BatchNorm>,
    },
    Input(usize),
    Linear {
        input: usize,
        layer: String,
        /// PyTorch [out_features, in_features] order.
        weight: Array,
        bias: Option<Array>,
    },
    /// Unit stride, no padding, OIHW weights.
    Conv2d {
        input: usize,
        layer: String,
        weight: Array,
        bias: Option<Array>,
    },
    Flatten(usize),
    Tanh(usize),
    Relu(usize),
    Cat(Vec<usize>),
    Activation {
        input: usize,
        kind: Activation,
    },
}

/// Unpadded, floor-mode pooling of one channel-first image.
#[derive(Clone, Copy, Debug)]
pub struct AveragePool {
    kernel: [usize; 2],
    stride: [usize; 2],
}

#[derive(Clone, Copy, Deserialize)]
#[serde(untagged)]
enum Pair {
    Square(usize),
    Rect([usize; 2]),
}
impl Pair {
    fn axes(self) -> [usize; 2] {
        match self {
            Self::Square(n) => [n, n],
            Self::Rect(pair) => pair,
        }
    }
}

impl AveragePool {
    /// Output dimensions and input offsets of each averaging window, shared
    /// between direct prediction and the expression compiler.
    pub fn windows(self, shape: &[usize]) -> Result<PoolWindows, String> {
        let &[c, h, w] = shape else {
            return Err("AvgPool2d requires a CHW image".into());
        };
        let [kh, kw] = self.kernel;
        let [sh, sw] = self.stride;
        if c == 0 || kh > h || kw > w || size(shape)? > MAX_VALUES {
            return Err(format!("invalid AvgPool2d shape {shape:?}"));
        }
        Ok(PoolWindows {
            pool: self,
            input: [h, w],
            output: [c, 1 + (h - kh) / sh, 1 + (w - kw) / sw],
        })
    }
}

/// Validated window geometry for a particular input image.
pub struct PoolWindows {
    pool: AveragePool,
    input: [usize; 2],
    output: [usize; 3],
}
impl PoolWindows {
    pub fn shape(&self) -> [usize; 3] {
        self.output
    }
    pub fn area(&self) -> usize {
        self.pool.kernel.iter().product()
    }
    pub fn offsets(&self) -> impl Iterator<Item = impl Iterator<Item = usize>> {
        let [h, w] = self.input;
        let [c, oh, ow] = self.output;
        let [kh, kw] = self.pool.kernel;
        let [sh, sw] = self.pool.stride;
        (0..c * oh * ow).map(move |i| {
            let start = (i / (oh * ow) * h + i / ow % oh * sh) * w + i % ow * sw;
            (0..kh).flat_map(move |row| {
                let p = start + row * w;
                p..p + kw
            })
        })
    }
}

/// Inference-mode BatchNorm for one feature vector or channel-first image.
/// The training buffers are preserved verbatim for export and never fitted.
#[derive(Clone, Debug)]
pub struct BatchNorm {
    image: bool,
    eps: f64,
    weight: Option<Array>,
    bias: Option<Array>,
    mean: Array,
    variance: Array,
    counter: Option<Array>,
}

impl BatchNorm {
    pub fn name(&self) -> &'static str {
        if self.image {
            "BatchNorm2d"
        } else {
            "BatchNorm1d"
        }
    }

    pub fn has_weight(&self) -> bool {
        self.weight.is_some()
    }
    pub fn has_bias(&self) -> bool {
        self.bias.is_some()
    }

    pub fn arrays(&self) -> impl Iterator<Item = (&'static str, &Array)> {
        [
            ("weight", self.weight.as_ref()),
            ("bias", self.bias.as_ref()),
            ("running_mean", Some(&self.mean)),
            ("running_var", Some(&self.variance)),
            ("num_batches_tracked", self.counter.as_ref()),
        ]
        .into_iter()
        .filter_map(|(name, array)| array.map(|a| (name, a)))
    }

    /// The number of successive row-major entries sharing one channel.
    pub fn channel_size(&self, shape: &[usize]) -> Result<usize, String> {
        let rank = if self.image { 3 } else { 1 };
        if shape.len() != rank || shape[0] != self.mean.data.len() || shape.contains(&0) {
            return Err(format!(
                "{} expected rank {rank} and {} channels, got {shape:?}",
                self.name(),
                self.mean.data.len()
            ));
        }
        size(&shape[1..])
    }

    /// Per-channel mean and denominator including epsilon.
    pub fn statistics(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.mean
            .data
            .iter()
            .zip(&self.variance.data)
            .map(|(&m, &v)| (m, (v + self.eps).sqrt()))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchNormArgs {
    num_features: usize,
    eps: Option<f64>,
    affine: Option<bool>,
    bias: Option<bool>,
    track_running_stats: Option<bool>,
    #[serde(rename = "momentum")]
    _momentum: Option<f64>,
}

impl BatchNormArgs {
    fn load(
        &self,
        image: bool,
        path: &str,
        arrays: &BTreeMap<String, Array>,
        array: impl Fn(&str, &[usize]) -> Result<Array, String>,
    ) -> Result<BatchNorm, String> {
        if self.track_running_stats == Some(false) {
            return Err(format!(
                "{path}: hybrid BatchNorm needs stored running statistics"
            ));
        }
        let eps = self.eps.unwrap_or(1e-5);
        let channels = [self.num_features];
        let mean = array("running_mean", &channels)?;
        let variance = array("running_var", &channels)?;
        if !eps.is_finite()
            || eps < 0.
            || !mean.data.iter().all(|m| m.is_finite())
            || variance
                .data
                .iter()
                .any(|&v| v < 0. || !(v + eps).is_finite() || v + eps <= 0.)
        {
            return Err(format!("{path}: invalid BatchNorm statistics or eps"));
        }
        let parameter = |name: &str, expected: bool| {
            if expected {
                let a = array(name, &channels)?;
                if a.data.iter().any(|v| !v.is_finite()) {
                    return Err(format!("{path}: nonfinite {name}"));
                }
                Ok(Some(a))
            } else if arrays.contains_key(&format!("{path}/{name}")) {
                Err(format!("{path}: unexpected {name}"))
            } else {
                Ok(None)
            }
        };
        let affine = self.affine.unwrap_or(true);
        let counter = arrays
            .contains_key(&format!("{path}/num_batches_tracked"))
            .then(|| array("num_batches_tracked", &[]))
            .transpose()?;
        if counter
            .as_ref()
            .is_some_and(|c| c.data[0] < 0. || c.data[0].fract() != 0.)
        {
            return Err(format!("{path}: invalid num_batches_tracked"));
        }
        Ok(BatchNorm {
            image,
            eps,
            mean,
            variance,
            counter,
            weight: parameter("weight", affine)?,
            bias: parameter("bias", affine && self.bias.unwrap_or(true))?,
        })
    }
}

/// Scalar activation functions supported by the hybrid expression compiler.
#[derive(Clone, Copy, Debug)]
pub enum Activation {
    Sigmoid,
    LeakyRelu { negative_slope: f64 },
    Clamp { min: f64, max: f64 },
    HardSigmoid,
    HardSwish,
    Silu,
    Softsign,
    Tanhshrink,
}

impl Activation {
    /// Label used in PEtab network summaries.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sigmoid => "sigmoid",
            Self::LeakyRelu { .. } => "leaky_relu",
            Self::Clamp { min: 0., max: 6. } => "relu6",
            Self::Clamp { .. } => "hardtanh",
            Self::HardSigmoid => "hardsigmoid",
            Self::HardSwish => "hardswish",
            Self::Silu => "silu",
            Self::Softsign => "softsign",
            Self::Tanhshrink => "tanhshrink",
        }
    }

    fn apply(self, v: f64) -> f64 {
        match self {
            Self::Sigmoid => {
                let z = (-v.abs()).exp();
                if v < 0. { z / (1. + z) } else { 1. / (1. + z) }
            }
            Self::LeakyRelu { negative_slope } => {
                if v < 0. {
                    v * negative_slope
                } else {
                    v
                }
            }
            Self::Clamp { min, max } => {
                if v < min {
                    min
                } else if v > max {
                    max
                } else {
                    v
                }
            }
            Self::HardSigmoid => (v + 3.).clamp(0., 6.) / 6.,
            Self::HardSwish => v * Self::HardSigmoid.apply(v),
            Self::Silu => v * Self::Sigmoid.apply(v),
            Self::Softsign => v / (1. + v.abs()),
            Self::Tanhshrink => v - v.tanh(),
        }
    }
}
#[derive(Deserialize)]
struct Model<L = Layer, K: Default = Options> {
    nn_model_id: String,
    inputs: Vec<Input>,
    layers: Vec<L>,
    forward: Vec<Step<K>>,
}

#[derive(Deserialize)]
struct Input {
    input_id: String,
}

#[derive(Deserialize)]
struct Layer {
    layer_id: String,
    #[serde(flatten)]
    module: Module,
}

#[derive(Deserialize)]
#[serde(tag = "layer_type", content = "args", deny_unknown_fields)]
enum Module {
    AvgPool2d {
        kernel_size: Pair,
        stride: Option<Pair>,
        padding: Option<Pair>,
        ceil_mode: Option<bool>,
        #[serde(rename = "count_include_pad")]
        _count_include_pad: Option<bool>,
        divisor_override: Option<usize>,
    },
    BatchNorm1d(BatchNormArgs),
    BatchNorm2d(BatchNormArgs),
    #[serde(
        alias = "Dropout1d",
        alias = "Dropout2d",
        alias = "Dropout3d",
        alias = "AlphaDropout",
        alias = "FeatureAlphaDropout"
    )]
    Dropout {
        p: Option<f64>,
        inplace: Option<bool>,
    },
    Linear {
        in_features: usize,
        out_features: usize,
        bias: Option<bool>,
    },
    Conv2d {
        in_channels: usize,
        out_channels: usize,
        kernel_size: [usize; 2],
        bias: Option<bool>,
        stride: Option<[usize; 2]>,
        padding: Option<[usize; 2]>,
        dilation: Option<[usize; 2]>,
        groups: Option<usize>,
        padding_mode: Option<String>,
    },
    Flatten {
        start_dim: i32,
        end_dim: i32,
    },
}

#[derive(Deserialize)]
struct Step<K: Default> {
    name: String,
    op: String,
    target: String,
    args: Vec<Arg>,
    #[serde(default)]
    kwargs: K,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Arg {
    Single(String),
    Many(Vec<String>),
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    dim: Option<i32>,
    negative_slope: Option<f64>,
    min_val: Option<f64>,
    max_val: Option<f64>,
    #[serde(default)]
    inplace: bool,
}

/// Load a network from its YAML description and HDF5 parameters.
pub fn read_network(yaml: &[u8], weights: &[u8]) -> Result<Network, String> {
    read_network_arrays(yaml, &read_arrays(weights)?)
}

/// Build a network using the arrays from one or more parameter files.
pub fn read_network_arrays(
    yaml: &[u8],
    arrays: &BTreeMap<String, Array>,
) -> Result<Network, String> {
    let Model {
        nn_model_id: id,
        inputs,
        layers,
        forward,
    }: Model = serde_norway::from_slice(yaml).map_err(|e| format!("network YAML: {e}"))?;
    if let Some(flag) = arrays.get(FORMAT)
        && flag.data != [1.0]
    {
        return Err(format!("{id}: expected PyTorch parameter layout"));
    }
    let inputs: Vec<_> = inputs.into_iter().map(|i| i.input_id).collect();
    if inputs.is_empty() || inputs.iter().collect::<BTreeSet<_>>().len() != inputs.len() {
        return Err(format!("{id}: missing or duplicate inputs"));
    }
    let mut modules = BTreeMap::new();
    for layer in layers {
        if modules.insert(layer.layer_id, layer.module).is_some() {
            return Err(format!("{id}: duplicate layer"));
        }
    }
    let mut names = BTreeMap::new();
    let mut nodes = Vec::new();
    let mut next_input = 0;
    let mut output = None;
    for Step {
        name,
        op,
        target,
        args,
        kwargs,
    } in forward
    {
        if output.is_some()
            || names.contains_key(&name)
            || kwargs.inplace
            || (kwargs.negative_slope.is_some() && target != "leaky_relu")
            || ((kwargs.min_val.is_some() || kwargs.max_val.is_some()) && target != "hardtanh")
            || (kwargs.dim.is_some() && target != "cat")
        {
            return Err(format!("{id}: invalid operation {name}"));
        }
        let resolve = |s: &String| {
            names
                .get(s)
                .copied()
                .ok_or_else(|| format!("{id}: unknown operand {s}"))
        };
        let node = match (op.as_str(), target.as_str(), args.as_slice()) {
            ("placeholder", _, []) => {
                next_input += 1;
                Node::Input(next_input - 1)
            }
            ("call_module", layer, [Arg::Single(input)]) => {
                let spec = modules
                    .get(layer)
                    .ok_or_else(|| format!("{id}: unknown layer {layer}"))?;
                let array = |key: &str, shape: &[usize]| {
                    let path = format!("parameters/{id}/{layer}/{key}");
                    let a = arrays.get(&path).ok_or_else(|| format!("missing {path}"))?;
                    if shape.contains(&0) || a.shape != shape || a.data.len() != size(shape)? {
                        return Err(format!("{path}: expected {shape:?}, got {:?}", a.shape));
                    }
                    Ok(a.clone())
                };
                let input = resolve(input)?;
                let bias_array = |bias: Option<bool>, n| {
                    bias.unwrap_or(true)
                        .then(|| array("bias", &[n]))
                        .transpose()
                };
                match spec {
                    Module::AvgPool2d {
                        kernel_size,
                        stride,
                        padding,
                        ceil_mode,
                        divisor_override,
                        ..
                    } if padding.map(Pair::axes).unwrap_or_default() == [0, 0]
                        && !ceil_mode.unwrap_or(false)
                        && divisor_override.is_none() =>
                    {
                        let kernel = kernel_size.axes();
                        let stride = stride.unwrap_or(*kernel_size).axes();
                        if kernel.contains(&0) || stride.contains(&0) {
                            return Err(format!("{id}: invalid AvgPool2d kernel or stride"));
                        }
                        Node::AvgPool2d {
                            input,
                            pool: AveragePool { kernel, stride },
                        }
                    }
                    Module::BatchNorm1d(args) | Module::BatchNorm2d(args) => Node::BatchNorm {
                        input,
                        layer: layer.to_owned(),
                        norm: Box::new(args.load(
                            matches!(spec, Module::BatchNorm2d(_)),
                            &format!("parameters/{id}/{layer}"),
                            arrays,
                            array,
                        )?),
                    },
                    Module::Dropout { p, inplace }
                        if (0. ..=1.).contains(&p.unwrap_or(0.5)) && !inplace.unwrap_or(false) =>
                    {
                        // Dropout is the identity in evaluation mode. Keep the
                        // original producer so adjacent layers can still fuse.
                        names.insert(name, input);
                        continue;
                    }
                    Module::Linear {
                        in_features,
                        out_features,
                        bias,
                    } => Node::Linear {
                        input,
                        layer: layer.to_owned(),
                        weight: array("weight", &[*out_features, *in_features])?,
                        bias: bias_array(*bias, *out_features)?,
                    },
                    Module::Conv2d {
                        in_channels,
                        out_channels,
                        kernel_size: [kh, kw],
                        bias,
                        stride,
                        padding,
                        dilation,
                        groups,
                        padding_mode,
                    } if stride.unwrap_or([1, 1]) == [1, 1]
                        && padding.unwrap_or([0, 0]) == [0, 0]
                        && dilation.unwrap_or([1, 1]) == [1, 1]
                        && groups.unwrap_or(1) == 1
                        && padding_mode.as_deref().unwrap_or("zeros") == "zeros" =>
                    {
                        Node::Conv2d {
                            input,
                            layer: layer.to_owned(),
                            weight: array("weight", &[*out_channels, *in_channels, *kh, *kw])?,
                            bias: bias_array(*bias, *out_channels)?,
                        }
                    }
                    Module::Flatten {
                        start_dim: 1,
                        end_dim: -1,
                    } => Node::Flatten(input),
                    _ => return Err(format!("{id}: unsupported settings for {layer}")),
                }
            }
            ("call_method" | "call_function", "tanh", [Arg::Single(x)]) => Node::Tanh(resolve(x)?),
            ("call_method" | "call_function", "relu", [Arg::Single(x)]) => Node::Relu(resolve(x)?),
            ("call_method" | "call_function", op, [Arg::Single(x)]) => {
                let kind = match op {
                    "sigmoid" => Activation::Sigmoid,
                    "silu" => Activation::Silu,
                    "softsign" => Activation::Softsign,
                    "tanhshrink" => Activation::Tanhshrink,
                    "hardsigmoid" => Activation::HardSigmoid,
                    "hardswish" => Activation::HardSwish,
                    "relu6" => Activation::Clamp { min: 0., max: 6. },
                    "hardtanh" => {
                        let min = kwargs.min_val.unwrap_or(-1.);
                        let max = kwargs.max_val.unwrap_or(1.);
                        if !min.is_finite() || !max.is_finite() || min > max {
                            return Err(format!("{id}: invalid hardtanh bounds"));
                        }
                        Activation::Clamp { min, max }
                    }
                    "leaky_relu" => {
                        let negative_slope = kwargs.negative_slope.unwrap_or(0.01);
                        if !negative_slope.is_finite() {
                            return Err(format!("{id}: invalid negative_slope"));
                        }
                        Activation::LeakyRelu { negative_slope }
                    }
                    _ => return Err(format!("{id}: unsupported activation {op}")),
                };
                Node::Activation {
                    input: resolve(x)?,
                    kind,
                }
            }
            ("call_function", "cat", [Arg::Many(xs)])
                if !xs.is_empty() && matches!(kwargs.dim, None | Some(0 | -1)) =>
            {
                Node::Cat(xs.iter().map(resolve).collect::<Result<_, _>>()?)
            }
            ("output", "output", [Arg::Single(x)]) => {
                output = Some(resolve(x)?);
                continue;
            }
            _ => return Err(format!("{id}: unsupported operation {op} {target}")),
        };
        names.insert(name, nodes.len());
        nodes.push(node);
    }
    if next_input != inputs.len() {
        return Err(format!("{id}: input and placeholder counts differ"));
    }
    Ok(Network {
        id,
        inputs,
        nodes,
        output: output.ok_or("missing network output")?,
    })
}
