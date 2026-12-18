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
