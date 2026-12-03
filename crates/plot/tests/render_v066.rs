//! The room of the tick labels of an axis (`tick_label_room`, since 0.66.0): the axis keeps the
//! room of a tick label of a width, so the plot area stays at the same pixels whatever tick
//! labels the axis draws, also without ticks.

mod support;

use roxmltree::Document;
use sbmlsim_plot::{Figure, geometry, parse, render_svg, text_width};
use serde_json::{Value, json};
use support::{assert_golden, spec_text};

/// The tick font of the fixtures, the default one.
const TICK: f64 = 11.0;
/// The room of the y axis of the fixtures, in pixels.
const Y_ROOM: f64 = 50.0;
/// The room of the x axis of the fixtures, in pixels.
const X_ROOM: f64 = 48.0;

/// Parses a figure of JSON text.
fn spec(json: &str) -> Figure {
    parse(json).unwrap_or_else(|e| panic!("{e}"))
}

/// The message of a spec the renderer refuses.
fn refused(json: &str) -> String {
    match parse(json) {
        Ok(_) => panic!("the spec was taken: {json}"),
        Err(e) => e.to_string(),
    }
}

/// A figure of one plot whose axes have the ticks and labels given, `None` the ticks the axis
/// computes, and the rooms given.
fn figure(
    x: (Option<Vec<f64>>, Option<Vec<&str>>),
    y: (Option<Vec<f64>>, Option<Vec<&str>>),
    rooms: (Option<f64>, Option<f64>),
    data: bool,
) -> String {
    let axis = |label: &str,
                (min, max): (f64, f64),
                ticks: &(Option<Vec<f64>>, Option<Vec<&str>>),
                room: Option<f64>| {
        let mut a = json!({"label": label, "min": min, "max": max});
        if let Some(t) = &ticks.0 {
            a["ticks"] = json!(t);
        }
        if let Some(l) = &ticks.1 {
            a["tick_labels"] = json!(l);
        }
        if let Some(r) = room {
            a["tick_label_room"] = json!(r);
        }
        a
    };
    let elements = if data {
        json!([{"id": "c", "kind": "curve", "x": [0, 5, 10], "y": [-0.0025, 0.0, 0.0012]}])
    } else {
        json!([])
    };
    json!({
        "contract": "figure/1",
        "width": 360,
        "height": 240,
        "grid": {"rows": 1, "columns": 1},
        "plots": [{
            "id": "p", "row": 0, "column": 0, "legend": false,
            "x": axis("time", (0.0, 10.0), &x, rooms.0),
            "y": axis("rate", (-0.003, 0.002), &y, rooms.1),
            "elements": elements,
        }],
    })
    .to_string()
}

/// The paths of the lines of the axes of an SVG, in the order of the drawing.
fn axis_lines(svg: &str) -> Vec<String> {
    let doc = Document::parse(svg).unwrap();
    let lines: Vec<String> = doc
        .descendants()
        .filter(|n| n.attribute("class") == Some("charton-axis-line"))
        .filter_map(|g| g.children().find(|c| c.has_tag_name("path")))
        .map(|p| p.attribute("d").unwrap().to_string())
        .collect();
    assert!(!lines.is_empty(), "no axis line in {svg}");
    lines
}

/// The panel of the one plot of a figure, from its geometry.
fn panel(json: &str) -> Value {
    serde_json::to_value(geometry(&spec(json)).plots[0].rect).unwrap()
}

/// The three states of the axes of a frame: no ticks, short labels and labels of six and seven
/// characters, of a figure with data or without.
fn states(rooms: (Option<f64>, Option<f64>), data: bool) -> Vec<String> {
    vec![
        figure((Some(vec![]), None), (Some(vec![]), None), rooms, data),
        figure(
            (Some(vec![0.0, 10.0]), Some(vec!["0", "1"])),
            (Some(vec![0.0]), Some(vec!["0"])),
            rooms,
            data,
        ),
        figure(
            (Some(vec![0.0, 10.0]), Some(vec!["0.0012", "-0.0025"])),
            (
                Some(vec![-0.0025, 0.0, 0.0012]),
                Some(vec!["-0.0025", "0", "0.0012"]),
            ),
            rooms,
            data,
        ),
    ]
}

