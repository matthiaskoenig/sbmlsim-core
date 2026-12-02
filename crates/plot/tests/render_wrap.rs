//! Long texts wrap instead of being cut (since 0.61.0): a figure, row or plot title wider than
//! its box wraps onto the lines the box holds, at word boundaries, and the layout reserves the
//! height of its lines before the plots; a label of a legend above or below the grid wraps
//! within its column rather than reach beyond the figure. A text which fits is drawn as before,
//! byte for byte.

mod support;

use roxmltree::{Document, Node};
use sbmlsim_plot::{Figure, geometry, parse, render_svg, text_width_weighted};
use serde_json::{Value, json};
use support::assert_golden;

/// The title of the figure of [`narrow`].
const TITLE: &str = "Oxygen uptake per gram of liver in normothermic perfusion of warm \
                     ischemic livers with erythrocytes";
/// The title of the plot of [`narrow`].
const PLOT_TITLE: &str =
    "Cumulative bile per gram of liver, hourly at the middle of the hour, of every donor group";
/// The label of the long legend entry of [`narrow`].
const LABEL: &str = "3 ml/min/g + MC, periportal zone of the lobule, simulated";

/// Parses a figure of JSON.
fn spec(v: &Value) -> Figure {
    parse(&v.to_string()).unwrap_or_else(|e| panic!("{e}"))
}

/// A figure of one plot of a curve and its study data, `width` pixels wide, with a title, a
/// plot title and the legend below the grid.
fn narrow(width: f64, title: &str, plot_title: &str, label: &str) -> Value {
    let curve = |id: &str, label: &str, color: &str, y: [f64; 4]| {
        json!({
            "id": id, "kind": "curve", "label": label, "x": [0, 1, 2, 3], "y": y,
            "style": {"color": color}
        })
    };
    json!({
        "contract": "figure/1",
        "width": width,
        "height": 300,
        "grid": {"rows": 1, "columns": 1},
        "title": title,
        "legend": {"position": "bottom"},
        "plots": [{
            "id": "p", "row": 0, "column": 0, "title": plot_title,
            "x": {"label": "time", "unit": "hr"},
            "y": {"label": "bile", "unit": "µl/g"},
            "elements": [
                curve("sim", label, "#1f77b4", [1.0, 2.0, 3.0, 4.0]),
                curve("data", "data", "#d62728", [1.0, 3.0, 3.0, 3.0]),
            ]
        }]
    })
}

/// Whether a node has a class.
fn has_class(n: Node, class: &str) -> bool {
    n.attribute("class")
        .is_some_and(|c| c.split_whitespace().any(|x| x == class))
}

/// The lines of the first text below the first group of a class, as they are drawn: the text
/// of every `tspan` with an `x`, else the text of the element.
fn lines_of(doc: &Document, class: &str) -> Vec<String> {
    let text = doc
        .descendants()
        .find(|n| has_class(*n, class))
        .and_then(|g| g.descendants().find(|n| n.has_tag_name("text")))
        .unwrap_or_else(|| panic!("no text of {class}"));
    text_lines(text)
}

/// The lines of a text element.
fn text_lines(text: Node) -> Vec<String> {
    let spans: Vec<Node> = text
        .children()
        .filter(|n| n.has_tag_name("tspan") && n.attribute("x").is_some())
        .collect();
    let content = |n: Node| -> String {
        n.descendants()
            .filter(|d| d.is_text())
            .filter_map(|d| d.text())
            .collect()
    };
    if spans.is_empty() {
        vec![content(text)]
    } else {
        spans.into_iter().map(content).collect()
    }
}

/// The lines of the label of the legend entry of a group.
fn entry_lines(doc: &Document, group: &str) -> Vec<String> {
    let entry = doc
        .descendants()
        .find(|n| {
            has_class(*n, "sbmlsim-legend-entry") && n.attribute("data-legend") == Some(group)
        })
        .unwrap_or_else(|| panic!("no entry of {group}"));
    let text = entry
        .descendants()
        .find(|n| has_class(*n, "sbmlsim-legend-label"))
        .unwrap();
    text_lines(text)
}

/// The frame of the legend of the figure: x, width.
fn legend_frame(doc: &Document) -> (f64, f64) {
    let rect = doc
        .descendants()
        .find(|n| has_class(*n, "sbmlsim-legend-frame"))
        .unwrap();
    let num = |a: &str| rect.attribute(a).unwrap().parse::<f64>().unwrap();
    (num("x"), num("width"))
}

