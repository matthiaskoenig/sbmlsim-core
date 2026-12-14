//! The correlations of the estimated parameters as a heat map.

use sbmlsim_plot::Aspect;

use crate::Built;
use crate::build::{below, category_axis, figure, label_rotation, plot, title_of, widest};
use crate::matrix::{cell_size, cell_texts, colorbar, fit_panels, heatmap, scale, two_decimals};
use crate::runs::empty;

/// The correlation matrix of the parameters: a disc per pair in a light grid, from -1 (blue)
/// over 0 to 1 (red) on `coolwarm`, whose area is the magnitude of the correlation (a full disc
/// at 1 and -1, none at 0), with its value while a cell is at least 28 pixels wide (at most 32
/// parameters); a correlation which is not defined (`null`) is a grey cell without a value.
pub fn correlation(c: &Correlation) -> Built {
    let n = c.parameters.len();
    if c.matrix.len() != n || c.matrix.iter().any(|row| row.len() != n) {
        return Err(format!(
            "{n} parameters and a matrix of {} rows of {} values, not {n} by {n}",
            c.matrix.len(),
            c.matrix.first().map_or(0, Vec::len)
        ));
    }
    let cell = cell_size(n);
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
    let scale = scale("coolwarm", (-1.0, 1.0), Some(0.0), 0.0);
    if n == 0 {
        p.x = crate::build::axis(None);
        p.y = crate::build::axis(None);
        p.aspect = None;
        empty(&mut p, "note", "no parameters");
    } else {
        p.elements.push(heatmap(
            "correlation".to_owned(),
            (c.parameters.clone(), c.parameters.clone()),
            c.matrix.clone(),
            cell_texts(&c.matrix, cell, two_decimals),
            scale.clone(),
        ));
        p.colorbar = Some(colorbar(
            scale,
            "Correlation",
            Some(vec![-1.0, -0.5, 0.0, 0.5, 1.0]),
        ));
    }
    let mut f = figure(width, height, 1, 1);
    f.title = title;
    f.plots.push(p);
    if n > 0 {
        fit_panels(&mut f, (n, n), 1);
    }
    Ok(f)
}

use crate::input::Correlation;
