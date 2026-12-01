//! The polygons coloured by value of 0.52.0: the lobule of pkpdsim, the colour of a value which
//! is no value, the scale of one value with its colour bar, the pick of a polygon and the
//! checks of the spec.

mod support;

use roxmltree::{Document, Node};
use sbmlsim_plot::{
    ColorScale, ColorScaleName, NO_VALUE_COLOR, color_scale, parse, pick, polygon_colors,
    render_svg,
};
use serde_json::{Value, json};
use support::{assert_golden, spec_text};

/// Renders a figure of JSON text.
fn render(json: &str) -> String {
    render_svg(&parse(json).unwrap_or_else(|e| panic!("{e}")))
}

/// A figure of one plot on the square from 0 to 10 with the given elements and plot fields.
fn figure(elements: Value, extra: Value) -> Value {
    let mut plot = json!({
        "id": "p", "row": 0, "column": 0,
        "x": {"min": 0, "max": 10}, "y": {"min": 0, "max": 10},
        "legend": false,
        "elements": elements,
    });
    if let (Some(plot), Value::Object(extra)) = (plot.as_object_mut(), extra) {
        plot.extend(extra);
    }
    json!({
        "contract": "figure/1", "width": 400, "height": 400,
        "grid": {"rows": 1, "columns": 1},
        "plots": [plot],
    })
}

/// A `polygons` element of the unit squares at `(2k, 0)`, one per value.
fn squares(values: Value, scale: Value) -> Value {
    let n = values.as_array().unwrap().len();
    let rings: Vec<Value> = (0..n)
        .map(|k| {
            let x = 2.0 * k as f64;
            json!([[[x, 0.0], [x + 1.0, 0.0], [x + 1.0, 1.0], [x, 1.0]]])
        })
        .collect();
    let ids: Vec<String> = (0..n).map(|k| format!("s{k}")).collect();
    json!({
        "id": "map", "kind": "polygons",
        "rings": rings, "polygon_ids": ids, "values": values, "scale": scale,
    })
}

/// The paths of the polygons of an element by their position: `(index, id, path)`.
fn polygon_paths<'a>(doc: &'a Document<'a>, element: &str) -> Vec<(usize, String, Node<'a, 'a>)> {
    let group = doc
        .descendants()
        .find(|n| n.has_tag_name("g") && n.attribute("data-element") == Some(element))
        .unwrap_or_else(|| panic!("no group of {element}"));
    group
        .descendants()
        .filter(|n| n.has_tag_name("path") && n.has_attribute("data-index"))
        .map(|n| {
            let index = n.attribute("data-index").unwrap().parse().unwrap();
            let id = n.attribute("data-polygon").unwrap().to_string();
            (index, id, n)
        })
        .collect()
}

/// The rings of a `d` of `M`, `L` and `Z`, moved by `(dx, dy)`: the points of every subpath.
fn rings_of(d: &str, (dx, dy): (f64, f64)) -> Vec<Vec<(f64, f64)>> {
    d.split_terminator('Z')
        .map(|ring| {
            ring.split(['M', 'L'])
                .filter(|p| !p.is_empty())
                .map(|p| {
                    let (x, y) = p.split_once(' ').unwrap();
                    (
                        x.parse::<f64>().unwrap() + dx,
                        y.parse::<f64>().unwrap() + dy,
                    )
                })
                .collect()
        })
        .collect()
}

/// The translation of the nearest group around a node which has one, `(0, 0)` without.
fn translation(node: Node) -> (f64, f64) {
    node.ancestors()
        .find_map(|a| {
            a.attribute("transform")?
                .strip_prefix("translate(")?
                .strip_suffix(')')
                .map(str::to_string)
        })
        .map_or((0.0, 0.0), |t| {
            let (x, y) = t.split_once(' ').unwrap();
            (x.parse().unwrap(), y.parse().unwrap())
        })
}

/// A scale of a name between two values.
fn scale(name: ColorScaleName, low: f64, high: f64) -> ColorScale {
    ColorScale {
        name: Some(name),
        stops: None,
        low,
        high,
        center: None,
        log: false,
        gamma: None,
        start: 0.0,
        end: 1.0,
    }
}

