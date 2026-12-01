//! The fields of `figure/1` since 0.55.0: the colour `currentColor`, a figure which is a
//! drawing (no paper, cropped to its panels) and the groups of elements.

mod support;

use roxmltree::{Document, Node};
use sbmlsim_plot::{CURRENT_COLOR, Figure, geometry, parse, pick, render_svg};
use support::{assert_golden, spec_text};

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

/// The figure of the fixture `v055` with a change of its JSON.
fn changed(f: impl FnOnce(&mut serde_json::Value)) -> String {
    let mut v: serde_json::Value = serde_json::from_str(&spec_text("v055")).unwrap();
    f(&mut v);
    v.to_string()
}

#[test]
fn golden_v055() {
    assert_golden("v055", &render_svg(&spec(&spec_text("v055"))));
}

#[test]
fn golden_v055_drawing() {
    assert_golden(
        "v055_drawing",
        &render_svg(&spec(&spec_text("v055_drawing"))),
    );
}

#[test]
fn the_fixtures_round_trip() {
    for name in ["v055", "v055_drawing"] {
        let f = spec(&spec_text(name));
        let text = serde_json::to_string(&f).unwrap();
        assert_eq!(spec(&text), f, "{name}");
    }
    let text = serde_json::to_string(&spec(&spec_text("v055_drawing"))).unwrap();
    assert!(text.contains(r#""drawing":true"#), "{text}");
    assert!(text.contains(r#""group":"pump""#), "{text}");
    assert!(text.contains(r#""color":"currentColor""#), "{text}");
    // a figure of before writes neither field
    let text = serde_json::to_string(&spec(&spec_text("curve"))).unwrap();
    assert!(
        !text.contains("drawing") && !text.contains("group"),
        "{text}"
    );
}

/// The group of the element of an id.
fn element<'a, 'i>(doc: &'a Document<'i>, id: &str) -> Node<'a, 'i> {
    doc.descendants()
        .find(|n| {
            n.has_tag_name("g")
                && n.attribute("data-element") == Some(id)
                && n.attribute("class")
                    .is_some_and(|c| c.split(' ').any(|k| k == "sbmlsim-element"))
        })
        .unwrap_or_else(|| panic!("no element {id}"))
}

/// The colours of the fills and strokes below a node, `none` left out.
fn colors(node: Node) -> Vec<String> {
    node.descendants()
        .flat_map(|n| [n.attribute("fill"), n.attribute("stroke")])
        .flatten()
        .filter(|c| *c != "none")
        .map(str::to_string)
        .collect()
}

#[test]
fn current_color_is_written_as_it_is() {
    let svg = render_svg(&spec(&spec_text("v055")));
    let doc = Document::parse(&svg).unwrap();
    // every element of the plot `ink` draws its lines, marks and texts in the ink of the page
    for id in ["ink_band", "ink_rule", "ink_text", "ink_polygon"] {
        let found = colors(element(&doc, id));
        assert!(!found.is_empty(), "{id}");
        assert!(found.iter().all(|c| c == CURRENT_COLOR), "{id}: {found:?}");
    }
    // the edges of the bars, the bars in their own colour
    let bars = colors(element(&doc, "ink_bars"));
    assert!(bars.contains(&CURRENT_COLOR.to_string()), "{bars:?}");
    assert!(bars.contains(&"#9ecae1".to_string()), "{bars:?}");
    // a marker is a piece of the defs: its edge in the ink, its fill white
    let marker = doc
        .descendants()
        .find(|n| {
            n.attribute("id")
                .is_some_and(|id| id.ends_with("-marker-0"))
        })
        .unwrap();
    assert_eq!(marker.attribute("stroke"), Some(CURRENT_COLOR));
    assert_eq!(marker.attribute("fill"), Some("#ffffff"));
    // the error bars of the curve
    assert!(colors(element(&doc, "ink_data")).contains(&CURRENT_COLOR.to_string()));
    // the swatches of the legend take the colour of their element
    let legend = doc
        .descendants()
        .find(|n| n.attribute("class") == Some("sbmlsim-legend"))
        .unwrap();
    assert!(colors(legend).contains(&CURRENT_COLOR.to_string()));
    // the fill of a polygon in the ink keeps its own opacity
    let fill = element(&doc, "ink_polygon")
        .descendants()
        .find(|n| n.attribute("fill") == Some(CURRENT_COLOR))
        .unwrap();
    assert_eq!(fill.attribute("opacity"), Some("0.15"));
    // nothing became black on its way through Charton
    assert!(!svg.contains("#000000"), "{svg}");
}

#[test]
fn current_color_is_one_spelling_and_no_stop() {
    let message = refused(&changed(|v| {
        v["plots"][0]["elements"][0]["style"]["color"] = "currentcolor".into();
    }));
    assert!(
        message.contains("plots[0].elements[0].style.color")
            && message.contains("is not of the form #rrggbb or currentColor"),
        "{message}"
    );
    let message = refused(&changed(|v| {
        v["plots"][0]["colorbar"] = serde_json::json!({
            "scale": {"stops": [[0, "#ffffff"], [1, "currentColor"]], "low": 0, "high": 1}
        });
    }));
    assert!(message.contains("stops[1]"), "{message}");
}

/// The element groups and the groups of elements of a plot in the order of the drawing, each
/// with the ids of the elements inside it.
fn drawn(doc: &Document, plot: &str) -> Vec<(String, Vec<String>)> {
    let panel = doc
        .descendants()
        .find(|n| n.attribute("data-plot") == Some(plot))
        .unwrap()
        .descendants()
        .find(|n| n.attribute("class") == Some("charton-plot"))
        .unwrap();
    panel
        .children()
        .filter(|n| n.attribute("data-element").is_some())
        .map(|n| {
            let inside = n
                .children()
                .filter_map(|c| c.attribute("data-element"))
                .map(str::to_string)
                .collect();
            (n.attribute("data-element").unwrap().to_string(), inside)
        })
        .collect()
}

#[test]
fn a_group_draws_its_elements_in_one_group() {
    let svg = render_svg(&spec(&spec_text("v055")));
    let doc = Document::parse(&svg).unwrap();
    let names = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    // the reservoir at the `z` of its body, under the pump; its label pulled to it, and the
    // label of the pump pulled over the tube to its body
    assert_eq!(
        drawn(&doc, "parts"),
        vec![
            (
                "reservoir".to_string(),
                names(&["reservoir_body", "reservoir_label"])
            ),
            ("pump".to_string(), names(&["pump_body", "pump_label"])),
            ("tube".to_string(), Vec::new()),
        ]
    );
    let group = doc
        .descendants()
        .find(|n| n.attribute("data-element") == Some("pump"))
        .unwrap();
    assert_eq!(group.attribute("class"), Some("sbmlsim-group"));
    assert_eq!(group.attribute("data-legend"), None);
    // a plot without groups is drawn as before
    assert!(
        drawn(&doc, "ink")
            .iter()
            .all(|(_, inside)| inside.is_empty()),
        "{:?}",
        drawn(&doc, "ink")
    );
}

#[test]
fn a_pick_in_a_group_names_its_element() {
    let f = spec(&spec_text("v055_drawing"));
    // the middle of the tube between the reservoir and the pump, y upwards
    let hit = pick(&f, 115.0, 100.0, 4.0).expect("a pick on the tube");
    assert_eq!(hit.element, "tube");
}

#[test]
fn groups_are_checked() {
    let element = |plot: usize, k: usize| format!("plots[{plot}].elements[{k}].group");
    let message = refused(&changed(|v| {
        v["plots"][0]["elements"][0]["group"] = "pump".into();
    }));
    assert!(
        message.contains(&element(1, 0)) && message.contains("is in plot `ink` already"),
        "{message}"
    );
    let message = refused(&changed(|v| {
        v["plots"][1]["elements"][0]["group"] = "tube".into();
    }));
    assert!(
        message.contains(&element(1, 0)) && message.contains("is the id of an element"),
        "{message}"
    );
    let message = refused(&changed(|v| {
        v["plots"][1]["elements"][0]["group"] = "".into();
    }));
    assert!(message.contains("must not be empty"), "{message}");
    let message = refused(&changed(|v| {
        v["plots"][1]["elements"][2]["clip"] = false.into();
    }));
    assert!(
        message.contains(&element(1, 2)) && message.contains("unclipped is in no group"),
        "{message}"
    );
}

#[test]
fn a_drawing_is_its_panels_on_no_paper() {
    let svg = render_svg(&spec(&spec_text("v055_drawing")));
    let doc = Document::parse(&svg).unwrap();
    let root = doc.root_element();
    assert_eq!(root.attribute("width"), Some("300"));
    assert_eq!(root.attribute("height"), Some("200"));
    assert_eq!(root.attribute("viewBox"), Some("0 0 300 200"));
    assert!(!svg.contains("charton-background"), "{svg}");
    assert!(!svg.contains("sbmlsim-figure-title"), "{svg}");
    // the panel is the figure: one unit of the axes one pixel
    let g = geometry(&spec(&spec_text("v055_drawing")));
    assert_eq!((g.width, g.height), (300.0, 200.0));
    let rect = g.plots[0].rect;
    assert_eq!(
        (rect.x, rect.y, rect.width, rect.height),
        (0.0, 0.0, 300.0, 200.0)
    );
    // the clip of the panel and the corner of the polygon of the pump at its pixels
    let clip = doc
        .descendants()
        .find(|n| n.has_tag_name("clipPath"))
        .and_then(|c| c.first_element_child())
        .unwrap();
    let plot = doc
        .descendants()
        .find(|n| n.attribute("data-plot") == Some("setup"))
        .unwrap();
    let at = |n: Node, a: &str| n.attribute(a).unwrap().parse::<f64>().unwrap();
    assert_eq!(at(plot, "x") + at(clip, "x"), 0.0);
    assert_eq!(at(plot, "y") + at(clip, "y"), 0.0);
    assert_eq!((at(clip, "width"), at(clip, "height")), (300.0, 200.0));
}

#[test]
fn a_drawing_with_axes_is_cropped_to_its_panel() {
    // visible axes take room which depends on the panel: the drawing is still cropped to it
    let text = spec_text("v055_drawing")
        .replace(r#""label_visible": false"#, r#""label_visible": true"#)
        .replace(r#""ticks_visible": false"#, r#""ticks_visible": true"#);
    let f = spec(&text);
    let g = geometry(&f);
    let rect = g.plots[0].rect;
    assert_eq!((rect.x, rect.y), (0.0, 0.0));
    assert!((rect.width - g.width).abs() < 0.01 && (rect.height - g.height).abs() < 0.01);
    assert!(
        (g.width - 300.0).abs() < 1.0 && (g.height - 200.0).abs() < 1.0,
        "{g:?}"
    );
}

#[test]
fn a_figure_which_is_no_drawing_keeps_its_paper() {
    let mut v: serde_json::Value = serde_json::from_str(&spec_text("v055_drawing")).unwrap();
    v["drawing"] = false.into();
    let svg = render_svg(&spec(&v.to_string()));
    assert!(svg.contains("charton-background"), "{svg}");
    assert!(svg.contains("sbmlsim-figure-title"), "{svg}");
    let doc = Document::parse(&svg).unwrap();
    assert_eq!(doc.root_element().attribute("width"), Some("300"));
}

#[cfg(feature = "png")]
#[test]
fn a_png_draws_current_color_in_the_ink_of_the_light_theme() {
    let f = spec(&spec_text("v055_drawing"));
    let png = sbmlsim_plot::render_png(&f, 72.0).unwrap();
    let pixmap = resvg_pixmap(&png);
    assert_eq!((pixmap.0, pixmap.1), (300, 200));
    // the top edge of the pump at y 90 upwards, 110 down the picture, half way along it
    let (r, g, b) = pixmap.2[(110 * 300 + 255) as usize];
    assert_eq!((r, g, b), (0x1b, 0x1f, 0x24));
    // the drawing has no paper but the PNG is opaque: white where nothing is drawn
    assert_eq!(pixmap.2[(5 * 300 + 150) as usize], (255, 255, 255));
}

/// The size and the RGB pixels of a PNG.
#[cfg(feature = "png")]
fn resvg_pixmap(png: &[u8]) -> (u32, u32, Vec<(u8, u8, u8)>) {
    let decoder = png::Decoder::new(std::io::Cursor::new(png));
    let mut reader = decoder.read_info().unwrap();
    let mut buffer = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buffer).unwrap();
    let channels = info.line_size / info.width as usize;
    let pixels = buffer[..info.buffer_size()]
        .chunks(channels)
        .map(|p| (p[0], p[1], p[2]))
        .collect();
    (info.width, info.height, pixels)
}
