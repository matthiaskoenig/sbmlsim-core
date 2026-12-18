//! Channel-first spatial layers. Missing depth and height are unit axes so
//! every kernel walks contiguous rows without materializing padded tensors.
use crate::{Array, MAX_VALUES};
use serde_norway::Value;
use std::collections::BTreeMap;

type Args = BTreeMap<String, Value>;

fn size(value: &Value, key: &str, minimum: usize) -> Result<usize, String> {
    value
        .as_u64()
        .filter(|&v| (minimum as u64..=MAX_VALUES as u64).contains(&v))
        .map(|v| v as usize)
        .ok_or_else(|| format!("invalid {key}: expected an integer in {minimum}..={MAX_VALUES}"))
}

fn axis_arg<'a>(
    args: &'a Args,
    key: &str,
    rank: usize,
    axis: usize,
) -> Result<Option<&'a Value>, String> {
    match args.get(key) {
        Some(Value::Sequence(values)) if values.len() == rank => Ok(Some(&values[axis])),
        Some(Value::Sequence(_)) => Err(format!("{key} needs {rank} entries")),
        value => Ok(value),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Padding {
    Zeros,
    Reflect,
    Circular,
    Replicate,
}

fn flag(args: &Args, key: &str, default: bool) -> Result<bool, String> {
    args.get(key).map_or(Ok(default), |v| {
        v.as_bool().ok_or_else(|| format!("expected boolean {key}"))
    })
}

fn volume(shape: &[usize]) -> Result<usize, String> {
    shape.iter().try_fold(1usize, |n, &d| {
        n.checked_mul(d)
            .filter(|v| (1..=MAX_VALUES).contains(v))
            .ok_or_else(|| format!("invalid or oversized spatial tensor {shape:?}"))
    })
}

#[derive(Clone, Copy)]
struct Axis {
    input: usize,
    output: usize,
    kernel: usize,
    stride: usize,
    dilation: usize,
    pad: i64,
    mode: Padding,
    adaptive: bool,
}

impl Axis {
    const UNIT: Self = Self {
        input: 1,
        output: 1,
        kernel: 1,
        stride: 1,
        dilation: 1,
        pad: 0,
        mode: Padding::Zeros,
        adaptive: false,
    };

    fn new(op: &str, args: &Args, rank: usize, axis: usize, input: usize) -> Result<Self, String> {
        let arg = |key: &str, default: Option<usize>, min| match axis_arg(args, key, rank, axis)? {
            None | Some(Value::Null) => default.ok_or_else(|| format!("missing {key}")),
            Some(value) => size(value, key, min),
        };
        if op.starts_with("Adaptive") {
            if args.get("output_size").is_none_or(Value::is_null) {
                return Err("missing output_size".into());
            }
            let output = arg("output_size", (rank > 1).then_some(input), 1)?;
            return Ok(Self {
                input,
                output,
                adaptive: true,
                ..Self::UNIT
            });
        }
        let pool = op.ends_with("Pool");
        let kernel = arg("kernel_size", None, 1)?;
        let stride = arg("stride", Some(if pool { kernel } else { 1 }), 1)?;
        let dilation =
            arg("dilation", Some(1), 1).map_err(|_| format!("{op}: dilation must be positive"))?;
        let mode = match args
            .get("padding_mode")
            .and_then(Value::as_str)
            .unwrap_or("zeros")
        {
            "zeros" => Padding::Zeros,
            "reflect" if op == "Conv" => Padding::Reflect,
            "circular" if op == "Conv" => Padding::Circular,
            "replicate" if op == "Conv" => Padding::Replicate,
            other => return Err(format!("invalid {op} padding_mode '{other}'")),
        };
        // Signed and wide even on wasm32, before checking the allocation.
        let extent = (kernel - 1) as i64 * dilation as i64 + 1;
        let (pad, total) = match args.get("padding").and_then(Value::as_str) {
            Some("valid") if op == "Conv" => (0, 0),
            Some("same") if op == "Conv" && stride == 1 => ((extent - 1) / 2, extent - 1),
            Some(mode) => {
                return Err(format!(
                    "invalid padding '{mode}' for {op} and stride {stride}"
                ));
            }
            None => {
                let p = match axis_arg(args, "padding", rank, axis)? {
                    None => 0,
                    Some(v) => v
                        .as_i64()
                        .filter(|v| v.unsigned_abs() <= MAX_VALUES as u64)
                        .ok_or("invalid padding")?,
                };
                if p < 0 && mode == Padding::Zeros {
                    return Err(format!("negative padding for {op}"));
                }
                (p, 2 * p)
            }
        };
        let largest = pad.max(total - pad);
        if mode == Padding::Reflect && largest >= input as i64 {
            return Err("reflect padding must be smaller than the input".into());
        }
        if mode == Padding::Circular && largest > input as i64 {
            return Err("circular padding may not exceed the input".into());
        }
        if pool && total > kernel as i64 {
            return Err("pool padding exceeds half the kernel_size".into());
        }
        let step = stride as i64;
        let width = input as i64;
        let output = if op == "ConvTranspose" {
            let extra = arg("output_padding", Some(0), 0)
                .map_err(|_| "invalid or negative output_padding")?;
            if extra >= stride.max(dilation) {
                return Err("output_padding must be smaller than stride or dilation".into());
            }
            (width - 1) * step - total + extent + extra as i64
        } else {
            let ceil = pool && flag(args, "ceil_mode", false)?;
            let numerator = width + total - extent + if ceil { step - 1 } else { 0 };
            let mut n = numerator.div_euclid(step) + 1;
            if ceil && n > 0 && (n - 1) * step >= width + pad {
                n -= 1;
            }
            n
        };
        if output < 1 || (op == "AvgPool" && rank == 3 && kernel > input) {
            return Err(format!("{op}: the kernel is larger than the input"));
        }
        if !(1..=MAX_VALUES as i64).contains(&output) || pad > MAX_VALUES as i64 {
            return Err(format!("invalid {op} output size {output}"));
        }
        Ok(Self {
            input,
            output: output as usize,
            kernel,
            stride,
            dilation,
            pad,
            mode,
            adaptive: false,
        })
    }

    // The transposed operator scatters along exactly the same edges
    // as the forward operator gathers, with source and destination swapped.
    fn window(self, index: usize) -> Window {
        if self.adaptive {
            let start = index as u64 * self.input as u64 / self.output as u64;
            let end = ((index + 1) as u64 * self.input as u64).div_ceil(self.output as u64);
            return Window {
                first: 0,
                len: (end - start) as usize,
                offset: start as i64,
                mode: Padding::Zeros,
                input: self.input as i64,
                step: 1,
                padded: (end - start) as usize,
            };
        }
        let origin = index as i64 * self.stride as i64 - self.pad;
        let boundary = |end: i64| {
            ((end - origin + self.dilation as i64 - 1).div_euclid(self.dilation as i64))
                .clamp(0, self.kernel as i64) as usize
        };
        if self.mode != Padding::Zeros {
            return Window {
                first: 0,
                len: self.kernel,
                offset: origin,
                step: self.dilation,
                padded: self.kernel,
                mode: self.mode,
                input: self.input as i64,
            };
        }
        let first = boundary(0);
        let len = boundary(self.input as i64) - first;
        Window {
            first,
            len,
            offset: origin + first as i64 * self.dilation as i64,
            mode: self.mode,
            input: self.input as i64,
            step: self.dilation,
            padded: boundary(self.input as i64 + self.pad),
        }
    }
}

#[derive(Clone, Copy)]
struct Window {
    first: usize,
    len: usize,
    offset: i64,
    mode: Padding,
    input: i64,
    step: usize,
    padded: usize,
}

impl Window {
    fn samples(self) -> impl Iterator<Item = (usize, usize)> {
        (0..self.len).map(move |i| {
            let at = self.offset + i as i64 * self.step as i64;
            // Reflect and circular padding are bounded by one input width.
            let index = match self.mode {
                Padding::Zeros => at,
                Padding::Replicate => at.clamp(0, self.input - 1),
                Padding::Circular => at.rem_euclid(self.input),
                Padding::Reflect if at >= self.input => 2 * self.input - 2 - at,
                Padding::Reflect => at.abs(),
            };
            (index as usize, self.first + i)
        })
    }
}

type Axes = [Axis; 3];

fn windows([z, y, x]: Axes, mut visit: impl FnMut(usize, [Window; 3])) {
    let mut index = 0;
    for d in 0..z.output {
        let depth = z.window(d);
        for h in 0..y.output {
            let height = y.window(h);
            for w in 0..x.output {
                visit(index, [depth, height, x.window(w)]);
                index += 1;
            }
        }
    }
}

fn samples(
    [_, y, x]: Axes,
    [depth, height, width]: [Window; 3],
    mut visit: impl FnMut(usize, usize),
) {
    for (d, kd) in depth.samples() {
        for (h, kh) in height.samples() {
            let row = (d * y.input + h) * x.input;
            let kernel = (kd * y.kernel + kh) * x.kernel;
            for (w, kw) in width.samples() {
                visit(row + w, kernel + kw);
            }
        }
    }
}

fn convolve(
    mut axes: Axes,
    x: &Array,
    y: &mut Array,
    weight: &Array,
    bias: Option<&Array>,
    groups: usize,
    transposed: bool,
) {
    if transposed {
        for a in &mut axes {
            std::mem::swap(&mut a.input, &mut a.output);
        }
    }
    let input = axes.iter().map(|a| a.input).product::<usize>();
    let output = axes.iter().map(|a| a.output).product::<usize>();
    let kernel = axes.iter().map(|a| a.kernel).product::<usize>();
    let channels = weight.shape[1];
    let filters = weight.shape[0];
    let (src, dst) = if transposed {
        (filters * output, groups * channels * input)
    } else {
        (groups * channels * input, filters * output)
    };
    for (source, target) in x.data.chunks_exact(src).zip(y.data.chunks_exact_mut(dst)) {
        if let Some(b) = bias {
            for (plane, &value) in target.chunks_exact_mut(dst / b.data.len()).zip(&b.data) {
                plane.fill(value);
            }
        }
        for f in 0..filters {
            let group = f / (filters / groups);
            windows(axes, |position, window| {
                let j = f * output + position;
                let mut sum = 0.;
                for c in 0..channels {
                    let i = (group * channels + c) * input;
                    let k = (f * channels + c) * kernel;
                    samples(axes, window, |offset, tap| {
                        let w = weight.data[k + tap];
                        if transposed {
                            target[i + offset] += source[j] * w;
                        } else {
                            sum += source[i + offset] * w;
                        }
                    });
                }
                if !transposed {
                    target[j] += sum;
                }
            });
        }
    }
}

fn pool(op: &str, args: &Args, axes: Axes, x: &Array, y: &mut Array) -> Result<(), String> {
    if flag(args, "return_indices", false)? {
        return Err("pooling with return_indices is unsupported".into());
    }
    let include = flag(args, "count_include_pad", true)?;
    let divisor = match args.get("divisor_override") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_i64()
                .filter(|&n| n != 0)
                .ok_or("invalid divisor_override")? as f64,
        ),
    };
    let max = op.ends_with("MaxPool");
    let lp = op == "LPPool";
    let p = if lp {
        args.get("norm_type")
            .and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse::<f64>().ok()))
            .filter(|n| !n.is_nan() && *n != 0.)
            .ok_or("invalid norm_type")?
    } else {
        1.
    };
    let input = axes.iter().map(|a| a.input).product::<usize>();
    let output = axes.iter().map(|a| a.output).product::<usize>();
    let kernel = volume(&axes.map(|a| a.kernel))?;
    for (source, target) in x
        .data
        .chunks_exact(input)
        .zip(y.data.chunks_exact_mut(output))
    {
        windows(axes, |j, window| {
            let mut value = if max || p.is_infinite() {
                f64::NEG_INFINITY
            } else {
                0.
            };
            samples(axes, window, |i, _| {
                let v = source[i];
                if max {
                    value = value.max(v);
                } else if p.is_infinite() {
                    value = value.max(p.signum() * v.abs());
                } else if lp {
                    value += v.powf(p);
                } else {
                    value += v;
                }
            });
            let count = window
                .iter()
                .map(|w| if include { w.padded } else { w.len })
                .product::<usize>() as f64;
            target[j] = if max {
                value
            } else if p.is_infinite() {
                p.signum() * value
            } else if lp {
                (value * kernel as f64 / count).powf(1. / p)
            } else {
                value / divisor.unwrap_or(count)
            };
        });
    }
    Ok(())
}

