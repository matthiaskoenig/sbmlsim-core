//! The polygons coloured by value (since 0.52.0): one `<path>` per polygon, its rings the
//! subpaths of the path, filled by the even-odd rule in the colour of its value on the scale
//! of the element ([`polygon_colors`]).
//!
//! Every path carries the position of its polygon (`data-index`) and its id (`data-polygon`),
//! so a page recolours the polygons of a drawn figure in place (`figure.update` of
//! `js/figure.mjs` with the colours of `colors` of `plot.wasm`, the same function) and names
//! the polygon a click is on. The outline of a polygon is its own fill without a `stroke`, so
//! neighbouring polygons meet without the hairline seam of their antialiased edges.

use super::annot::runs_d;
use super::marks::Pixels;
use crate::NO_VALUE_COLOR;
use crate::colors::polygon_colors;
use crate::spec::{ColorScale, Coordinates, Style};
use crate::svg::{RawSvg, attr_css, attr_num, attr_opacity, escape};

/// The data of a `polygons` element.
pub(crate) struct Polygons<'a> {
    /// The rings of every polygon.
    pub rings: &'a [Vec<Vec<[f64; 2]>>],
    /// The id of every polygon.
    pub ids: &'a [String],
    /// The value of every polygon.
    pub values: &'a [f64],
    /// The colour scale of the values.
    pub scale: &'a ColorScale,
    /// The colour of a polygon without a value, [`NO_VALUE_COLOR`] without one.
    pub missing: Option<&'a str>,
    /// The colour of the outlines, the fill of every polygon without one.
    pub stroke: Option<&'a str>,
    /// The width of the outlines in pixels, 0 for none.
    pub stroke_width: f64,
}

/// The SVG of the polygons in the pixels of their panel: a path per polygon with a ring the
/// axes can show (a ring with a point at or below 0 on a log axis is left out, and a polygon
/// without a ring left is not drawn).
pub(crate) fn polygons_svg(p: &Polygons, style: &Style, px: &Pixels) -> RawSvg {
    let fills = polygon_colors(p.scale, p.values, p.missing.unwrap_or(NO_VALUE_COLOR));
    let mut svg = String::new();
    for (k, (polygon, fill)) in p.rings.iter().zip(&fills).enumerate() {
        let mut d = String::new();
        for ring in polygon {
            let points: Vec<(f64, f64)> = ring
                .iter()
                .map(|[x, y]| px.at(Coordinates::Data, *x, *y))
                .collect();
            if points.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
                runs_d(&mut d, &points, true);
            }
        }
        if d.is_empty() {
            continue;
        }
        svg.push_str("<path d=\"");
        svg.push_str(&d);
        svg.push('"');
        attr_css(&mut svg, "fill", fill);
        svg.push_str(" fill-rule=\"evenodd\"");
        attr_opacity(&mut svg, "fill-opacity", style.opacity);
        if p.stroke_width > 0.0 {
            attr_css(&mut svg, "stroke", p.stroke.unwrap_or(fill));
            attr_num(&mut svg, "stroke-width", p.stroke_width);
            attr_opacity(&mut svg, "stroke-opacity", style.opacity);
        }
        svg.push_str(&format!(" data-index=\"{k}\" data-polygon=\""));
        escape(&mut svg, &p.ids[k]);
        svg.push_str("\"/>");
    }
    RawSvg {
        clipped: svg,
        ..RawSvg::default()
    }
}
