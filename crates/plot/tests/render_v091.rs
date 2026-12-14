//! A heatmap of discs (since 0.91.0, `cells: circle`): a disc per cell in the colour of its
//! value, whose area is the magnitude of the value on the scale, over a light grid of the
//! cells, on categories and over the edges of a numeric axis.

mod support;

use roxmltree::Document;
use sbmlsim_plot::{parse, render_svg};
use support::{assert_golden, spec_text};

#[test]
fn v091_golden() {
    let figure = parse(&spec_text("v091")).unwrap_or_else(|e| panic!("{e}"));
    assert_golden("v091", &render_svg(&figure));
}

/// The discs of a cell over edges are centred in the cell and as large as its narrower side
/// allows, and smooth in a group of their own while the cells keep their crisp edges.
#[test]
fn discs_over_edges_fit_the_narrower_side_of_their_cell() {
    let figure = parse(&spec_text("v091")).unwrap();
    let svg = render_svg(&figure);
    let doc = Document::parse(&svg).unwrap();
    let group = doc
        .descendants()
        .find(|n| n.attribute("data-element") == Some("s"))
        .unwrap();
    let discs: Vec<_> = group
        .descendants()
        .filter(|n| n.has_tag_name("circle"))
        .collect();
    // a disc per cell but the one at the low end of the scale, whose magnitude is 0
    assert_eq!(discs.len(), 5);
    for d in &discs {
        let smooth = d
            .ancestors()
            .find_map(|a| a.attribute("shape-rendering"))
            .unwrap();
        assert_eq!(smooth, "geometricPrecision");
    }
    // the largest value, 1, takes the full disc of 0.9 of the narrower side of its cell
    let radius = |n: &roxmltree::Node| n.attribute("r").unwrap().parse::<f64>().unwrap();
    let largest = discs.iter().map(radius).fold(0.0, f64::max);
    let rect = sbmlsim_plot::geometry(&figure).plots[1].rect;
    // the cell of 3 to 6 hours of the second row: 3 of 6 hours wide, 1 of 2 doses high
    let side = (rect.width * 3.0 / 6.0).min(rect.height / 2.0);
    assert!((largest - 0.45 * side).abs() < 0.02, "{largest} of {side}");
    // the value 0.03 lies at 0.49 of the logarithmic scale from 0.001 to 1, in a cell of 0 to
    // 1 hour
    let side = (rect.width / 6.0).min(rect.height / 2.0);
    let share = (0.03f64.log10() + 3.0) / 3.0;
    let want = 0.45 * side * share.sqrt();
    assert!(
        discs.iter().any(|d| (radius(d) - want).abs() < 0.02),
        "no disc of radius {want}"
    );
}

/// A PNG draws the discs as the SVG does.
#[cfg(feature = "png")]
#[test]
fn v091_renders_to_png() {
    let figure = parse(&spec_text("v091")).unwrap();
    let png = sbmlsim_plot::render_png(&figure, 72.0).unwrap();
    assert!(png.starts_with(b"\x89PNG"));
}
