//! The global sensitivity indices of outputs to the parameters (`plot_indices` of the
//! sensitivity plots of sbmlsim).

use sbmlsim_plot::{Anchor, ElementKind, Errors, FontWeight, Style};

use crate::Built;
use crate::build::{
    BLACK, NOTE_COLOR, S1_COLOR, ST_COLOR, axis, below, category_axis, element, figure, format_g,
    grid_of, label_rotation, labelled, plot, right_legend, text, title_of, used_groups, widest,
};
use crate::input::{Sensitivity, SensitivityOutput};
use crate::matrix::{
    cell_size, cell_texts, colorbar, fit_panels, heatmap, scale as matrix_scale, two_decimals,
};
use crate::runs::{empty, note};

/// The share of `blues` an index of 0 takes in a matrix, so the disc of a small index stays
/// visible on the background.
const SEQUENTIAL_START: f64 = 0.15;

/// The font size of the title of a panel (`label` of the fonts of the spec).
const PLOT_TITLE: f64 = 13.0;

/// The width of a bar, half of the room of a parameter.
const BAR: f64 = 0.4;

/// The note of an output whose indices are all zero, which the estimators give for an output
/// whose values are the same at every sample.
const NO_VARIANCE: &str = "The output does not vary\nover the samples";

/// One of the two bars of a parameter: its key, its label, its colour, its values and the
/// half widths of their error bars.
type Series<'a> = (
    &'static str,
    &'static str,
    &'static str,
    &'a Vec<f64>,
    &'a Option<Vec<f64>>,
);

