//! Standalone prediction preserves batch dimensions and graph output order.
mod activation;
mod normalization;

use super::{Arg, Array, FORMAT, MAX_VALUES, Model, size};
use serde::Deserialize;
use serde_norway::Value;
use std::collections::{BTreeMap, BTreeSet};

type Args = BTreeMap<String, Value>;
type Parameters<'a> = BTreeMap<&'a str, &'a Array>;

#[derive(Deserialize)]
struct Operation {
    layer_id: String,
    layer_type: String,
    #[serde(default)]
    args: Args,
}

/// Evaluate a standalone PyTorch-layout model. In reference mode replace each
/// dropout layer by its training-time expectation. This equals the expected
/// network output only when downstream operations are affine.
pub fn predict(
    yaml: &[u8],
    arrays: &BTreeMap<String, Array>,
    inputs: &[Array],
    dropout_mean: bool,
) -> Result<Vec<Array>, String> {
    let model: Model<Operation, Args> =
        serde_norway::from_slice(yaml).map_err(|e| format!("network YAML: {e}"))?;
    if arrays.get(FORMAT).is_some_and(|a| a.data != [1.]) {
        return Err("expected PyTorch parameter layout".into());
    }
    if model.inputs.len() != inputs.len()
        || model
            .inputs
            .iter()
            .map(|x| &x.input_id)
            .collect::<BTreeSet<_>>()
            .len()
            != inputs.len()
    {
        return Err(format!(
            "expected {} distinct inputs, got {}",
            model.inputs.len(),
            inputs.len()
        ));
    }
    for a in inputs.iter().chain(arrays.values()) {
        a.validate()?;
    }
    let mut modules = BTreeMap::new();
    for op in model.layers {
        let prefix = format!("parameters/{}/{}/", model.nn_model_id, op.layer_id);
        let params = arrays
            .iter()
            .filter_map(|(k, a)| k.strip_prefix(&prefix).map(|name| (name, a)))
            .collect();
        if modules
            .insert(op.layer_id, (op.layer_type, op.args, params))
            .is_some()
        {
            return Err("duplicate layer".into());
        }
    }
    let mut provided = inputs.iter();
    let mut values = BTreeMap::<String, Array>::new();
    let mut remaining = MAX_VALUES;
    let mut output = None;
    for step in model.forward {
        if output.is_some() || values.contains_key(&step.name) {
            return Err(format!("invalid graph step {}", step.name));
        }
        let mut operands = Vec::new();
        for arg in &step.args {
            let names = match arg {
                Arg::Single(s) => std::slice::from_ref(s),
                Arg::Many(ss) => ss.as_slice(),
            };
            for name in names {
                operands.push(
                    values
                        .get(name)
                        .ok_or_else(|| format!("unknown operand {name}"))?,
                );
            }
        }
        let target = step.target.as_str();
        let value = match step.op.as_str() {
            "placeholder" if operands.is_empty() => {
                provided.next().ok_or("too many placeholders")?.clone()
            }
            "call_module" => {
                let (kind, args, params) = modules
                    .get(target)
                    .ok_or_else(|| format!("unknown layer {target}"))?;
                run(kind, args, params, &operands, dropout_mean)
                    .map_err(|e| format!("{target} ({kind}): {e}"))?
            }
            "call_function" | "call_method" => run(
                target,
                &step.kwargs,
                &Parameters::new(),
                &operands,
                dropout_mean,
            )
            .map_err(|e| format!("{target}: {e}"))?,
            "output" if !operands.is_empty() => {
                operands
                    .iter()
                    .try_fold(MAX_VALUES, |budget, a| budget.checked_sub(a.data.len()))
                    .ok_or("network outputs exceed array limit")?;
                output = Some(operands.into_iter().cloned().collect());
                continue;
            }
            _ => return Err(format!("unsupported operation {} {target}", step.op)),
        };
        remaining = remaining
            .checked_sub(value.data.len())
            .ok_or("network exceeds array limit")?;
        values.insert(step.name, value);
    }
    if provided.next().is_some() {
        return Err("missing placeholders".into());
    }
    output.ok_or_else(|| "missing network output".into())
}

/// Apply a single layer using local parameter names such as weight and bias.
pub fn apply_layer(
    kind: &str,
    args: &serde_json::Value,
    arrays: &BTreeMap<String, Array>,
    input: &Array,
) -> Result<Array, String> {
    input.validate()?;
    for a in arrays.values() {
        a.validate()?;
    }
    let params = arrays.iter().map(|(k, v)| (k.as_str(), v)).collect();
    let args = serde_norway::to_value(args)
        .and_then(serde_norway::from_value)
        .map_err(|e| format!("layer arguments: {e}"))?;
    run(kind, &args, &params, &[input], false)
}

fn option<T: serde::de::DeserializeOwned>(
    args: &Args,
    name: &str,
    default: T,
) -> Result<T, String> {
    match args.get(name) {
        None => Ok(default),
        Some(v) => serde_norway::from_value(v.clone()).map_err(|e| format!("invalid {name}: {e}")),
    }
}