/// The lobule of pkpdsim (`tests/specs/lobule.py`), the 20 bands of `lobule_bands(20)` with the
/// values 0..19 on viridis from 0 to 19, whose fills python computed and wrote as the colour of a
/// `polygon` element per band, drawn again as one `polygons` element coloured by the renderer:
/// every band has the paths of its rings and the fill of the hand-coloured figure, its outline
/// of 0.6 pixels in its own fill as the seams of pkpdsim.
#[test]
fn polygons_render_like_the_hand_coloured_lobule() {
    let hand: Value = serde_json::from_str(&spec_text("lobule")).unwrap();
    let elements = hand["plots"][0]["elements"].as_array().unwrap().clone();
    assert_eq!(elements.len(), 20, "a band per zone");
    let rings: Vec<Value> = elements.iter().map(|e| e["paths"].clone()).collect();
    let fills: Vec<String> = elements
        .iter()
        .map(|e| e["style"]["color"].as_str().unwrap().to_string())
        .collect();
    let ids: Vec<String> = (1..=20).map(|k| format!("z{k}")).collect();
    let values: Vec<f64> = (0..20).map(f64::from).collect();
    let mut coloured = hand.clone();
    coloured["plots"][0]["elements"] = json!([{
        "id": "lobule", "kind": "polygons",
        "rings": rings, "polygon_ids": ids, "values": values,
        "scale": {"name": "viridis", "low": 0, "high": 19},
        "stroke_width": 0.6,
    }]);

    let hand_svg = render(&hand.to_string());
    let svg = render(&coloured.to_string());
    let (hand_doc, doc) = (
        Document::parse(&hand_svg).unwrap(),
        Document::parse(&svg).unwrap(),
    );
    let mut points = 0;
    let polygons = polygon_paths(&doc, "lobule");
    assert_eq!(polygons.len(), 20);
    for (k, (index, id, path)) in polygons.iter().enumerate() {
        assert_eq!((*index, id.as_str()), (k, ids[k].as_str()));
        // the bands of the hand-coloured figure: a filled path and an outline per ring
        let band = hand_doc
            .descendants()
            .find(|n| n.attribute("data-element") == Some(&format!("p0-z{}", k + 1)))
            .unwrap();
        let hand_paths: Vec<Node> = band
            .descendants()
            .filter(|n| n.has_tag_name("path"))
            .collect();
        let filled: Vec<Vec<(f64, f64)>> = hand_paths
            .iter()
            .filter(|n| n.attribute("fill") != Some("none"))
            .flat_map(|n| rings_of(n.attribute("d").unwrap(), translation(*n)))
            .collect();
        assert_eq!(filled.len(), 12, "the twelve wedges of band {k}");
        // the crate draws the polygons in a group moved to the panel, Charton in the figure:
        // every point of every ring at the pixel of the hand-coloured figure, to the hundredth
        // of a pixel the SVG writes (the last decimal of a coordinate rounded on either side)
        let drawn = rings_of(path.attribute("d").unwrap(), translation(*path));
        assert_eq!(drawn.len(), filled.len(), "band {k}");
        for (ring, hand_ring) in drawn.iter().zip(&filled) {
            assert_eq!(ring.len(), hand_ring.len(), "band {k}");
            for (a, b) in ring.iter().zip(hand_ring) {
                let off = (a.0 - b.0).abs().max((a.1 - b.1).abs());
                assert!(off <= 0.01 + 1e-9, "band {k}: {a:?} and {b:?}");
                points += 1;
            }
        }
        for n in &hand_paths {
            let colour = n.attribute("fill").filter(|f| *f != "none");
            let colour = colour.or(n.attribute("stroke")).unwrap();
            assert_eq!(colour, fills[k], "the hand colour of band {k}");
        }
        assert_eq!(path.attribute("fill"), Some(fills[k].as_str()), "band {k}");
        assert_eq!(
            path.attribute("stroke"),
            Some(fills[k].as_str()),
            "band {k}"
        );
        let width = hand_paths
            .iter()
            .find_map(|n| n.attribute("stroke-width"))
            .unwrap();
        assert_eq!(path.attribute("stroke-width"), Some(width));
        assert_eq!(path.attribute("fill-rule"), Some("evenodd"));
    }
    let given: usize = rings
        .iter()
        .flat_map(|band| band.as_array().unwrap())
        .map(|ring| ring.as_array().unwrap().len())
        .sum();
    assert_eq!(points, given, "every point of every ring");
    // the colours python computed are the colours of the scale
    assert_eq!(
        color_scale(&scale(ColorScaleName::Viridis, 0.0, 19.0), &values),
        fills
    );
    assert_golden("lobule", &hand_svg);
}