/// The global sensitivity of every output to the parameters as a pair of horizontal bars per
/// parameter with their bootstrap standard deviations or confidence intervals. Each parameter
/// has a row with a horizontal label, and each output has a panel with the first order (S1) and total
/// order (ST) index of Sobol and FAST, or the mean of the absolute elementary effects (`mu*`)
/// and their standard deviation (`sigma`) of Morris. A parameter without indices is `n/a`, and
/// an output whose indices are all zero does not vary over the samples, which its panel says.
pub fn sensitivity(s: &Sensitivity) -> Built {
    let morris = s.method.as_deref() == Some("morris");
    let n = s.parameters.len();
    check(s, morris)?;
    let label = match s.method.as_deref() {
        Some("sobol") => "Sobol index",
        Some("fast") => "FAST index",
        Some("morris") => "Elementary effect (\u{3bc}* and \u{3c3})",
        _ => "Sensitivity index",
    };
    let panels = s.outputs.len();
    let (rows, columns) = grid_of(panels, 3);
    let labels = widest(&s.parameters);
    let panel_width = 300.0;
    let panel_height = 90.0 + 34.0 * n.max(1) as f64;
    let title = title_of(&s.title, "");
    let mut f = figure(
        panel_width * columns as f64 + labels,
        panel_height * rows as f64 + if title.is_some() { 30.0 } else { 0.0 },
        rows,
        columns,
    );
    f.grid.wspace = 0.15;
    f.title = title;
    if panels == 0 {
        let mut p = plot(
            "sensitivity_0",
            0,
            0,
            crate::build::axis(Some(label)),
            crate::build::axis(None),
        );
        empty(&mut p, "note", "no outputs");
        f.plots.push(p);
        return Ok(f);
    }
    let positions: Vec<f64> = (0..n).map(|k| k as f64).collect();
    for (k, o) in s.outputs.iter().enumerate() {
        let pair = series(o, morris);
        let mut y = category_axis(None, s.parameters.clone());
        y.reverse = true;
        // the names of the parameters left of the first panel of a row
        y.ticks_visible = k % columns as usize == 0;
        let axis_label = if !morris && o.first_sd.is_some() && o.total_sd.is_some() {
            "Sobol index (±1 bootstrap SD)"
        } else {
            label
        };
        let mut x = crate::build::axis(Some(axis_label));
        x.grid = true;
        // the ends of the bars and of their error bars, each series with its own intervals
        let mut ends: Vec<f64> = Vec::new();
        for (_, _, _, values, conf) in pair {
            for (i, v) in values.iter().enumerate() {
                let c = conf
                    .as_ref()
                    .and_then(|c| c.get(i))
                    .copied()
                    .filter(|c| c.is_finite())
                    .unwrap_or(0.0);
                ends.extend([v - c, v + c]);
            }
        }
        ends.retain(|v| v.is_finite());
        // the estimators give indices of zero to an output of the same value at every sample
        let constant = !ends.is_empty() && ends.iter().all(|v| *v == 0.0);
        let top = ends.iter().copied().fold(0.0, f64::max);
        let bottom = ends.iter().copied().fold(0.0, f64::min);
        // the indices of Sobol and FAST are fractions of the variance, the effects of Morris
        // have the units of the output
        let unit = if morris { 0.0 } else { 1.0 };
        let reach = if top > unit && !constant { top } else { 1.0 };
        x.min = Some(if bottom < 0.0 { bottom * 1.05 } else { 0.0 });
        x.max = Some(if top > unit && !constant {
            top * 1.05
        } else {
            1.0
        });
        let mut p = plot(
            &format!("sensitivity_{k}"),
            (k / columns as usize) as u32,
            (k % columns as usize) as u32,
            x,
            y,
        );
        p.title = Some(o.name.clone());
        if constant {
            // the axis keeps its ticks, so the panel lines up with the ones beside it
            p.x.grid = false;
            p.elements.push(note(&format!("constant_{k}"), NO_VARIANCE));
            f.plots.push(p);
            continue;
        }
        for (offset, (key, text, color, values, conf)) in
            [-BAR / 2.0, BAR / 2.0].into_iter().zip(pair)
        {
            let mut b = element(
                format!("{key}_{k}"),
                ElementKind::Bar {
                    x: positions.iter().map(|x| x + offset).collect(),
                    height: values.clone(),
                    err: conf.clone().map(Errors::Symmetric),
                    horizontal: true,
                    width: Some(BAR),
                    error_cap: 3.0,
                    error_width: None,
                    // black, as matplotlib draws them, which a dark page recolours
                    error_color: conf.as_ref().map(|_| BLACK.to_owned()),
                    base: None,
                    edge_color: None,
                    edge_width: None,
                },
            );
            b.style = Style {
                color: Some(color.to_owned()),
                ..Style::default()
            };
            p.elements.push(labelled(b, text, key));
        }
        let [(_, _, _, a, _), (_, _, _, b, _)] = pair;
        for i in 0..n {
            if !a[i].is_finite() && !b[i].is_finite() {
                p.elements.push(text(
                    format!("na_{k}_{i}"),
                    0.02 * reach,
                    i as f64,
                    "n/a",
                    Anchor::Start,
                    NOTE_COLOR,
                ));
            }
        }
        f.plots.push(p);
    }
    let keys = series(&s.outputs[0], morris).map(|(key, ..)| key.to_owned());
    let groups = used_groups(&f.plots, &keys);
    if !groups.is_empty() {
        f.legends = Some(vec![right_legend(groups, None)]);
    }
    Ok(f)
}