fn axis(dim: i64, rank: usize) -> Result<usize, String> {
    let d = if dim < 0 { rank as i64 + dim } else { dim };
    if d < 0 || d >= rank as i64 {
        return Err(format!("axis {dim} outside rank {rank}"));
    }
    Ok(d as usize)
}

fn run(
    kind: &str,
    args: &Args,
    params: &Parameters,
    inputs: &[&Array],
    dropout_mean: bool,
) -> Result<Array, String> {
    if kind == "cat" {
        return cat(inputs, option(args, "dim", 0)?);
    }
    if kind == "Bilinear" {
        let [x, y] = inputs else {
            return Err("expected two operands".into());
        };
        return dense(args, params, x, Some(y));
    }
    let &[x] = inputs else {
        return Err("expected one operand".into());
    };
    match kind {
        "Linear" => dense(args, params, x, None),
        "Flatten" | "flatten" => {
            if x.shape.is_empty() {
                return Ok(Array {
                    shape: vec![1],
                    data: x.data.clone(),
                });
            }
            let start = axis(option(args, "start_dim", 1)?, x.shape.len())?;
            let end = axis(option(args, "end_dim", -1)?, x.shape.len())?;
            if start > end {
                return Err("flatten start_dim exceeds end_dim".into());
            }
            let mut out = x.clone();
            out.shape
                .splice(start..=end, [size(&x.shape[start..=end])?]);
            Ok(out)
        }
        k if k.starts_with("Conv") || k.contains("Pool") => super::spatial::spatial(
            k,
            args,
            x,
            params.get("weight").copied(),
            params.get("bias").copied(),
        ),
        k if k.contains("Norm") => normalization::normalize(k, args, params, x),
        _ => activation::apply(kind, args, x, dropout_mean),
    }
}

fn cat(inputs: &[&Array], dim: i64) -> Result<Array, String> {
    let first = inputs.first().ok_or("cat requires inputs")?;
    let mut shape = first.shape.clone();
    let d = axis(dim, shape.len())?;
    let rows = size(&shape[..d])?;
    shape[d] = 0;
    for x in inputs {
        if x.shape.len() != shape.len()
            || x.shape[..d] != shape[..d]
            || x.shape[d + 1..] != shape[d + 1..]
        {
            return Err("incompatible shapes for cat".into());
        }
        shape[d] = shape[d]
            .checked_add(x.shape[d])
            .ok_or("cat dimension overflow")?;
    }
    let n = size(&shape)?;
    if n > MAX_VALUES {
        return Err("cat exceeds array limit".into());
    }
    let mut data = Vec::with_capacity(n);
    for row in 0..rows {
        for x in inputs {
            let width = x.data.len() / rows;
            data.extend_from_slice(&x.data[row * width..(row + 1) * width]);
        }
    }
    Ok(Array { shape, data })
}

fn dense(args: &Args, params: &Parameters, x: &Array, y: Option<&Array>) -> Result<Array, String> {
    let w = params.get("weight").ok_or("missing weight")?;
    let (&nx, batch) = x.shape.split_last().ok_or("expected vector input")?;
    let mut expected = vec![option(
        args,
        "out_features",
        w.shape.first().copied().unwrap_or(0),
    )?];
    if let Some(y) = y {
        let (&ny, by) = y.shape.split_last().ok_or("expected vector input")?;
        if batch != by {
            return Err("Bilinear batch shape mismatch".into());
        }
        expected.extend([
            option(args, "in1_features", nx)?,
            option(args, "in2_features", ny)?,
        ]);
        if expected[1..] != [nx, ny] {
            return Err("Bilinear input shape mismatch".into());
        }
    } else {
        expected.push(option(args, "in_features", nx)?);
        if expected[1] != nx {
            return Err("Linear input shape mismatch".into());
        }
    }
    let rows = expected[0];
    if w.shape != expected {
        return Err(format!("expected weight {expected:?}, got {:?}", w.shape));
    }
    let bias = params.get("bias");
    if bias.is_some_and(|b| b.shape != [rows]) || option(args, "bias", true)? != bias.is_some() {
        return Err("missing or incompatible bias".into());
    }
    let mut shape = batch.to_vec();
    shape.push(rows);
    let count = size(&shape)?;
    if count > MAX_VALUES {
        return Err("dense output exceeds array limit".into());
    }
    let mut data = Vec::with_capacity(count);
    for (sample, features) in x.data.chunks_exact(nx).enumerate() {
        for (r, weights) in w.data.chunks_exact(w.data.len() / rows).enumerate() {
            let v = if let Some(y) = y {
                let ny = expected[2];
                let other = &y.data[sample * ny..(sample + 1) * ny];
                features
                    .iter()
                    .zip(weights.chunks_exact(ny))
                    .map(|(v, row)| v * super::evaluate::dot(row, other))
                    .sum()
            } else {
                super::evaluate::dot(features, weights)
            };
            data.push(v + bias.map_or(0., |b| b.data[r]));
        }
    }
    Ok(Array { shape, data })
}
