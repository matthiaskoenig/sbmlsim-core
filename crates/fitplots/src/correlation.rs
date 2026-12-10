//! The correlations of the estimated parameters as a heat map.

use sbmlsim_plot::{Aspect, ColorBar, ColorBarExtend, ColorBarPlacement, ColorScale, ElementKind};

use crate::Built;
use crate::build::{below, category_axis, element, figure, label_rotation, plot, title_of, widest};
use crate::runs::empty;

/// The size of a cell in pixels, and the most parameters whose cells carry their value.
const CELL: f64 = 44.0;
const MAX_TEXT: usize = 15;

/// The correlation matrix of the parameters: a cell per pair, from -1 (blue) over 0 (white) to
/// 1 (red) on `coolwarm`, with its value where there are at most 15 parameters; a correlation
/// which is not defined (`null`) is a grey cell without a value.
pub fn correlation(c: &Correlation) -> Built {
    let n = c.parameters.len();
    if c.matrix.len() != n || c.matrix.iter().any(|row| row.len() != n) {
        return Err(format!(
            "{n} parameters and a matrix of {} rows of {} values, not {n} by {n}",
            c.matrix.len(),
            c.matrix.first().map_or(0, Vec::len)
        ));
    }
    let cell = if n > 20 {
        (900.0 / n as f64).max(8.0)
    } else {
        CELL
    };
    let rotation = label_rotation(&c.parameters, cell, 120.0);
    let labels = widest(&c.parameters);
    let title = title_of(&c.title, "Parameter correlations");
    let side = cell * n.max(1) as f64;
    let width = side + labels + 190.0;
    let height =
        side + below(&c.parameters, rotation) + 90.0 + if title.is_some() { 30.0 } else { 0.0 };
    let mut x = category_axis(None, c.parameters.clone());
    x.tick_rotation = rotation;
    let mut y = category_axis(None, c.parameters.clone());
    y.reverse = true;
    let mut p = plot("correlation", 0, 0, x, y);
    p.legend = false;
    p.aspect = Some(Aspect::Equal);
    let scale = ColorScale {
        name: Some("coolwarm".parse().expect("a colour scale of the renderer")),
        stops: None,
        low: -1.0,
        high: 1.0,
        center: Some(0.0),
        log: false,
        gamma: None,
        start: 0.0,
        end: 1.0,
    };
    let text = (n <= MAX_TEXT).then(|| {
        c.matrix
            .iter()
            .map(|row| {
                row.iter()
                    .map(|v| {
                        if v.is_finite() {
                            format!("{v:.2}")
                        } else {
                            String::new()
                        }
                    })
                    .collect()
            })
            .collect()
    });
    if n == 0 {
        p.x = crate::build::axis(None);
        p.y = crate::build::axis(None);
        p.aspect = None;
        empty(&mut p, "note", "no parameters");
    } else {
        p.elements.push(element(
            "correlation".to_owned(),
            ElementKind::Heatmap {
                rows: c.parameters.clone(),
                columns: c.parameters.clone(),
                values: c.matrix.clone(),
                text,
                scale: scale.clone(),
                x_edges: None,
                y_edges: None,
            },
        ));
        p.colorbar = Some(ColorBar {
            scale,
            label: Some("Correlation".to_owned()),
            ticks: Some(vec![-1.0, -0.5, 0.0, 0.5, 1.0]),
            tick_labels: None,
            categorical: false,
            marks: None,
            placement: ColorBarPlacement::default(),
            loc: None,
            length: None,
            thickness: None,
            extend: ColorBarExtend::default(),
            rows: None,
            tick_side: None,
        });
    }
    let mut f = figure(width, height, 1, 1);
    f.title = title;
    f.plots.push(p);
    if n > 0 {
        square(&mut f);
    }
    Ok(f)
}

/// The figure narrowed or lowered until its panel is a square, which the square matrix then
/// fills: the equal aspect of a panel of another shape widens the limits of one axis, whose line
/// would run past the matrix. The size of the figure is rounded to a hundredth of a pixel, so
/// the spec is the same wherever the layout is computed.
fn square(f: &mut sbmlsim_plot::Figure) {
    for _ in 0..4 {
        let rect = sbmlsim_plot::geometry(f).plots[0].rect;
        let excess = rect.width - rect.height;
        if excess.abs() < 0.01 {
            return;
        }
        let hundredths = |v: f64| (v * 100.0).round() / 100.0;
        if excess > 0.0 {
            f.width = hundredths(f.width - excess);
        } else {
            f.height = hundredths(f.height + excess);
        }
    }
}

use crate::input::Correlation;
