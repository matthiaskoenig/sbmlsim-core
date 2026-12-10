//! The global sensitivity indices of outputs to the parameters (`plot_indices` of the
//! sensitivity plots of sbmlsim).

use sbmlsim_plot::{Anchor, ElementKind, Errors, Style};

use crate::Built;
use crate::build::{
    BLACK, NOTE_COLOR, S1_COLOR, ST_COLOR, category_axis, element, figure, grid_of, labelled, plot,
    right_legend, text, title_of, used_groups, widest,
};
use crate::input::{Sensitivity, SensitivityOutput};
use crate::runs::{empty, note};

/// The width of a bar, half of the room of a parameter.
const BAR: f64 = 0.4;

/// The note of an output whose indices are all zero, which the estimators give for an output
/// whose values are the same at every sample.
const NO_VARIANCE: &str = "The output does not vary\nover the samples";

/// One of the two bars of a parameter: its key, its label, its colour, its values and the half
/// widths of their confidence intervals.
type Series<'a> = (
    &'static str,
    &'static str,
    &'static str,
    &'a Vec<f64>,
    &'a Option<Vec<f64>>,
);

/// The global sensitivity of every output to the parameters as a pair of horizontal bars per
/// parameter with their confidence intervals, a row per parameter (whose names, long ids of
/// PEtab, read without a rotation) and a panel per output: the first order (S1) and the total
/// order (ST) index of Sobol and FAST, or the mean of the absolute elementary effects (`mu*`)
/// and their standard deviation (`sigma`) of Morris. A parameter without indices is `n/a`, and
/// an output whose indices are all zero does not vary over the samples, which its panel says.
pub fn sensitivity(s: &Sensitivity) -> Built {
    let morris = s.method.as_deref() == Some("morris");
    let n = s.parameters.len();
    for o in &s.outputs {
        for (key, _, _, values, conf) in series(o, morris) {
            for (name, len) in [
                (key.to_owned(), values.len()),
                (format!("{key}_conf"), conf.as_ref().map_or(n, Vec::len)),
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
        let mut x = crate::build::axis(Some(label));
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
        [
            ("S1", "first order S1", S1_COLOR, &o.first, &o.first_conf),
            ("ST", "total order ST", ST_COLOR, &o.total, &o.total_conf),
        ]
    }
}