/// A gap, a value which is not finite and, on a log scale, a value which is not positive have
/// no colour: such a polygon is drawn in `missing` (the light grey of a heatmap cell without a
/// value without one), never black and never transparent.
#[test]
fn a_value_which_is_not_finite_is_drawn_missing() {
    let viridis = json!({"name": "viridis", "low": 0, "high": 2});
    let mut element = squares(json!([0.0, null, 2.0]), viridis.clone());
    element["missing"] = json!("#f0f0f0");
    let svg = render(&figure(json!([element]), json!({})).to_string());
    let doc = Document::parse(&svg).unwrap();
    let fills: Vec<&str> = polygon_paths(&doc, "map")
        .iter()
        .map(|(_, _, n)| n.attribute("fill").unwrap())
        .collect();
    assert_eq!(fills, ["#440154", "#f0f0f0", "#fde725"]);
    for (_, _, n) in polygon_paths(&doc, "map") {
        assert!(!n.has_attribute("fill-opacity") && !n.has_attribute("opacity"));
    }

    // without `missing` the colour of a value which has none
    let svg = render(&figure(json!([squares(json!([null]), viridis)]), json!({})).to_string());
    let doc = Document::parse(&svg).unwrap();
    assert_eq!(
        polygon_paths(&doc, "map")[0].2.attribute("fill"),
        Some(NO_VALUE_COLOR)
    );

    // infinity is no JSON, but a value of the Rust API and of a page; the renderer and a page
    // colour alike
    let s = scale(ColorScaleName::Viridis, 0.0, 2.0);
    let values = [f64::INFINITY, f64::NEG_INFINITY, f64::NAN, 1.0];
    let colours = polygon_colors(&s, &values, "#f0f0f0");
    assert_eq!(colours[..3], ["#f0f0f0", "#f0f0f0", "#f0f0f0"]);
    assert_eq!(colours[3], color_scale(&s, &[1.0])[0]);
    let log = ColorScale {
        log: true,
        low: 1.0,
        high: 100.0,
        ..s
    };
    assert_eq!(
        polygon_colors(&log, &[0.0, -1.0, 10.0], "#f0f0f0"),
        ["#f0f0f0", "#f0f0f0", color_scale(&log, &[10.0])[0].as_str()]
    );
}

