use super::{Args, Array, Parameters, Value, option, size};

/// Each value belongs to a statistics group and an affine parameter index.
/// BatchNorm groups by channel, InstanceNorm by sample and channel, and
/// LayerNorm by the outer dimensions before normalized_shape.
pub(super) fn normalize(
    kind: &str,
    args: &Args,
    params: &Parameters,
    x: &Array,
) -> Result<Array, String> {
    let eps = option(args, "eps", 1e-5f64)?;
    if eps < 0. || !eps.is_finite() {
        return Err("invalid normalization eps".into());
    }
    let rank = x.shape.len();
    let layer = kind == "LayerNorm";
    let batch = kind.starts_with("BatchNorm");
    let (param_shape, block, groups) = if layer {
        let shape = match args.get("normalized_shape") {
            Some(Value::Number(_)) => vec![option(args, "normalized_shape", 0usize)?],
            _ => option(args, "normalized_shape", Vec::<usize>::new())?,
        };
        if shape.is_empty() || !x.shape.ends_with(&shape) {
            return Err(format!(
                "expected normalized_shape {shape:?}, got {:?}",
                x.shape
            ));
        }
        let block = size(&shape)?;
        (shape, block, x.data.len() / block)
    } else {
        let n = match kind {
            "BatchNorm1d" | "InstanceNorm1d" => 1,
            "BatchNorm2d" | "InstanceNorm2d" => 2,
            "BatchNorm3d" | "InstanceNorm3d" => 3,
            _ => return Err(format!("unsupported normalization {kind}")),
        };
        if rank != n + 2 && !(rank == n + 1 && (!batch || n == 1)) {
            return Err(format!("{kind}: unexpected input rank {rank}"));
        }
        let d = if batch { 1 } else { rank - n - 1 };
        let channels = x.shape[d];
        let expected = option(args, "num_features", channels)?;
        if channels != expected {
            return Err(format!("expected {expected} channels, got {channels}"));
        }
        let block = size(&x.shape[d + 1..])?;
        (
            vec![channels],
            block,
            if batch {
                channels
            } else {
                x.data.len() / block
            },
        )
    };
    let get = |key: &str| -> Result<Option<&[f64]>, String> {
        match params.get(key) {
            Some(a) if a.shape != param_shape => Err(format!(
                "{key} has shape {:?}, expected {param_shape:?}",
                a.shape
            )),
            Some(a) => Ok(Some(&a.data)),
            None => Ok(None),
        }
    };
    let weight = get("weight")?;
    let bias = get("bias")?;
    let running_mean = get("running_mean")?;
    let running_var = get("running_var")?;
    if running_mean.is_some() != running_var.is_some() || (layer && running_mean.is_some()) {
        return Err(
            "running_mean and running_var must be supplied together for BatchNorm or InstanceNorm"
                .into(),
        );
    }
    let channels = param_shape[0];
    let group = |i: usize| (i / block) % groups;
    let mut mean = vec![0.; groups];
    let mut variance = vec![0.; groups];
    if let (Some(m), Some(v)) = (running_mean, running_var) {
        for g in 0..groups {
            mean[g] = m[g % channels];
            variance[g] = v[g % channels];
        }
    } else {
        let n = x.data.len() / groups;
        if !layer && n == 1 {
            return Err("without running statistics need more than one value per channel".into());
        }
        for (i, &v) in x.data.iter().enumerate() {
            mean[group(i)] += v;
        }
        for m in &mut mean {
            *m /= n as f64;
        }
        for (i, &v) in x.data.iter().enumerate() {
            let g = group(i);
            variance[g] += (v - mean[g]).powi(2);
        }
        for v in &mut variance {
            *v /= n as f64;
        }
    }
    for v in &mut variance {
        *v = (*v + eps).sqrt();
    }
    let mut out = x.clone();
    for (i, v) in out.data.iter_mut().enumerate() {
        let g = group(i);
        let k = if layer { i % block } else { g % channels };
        *v = (*v - mean[g]) / variance[g] * weight.map_or(1., |w| w[k]) + bias.map_or(0., |b| b[k]);
    }
    Ok(out)
}