#[test]
fn golden_v066() {
    assert_golden("v066", &render_svg(&spec(&spec_text("v066"))));
}

#[test]
fn the_plot_area_is_the_same_whatever_the_tick_labels() {
    // the labels fit into the rooms, so the rooms decide the margins
    assert!(text_width("-0.0025", TICK) < Y_ROOM);
    assert!(text_width("-0.0025", TICK) < X_ROOM);
    for data in [false, true] {
        let figures = states((Some(X_ROOM), Some(Y_ROOM)), data);
        let lines: Vec<Vec<String>> = figures
            .iter()
            .map(|f| axis_lines(&render_svg(&spec(f))))
            .collect();
        assert_eq!(lines[0], lines[1], "no ticks and short labels, data {data}");
        assert_eq!(lines[1], lines[2], "short and long labels, data {data}");
        let panels: Vec<Value> = figures.iter().map(|f| panel(f)).collect();
        assert_eq!(panels[0], panels[1]);
        assert_eq!(panels[1], panels[2]);
    }
}

#[test]
fn without_the_room_the_plot_area_follows_the_tick_labels() {
    let figures = states((None, None), true);
    let lines: Vec<Vec<String>> = figures
        .iter()
        .map(|f| axis_lines(&render_svg(&spec(f))))
        .collect();
    assert_ne!(lines[1], lines[2]);
    assert_ne!(lines[0], lines[2]);
}

#[test]
fn the_room_is_at_least_the_one_of_the_labels() {
    // the room of the labels of six and seven characters, which the margin does not go below
    let [_, _, long] = &states((None, None), true)[..] else {
        unreachable!()
    };
    let [_, _, kept] = &states((Some(X_ROOM), Some(Y_ROOM)), true)[..] else {
        unreachable!()
    };
    let (free, room) = (panel(long), panel(kept));
    let f = |v: &Value, k: &str| v[k].as_f64().unwrap();
    assert!(f(&room, "x") >= f(&free, "x"), "{room} {free}");
    assert!(f(&room, "width") <= f(&free, "width"), "{room} {free}");
}

#[test]
fn a_label_wider_than_the_room_grows_the_margin() {
    let narrow = |labels: Vec<&str>| {
        figure(
            (None, None),
            (Some(vec![-0.0025, 0.0, 0.0012]), Some(labels)),
            (None, Some(10.0)),
            true,
        )
    };
    let short = panel(&narrow(vec!["a", "b", "c"]));
    let wide = panel(&narrow(vec!["-0.0025", "0", "0.0012"]));
    assert!(
        wide["x"].as_f64().unwrap() > short["x"].as_f64().unwrap(),
        "{wide} {short}"
    );
}

#[test]
fn hidden_tick_labels_keep_the_room() {
    let shown = figure(
        (None, None),
        (None, None),
        (Some(X_ROOM), Some(Y_ROOM)),
        true,
    );
    let mut v: Value = serde_json::from_str(&shown).unwrap();
    v["plots"][0]["x"]["ticks_visible"] = json!(false);
    v["plots"][0]["y"]["ticks_visible"] = json!(false);
    let hidden = v.to_string();
    assert_eq!(
        axis_lines(&render_svg(&spec(&shown))),
        axis_lines(&render_svg(&spec(&hidden)))
    );
}

#[test]
fn the_right_and_top_axes_keep_their_room() {
    let with = |labels: &[&str]| {
        let mut v: Value = serde_json::from_str(&figure(
            (None, None),
            (None, None),
            (Some(X_ROOM), Some(Y_ROOM)),
            true,
        ))
        .unwrap();
        let ticks: Vec<f64> = (0..labels.len()).map(|k| k as f64 / 4.0).collect();
        let axis = json!({"min": 0, "max": 1, "ticks": ticks, "tick_labels": labels,
                          "tick_label_room": Y_ROOM});
        v["plots"][0]["y2"] = axis.clone();
        v["plots"][0]["x2"] = axis;
        v.to_string()
    };
    let lines = |labels: &[&str]| axis_lines(&render_svg(&spec(&with(labels))));
    assert_eq!(lines(&[]), lines(&["0", "1"]));
    assert_eq!(lines(&["0", "1"]), lines(&["0.0012", "-0.0025", "0"]));
}

