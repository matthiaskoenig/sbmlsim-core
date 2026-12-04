//! The axes of curves of tiny values (since 0.54.1, #233): a linear axis whose span is below
//! the precision Charton draws gives it coordinates scaled by a power of ten, so a curve of
//! order `1e-25` shows its variation and its ticks are distinct, where it was drawn flat with
//! every tick at one place.

mod support;

use roxmltree::Document;
use sbmlsim_plot::{Figure, geometry, parse, render_svg};
use support::{assert_golden, spec_text};

/// The figure of the fixture.
fn figure() -> Figure {
    parse(&spec_text("small_values")).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn golden_small_values() {
    assert_golden("small_values", &render_svg(&figure()));
}

/// The vertical pixels of the points of the path of an element.
fn path_ys(doc: &Document, element: &str) -> Vec<f64> {
    let group = doc
        .descendants()
        .find(|n| n.attribute("data-element") == Some(element))
        .unwrap_or_else(|| panic!("no element {element}"));
    let d = group
        .descendants()
        .find_map(|n| n.has_tag_name("path").then(|| n.attribute("d")).flatten())
        .unwrap_or_else(|| panic!("no path of {element}"));
    d.split(['M', 'L'])
        .filter(|p| !p.is_empty())
        .map(|p| p.split(' ').nth(1).unwrap().trim().parse().unwrap())
        .collect()
}

/// The spread of values.
fn spread(values: &[f64]) -> f64 {
    let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    hi - lo
}

#[test]
fn a_curve_of_tiny_values_spans_its_panel() {
    let f = figure();
    let svg = render_svg(&f);
    let doc = Document::parse(&svg).unwrap();
    let panels = geometry(&f).plots;
    let height = |id: &str| panels.iter().find(|p| p.id == id).unwrap().rect.height;
    // alone, the curve of 1e-25 and the noise about 0 take most of the height of their panel
    for (plot, element) in [("tiny", "tiny_values"), ("noise", "noise_values")] {
        let ys = path_ys(&doc, element);
        assert!(spread(&ys) > 0.8 * height(plot), "{element}: {ys:?}");
    }
    // next to a curve of 1e-12 the one of 1e-25 is flat at 0, as it is on that axis
    assert!(spread(&path_ys(&doc, "both_tiny")) < 0.01);
    assert!(spread(&path_ys(&doc, "both_reference")) > 0.8 * height("both"));
}

/// The tick labels of every y axis of a drawing, in the order of the plots: the vertical pixel
/// and the text of each.
fn y_ticks(doc: &Document) -> Vec<Vec<(f64, String)>> {
    doc.descendants()
        .filter(|n| n.attribute("data-axis") == Some("y"))
        .map(|axis| {
            axis.descendants()
                .filter(|n| {
                    n.has_tag_name("g")
                        && n.attribute("class")
                            .is_some_and(|c| c.contains("charton-tick-label"))
                })
                .flat_map(|g| g.children().filter(|t| t.has_tag_name("text")))
                .map(|t| {
                    let y = t.attribute("y").unwrap().parse().unwrap();
                    let text: String = t
                        .descendants()
                        .filter(|n| n.is_text())
                        .filter_map(|n| n.text())
                        .collect();
                    (y, text)
                })
                .collect()
        })
        .collect()
}

#[test]
fn the_ticks_of_tiny_values_are_distinct() {
    let svg = render_svg(&figure());
    let doc = Document::parse(&svg).unwrap();
    // the multiplier of the axes of 1e-25 and of 1e-12
    assert_eq!(svg.matches(">\u{2212}25</tspan>").count(), 2, "{svg}");
    assert_eq!(svg.matches(">\u{2212}12</tspan>").count(), 1, "{svg}");
    let axes = y_ticks(&doc);
    assert_eq!(axes.len(), 4, "{axes:?}");
    for ticks in &axes {
        assert!(ticks.len() >= 2, "{ticks:?}");
        assert!(
            ticks
                .windows(2)
                .all(|w| (w[1].0 - w[0].0).abs() > 10.0 && w[1].1 != w[0].1),
            "{ticks:?}"
        );
    }
    // the axis of 1e-25 is the one of the same curve of order 1, with the multiplier
    let mut spec: serde_json::Value = serde_json::from_str(&spec_text("small_values")).unwrap();
    for v in spec["plots"][0]["elements"][0]["y"].as_array_mut().unwrap() {
        *v = (v.as_f64().unwrap() * 1e25).into();
    }
    let scaled = parse(&spec.to_string()).unwrap();
    let scaled_svg = render_svg(&scaled);
    let order_one = y_ticks(&Document::parse(&scaled_svg).unwrap());
    assert_eq!(axes[0], order_one[0]);
    // exact zeros keep their axis from -1 to 1, of which a quantity which is not negative
    // starts at 0 (since 0.67.1)
    let zeros: Vec<&str> = axes[3].iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(zeros, ["0", "0.5", "1"]);
}
