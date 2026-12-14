//! The heat maps of a matrix of values, the correlations of the parameters and the sensitivity
//! indices of outputs to them, in the style of R's `corrplot`: a disc per cell in a light grid
//! (`cells: circle` of the renderer), whose colour is the value on the scale of the matrix and
//! whose area is its magnitude on that scale, with the value in the cell while the cells are
//! large enough to read it.

use sbmlsim_plot::{ColorBar, ColorBarExtend, ColorBarPlacement, ColorScale, Element, ElementKind};

use crate::build::element;

/// The side of a cell in pixels while a matrix has at most [`FULL_CELLS`] cells along a side.
pub const CELL: f64 = 44.0;
/// The most cells along a side which take [`CELL`] pixels; a larger matrix shares
/// [`MATRIX_SIDE`] pixels between them.
const FULL_CELLS: usize = 20;
/// The pixels a side of a large matrix takes.
const MATRIX_SIDE: f64 = 900.0;
/// The smallest side of a cell in pixels.
const MIN_CELL: f64 = 8.0;
/// The smallest side of a cell in pixels which carries the value as a number (a matrix of at
/// most 32 cells along a side); the discs of smaller cells stand alone, and a page reads their
/// values out under the pointer.
const MIN_TEXT_CELL: f64 = 28.0;

/// The text of a cell without a value (a correlation which is not defined, a parameter without
/// an index), which the renderer writes muted on the grey of the cell.
pub const NO_VALUE: &str = "n/a";

/// The side of a cell of a matrix of `n` cells along its longer side in pixels.
pub fn cell_size(n: usize) -> f64 {
    if n > FULL_CELLS {
        (MATRIX_SIDE / n as f64).max(MIN_CELL)
    } else {
        CELL
    }
}

/// The numbers of the cells of a matrix with cells of `cell` pixels, `None` below
/// [`MIN_TEXT_CELL`]: a value in the format given, [`NO_VALUE`] for a value which is not finite.
pub fn cell_texts(
    values: &[Vec<f64>],
    cell: f64,
    format: impl Fn(f64) -> String,
) -> Option<Vec<Vec<String>>> {
    (cell >= MIN_TEXT_CELL).then(|| {
        values
            .iter()
            .map(|row| {
                row.iter()
                    .map(|v| {
                        if v.is_finite() {
                            format(*v)
                        } else {
                            NO_VALUE.to_owned()
                        }
                    })
                    .collect()
            })
            .collect()
    })
}

/// A value with two decimals, a value which rounds to zero without a sign (`0.00`, not the
/// `-0.00` of a small negative estimate).
pub fn two_decimals(v: f64) -> String {
    let text = format!("{v:.2}");
    match text.strip_prefix('-') {
        Some(rest) if rest.bytes().all(|b| b == b'0' || b == b'.') => rest.to_owned(),
        _ => text,
    }
}

/// The heat map of a matrix: a disc per cell, grey cells (`n/a`) for the values which are not
/// finite.
pub fn heatmap(
    id: String,
    (rows, columns): (Vec<String>, Vec<String>),
    values: Vec<Vec<f64>>,
    text: Option<Vec<Vec<String>>>,
    scale: ColorScale,
) -> Element {
    element(
        id,
        ElementKind::Heatmap {
            rows,
            columns,
            values,
            text,
            scale,
            x_edges: None,
            y_edges: None,
            cells: sbmlsim_plot::HeatmapCells::Circle,
        },
    )
}

/// A scale of a colour map from `low` to `high`, diverging about `center` with one.
pub fn scale(name: &str, (low, high): (f64, f64), center: Option<f64>, start: f64) -> ColorScale {
    ColorScale {
        name: Some(name.parse().expect("a colour scale of the renderer")),
        stops: None,
        low,
        high,
        center,
        log: false,
        gamma: None,
        start,
        end: 1.0,
    }
}

/// The colour bar of a matrix right of its panel, with its label and ticks (those of the
/// renderer without).
pub fn colorbar(scale: ColorScale, label: &str, ticks: Option<Vec<f64>>) -> ColorBar {
    ColorBar {
        scale,
        label: Some(label.to_owned()),
        ticks,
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
    }
}

/// The figure narrowed or lowered until the panels of its first row have the shape of their
/// matrix, `columns` by `rows` cells, whose cells are then square: the equal aspect of a panel
/// of another shape widens the limits of one axis, whose line would run past the matrix, and a
/// panel without it stretches its cells.
/// `panels` is the number of panels side by side. The size of the figure is rounded to a
/// hundredth of a pixel, so the spec is the same wherever the layout is computed.
pub fn fit_panels(f: &mut sbmlsim_plot::Figure, (columns, rows): (usize, usize), panels: usize) {
    let ratio = columns.max(1) as f64 / rows.max(1) as f64;
    for _ in 0..6 {
        let rect = sbmlsim_plot::geometry(f).plots[0].rect;
        let excess = rect.width - ratio * rect.height;
        if excess.abs() < 0.01 {
            return;
        }
        let hundredths = |v: f64| (v * 100.0).round() / 100.0;
        if excess > 0.0 {
            f.width = hundredths(f.width - excess * panels.max(1) as f64);
        } else {
            f.height = hundredths(f.height + excess / ratio);
        }
    }
}