#[test]
fn the_field_round_trips_and_is_checked() {
    let f = spec(&spec_text("v066"));
    let text = serde_json::to_string(&f).unwrap();
    assert_eq!(spec(&text), f);
    assert!(text.contains(r#""tick_label_room":50.0"#), "{text}");
    // a figure of before writes no room
    let text = serde_json::to_string(&spec(&spec_text("curve"))).unwrap();
    assert!(!text.contains("tick_label_room"), "{text}");
    for bad in ["-1", "1e400"] {
        let json = figure((None, None), (None, None), (None, None), true).replace(
            r#""label":"rate""#,
            &format!(r#""label":"rate","tick_label_room":{bad}"#),
        );
        let message = refused(&json);
        assert!(
            message.contains("plots[0].y.tick_label_room") || message.contains("tick_label_room"),
            "{message}"
        );
    }
}

/// The sides of the axes a plot lays out, its axis of each in the spec.
const SIDES: [&str; 4] = ["x", "y", "x2", "y2"];

/// The tick labels of the frames of a population, from one to five digits.
const LABEL_SETS: [&[&str]; 7] = [
    &["0"],
    &["0", "5", "10"],
    &["0", "0.5", "1"],
    &["0", "0.000"],
    &["0", "250", "500"],
    &["0", "1000", "2000"],
    &["0", "5000", "10000", "15000", "20000"],
];

/// A figure of one plot `width` pixels wide whose axis `side` has the tick labels given (no
/// ticks for none, spread over the axis with the last at its end) rotated by `rotation`, and
/// the room given; the other axes have no ticks, and every axis a title with `titles`.
fn side_figure(
    side: &str,
    labels: &[&str],
    room: Option<f64>,
    rotation: f64,
    width: f64,
    titles: bool,
) -> String {
    let bare = |title: &str| {
        let mut a = json!({"min": 0, "max": 1, "ticks": []});
        if titles {
            a["label"] = json!(title);
        }
        a
    };
    let mut axis = bare(side);
    let n = labels.len();
    let ticks: Vec<f64> = (0..n)
        .map(|k| {
            if n == 1 {
                1.0
            } else {
                k as f64 / (n - 1) as f64
            }
        })
        .collect();
    axis["ticks"] = json!(ticks);
    if n > 0 {
        axis["tick_labels"] = json!(labels);
    }
    if let Some(r) = room {
        axis["tick_label_room"] = json!(r);
    }
    if rotation != 0.0 {
        axis["tick_rotation"] = json!(rotation);
    }
    let mut plot = json!({
        "id": "p", "row": 0, "column": 0, "legend": false,
        "x": bare("x"), "y": bare("y"), "elements": [],
    });
    plot[side] = axis;
    json!({
        "contract": "figure/1",
        "width": width,
        "height": 240,
        "grid": {"rows": 1, "columns": 1},
        "plots": [plot],
    })
    .to_string()
}

/// The axis lines and the panel of a figure, what a room keeps in place.
fn layout(json: &str) -> (Vec<String>, Value) {
    (axis_lines(&render_svg(&spec(json))), panel(json))
}

/// The width of the widest of the tick labels, measured at the tick font.
fn widest(labels: &[&str]) -> f64 {
    labels
        .iter()
        .map(|l| text_width(l, TICK))
        .fold(0.0, f64::max)
}

#[test]
fn a_room_of_the_widest_label_takes_what_the_label_takes() {
    // every side, rotated or not, with and without titles, at three widths: the room of the
    // width of the widest label keeps the axes and the panel where the labels put them with
    // the room, the label alone and no tick at all
    for side in SIDES {
        for rotation in [0.0, 30.0, 90.0] {
            for width in [240.0, 360.0, 640.0] {
                for titles in [false, true] {
                    for labels in LABEL_SETS {
                        let room = Some(widest(labels));
                        let widest_label = *labels
                            .iter()
                            .max_by(|a, b| text_width(a, TICK).total_cmp(&text_width(b, TICK)))
                            .unwrap();
                        let at = |labels: &[&str]| {
                            layout(&side_figure(side, labels, room, rotation, width, titles))
                        };
                        let kept = at(&[]);
                        let case = format!("{side} {rotation} {width} {titles} {labels:?}");
                        assert_eq!(at(labels), kept, "the labels, {case}");
                        assert_eq!(at(&[widest_label]), kept, "the widest label, {case}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_room_holds_every_label_it_fits() {
    // the room of the widest label of all the frames keeps every frame at the same pixels
    let all: Vec<&str> = LABEL_SETS.iter().flat_map(|s| s.iter().copied()).collect();
    let room = Some(widest(&all));
    for side in SIDES {
        for rotation in [0.0, 45.0] {
            for width in [240.0, 360.0, 640.0] {
                let at = |labels: &[&str]| {
                    layout(&side_figure(side, labels, room, rotation, width, false))
                };
                let kept = at(&[]);
                for labels in LABEL_SETS {
                    assert_eq!(at(labels), kept, "{side} {rotation} {width} {labels:?}");
                }
            }
        }
    }
}

#[test]
fn a_room_of_the_measured_width_is_the_margin_of_the_label() {
    // the axes the writer lays out alone (`x2`, `y2`) and the bottom one, rotated or not:
    // the room of the width of a label is the margin the label takes without a room
    let labels = ["0", "5", "10", "0.000", "250", "1000", "20000", "-0.0025"];
    for side in ["x", "x2", "y2"] {
        for rotation in [0.0, 30.0, 90.0] {
            for width in [240.0, 360.0, 640.0] {
                for label in labels {
                    let room = Some(text_width(label, TICK));
                    assert_eq!(
                        layout(&side_figure(side, &[], room, rotation, width, false)),
                        layout(&side_figure(side, &[label], None, rotation, width, false)),
                        "{side} {rotation} {width} {label}"
                    );
                }
            }
        }
    }
    // the left axis, whose band Charton measures with its own estimate of the label: the room
    // of the margin a label takes, the left of its panel less the one without ticks (as the
    // population element of sbmlsim-web measures it), is that margin; `0.000` takes 27.5 px,
    // which a room of 27.5 laid out 4 px narrower before 0.66.1
    for width in [240.0, 360.0, 640.0] {
        let left = |labels: &[&str], room: Option<f64>| {
            panel(&side_figure("y", labels, room, 0.0, width, false))["x"]
                .as_f64()
                .unwrap()
        };
        for label in labels {
            let taken = left(&[label], None) - left(&[], None);
            assert!(
                text_width(label, TICK) >= taken,
                "the width of {label} reserves its margin"
            );
            assert_eq!(
                layout(&side_figure("y", &[], Some(taken), 0.0, width, false)),
                layout(&side_figure("y", &[label], None, 0.0, width, false)),
                "y {width} {label}"
            );
        }
        let zero = left(&["0.000"], None) - left(&[], None);
        assert!((zero - 27.5).abs() < 1e-9, "{zero}");
    }
}

#[test]
fn the_room_takes_the_band_of_a_label_of_its_width() {
    // a frame without titles, where the band of the labels and not the title sets the margin:
    // the room of `0.000` lays the left axis out where `0.000` puts it with the room, not the
    // 4 px narrower margin of 0.66.0
    let room = Some(text_width("0.000", TICK));
    let at = |labels: &[&str]| panel(&side_figure("y", labels, room, 0.0, 360.0, false));
    assert_eq!(at(&[]), at(&["0.000"]));
    assert_eq!(at(&["0"]), at(&["0.000"]));
}