/// A readout which is the same in every zone (a scale whose low end is its high end, e.g. at
/// the time 0) divides by no zero: every polygon is drawn in the middle colour of the part of
/// the map, and the colour bar of the scale is that one colour with one tick at its middle.
#[test]
fn a_constant_readout_draws_the_middle_colour() {
    let one = json!({"name": "viridis", "low": 5, "high": 5, "start": 0.0, "end": 0.8});
    let elements = json!([squares(json!([5.0, 5.0, null]), one.clone())]);
    let bar = json!({"colorbars": [{"scale": one, "label": "ATP [mM]"}]});
    let svg = render(&figure(elements, bar).to_string());
    let doc = Document::parse(&svg).unwrap();
    let middle = color_scale(&scale(ColorScaleName::Viridis, 0.0, 1.0), &[0.4])[0].clone();
    let fills: Vec<&str> = polygon_paths(&doc, "map")
        .iter()
        .map(|(_, _, n)| n.attribute("fill").unwrap())
        .collect();
    assert_eq!(fills, [middle.as_str(), middle.as_str(), NO_VALUE_COLOR]);

    // the gradient of the bar is the middle colour from end to end
    let gradient = doc
        .descendants()
        .find(|n| n.has_tag_name("linearGradient"))
        .expect("the gradient of the bar");
    let stops: Vec<&str> = gradient
        .children()
        .filter_map(|n| n.attribute("stop-color"))
        .collect();
    assert!(
        !stops.is_empty() && stops.iter().all(|c| *c == middle),
        "{stops:?}"
    );
    // one tick, labelled with the value, at the middle of the bar
    let bar_group = doc
        .descendants()
        .find(|n| n.attribute("class") == Some("sbmlsim-colorbar"))
        .expect("the group of the bar");
    let labels: Vec<&str> = bar_group
        .descendants()
        .filter(|n| n.has_tag_name("text"))
        .filter_map(|n| n.text())
        .collect();
    assert_eq!(labels, ["5", "ATP [mM]"], "{svg}");
    let rect = bar_group
        .descendants()
        .find(|n| n.has_tag_name("rect") && n.attribute("fill").is_some_and(|f| f.contains("url(")))
        .expect("the bar");
    let number = |n: Node, name: &str| n.attribute(name).unwrap().parse::<f64>().unwrap();
    let tick = bar_group
        .descendants()
        .find(|n| n.has_tag_name("text") && n.text() == Some("5"))
        .unwrap();
    let middle_y = number(rect, "y") + number(rect, "height") / 2.0;
    assert!((number(tick, "y") - middle_y).abs() < 0.01, "{svg}");

    // a log scale of one value alike, and the categorical bar of one band
    let log = json!({"name": "viridis", "low": 3, "high": 3, "log": true});
    let elements = json!([squares(json!([3.0]), log.clone())]);
    let bars = json!({"colorbars": [{"scale": log}, {"scale": {"name": "viridis", "low": 2, "high": 2}, "categorical": true}]});
    let svg = render(&figure(elements, bars).to_string());
    let doc = Document::parse(&svg).unwrap();
    let full_middle = color_scale(&scale(ColorScaleName::Viridis, 0.0, 1.0), &[0.5])[0].clone();
    assert_eq!(
        polygon_paths(&doc, "map")[0].2.attribute("fill"),
        Some(full_middle.as_str())
    );
    // a scale whose low end is above its high end stays refused
    let wrong = figure(
        json!([squares(
            json!([1.0]),
            json!({"name": "viridis", "low": 2, "high": 1})
        )]),
        json!({}),
    );
    let e = parse(&wrong.to_string()).unwrap_err().to_string();
    assert!(e.contains("plots[0].elements[0].scale.high"), "{e}");
}

/// A pointer in a polygon picks it, by its position and its id, with its value; a pointer in
/// the hole of a polygon picks it only within the reach of its edge; a polygon without a value
/// is picked without one.
#[test]
fn a_pointer_in_a_polygon_picks_it() {
    let mut element = squares(
        json!([1.0, null]),
        json!({"name": "viridis", "low": 0, "high": 2}),
    );
    // a frame around (6, 6) with a hole
    element["rings"].as_array_mut().unwrap().push(json!([
        [[4, 4], [8, 4], [8, 8], [4, 8]],
        [[5, 5], [7, 5], [7, 7], [5, 7]],
    ]));
    element["polygon_ids"]
        .as_array_mut()
        .unwrap()
        .push(json!("frame"));
    element["values"].as_array_mut().unwrap().push(json!(2.0));
    let spec = figure(json!([element]), json!({})).to_string();
    let f = parse(&spec).unwrap();
    let g = sbmlsim_plot::geometry(&f);
    let r = g.plots[0].rect;
    let at = |x: f64, y: f64| (r.x + r.width * x / 10.0, r.y + r.height * (1.0 - y / 10.0));

    let (x, y) = at(0.5, 0.5);
    let hit = pick(&f, x, y, 4.0).expect("the first square");
    assert_eq!((hit.element.as_str(), hit.index), ("map", 0));
    assert_eq!(hit.label.as_deref(), Some("s0"));
    assert_eq!(hit.values.get("value"), Some(&1.0));

    let (x, y) = at(2.5, 0.5);
    let hit = pick(&f, x, y, 4.0).expect("the square without a value");
    assert_eq!((hit.index, hit.label.as_deref()), (1, Some("s1")));
    assert!(hit.values.is_empty(), "{:?}", hit.values);

    let (x, y) = at(4.5, 4.5);
    let hit = pick(&f, x, y, 4.0).expect("the frame");
    assert_eq!((hit.index, hit.label.as_deref()), (2, Some("frame")));
    assert_eq!(hit.values.get("value"), Some(&2.0));
    // the middle of the hole is far from every edge
    let (x, y) = at(6.0, 6.0);
    assert!(pick(&f, x, y, 4.0).is_none());
    // and nothing between the squares beyond the reach
    let (x, y) = at(1.5, 3.0);
    assert!(pick(&f, x, y, 4.0).is_none());
}