/// The width of the SVG.
fn svg_width(doc: &Document) -> f64 {
    doc.root_element()
        .attribute("width")
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn golden_wrap() {
    let f = spec(&narrow(320.0, TITLE, PLOT_TITLE, LABEL));
    assert_golden("wrap", &render_svg(&f));
}

/// A figure title and a plot title wider than their boxes wrap onto three lines at a narrow
/// width, at the spaces, every line within the figure, and their words are the words given;
/// the panel moves down by the lines the titles take.
#[test]
fn titles_wrap_onto_their_lines() {
    let f = spec(&narrow(320.0, TITLE, PLOT_TITLE, "sim"));
    let svg = render_svg(&f);
    let doc = Document::parse(&svg).unwrap();
    let width = svg_width(&doc);
    let title = lines_of(&doc, "sbmlsim-figure-title");
    assert_eq!(title.len(), 3, "{title:?}");
    assert_eq!(title.join(" "), TITLE);
    let size = f.fonts.title;
    for line in &title {
        assert!(
            text_width_weighted(line, size, f.fonts.title_weight) <= width - 16.0,
            "{line}"
        );
    }
    let plot = lines_of(&doc, "charton-title");
    assert_eq!(plot.len(), 3, "{plot:?}");
    assert_eq!(plot.join(" "), PLOT_TITLE);
    for line in &plot {
        let w = text_width_weighted(line, f.fonts.plot_title_size(), f.fonts.plot_title_weight());
        assert!(w <= width, "{line}");
    }
    // the SVG is named by the title as it is given
    assert!(svg.contains(&format!("<title>{TITLE}</title>")));
    // the room of the lines is reserved above the panel
    let short = geometry(&spec(&narrow(320.0, "T", "P", "sim")));
    let long = geometry(&f);
    let (a, b) = (short.plots[0].rect, long.plots[0].rect);
    let (title_line, plot_line) = (1.2 * size, 1.2 * f.fonts.plot_title_size());
    assert!(
        (b.y - a.y - 2.0 * title_line - 2.0 * plot_line).abs() < 0.05,
        "{a:?} {b:?}"
    );
}

/// A word wider than the line breaks only where it alone is wider, between its characters.
#[test]
fn a_long_word_breaks_alone() {
    let word = "Pharmacokinetics_of_hydrochlorothiazide_in_healthy_volunteers";
    let f = spec(&narrow(240.0, &format!("of {word}"), "P", "sim"));
    let svg = render_svg(&f);
    let doc = Document::parse(&svg).unwrap();
    let title = lines_of(&doc, "sbmlsim-figure-title");
    assert_eq!(title[0], "of");
    assert!(title.len() > 2, "{title:?}");
    assert_eq!(title[1..].concat(), word);
}

/// A label of the legend below the grid wider than the figure wraps onto a second line within
/// its column, the legend inside the figure and as much taller as the line.
#[test]
fn a_legend_entry_wraps_onto_two_lines() {
    let f = spec(&narrow(320.0, "T", "P", LABEL));
    let svg = render_svg(&f);
    let doc = Document::parse(&svg).unwrap();
    let lines = entry_lines(&doc, "sim");
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines.join(" "), LABEL);
    assert_eq!(entry_lines(&doc, "data"), ["data"]);
    let (x, w) = legend_frame(&doc);
    assert!(x >= 0.0 && x + w <= svg_width(&doc), "{x} {w}");
    // the entry is a line taller than the one of a label which fits
    let g = geometry(&f);
    let entry = |id: &str| {
        g.legend_entries
            .iter()
            .find(|e| e.legend == id)
            .unwrap()
            .rect
    };
    let line = 1.2 * f.fonts.legend;
    assert!((entry("sim").height - entry("data").height - line).abs() < 1e-9);
}

/// Texts which fit are drawn as before, byte for byte: the golden files `wrap_fits` and
/// `wrap_fits_wide` were drawn by the renderer of 0.60.0, which wrapped nothing, and a text
/// that fits gets no line break.
#[test]
fn texts_which_fit_keep_their_bytes() {
    let f = spec(&narrow(600.0, "A title", "A plot title", "a label"));
    let svg = render_svg(&f);
    assert_golden("wrap_fits", &svg);
    let doc = Document::parse(&svg).unwrap();
    assert_eq!(lines_of(&doc, "sbmlsim-figure-title"), ["A title"]);
    assert_eq!(lines_of(&doc, "charton-title"), ["A plot title"]);
    assert_eq!(entry_lines(&doc, "sim"), ["a label"]);
    // a line break given in a text which fits stays where it is given
    let given = spec(&narrow(600.0, "A\ntitle", "A plot title", "a label"));
    let given_svg = render_svg(&given);
    let doc = Document::parse(&given_svg).unwrap();
    assert_eq!(lines_of(&doc, "sbmlsim-figure-title"), ["A", "title"]);
    // the wide figure of the long texts wraps none of them
    let wide = spec(&narrow(1400.0, TITLE, PLOT_TITLE, LABEL));
    let wide_svg = render_svg(&wide);
    assert_golden("wrap_fits_wide", &wide_svg);
    let doc = Document::parse(&wide_svg).unwrap();
    assert_eq!(lines_of(&doc, "sbmlsim-figure-title"), [TITLE]);
    assert_eq!(lines_of(&doc, "charton-title"), [PLOT_TITLE]);
    assert_eq!(entry_lines(&doc, "sim"), [LABEL]);
}

/// A legend title of the legend below the grid wraps with its labels, at the width of the
/// entries.
#[test]
fn a_legend_title_wraps_with_its_labels() {
    let mut v = narrow(260.0, "T", "P", LABEL);
    v["legend"]["title"] = json!("The simulations and the study data of the donor groups");
    let f = spec(&v);
    let svg = render_svg(&f);
    let doc = Document::parse(&svg).unwrap();
    let title = doc
        .descendants()
        .find(|n| has_class(*n, "sbmlsim-legend-title"))
        .unwrap();
    assert!(text_lines(title).len() >= 2, "{:?}", text_lines(title));
    let (x, w) = legend_frame(&doc);
    assert!(x >= 0.0 && x + w <= svg_width(&doc), "{x} {w}");
}