/// The global sensitivity of the outputs to the parameters as two matrices side by side, the
/// first order (S1) and the total order (ST) index of Sobol and FAST, or `mu*` and `sigma` of
/// Morris: a row per parameter and a column per output, a disc per cell in a light grid whose
/// area and colour (`blues`) are the index on one scale of both matrices from 0 to the largest
/// index rounded up to 1, 2 or 5 times a power of ten (at most 1, since an index is a share of
/// the variance of its output), with its value in the cell while a cell is at least 28 pixels
/// wide. The effects of Morris have the units of their output, so their discs are the effect
/// relative to the largest of its output and matrix, and the cells give the effects
/// themselves. A parameter without an index of an output (`null`, which an estimator gives
/// where it has no estimate) is a grey cell marked `n/a`, as `n/a` of the bars.
pub fn sensitivity_matrix(s: &Sensitivity) -> Built {
    let morris = s.method.as_deref() == Some("morris");
    let n = s.parameters.len();
    check(s, morris)?;
    let m = s.outputs.len();
    let outputs: Vec<String> = s.outputs.iter().map(|o| o.name.clone()).collect();
    let cell = cell_size(n.max(2 * m));
    let rotation = label_rotation(&outputs, cell, 120.0);
    let labels = widest(&s.parameters);
    let title = title_of(&s.title, "");
    let label = match s.method.as_deref() {
        Some("sobol") => "Sobol index",
        Some("fast") => "FAST index",
        Some("morris") => "Effect relative to the\nlargest of the output",
        _ => "Sensitivity index",
    };
    let width = 2.0 * cell * m.max(1) as f64 + labels + 230.0;
    let height = cell * n.max(1) as f64
        + below(&outputs, rotation)
        + 100.0
        + if title.is_some() { 30.0 } else { 0.0 };
    let mut f = figure(width, height, 1, 2);
    f.grid.wspace = 0.1;
    f.title = title;
    if n == 0 || m == 0 {
        let mut p = plot("sensitivity_0", 0, 0, axis(None), axis(None));
        empty(
            &mut p,
            "note",
            if m == 0 {
                "no outputs"
            } else {
                "no parameters"
            },
        );
        f.grid.columns = 1;
        f.plots.push(p);
        return Ok(f);
    }
    // the labels of the indices over the matrices where both fit, else their symbols
    let labelled = series(&s.outputs[0], morris).iter().all(|(_, text, ..)| {
        sbmlsim_plot::text_width_weighted(&capitalized(text), PLOT_TITLE, FontWeight::Bold)
            <= cell * m as f64
    });
    let mut matrices = Vec::new();
    for (k, (key, text, ..)) in series(&s.outputs[0], morris).into_iter().enumerate() {
        // a row per parameter, a column per output
        let raw: Vec<Vec<f64>> = (0..n)
            .map(|i| {
                s.outputs
                    .iter()
                    .map(|o| series(o, morris)[k].3[i])
                    .collect()
            })
            .collect();
        let (values, texts) = if morris {
            // each effect relative to the largest of its output, the effect in the cell
            let largest: Vec<f64> = (0..m)
                .map(|j| {
                    raw.iter()
                        .map(|row| row[j])
                        .filter(|v| v.is_finite())
                        .fold(0.0, f64::max)
                })
                .collect();
            let values = raw
                .iter()
                .map(|row| {
                    row.iter()
                        .zip(&largest)
                        .map(|(v, l)| if *l > 0.0 { v / l } else { *v })
                        .collect()
                })
                .collect();
            (values, cell_texts(&raw, cell, effect_text))
        } else {
            let texts = cell_texts(&raw, cell, two_decimals);
            (raw, texts)
        };
        matrices.push((k, key, text, values, texts));
    }
    // one scale of both matrices, to the largest of their values
    let largest = matrices
        .iter()
        .flat_map(|(_, _, _, values, _)| values.iter().flatten())
        .copied()
        .filter(|v| v.is_finite())
        .fold(0.0, f64::max);
    let scale = matrix_scale("blues", (0.0, ceiling(largest)), None, SEQUENTIAL_START);
    for (k, key, text, values, texts) in matrices {
        let mut x = category_axis(None, outputs.clone());
        x.tick_rotation = rotation;
        let mut y = category_axis(None, s.parameters.clone());
        y.reverse = true;
        // the names of the parameters left of the first matrix
        y.ticks_visible = k == 0;
        let mut p = plot(&format!("sensitivity_{key}"), 0, k as u32, x, y);
        p.legend = false;
        // no equal aspect: a page which draws the figure at another size stretches the cells,
        // whose discs stay round, rather than widening the limits of an axis past the matrix
        p.title = Some(if labelled {
            capitalized(text)
        } else {
            symbol(key).to_owned()
        });
        p.elements.push(heatmap(
            key.to_owned(),
            (s.parameters.clone(), outputs.clone()),
            values,
            texts,
            scale.clone(),
        ));
        if k == 1 {
            p.colorbar = Some(colorbar(scale.clone(), label, Some(ticks(scale.high))));
        }
        f.plots.push(p);
    }
    fit_panels(&mut f, (m, n), 2);
    Ok(f)
}