/// The fields of a `polygons` element are checked: one id and one value per polygon, ids
/// unique, every polygon a ring and every ring three points, colours `#rrggbb` and a width not
/// negative; the element takes no field of another kind and round trips.
#[test]
fn the_fields_of_polygons_are_checked() {
    let base = squares(
        json!([1.0, 2.0]),
        json!({"name": "viridis", "low": 0, "high": 2}),
    );
    let refused = |change: &dyn Fn(&mut Value), path: &str| {
        let mut element = base.clone();
        change(&mut element);
        let e = parse(&figure(json!([element]), json!({})).to_string())
            .unwrap_err()
            .to_string();
        assert!(e.contains(path), "{path}: {e}");
    };
    refused(
        &|e| e["polygon_ids"] = json!(["a"]),
        "elements[0].polygon_ids",
    );
    refused(&|e| e["values"] = json!([1.0]), "elements[0].values");
    refused(
        &|e| e["polygon_ids"] = json!(["a", "a"]),
        "elements[0].polygon_ids[1]",
    );
    refused(&|e| e["rings"][1] = json!([]), "elements[0].rings[1]");
    refused(
        &|e| e["rings"][0][0] = json!([[0, 0], [1, 1]]),
        "elements[0].rings[0][0]",
    );
    refused(&|e| e["missing"] = json!("grey"), "elements[0].missing");
    refused(&|e| e["stroke"] = json!("#12345"), "elements[0].stroke");
    refused(
        &|e| e["stroke_width"] = json!(-1),
        "elements[0].stroke_width",
    );
    refused(&|e| e["paths"] = json!([]), "paths");
    refused(
        &|e| e["coordinates"] = json!("axes"),
        "elements[0].coordinates",
    );

    let mut full = base.clone();
    full["missing"] = json!("#f0f0f0");
    full["stroke"] = json!("#ffffff");
    full["stroke_width"] = json!(1.5);
    full["pickable"] = json!(true);
    full["values"] = json!([1.0, null]);
    let spec = figure(json!([full.clone()]), json!({}));
    let back: Value = serde_json::to_value(parse(&spec.to_string()).unwrap()).unwrap();
    assert_eq!(
        back["plots"][0]["elements"][0]["values"],
        json!([1.0, null])
    );
    for field in [
        "rings",
        "polygon_ids",
        "missing",
        "stroke",
        "stroke_width",
        "pickable",
    ] {
        assert_eq!(
            back["plots"][0]["elements"][0][field], full[field],
            "{field}"
        );
    }
    // the defaults are not written
    let back: Value =
        serde_json::to_value(parse(&figure(json!([base]), json!({})).to_string()).unwrap())
            .unwrap();
    let written = back["plots"][0]["elements"][0].as_object().unwrap();
    for field in ["missing", "stroke", "stroke_width", "pickable"] {
        assert!(!written.contains_key(field), "{field}");
    }
}

/// The polygons, their outline and the colour bars of 0.52.0 in one figure: a map with a gap
/// and white outlines, the map of a constant readout and their bars.
#[test]
fn golden_v052() {
    assert_golden("v052", &render(&spec_text("v052")));
}