/// Unit-stride convolution used by the compiled pre-initialization network.
pub(crate) fn conv2d(x: &Array, weight: &Array, bias: Option<&Array>) -> Result<Array, String> {
    let &[out, channels, h, w] = weight.shape.as_slice() else {
        return Err("Conv2d requires OIHW weights".into());
    };
    let args = Args::from([
        ("in_channels".into(), Value::from(channels)),
        ("out_channels".into(), Value::from(out)),
        (
            "kernel_size".into(),
            Value::Sequence(vec![Value::from(h), Value::from(w)]),
        ),
        ("bias".into(), Value::from(bias.is_some())),
    ]);
    spatial("Conv2d", &args, x, Some(weight), bias)
}

pub(crate) fn spatial(
    kind: &str,
    args: &Args,
    x: &Array,
    weight: Option<&Array>,
    bias: Option<&Array>,
) -> Result<Array, String> {
    let (op, rank) = [("1d", 1), ("2d", 2), ("3d", 3)]
        .into_iter()
        .find_map(|(suffix, n)| kind.strip_suffix(suffix).map(|op| (op, n)))
        .ok_or_else(|| format!("unsupported spatial layer {kind}"))?;
    if !(rank + 1..=rank + 2).contains(&x.shape.len()) || volume(&x.shape)? != x.data.len() {
        return Err(format!(
            "{kind}: invalid input shape {:?} with {} axes",
            x.shape,
            x.shape.len()
        ));
    }
    if kind == "AvgPool1d" && args.get("divisor_override").is_some_and(|v| !v.is_null()) {
        return Err("AvgPool1d has no divisor_override".into());
    }
    let channel = x.shape.len() - rank - 1;
    let input = x.shape[channel];
    let mut shape = x.shape.clone();
    let mut axes = [Axis::UNIT; 3];
    for i in 0..rank {
        let dim = channel + 1 + i;
        let axis = Axis::new(op, args, rank, i, x.shape[dim])?;
        axes[3 - rank + i] = axis;
        shape[dim] = axis.output;
    }
    let allocate = |shape: Vec<usize>| -> Result<Array, String> {
        Ok(Array {
            data: vec![0.; volume(&shape)?],
            shape,
        })
    };
    match op {
        "Conv" | "ConvTranspose" => {
            let transpose = op == "ConvTranspose";
            let channels = |key: &str| {
                size(
                    args.get(key).ok_or_else(|| format!("missing {key}"))?,
                    key,
                    1,
                )
            };
            let output = channels("out_channels")?;
            let groups = args.get("groups").map_or(Ok(1), |v| size(v, "groups", 1))?;
            let expected_input = channels("in_channels")?;
            if expected_input != input {
                return Err(format!(
                    "{kind}: expected {expected_input} channels, got {input}"
                ));
            }
            if !input.is_multiple_of(groups) {
                return Err("in_channels must be divisible by groups".into());
            }
            if !output.is_multiple_of(groups) {
                return Err("out_channels must be divisible by groups".into());
            }
            let w = weight.ok_or("missing convolution weight")?;
            let mut expected = if transpose {
                vec![input, output / groups]
            } else {
                vec![output, input / groups]
            };
            expected.extend(axes[3 - rank..].iter().map(|a| a.kernel));
            if w.shape != expected || volume(&w.shape)? != w.data.len() {
                return Err(format!(
                    "expected {kind} weight shape {expected:?}, got {:?}",
                    w.shape
                ));
            }
            if bias.is_some() != flag(args, "bias", true)?
                || bias.is_some_and(|b| b.shape != [output] || b.data.len() != output)
            {
                return Err(format!("invalid or missing {kind} bias"));
            }
            shape[channel] = output;
            let mut y = allocate(shape)?;
            convolve(axes, x, &mut y, w, bias, groups, transpose);
            Ok(y)
        }
        "MaxPool" | "AvgPool" | "LPPool" | "AdaptiveMaxPool" | "AdaptiveAvgPool" => {
            let mut y = allocate(shape)?;
            pool(op, args, axes, x, &mut y)?;
            Ok(y)
        }
        _ => Err(format!("unsupported spatial layer {kind}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn array(shape: &[usize], data: &[f64]) -> Array {
        Array {
            shape: shape.to_vec(),
            data: data.to_vec(),
        }
    }

    #[test]
    fn grouped_convolution_keeps_batches_and_channels_separate() {
        let args = serde_norway::from_str(
            "{in_channels: 2, out_channels: 2, groups: 2, kernel_size: [2], dilation: 2}",
        )
        .unwrap();
        let x = array(
            &[2, 2, 3],
            &[1., 2., 3., 4., 5., 6., 7., 8., 9., 10., 11., 12.],
        );
        let w = array(&[2, 1, 2], &[1., -1., 2., 3.]);
        let b = array(&[2], &[1., -1.]);
        assert_eq!(
            spatial("Conv1d", &args, &x, Some(&w), Some(&b)).unwrap(),
            array(&[2, 2, 1], &[-1., 25., -1., 55.])
        );
    }

    #[test]
    fn transpose_scatter_respects_stride_padding_and_bias() {
        let args=serde_norway::from_str("{in_channels: 1, out_channels: 1, kernel_size: [1, 3], stride: [1, 2], padding: [0, 1], output_padding: [0, 1]}").unwrap();
        let x = array(&[1, 1, 2], &[2., 3.]);
        let w = array(&[1, 1, 1, 3], &[1., 2., 4.]);
        let b = array(&[1], &[1.]);
        assert_eq!(
            spatial("ConvTranspose2d", &args, &x, Some(&w), Some(&b)).unwrap(),
            array(&[1, 1, 4], &[5., 12., 7., 13.])
        );
    }

    #[test]
    fn pooling_excludes_ceil_overhang_and_uses_overlapping_adaptive_bins() {
        let x = array(&[1, 1, 1, 4], &[-1., -2., -3., -4.]);
        let avg =
            serde_norway::from_str("{kernel_size: [1, 1, 3], stride: [1, 1, 2], ceil_mode: true}")
                .unwrap();
        assert_eq!(
            spatial("AvgPool3d", &avg, &x, None, None).unwrap(),
            array(&[1, 1, 1, 2], &[-2., -3.5])
        );
        let bins = serde_norway::from_str("{output_size: [1, 1, 3]}").unwrap();
        assert_eq!(
            spatial("AdaptiveMaxPool3d", &bins, &x, None, None).unwrap(),
            array(&[1, 1, 1, 3], &[-1., -2., -3.])
        );
        let lp = serde_norway::from_str("{kernel_size: [1, 1, 2], norm_type: 2}").unwrap();
        assert_eq!(
            spatial("LPPool3d", &lp, &x, None, None).unwrap(),
            array(&[1, 1, 1, 2], &[5f64.sqrt(), 5.])
        );
    }

    #[test]
    fn padding_remaps_edges_and_crops_other_axes() {
        let x = array(&[1, 3, 3], &[0., 0., 0., 1., 2., 3., 0., 0., 0.]);
        let w = array(&[1, 1, 1, 1], &[1.]);
        for (mode, expected) in [
            ("reflect", [2., 1., 2., 3., 2.]),
            ("circular", [3., 1., 2., 3., 1.]),
            ("replicate", [1., 1., 2., 3., 3.]),
        ] {
            let args=serde_norway::from_str(&format!("{{in_channels: 1, out_channels: 1, kernel_size: 1, bias: false, padding: [-1, 1], padding_mode: {mode}}}")).unwrap();
            assert_eq!(
                spatial("Conv2d", &args, &x, Some(&w), None).unwrap(),
                array(&[1, 1, 5], &expected)
            );
        }
    }

    #[test]
    fn infinite_lp_norms_compare_magnitudes() {
        let x = array(&[1, 4], &[-5., 3., -1., 2.]);
        for (norm, expected) in [("inf", [5., 2.]), ("-inf", [3., 1.])] {
            let args = serde_norway::from_str(&format!("{{kernel_size: 2, norm_type: '{norm}'}}"))
                .unwrap();
            assert_eq!(
                spatial("LPPool1d", &args, &x, None, None).unwrap(),
                array(&[1, 2], &expected)
            );
        }
    }

    #[test]
    fn rejects_invalid_windows_before_allocation() {
        let x = array(&[1, 1, 2], &[1., 2.]);
        for yaml in [
            "kernel_size: 0",
            "kernel_size: 3",
            "kernel_size: [1]",
            "kernel_size: 18446744073709551615",
        ] {
            let args = serde_norway::from_str(yaml).unwrap();
            assert!(spatial("AvgPool2d", &args, &x, None, None).is_err());
        }
        let args = serde_norway::from_str("output_size: [32000000, 32000000]").unwrap();
        assert!(spatial("AdaptiveMaxPool2d", &args, &x, None, None).is_err());
    }
}
