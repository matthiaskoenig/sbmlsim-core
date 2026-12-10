//! The global sensitivity indices of outputs to the parameters (`plot_indices` of the
//! sensitivity plots of sbmlsim).

use sbmlsim_plot::{Anchor, ElementKind, Errors, Style};

use crate::Built;
use crate::build::{
    NOTE_COLOR, S1_COLOR, ST_COLOR, category_axis, element, figure, grid_of, labelled, plot,
    right_legend, text, title_of, widest,
};
use crate::input::Sensitivity;
use crate::runs::empty;

/// The width of a bar, half of the room of a parameter.
const BAR: f64 = 0.4;

/// The first order (S1) and the total order (ST) index of every parameter as a pair of
/// horizontal bars with their confidence intervals, a row per parameter (whose names, long ids
/// of PEtab, read without a rotation) and a panel per output; a parameter without indices is
/// `n/a`.
pub fn sensitivity(s: &Sensitivity) -> Built {
    let n = s.parameters.len();
    for o in &s.outputs {
        for (name, len) in [
            ("S1", o.first.len()),
            ("ST", o.total.len()),
            ("S1_conf", o.first_conf.as_ref().map_or(n, Vec::len)),
            ("ST_conf", o.total_conf.as_ref().map_or(n, Vec::len)),
        ] {
            if len != n {
                return Err(format!(
                    "{n} parameters and {len} values of {name} of '{}'",
                    o.name
                ));
            }
        }
    }
    let label = match s.method.as_deref() {
        Some("sobol") => "Sobol index",
        Some("fast") => "FAST index",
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
        let mut y = category_axis(None, s.parameters.clone());
        y.reverse = true;
        // the names of the parameters left of the first panel of a row
        y.ticks_visible = k % columns as usize == 0;
        let mut x = crate::build::axis(Some(label));
        x.grid = true;
        // the ends of the bars and of their error bars, each series with its own intervals
        let mut ends: Vec<f64> = Vec::new();
        for (values, conf) in [(&o.first, &o.first_conf), (&o.total, &o.total_conf)] {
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
        let top = ends.iter().copied().fold(0.0, f64::max);
        let bottom = ends.iter().copied().fold(0.0, f64::min);
        x.min = Some(if bottom < 0.0 { bottom * 1.05 } else { 0.0 });
        x.max = Some(if top <= 1.0 { 1.0 } else { top * 1.05 });
        let mut p = plot(
            &format!("sensitivity_{k}"),
            (k / columns as usize) as u32,
            (k % columns as usize) as u32,
            x,
            y,
        );
        p.title = Some(o.name.clone());
        for (offset, key, color, values, conf) in [
            (-BAR / 2.0, "S1", S1_COLOR, &o.first, &o.first_conf),
            (BAR / 2.0, "ST", ST_COLOR, &o.total, &o.total_conf),
        ] {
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
                    base: None,
                    edge_color: None,
                    edge_width: None,
                },
            );
            b.style = Style {
                color: Some(color.to_owned()),
                ..Style::default()
            };
            let text = if key == "S1" {
                "first order S1"
            } else {
                "total order ST"
            };
            p.elements.push(labelled(b, text, key));
        }
        for i in 0..n {
            if !o.first[i].is_finite() && !o.total[i].is_finite() {
                p.elements.push(text(
                    format!("na_{k}_{i}"),
                    0.02 * if top > 1.0 { top } else { 1.0 },
                    i as f64,
                    "n/a",
                    Anchor::Start,
                    NOTE_COLOR,
                ));
            }
        }
        f.plots.push(p);
    }
    f.legends = Some(vec![right_legend(
        vec!["S1".to_owned(), "ST".to_owned()],
        None,
    )]);
    Ok(f)
}
