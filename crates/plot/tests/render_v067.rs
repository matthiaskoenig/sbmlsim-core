//! A linear value axis of a quantity which is not negative starts at 0 and cuts the error bars
//! which reach below 0 without a cap there, and a marker at an edge of the panel is drawn whole
//! (since 0.67.1, the rules of the panels of sbmlsim-web 0.14.2).

mod support;

use roxmltree::{Document, Node};
use sbmlsim_plot::{Figure, geometry, parse, render_svg};
use serde_json::{Value, json};

/// Parses a figure of a JSON value.
fn spec(v: &Value) -> Figure {
    parse(&v.to_string()).unwrap_or_else(|e| panic!("{e}"))
}

/// A figure of one plot of the elements given, with the y axis given.
fn figure(y: Value, elements: Value) -> Value {
    json!({
        "contract": "figure/1",
        "width": 400,
        "height": 300,
        "grid": {"rows": 1, "columns": 1},
        "plots": [{
            "id": "p", "row": 0, "column": 0, "legend": false,
            "x": {"label": "time", "unit": "hr"},
            "y": y,
            "elements": elements,
        }],
    })
}

/// A curve from 0 with markers and error bars, the one of the second point reaching below 0
/// (the 36 h point of rapamycin, 4.6 +- 5.2).
fn data(yerr: Value) -> Value {
    json!([{
        "id": "d", "kind": "curve",
        "x": [0, 12, 24, 36], "y": [0.0, 4.6, 9.0, 3.0], "yerr": yerr,
        "error_cap": 3,
        "style": {"line": {"width": 0}, "marker": {"type": "circle", "size": 8}},
    }])
}

/// The limits of the y axis of the one plot.
fn y_limits(v: &Value) -> (f64, f64) {
    let y = &geometry(&spec(v)).plots[0].y;
    (y.low, y.high)
}

/// The rectangle of a `clipPath` by its id.
fn clip_rect(doc: &Document, id: &str) -> [f64; 4] {
    let rect = doc
        .descendants()
        .find(|n| n.has_tag_name("clipPath") && n.attribute("id") == Some(id))
        .and_then(|c| c.first_element_child())
        .unwrap_or_else(|| panic!("no clip {id}"));
    let a = |name: &str| rect.attribute(name).unwrap().parse::<f64>().unwrap();
    [a("x"), a("y"), a("width"), a("height")]
}

/// The id a `clip-path` attribute of a node names.
fn clip_of(n: Node) -> Option<String> {
    n.attribute("clip-path").map(|c| {
        c.trim_start_matches("url(#")
            .trim_end_matches(')')
            .to_string()
    })
}

/// The plot group of the drawing.
fn plot_group<'a>(doc: &'a Document<'a>) -> Node<'a, 'a> {
    doc.descendants()
        .find(|n| n.attribute("class") == Some("charton-plot"))
        .expect("a plot group")
}

/// The segments of the error bars of the curve `d`, each `(x0, y0, x1, y1)` in pixels.
fn error_segments(doc: &Document) -> Vec<[f64; 4]> {
    let group = doc
        .descendants()
        .find(|n| n.attribute("class") == Some("sbmlsim-element sbmlsim-curve sbmlsim-errors"))
        .expect("the error bars");
    let d = group
        .descendants()
        .find(|n| n.has_tag_name("path"))
        .and_then(|p| p.attribute("d"))
        .expect("a path");
    d.split('M')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let v: Vec<f64> = s
                .split(['L', ' '])
                .filter(|t| !t.is_empty())
                .map(|t| t.parse().unwrap())
                .collect();
            [v[0], v[1], v[2], v[3]]
        })
        .collect()
}

#[test]
fn an_axis_of_a_quantity_which_is_not_negative_starts_at_0() {
    // the error bar of 4.6 +- 5.2 reached -0.6 and the axis its margin below it
    let v = figure(json!({"label": "c"}), data(json!([0.0, 5.2, 1.0, 0.5])));
    let (low, high) = y_limits(&v);
    assert_eq!(low, 0.0);
    assert!(high > 10.0, "{high}");
    // a curve which starts at 0 without error bars starts the axis at 0 too
    let v = figure(json!({"label": "c"}), data(json!(null)));
    assert_eq!(y_limits(&v).0, 0.0);
    // what an integrator leaves a few tolerances below 0 is 0
    let mut noisy = data(json!(null));
    noisy[0]["y"] = json!([-1e-9, 4.6, 9.0, 3.0]);
    assert_eq!(y_limits(&figure(json!({"label": "c"}), noisy)).0, 0.0);
    // a curve which does not reach down to the margin keeps it
    let mut high_up = data(json!(null));
    high_up[0]["y"] = json!([5.0, 6.0, 9.0, 7.0]);
    let (low, _) = y_limits(&figure(json!({"label": "c"}), high_up));
    assert!(low > 0.0 && low < 5.0, "{low}");
}

