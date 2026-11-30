//! The fields of `figure/1` since 0.51.0: the median of a band drawn at its own `z`
//! (`median_z`), the band one element for the legend and the pick.

mod support;

use roxmltree::{Document, Node};
use sbmlsim_plot::{ElementKind, Figure, Geometry, geometry, parse, pick, render_svg};
use support::{assert_golden, spec_text};

/// Parses a figure of JSON text.
fn spec(json: &str) -> Figure {
    parse(json).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn golden_v051() {
    assert_golden("v051", &render_svg(&spec(&spec_text("v051"))));
}

#[test]
fn the_fixture_round_trips() {
    let f = spec(&spec_text("v051"));
    let text = serde_json::to_string(&f).unwrap();
    assert!(text.contains(r#""median_z":0.0"#), "{text}");
    assert_eq!(spec(&text), f);
}

/// The element groups of a plot in the order they are drawn: element id and whether the group
/// is the median of a band.
fn groups(doc: &Document, plot: &str) -> Vec<(String, bool)> {
    doc.descendants()
        .filter(|n| {
            n.has_tag_name("g")
                && n.attribute("data-element")
                    .is_some_and(|e| e.starts_with(&format!("{plot}_")))
        })
        .map(|n| {
            let median = n
                .attribute("class")
                .is_some_and(|c| c.split(' ').any(|k| k == "sbmlsim-median"));
            (n.attribute("data-element").unwrap().to_string(), median)
        })
        .collect()
}

/// The `(id, median)` pairs of the ids, with the plot as their prefix.
fn named(plot: &str, ids: &[(&str, bool)]) -> Vec<(String, bool)> {
    ids.iter()
        .map(|(id, m)| (format!("{plot}_{id}"), *m))
        .collect()
}

#[test]
fn a_median_at_its_own_z_is_drawn_among_the_elements() {
    let svg = render_svg(&spec(&spec_text("v051")));
    let doc = Document::parse(&svg).unwrap();
    // without `median_z` the median is drawn with its area, as before
    assert_eq!(
        groups(&doc, "with_area"),
        named(
            "with_area",
            &[("low_dose", false), ("high_dose", false), ("data", false)]
        )
    );
    // with it, the areas at their `z` -0.5, then the medians and the curve at 0 in their order
    assert_eq!(
        groups(&doc, "own_z"),
        named(
            "own_z",
            &[
                ("low_dose", false),
                ("high_dose", false),
                ("low_dose", true),
                ("high_dose", true),
                ("data", false),
            ]
        )
    );
    // the group of the median holds the line, the group of the band its area alone
    let group = |id: &str, median: bool| -> Node {
        doc.descendants()
            .find(|n| {
                n.attribute("data-element") == Some(id)
                    && n.attribute("class")
                        .is_some_and(|c| c.contains("sbmlsim-median") == median)
            })
            .unwrap()
    };
    let paths = |n: Node| -> Vec<(Option<String>, Option<String>)> {
        n.descendants()
            .filter(|d| d.has_tag_name("path") || d.has_tag_name("polygon"))
            .map(|d| {
                (
                    d.attribute("fill").map(str::to_string),
                    d.attribute("stroke").map(str::to_string),
                )
            })
            .collect()
    };
    let area = paths(group("own_z_low_dose", false));
    let median = paths(group("own_z_low_dose", true));
    assert!(!area.is_empty() && !median.is_empty());
    assert!(
        area.iter()
            .all(|(fill, _)| fill.as_deref() == Some("#1f77b4")),
        "{area:?}"
    );
    assert!(
        median
            .iter()
            .all(|(_, stroke)| stroke.as_deref() == Some("#1f77b4")),
        "{median:?}"
    );
    // the same drawing as the band drawn with its median, one group apart: the marks of both
    // groups together are the marks of the band without `median_z`
    let both: Vec<_> = area.into_iter().chain(median).collect();
    assert_eq!(both, paths(group("with_area_low_dose", false)));
}

#[test]
fn the_legend_of_a_band_is_one_entry_as_before() {
    let svg = render_svg(&spec(&spec_text("v051")));
    let doc = Document::parse(&svg).unwrap();
    let entries = |plot: &str| -> Vec<String> {
        doc.descendants()
            .filter(|n| n.attribute("data-plot") == Some(plot))
            .flat_map(|l| {
                l.descendants()
                    .filter(|n| {
                        n.attribute("class")
                            .is_some_and(|c| c.contains("sbmlsim-legend-entry"))
                    })
                    .map(|n| {
                        // the entry without its place and the ids of its plot
                        let mut s = String::new();
                        for d in n.descendants() {
                            s.push_str(d.tag_name().name());
                            for a in d.attributes() {
                                if !["id", "transform", "x"].contains(&a.name()) {
                                    s.push_str(&format!(" {}={}", a.name(), a.value()));
                                }
                            }
                            s.push_str(d.text().unwrap_or(""));
                        }
                        s
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let (with_area, own_z) = (entries("with_area"), entries("own_z"));
    assert_eq!(with_area.len(), 3);
    assert_eq!(with_area, own_z);
}

#[test]
fn median_z_null_is_no_median_z() {
    // a band with `median_z` null is drawn as one without it, whose bytes are the ones of
    // before (no golden file of another fixture changes)
    let text = spec_text("v051");
    let null = text.replace(r#""z": -0.5,"#, r#""z": -0.5, "median_z": null,"#);
    assert_ne!(null, text);
    let (a, b) = (spec(&text), spec(&null));
    let without = |f: &Figure| {
        let mut f = f.clone();
        f.plots.truncate(1);
        render_svg(&f)
    };
    assert_eq!(without(&a), without(&b));
}

#[test]
fn a_band_without_a_median_or_an_area_keeps_its_group() {
    let figure = |band: &str| {
        spec(&format!(
            r#"{{"contract": "figure/1", "width": 400, "height": 300,
                "grid": {{"rows": 1, "columns": 1}},
                "plots": [{{"id": "p", "row": 0, "column": 0, "x": {{}}, "y": {{}},
                    "elements": [{band},
                        {{"id": "c", "kind": "curve", "x": [0, 2], "y": [0, 3]}}]}}]}}"#
        ))
    };
    let kinds = |f: &Figure| {
        let svg = render_svg(f);
        let doc = Document::parse(&svg).unwrap();
        doc.descendants()
            .filter(|n| n.has_tag_name("g") && n.attribute("data-element").is_some())
            .map(|n| {
                (
                    n.attribute("data-element").unwrap().to_string(),
                    n.attribute("class").unwrap().to_string(),
                    n.children().count(),
                )
            })
            .collect::<Vec<_>>()
    };
    // no median: the band alone, `median_z` draws nothing
    let no_median = kinds(&figure(
        r#"{"id": "b", "kind": "band", "x": [0, 1, 2], "low": [0, 1, 1], "high": [1, 2, 3],
            "median_z": 1}"#,
    ));
    assert_eq!(
        no_median
            .iter()
            .map(|(id, class, _)| (id.as_str(), class.as_str()))
            .collect::<Vec<_>>(),
        [
            ("b", "sbmlsim-element sbmlsim-band"),
            ("c", "sbmlsim-element sbmlsim-curve")
        ]
    );
    // and the bytes of the band without the field
    let band = r#"{"id": "b", "kind": "band", "x": [0, 1, 2], "low": [0, 1, 1], "high": [1, 2, 3]"#;
    assert_eq!(
        render_svg(&figure(&format!(r#"{band}, "median_z": 1}}"#))),
        render_svg(&figure(&format!("{band}}}")))
    );
    // no area (every edge a gap): the empty group of the band, then its median over the curve
    let no_area = kinds(&figure(
        r#"{"id": "b", "kind": "band", "x": [0, 1, 2], "low": [null, null, null],
            "high": [null, null, null], "median": [0.5, 1.5, 2], "median_z": 1}"#,
    ));
    assert_eq!(
        no_area,
        [
            ("b".into(), "sbmlsim-element sbmlsim-band".into(), 0),
            ("c".into(), "sbmlsim-element sbmlsim-curve".into(), 1),
            (
                "b".into(),
                "sbmlsim-element sbmlsim-band sbmlsim-median".into(),
                1
            ),
        ]
    );
}

#[test]
fn median_z_is_a_number_of_a_band() {
    let band = r#"{"id": "b", "kind": "band", "x": [0, 1], "low": [0, 0], "high": [1, 1],
        "median": [0.5, 0.5], "median_z": "high"}"#;
    let json = format!(
        r#"{{"contract": "figure/1", "width": 400, "height": 300,
            "grid": {{"rows": 1, "columns": 1}},
            "plots": [{{"id": "p", "row": 0, "column": 0, "x": {{}}, "y": {{}},
                "elements": [{band}]}}]}}"#
    );
    let e = parse(&json).expect_err("a text is refused");
    assert!(
        e.path.starts_with("plots[0].elements[0]") && e.message.contains("f64"),
        "{} {}",
        e.path,
        e.message
    );
    let curve = json.replace(
        r#""kind": "band", "x": [0, 1], "low": [0, 0], "high": [1, 1],
        "median": [0.5, 0.5], "median_z": "high""#,
        r#""kind": "curve", "x": [0, 1], "y": [0, 1], "median_z": 1"#,
    );
    assert_ne!(curve, json);
    let e = parse(&curve).expect_err("a field of a band is refused on a curve");
    assert!(e.message.contains("median_z"), "{} {}", e.path, e.message);
}

/// The pixel of a value of the linear axes of the plot `k`.
fn pixel(g: &Geometry, k: usize, x: f64, y: f64) -> (f64, f64) {
    let p = &g.plots[k];
    let share = |s: &sbmlsim_plot::Scale, v: f64| (v - s.low) / (s.high - s.low);
    (
        p.rect.x + share(&p.x, x) * p.rect.width,
        p.rect.y + p.rect.height - share(&p.y, y) * p.rect.height,
    )
}

/// The x and median of a band of the fixture.
fn median_of(f: &Figure, plot: usize, id: &str) -> (Vec<f64>, Vec<f64>) {
    let e = f.plots[plot]
        .elements
        .iter()
        .find(|e| e.id.ends_with(id))
        .unwrap();
    match &e.kind {
        ElementKind::Band {
            x, median: Some(m), ..
        } => (x.clone(), m.clone()),
        _ => panic!("no band {id}"),
    }
}

#[test]
fn a_pick_on_a_median_at_its_own_z_is_its_band() {
    let f = spec(&spec_text("v051"));
    let g = geometry(&f);
    // the median of the low dose at 4 h lies inside the area of the high dose, which is drawn
    // after the low dose
    let (x, m) = median_of(&f, 1, "low_dose");
    let i = 8;
    assert_eq!(x[i], 4.0);
    for (k, plot, expected) in [
        // drawn with its area, the median is covered by the area of the high dose, which wins
        (0, "with_area", "high_dose"),
        // drawn over the areas, it is the band of the low dose, also beside the centre of the
        // line on its stroke (half its width of 2 pixels)
        (1, "own_z", "low_dose"),
    ] {
        let (px, py) = pixel(&g, k, x[i], m[i]);
        for dy in [0.0, 0.8, -0.8] {
            let p = pick(&f, px, py + dy, 5.0).expect("a pick");
            assert_eq!(
                (p.plot.as_str(), p.element.as_str()),
                (plot, format!("{plot}_{expected}").as_str()),
                "{dy}"
            );
            assert_eq!(p.legend.as_deref(), Some(expected));
            assert_eq!(p.index, i);
            let keys: Vec<&str> = p.values.keys().map(String::as_str).collect();
            assert_eq!(keys, ["high", "low", "median", "x"]);
        }
    }
    // the band of the low dose with its label and values, as it is picked inside its area
    let (px, py) = pixel(&g, 1, x[i], m[i]);
    let p = pick(&f, px, py + 0.8, 5.0).unwrap();
    assert_eq!(p.label.as_deref(), Some("10 mg"));
    assert_eq!(p.values["x"], 4.0);
    assert_eq!(p.values["median"], m[i]);
    // off the stroke the area of the high dose, drawn after the area of the low dose, wins
    let p = pick(&f, px, py + 2.0, 5.0).unwrap();
    assert_eq!(p.element, "own_z_high_dose");
    // between two points the median picks its nearer end
    let (ax, ay) = pixel(&g, 1, x[i], m[i]);
    let (bx, by) = pixel(&g, 1, x[i + 1], m[i + 1]);
    let (qx, qy) = (ax + 0.3 * (bx - ax), ay + 0.3 * (by - ay));
    let p = pick(&f, qx, qy, 5.0).unwrap();
    assert_eq!((p.element.as_str(), p.index), ("own_z_low_dose", i));
}

/// A figure of one plot of 400 x 300 with these extra plot fields and elements.
fn one_plot(extra: &str, elements: &str) -> Figure {
    spec(&format!(
        r#"{{"contract": "figure/1", "width": 400, "height": 300,
            "grid": {{"rows": 1, "columns": 1}},
            "plots": [{{"id": "p", "row": 0, "column": 0,
                "x": {{"min": 0, "max": 4}}, "y": {{"min": 0, "max": 4}} {extra},
                "elements": [{elements}]}}]}}"#
    ))
}

/// The pixel of a value of the plot of [`one_plot`], on the left or right y axis.
fn at(g: &Geometry, x: f64, y: f64, right: bool) -> (f64, f64) {
    let p = &g.plots[0];
    let ys = if right { p.y2.as_ref().unwrap() } else { &p.y };
    let share = |s: &sbmlsim_plot::Scale, v: f64| (v - s.low) / (s.high - s.low);
    (
        p.rect.x + share(&p.x, x) * p.rect.width,
        p.rect.y + p.rect.height - share(ys, y) * p.rect.height,
    )
}

#[test]
fn a_band_of_the_right_axis_draws_and_picks_its_median_at_its_own_z() {
    // the band of the right axis: its area under the area and the curve of the left axis, its
    // median over them (the overlay chart of the right axis writes both groups)
    let f = one_plot(
        r#", "y2": {"min": 0, "max": 40}"#,
        r#"{"id": "b", "axis": "y2", "kind": "band", "x": [0, 1, 2, 3, 4],
            "low": [5, 10, 10, 10, 5], "high": [15, 30, 30, 30, 15],
            "median": [10, 20, 20, 20, 10], "z": -0.5, "median_z": 1},
           {"id": "a", "kind": "area", "x": [0, 1, 2, 3, 4], "from": [1, 1, 1, 1, 1],
            "to": [3, 3, 3, 3, 3]},
           {"id": "c", "kind": "curve", "x": [0, 4], "y": [0.5, 0.5]}"#,
    );
    let svg = render_svg(&f);
    let doc = Document::parse(&svg).unwrap();
    let drawn: Vec<(String, bool)> = doc
        .descendants()
        .filter(|n| n.has_tag_name("g") && n.attribute("data-element").is_some())
        .map(|n| {
            (
                n.attribute("data-element").unwrap().to_string(),
                n.attribute("class").unwrap().contains("sbmlsim-median"),
            )
        })
        .collect();
    let expected: Vec<(String, bool)> = [("b", false), ("a", false), ("c", false), ("b", true)]
        .iter()
        .map(|(id, m)| (id.to_string(), *m))
        .collect();
    assert_eq!(drawn, expected);
    // the median at 2 lies in the area of the left axis, which is drawn over the area of the
    // band: on the stroke of the median the band, beside it the area
    let g = geometry(&f);
    let (px, py) = at(&g, 2.0, 20.0, true);
    let p = pick(&f, px, py + 0.8, 5.0).expect("a pick");
    assert_eq!((p.element.as_str(), p.index), ("b", 2));
    assert_eq!(p.values["median"], 20.0);
    assert_eq!(pick(&f, px, py + 3.0, 5.0).unwrap().element, "a");
}

#[test]
fn a_median_at_its_own_z_breaks_at_a_gap_as_drawn() {
    // the median has a gap at 2; the area `a` over the band is drawn after the area of the band
    let f = one_plot(
        "",
        r#"{"id": "b", "kind": "band", "x": [0, 1, 2, 3, 4], "low": [0, 1, 1, 1, 0],
            "high": [2, 3, 3, 3, 2], "median": [1, 2, null, 2, 1], "z": -0.5, "median_z": 1},
           {"id": "a", "kind": "area", "x": [0, 1, 2, 3, 4], "from": [1.5, 1.5, 1.5, 1.5, 1.5],
            "to": [2.5, 2.5, 2.5, 2.5, 2.5]}"#,
    );
    // the median is drawn in two runs, none across the gap
    let svg = render_svg(&f);
    let doc = Document::parse(&svg).unwrap();
    let median = doc
        .descendants()
        .find(|n| {
            n.attribute("data-element") == Some("b")
                && n.attribute("class").unwrap().contains("sbmlsim-median")
        })
        .unwrap();
    let runs: usize = median
        .descendants()
        .filter_map(|n| n.attribute("d"))
        .map(|d| d.matches('M').count())
        .sum();
    assert_eq!(runs, 2);
    let g = geometry(&f);
    // in the gap the area over the band, as where no median is drawn
    let (px, py) = at(&g, 2.0, 2.0, false);
    assert_eq!(pick(&f, px, py, 5.0).unwrap().element, "a");
    // between the columns, where a line across the gap would be, nothing
    let (px, py) = at(&g, 1.5, 2.0, false);
    assert_eq!(pick(&f, px, py, 5.0), None);
    // on the runs of the median the band, at the nearer end of a segment
    let (px, py) = at(&g, 1.0, 2.0, false);
    let p = pick(&f, px, py, 5.0).unwrap();
    assert_eq!((p.element.as_str(), p.index), ("b", 1));
    let (px, py) = at(&g, 3.25, 1.75, false);
    let p = pick(&f, px, py, 5.0).unwrap();
    assert_eq!((p.element.as_str(), p.index), ("b", 3));
}
