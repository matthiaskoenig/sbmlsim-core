//! The ticks of an axis of a span tiny against its values, written above an offset (since
//! 0.81.0): the labels are the decimals of the ticks above it, without the error of the last
//! bits of their doubles, which the waterfall of a fit drew as `1.99999999999` and
//! `-0.00000000001` above `×10^{−5} + 1`.

mod support;

use roxmltree::Document;
use sbmlsim_plot::{Figure, parse, render_svg};
use support::{assert_golden, spec_text};

/// The figure of the fixture.
fn figure() -> Figure {
    parse(&spec_text("offset_ticks")).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn golden_offset_ticks() {
    assert_golden("offset_ticks", &render_svg(&figure()));
}

/// The text of the descendants of a node.
fn text_of(node: roxmltree::Node) -> String {
    node.descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect()
}

/// The tick labels and the multiplier of every y axis, in the order of the plots.
fn y_axes(doc: &Document) -> Vec<(Vec<String>, Option<String>)> {
    doc.descendants()
        .filter(|n| n.attribute("data-axis") == Some("y"))
        .map(|axis| {
            let labels = axis
                .descendants()
                .filter(|n| {
                    n.has_tag_name("g")
                        && n.attribute("class")
                            .is_some_and(|c| c.contains("charton-tick-label"))
                })
                .flat_map(|g| g.children().filter(|t| t.has_tag_name("text")))
                .map(text_of)
                .collect();
            let multiplier = axis
                .descendants()
                .find(|n| n.attribute("class") == Some("sbmlsim-axis-multiplier"))
                .map(text_of);
            (labels, multiplier)
        })
        .collect()
}

#[test]
fn the_labels_above_an_offset_are_the_decimals_of_the_ticks() {
    let svg = render_svg(&figure());
    let axes = y_axes(&Document::parse(&svg).unwrap());
    let want: [(&[&str], &str); 3] = [
        // the waterfall of the fit of a model: within 1.2e-4 of the best start on a log axis
        (
            &["0", "0.00002", "0.00004", "0.00006", "0.00008", "0.0001"],
            "+ 1",
        ),
        // within 1e-5 of 1, with the multiplier of the ticks above the offset
        (&["0", "2", "4", "6", "8"], "\u{d7}10\u{2212}6\u{a0}+ 1"),
        // below a negative offset
        (
            &["-3", "-2.5", "-2", "-1.5", "-1", "-0.5", "0"],
            "\u{d7}10\u{2212}5\u{a0}\u{2212} 5",
        ),
    ];
    assert_eq!(axes.len(), want.len(), "{axes:?}");
    for ((labels, multiplier), (want_labels, want_multiplier)) in axes.iter().zip(want) {
        assert_eq!(labels, want_labels, "{axes:?}");
        assert_eq!(multiplier.as_deref(), Some(want_multiplier), "{axes:?}");
    }
}
