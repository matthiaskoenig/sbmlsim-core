use super::{Args, Array, axis, option, size};
use crate::Activation;

fn softplus(v: f64) -> f64 {
    v.max(0.) + (-v.abs()).exp().ln_1p()
}

fn softmax(x: &Array, dim: i64, log: bool) -> Result<Array, String> {
    let d = axis(dim, x.shape.len())?;
    let stride = size(&x.shape[d + 1..])?;
    let mut out = x.clone();
    for block in out.data.chunks_exact_mut(x.shape[d] * stride) {
        for j in 0..stride {
            let entries = &mut block[j..];
            let max = entries
                .iter()
                .step_by(stride)
                .copied()
                .fold(f64::NEG_INFINITY, f64::max);
            let sum = entries
                .iter()
                .step_by(stride)
                .map(|v| (v - max).exp())
                .sum::<f64>();
            for v in entries.iter_mut().step_by(stride) {
                *v = if log {
                    *v - max - sum.ln()
                } else {
                    (*v - max).exp() / sum
                };
            }
        }
    }
    Ok(out)
}

pub(super) fn apply(
    kind: &str,
    args: &Args,
    x: &Array,
    dropout_mean: bool,
) -> Result<Array, String> {
    if matches!(kind, "softmax" | "log_softmax") {
        return softmax(x, option(args, "dim", -1)?, kind == "log_softmax");
    }
    let mut out = x.clone();
    let mut map = |f: &dyn Fn(f64) -> f64| {
        for v in &mut out.data {
            *v = f(*v);
        }
    };
    const ALPHA: f64 = 1.673_263_242_354_377_2;
    const SCALE: f64 = 1.050_700_987_355_480_5;
    match kind {
        "Dropout"
        | "Dropout1d"
        | "Dropout2d"
        | "Dropout3d"
        | "AlphaDropout"
        | "FeatureAlphaDropout" => {
            let p = option(args, "p", 0.5f64)?;
            if !(0. ..=1.).contains(&p) {
                return Err("invalid dropout probability".into());
            }
            if dropout_mean && p == 1. {
                map(&|_| 0.);
            } else if dropout_mean && kind.ends_with("AlphaDropout") {
                // Inverted dropout cancels in expectation. Alpha dropout also
                // shifts and rescales to preserve the SELU fixed point.
                let gain = ((1. - p) / (1. + p * (SCALE * ALPHA).powi(2))).sqrt();
                map(&|v| gain * v);
            }
        }
        "tanh" => map(&f64::tanh),
        "relu" => map(&|v| if v < 0. { 0. } else { v }),
        "relu6" => map(&|v| Activation::Clamp { min: 0., max: 6. }.apply(v)),
        "hardtanh" => {
            let lo = option(args, "min_val", -1f64)?;
            let hi = option(args, "max_val", 1f64)?;
            if !lo.is_finite() || !hi.is_finite() || lo > hi {
                return Err("invalid hardtanh bounds".into());
            }
            map(&|v| Activation::Clamp { min: lo, max: hi }.apply(v));
        }
        "hardswish" => map(&|v| Activation::HardSwish.apply(v)),
        "hardsigmoid" => map(&|v| Activation::HardSigmoid.apply(v)),
        "selu" => map(&|v| SCALE * if v > 0. { v } else { ALPHA * v.exp_m1() }),
        "leaky_relu" => {
            let slope = option(args, "negative_slope", 0.01)?;
            map(&|v| {
                Activation::LeakyRelu {
                    negative_slope: slope,
                }
                .apply(v)
            });
        }
        "gelu" => match args
            .get("approximate")
            .and_then(|v| v.as_str())
            .unwrap_or("none")
        {
            "none" => map(&|v| 0.5 * v * libm::erfc(-v * std::f64::consts::FRAC_1_SQRT_2)),
            "tanh" => map(&|v| {
                0.5 * v
                    * (1.
                        + (std::f64::consts::FRAC_2_PI.sqrt() * (v + 0.044715 * v.powi(3))).tanh())
            }),
            _ => return Err("invalid GELU approximation".into()),
        },
        "log_sigmoid" | "logsigmoid" => map(&|v| -softplus(-v)),
        "tanhshrink" => map(&|v| Activation::Tanhshrink.apply(v)),
        "softsign" => map(&|v| Activation::Softsign.apply(v)),
        "softplus" => {
            let beta = option(args, "beta", 1f64)?;
            let threshold = option(args, "threshold", 20f64)?;
            if beta <= 0. {
                return Err("expected positive softplus beta".into());
            }
            map(&|v| {
                if v * beta > threshold {
                    v
                } else {
                    softplus(beta * v) / beta
                }
            });
        }
        "sigmoid" => map(&|v| Activation::Sigmoid.apply(v)),
        "silu" => map(&|v| Activation::Silu.apply(v)),
        "mish" => map(&|v| v * softplus(v).tanh()),
        "elu" | "celu" => {
            let alpha = option(args, "alpha", 1f64)?;
            let scale = if kind == "celu" { alpha } else { 1. };
            if scale == 0. {
                return Err("CELU alpha cannot be zero".into());
            }
            map(&|v| {
                if v >= 0. {
                    v
                } else {
                    alpha * (v / scale).exp_m1()
                }
            });
        }
        _ => return Err(format!("unsupported operation {kind}")),
    }
    Ok(out)
}