#[test]
fn a_negative_value_a_given_minimum_a_log_axis_and_a_box_keep_their_limits() {
    // a value below 0 is no quantity which is not negative: the margin below it stays
    let mut negative = data(json!([0.0, 5.2, 1.0, 0.5]));
    negative[0]["y"] = json!([-1.0, 4.6, 9.0, 3.0]);
    let (low, _) = y_limits(&figure(json!({"label": "c"}), negative));
    assert!(low < -1.0, "{low}");
    // a given minimum wins
    let v = figure(
        json!({"label": "c", "min": -2.0}),
        data(json!([0.0, 5.2, 1.0, 0.5])),
    );
    assert_eq!(y_limits(&v).0, -2.0);
    // a log axis is as before: the decades of its positive values
    let v = figure(
        json!({"label": "c", "scale": "log"}),
        data(json!([0.0, 5.2, 1.0, 0.5])),
    );
    let (low, high) = y_limits(&v);
    assert!(low > 2.0 && low < 3.0 && high > 10.0, "{low} {high}");
    // the whisker of a box at 0 keeps the margin below it
    let boxes = json!([{
        "id": "b", "kind": "box", "positions": [0],
        "stats": [{"low_whisker": 0.0, "q1": 1.0, "median": 2.0, "q3": 3.0, "high_whisker": 4.0}],
    }]);
    assert!(y_limits(&figure(json!({"label": "c"}), boxes)).0 < 0.0);
}

#[test]
fn an_error_bar_below_0_is_cut_at_the_axis_without_a_cap() {
    let v = figure(json!({"label": "c"}), data(json!([null, 5.2, 1.0, 0.5])));
    let svg = render_svg(&spec(&v));
    let doc = Document::parse(&svg).unwrap();
    let rect = geometry(&spec(&v)).plots[0].rect;
    let bottom = rect.height;
    let segments = error_segments(&doc);
    // the bars run along y, the caps along x
    let (bars, caps): (Vec<&[f64; 4]>, Vec<&[f64; 4]>) =
        segments.iter().partition(|s| s[0] == s[2]);
    assert_eq!(bars.len(), 3, "{segments:?}");
    // the bar of 4.6 +- 5.2 ends at the lower edge of the panel, the others inside it
    let lowest: Vec<f64> = bars.iter().map(|s| s[1].max(s[3])).collect();
    let cut: Vec<&f64> = lowest
        .iter()
        .filter(|y| (**y - bottom).abs() < 0.011)
        .collect();
    assert_eq!(cut.len(), 1, "{lowest:?} bottom {bottom}");
    // two caps for each of the bars which are not cut and one for the cut one
    assert_eq!(caps.len(), 5, "{segments:?}");
    assert!(caps.iter().all(|s| s[1] < bottom - 0.5), "{caps:?}");
}

#[test]
fn a_marker_at_an_edge_is_drawn_whole() {
    let v = figure(json!({"label": "c"}), data(json!([0.0, 5.2, 1.0, 0.5])));
    let svg = render_svg(&spec(&v));
    let doc = Document::parse(&svg).unwrap();
    let plot = plot_group(&doc);
    let widened = clip_rect(&doc, &clip_of(plot).unwrap());
    let panel_id = support::panel_clip_id(&doc, plot.attribute("clip-path").unwrap());
    assert!(panel_id.ends_with("-clip-panel"), "{panel_id}");
    let panel = clip_rect(&doc, &panel_id);
    // the plot group holds the reach of the marker of 8 pixels beyond the panel
    let room = panel[0] - widened[0];
    assert!(room > 4.0 && room < 8.0, "{widened:?} {panel:?}");
    assert!((widened[2] - panel[2] - 2.0 * room).abs() < 0.011);
    // the markers are clipped by the plot group alone, the error bars by the panel
    let markers = doc
        .descendants()
        .filter(|n| n.has_tag_name("use"))
        .collect::<Vec<_>>();
    assert_eq!(markers.len(), 4);
    for m in &markers {
        assert!(
            m.ancestors()
                .all(|a| clip_of(a).is_none_or(|c| c != panel_id)),
            "a marker clipped to the panel"
        );
    }
    let errors = doc
        .descendants()
        .find(|n| n.attribute("class") == Some("sbmlsim-element sbmlsim-curve sbmlsim-errors"))
        .unwrap();
    assert!(
        errors
            .descendants()
            .any(|n| clip_of(n).is_some_and(|c| c == panel_id)),
        "the error bars are clipped to the panel"
    );
}

#[test]
fn a_marker_beyond_the_axis_is_not_drawn_and_markers_inside_change_nothing() {
    // the point at 0 is on the edge, the one of 9 beyond the given maximum
    let v = figure(
        json!({"label": "c", "max": 8.0}),
        data(json!([0.0, 5.2, 1.0, 0.5])),
    );
    let svg = render_svg(&spec(&v));
    let doc = Document::parse(&svg).unwrap();
    assert_eq!(
        doc.descendants().filter(|n| n.has_tag_name("use")).count(),
        3
    );
    // markers inside the panel: no room, one clip, the drawing of before
    let mut inside = data(json!(null));
    inside[0]["x"] = json!([2, 12, 24, 30]);
    inside[0]["y"] = json!([2.0, 4.6, 9.0, 3.0]);
    let svg = render_svg(&spec(&figure(json!({"label": "c"}), inside)));
    assert!(!svg.contains("-clip-panel"), "{svg}");
    assert_eq!(svg.matches("<clipPath").count(), 1);
}