/// The high end of the scale of the matrices of indices: the largest index rounded up to 1, 2
/// or 5 times a power of ten, at most 1 (an index is a share of the variance of its output; an
/// estimate above 1 takes the full disc) and at least 0.01, 1 for indices of none.
fn ceiling(largest: f64) -> f64 {
    if largest <= 0.0 {
        return 1.0;
    }
    [0.01, 0.02, 0.05, 0.1, 0.2, 0.5]
        .into_iter()
        .find(|c| largest <= *c * (1.0 + 1e-9))
        .unwrap_or(1.0)
}

/// The ticks of the colour bar of the matrices of indices from 0 to their `ceiling`: in steps
/// of a quarter of a ceiling of 2 times a power of ten, else of a fifth.
fn ticks(high: f64) -> Vec<f64> {
    let leading = high / 10f64.powi(libm::floor(libm::log10(high)) as i32);
    let steps = if (leading - 2.0).abs() < 1e-9 { 4 } else { 5 };
    (0..=steps)
        .map(|k| {
            // rounded to the digits of the step, so a tick is 0.6 rather than 0.6000000000000001
            let v = high * f64::from(k) / f64::from(steps);
            (v * 1e9).round() / 1e9
        })
        .collect()
}

/// An elementary effect of Morris in a cell: two significant digits, in full from 0.001 to
/// 99 999 (`2200`, `5.4`, `0.47`), else with an exponent.
fn effect_text(v: f64) -> String {
    let a = v.abs();
    if a == 0.0 || !(1e-3..1e5).contains(&a) {
        return format_g(v, 2);
    }
    let exponent = libm::floor(libm::log10(a)) as i32;
    if exponent >= 1 {
        let unit = 10f64.powi(exponent - 1);
        format!("{:.0}", (v / unit).round() * unit)
    } else {
        format!("{v:.*}", (1 - exponent) as usize)
    }
}

/// The symbol of an index by its key: `S1`, `ST`, `μ*` or `σ`.
fn symbol(key: &str) -> &str {
    match key {
        "mu_star" => "\u{3bc}*",
        "sigma" => "\u{3c3}",
        other => other,
    }
}

/// A text with its first letter in upper case.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().chain(chars).collect::<String>()
    })
}

/// The indices of every output, one per parameter, and their intervals.
fn check(s: &Sensitivity, morris: bool) -> Result<(), String> {
    let n = s.parameters.len();
    for o in &s.outputs {
        if !morris && o.first_sd.is_some() != o.total_sd.is_some() {
            return Err(format!(
                "S1_sd and ST_sd must be supplied together for '{}'",
                o.name
            ));
        }
        let suffix = if !morris && o.first_sd.is_some() {
            "sd"
        } else {
            "conf"
        };
        for (key, _, _, values, conf) in series(o, morris) {
            for (name, len) in [
                (key.to_owned(), values.len()),
                (format!("{key}_{suffix}"), conf.as_ref().map_or(n, Vec::len)),
            ] {
                if len != n {
                    return Err(format!(
                        "{n} parameters and {len} values of {name} of '{}'",
                        o.name
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The two bars of every parameter of an output.
fn series(o: &SensitivityOutput, morris: bool) -> [Series<'_>; 2] {
    if morris {
        [
            (
                "mu_star",
                "mean |effect| \u{3bc}*",
                S1_COLOR,
                &o.mu_star,
                &o.mu_star_conf,
            ),
            ("sigma", "std. deviation \u{3c3}", ST_COLOR, &o.sigma, &None),
        ]
    } else {
        let (first, total) = if o.first_sd.is_some() {
            (&o.first_sd, &o.total_sd)
        } else {
            (&o.first_conf, &o.total_conf)
        };
        [
            ("S1", "first order S1", S1_COLOR, &o.first, first),
            ("ST", "total order ST", ST_COLOR, &o.total, total),
        ]
    }
}
