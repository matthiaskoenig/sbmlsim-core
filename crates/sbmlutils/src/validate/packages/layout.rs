//! SBML Level 3 Layout v1. Resolve model and per-layout references separately.
use super::{Element, Report, attr, elements, real};
use crate::valid_sid;
use roxmltree::{Node, NodeId};
use std::collections::HashMap;

const LAYOUT: &str = "http://www.sbml.org/sbml/level3/version1/layout/version1";
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
const GLYPHS: &[&str] = &[
    "graphicalObject",
    "compartmentGlyph",
    "speciesGlyph",
    "reactionGlyph",
    "generalGlyph",
    "textGlyph",
    "speciesReferenceGlyph",
    "referenceGlyph",
];

fn field<'a>(n: Element<'a>, key: &str) -> Option<&'a str> {
    super::package_field(n, LAYOUT, key)
}

#[derive(Default)]
struct Index<'a> {
    ids: HashMap<&'a str, Element<'a>>,
    meta: HashMap<&'a str, NodeId>,
    graphical: HashMap<(NodeId, &'a str), &'a str>,
}

// Each container has its own attribute, child and (where applicable)
// non-empty constraint. Keep these independent of the item validators.
struct List(u32, u32, u32, &'static [&'static str]);
fn list(tag: &str) -> Option<List> {
    Some(match tag {
        "listOfLayouts" => List(6020204, 6020203, 6020202, &["layout"]),
        "listOfCompartmentGlyphs" => List(6020307, 6020308, 6020304, &["compartmentGlyph"]),
        "listOfSpeciesGlyphs" => List(6020309, 6020310, 6020304, &["speciesGlyph"]),
        "listOfReactionGlyphs" => List(6020311, 6020312, 6020304, &["reactionGlyph"]),
        "listOfAdditionalGraphicalObjects" => List(
            6020313,
            6020314,
            6020304,
            &["generalGlyph", "graphicalObject"],
        ),
        "listOfTextGlyphs" => List(6020316, 6020317, 6020304, &["textGlyph"]),
        "listOfSpeciesReferenceGlyphs" => {
            List(6020711, 6020710, 6020712, &["speciesReferenceGlyph"])
        }
        "listOfReferenceGlyphs" => List(6020811, 6020810, 0, &["referenceGlyph"]),
        "listOfSubGlyphs" => List(6020813, 6020812, 0, GLYPHS),
        "listOfCurveSegments" => List(6021405, 6021406, 6021407, &["curveSegment"]),
        _ => return None,
    })
}

struct Shape {
    base: u32,
    required: &'static [&'static str],
    optional: &'static [&'static str],
    children: &'static [&'static str],
    mandatory: &'static [&'static str],
}
fn shape(tag: &str, bezier: bool) -> Option<Shape> {
    let mut shape = Shape {
        base: 0,
        required: &["id"],
        optional: &[],
        children: &["boundingBox"],
        mandatory: &[],
    };
    // In the Layout rule table offsets 1 and 2 cover Core children and
    // attributes. Offsets 3 and 4 cover Layout children and attributes.
    match tag {
        "layout" => {
            shape.base = 6020300;
            shape.optional = &["name"];
            shape.children = &[
                "dimensions",
                "listOfCompartmentGlyphs",
                "listOfSpeciesGlyphs",
                "listOfReactionGlyphs",
                "listOfAdditionalGraphicalObjects",
                "listOfTextGlyphs",
            ];
            shape.mandatory = &["dimensions"];
        }
        "graphicalObject" => {
            shape.base = 6020400;
            shape.optional = &["metaidRef"];
            shape.mandatory = &["boundingBox"];
        }
        "compartmentGlyph" => {
            shape.base = 6020500;
            shape.optional = &["metaidRef", "compartment", "order"];
        }
        "speciesGlyph" => {
            shape.base = 6020600;
            shape.optional = &["metaidRef", "species"];
        }
        "reactionGlyph" => {
            shape.base = 6020700;
            shape.optional = &["metaidRef", "reaction"];
            shape.children = &["boundingBox", "curve", "listOfSpeciesReferenceGlyphs"];
            shape.mandatory = &["listOfSpeciesReferenceGlyphs"];
        }
        "generalGlyph" => {
            shape.base = 6020800;
            shape.optional = &["metaidRef", "reference"];
            shape.children = &[
                "boundingBox",
                "curve",
                "listOfSubGlyphs",
                "listOfReferenceGlyphs",
            ];
        }
        "textGlyph" => {
            shape.base = 6020900;
            shape.optional = &["metaidRef", "originOfText", "graphicalObject", "text"];
            shape.mandatory = &["boundingBox"];
        }
        "speciesReferenceGlyph" => {
            shape.base = 6021000;
            shape.optional = &["metaidRef", "speciesReference", "speciesGlyph", "role"];
            shape.children = &["boundingBox", "curve"];
        }
        "referenceGlyph" => {
            shape.base = 6021100;
            shape.required = &["id", "glyph"];
            shape.optional = &["metaidRef", "reference", "role"];
            shape.children = &["boundingBox", "curve"];
        }
        "position" | "start" | "end" | "basePoint1" | "basePoint2" => {
            shape.base = 6021200;
            shape.required = &["x", "y"];
            shape.optional = &["id", "z"];
            shape.children = &[];
        }
        "boundingBox" => {
            shape.base = 6021300;
            shape.required = &[];
            shape.optional = &["id"];
            shape.children = &["position", "dimensions"];
            shape.mandatory = shape.children;
        }
        "curve" => {
            shape.base = 6021400;
            shape.required = &[];
            shape.children = &["listOfCurveSegments"];
            shape.mandatory = shape.children;
        }
        "curveSegment" => {
            shape.base = if bezier { 6021600 } else { 6021500 };
            shape.required = &[];
            shape.children = if bezier {
                &["start", "end", "basePoint1", "basePoint2"]
            } else {
                &["start", "end"]
            };
            shape.mandatory = shape.children;
        }
        "dimensions" => {
            shape.base = 6021700;
            shape.required = &["width", "height"];
            shape.optional = &["id", "depth"];
            shape.children = &[];
        }
        _ => return None,
    }
    Some(shape)
}

fn check_node(n: Node, layout: NodeId, index: &Index, report: &mut Report) {
    let tag = n.tag_name().name();
    let core = n.document().root_element().tag_name().namespace();
    let ty = n.attribute((XSI, "type"));
    let segment = tag == "curveSegment";
    if report.options.specification && segment && !matches!(ty, Some("LineSegment" | "CubicBezier"))
    {
        report.error(
            n,
            10102,
            "A curve segment needs a recognized concrete type.",
        );
    }
    if segment != ty.is_some() {
        report.error(n, 6010401, "Only curve segments require xsi:type.");
    }
    if segment && ty.is_some_and(|s| !matches!(s, "LineSegment" | "CubicBezier")) {
        report.error(n, 6010402, "Unknown curve segment type.");
    }
    let children = n.children().filter(Node::is_element).filter(|c| {
        c.tag_name().namespace() == Some(LAYOUT)
            || c.tag_name().namespace() == core
                && !matches!(c.tag_name().name(), "notes" | "annotation")
    });
    if let Some(List(attrs, items, empty, allowed)) = list(tag) {
        if n.attributes().any(|a| match a.namespace() {
            None => !matches!(a.name(), "metaid" | "sboTerm"),
            Some(LAYOUT) => true,
            other => other == core,
        }) {
            report.error(n, attrs, format!("Unexpected attribute on {tag}."));
        }
        let mut populated = false;
        for child in children {
            if child.tag_name().namespace() != Some(LAYOUT)
                || !allowed.contains(&child.tag_name().name())
            {
                report.error(child, items, format!("Unexpected child of {tag}."));
            } else {
                populated = true;
            }
        }
        if !populated && empty != 0 {
            report.error(n, empty, format!("{tag} cannot be empty."));
        }
        return;
    }
    let Some(s) = shape(tag, ty == Some("CubicBezier")) else {
        return;
    };
    let base = s.base;
    let numeric = matches!(base, 6021200 | 6021700);
    let attrs = if numeric {
        base + 3
    } else if tag == "layout" {
        6020305
    } else {
        base + 4
    };
    for a in n.attributes() {
        let key = a.name();
        match a.namespace() {
            Some(LAYOUT) => {
                if !s.required.contains(&key) && !s.optional.contains(&key) {
                    report.error(
                        n,
                        attrs,
                        format!("Unexpected Layout attribute '{key}' on {tag}."),
                    );
                } else if numeric && key != "id" && !real(a.value().trim_ascii()) {
                    report.error(n, base + 4, format!("{key} must be a double."));
                }
            }
            None if matches!(key, "metaid" | "sboTerm") || super::core_field(n, key) => {}
            ns if ns.is_none() || ns == core => report.error(
                n,
                base + 2,
                format!("Unexpected Core attribute '{key}' on {tag}."),
            ),
            _ => {}
        }
    }
    for &key in s.required {
        if field(n, key).is_none() {
            report.error(n, attrs, format!("Missing required Layout {key} on {tag}."));
        }
    }
    let mut seen = Vec::new();
    for c in children {
        let name = c.tag_name().name();
        if c.tag_name().namespace() != Some(LAYOUT) {
            report.error(c, base + 1, format!("Unexpected Core element on {tag}."));
        } else if !s.children.contains(&name) || seen.contains(&name) {
            report.error(
                c,
                match (tag, name) {
                    ("layout", "dimensions") => 6020315,
                    ("graphicalObject", "boundingBox") => 6020407,
                    ("curveSegment", "start" | "end") => 6021503,
                    _ => base + 3,
                },
                format!("Unexpected or repeated {name} in {tag}."),
            );
        } else {
            seen.push(name);
        }
    }
    if matches!(
        tag,
        "reactionGlyph" | "generalGlyph" | "speciesReferenceGlyph"
    ) && !seen.contains(&"boundingBox")
        && !seen.contains(&"curve")
    {
        report.error(
            n,
            base + 3,
            format!("{tag} requires a boundingBox or curve."),
        );
    }
    for key in s.mandatory {
        if !seen.contains(key) {
            report.error(
                n,
                match tag {
                    "layout" => 6020315,
                    "graphicalObject" => 6020407,
                    _ => base + 3,
                },
                format!("{tag} requires {key}."),
            );
        }
    }
    if tag == "boundingBox"
        && n.children()
            .any(|c| c.has_tag_name((LAYOUT, "dimensions")) && field(c, "depth").is_some())
        && !n
            .children()
            .any(|c| c.has_tag_name((LAYOUT, "position")) && field(c, "z").is_some())
    {
        report.error(
            n,
            6021305,
            "A bounding box with depth requires a z position.",
        );
    }
    if GLYPHS.contains(&tag) {
        check_glyph(n, layout, index, base, report);
    }
}
fn check_glyph(n: Node, layout: NodeId, index: &Index, base: u32, out: &mut Report) {
    let tag = n.tag_name().name();
    let meta = field(n, "metaidRef");
    if let Some(id) = meta {
        if !super::super::numeric::valid_metaid(id) {
            out.error(n, base + 5, "Expected a valid metaidRef.");
        }
        if !index.meta.contains_key(id) {
            out.error(n, base + 6, format!("Unknown metaidRef '{id}'."));
        }
    }
    let key = match tag {
        "compartmentGlyph" => "compartment",
        "speciesGlyph" => "species",
        "reactionGlyph" => "reaction",
        "generalGlyph" | "referenceGlyph" => "reference",
        "textGlyph" => "originOfText",
        "speciesReferenceGlyph" => "speciesReference",
        _ => return,
    };
    if let Some(id) = field(n, key) {
        let target = index.ids.get(id);
        if !valid_sid(id) {
            out.error(n, base + 7, format!("Invalid {key} identifier."));
        }
        if target.is_none_or(|t| match key {
            "originOfText" | "reference" => false,
            "speciesReference" => !matches!(
                t.tag_name().name(),
                "speciesReference" | "modifierSpeciesReference"
            ),
            _ => t.tag_name().name() != key,
        }) {
            out.error(
                n,
                base + 8,
                format!("{key} does not resolve to the expected object."),
            );
        } else if let Some(m) = meta.and_then(|m| index.meta.get(m))
            && target.is_some_and(|t| t.id() != *m)
        {
            out.error(
                n,
                base + 9,
                format!("{key} and metaidRef must reference the same object."),
            );
        }
    }
    if tag == "compartmentGlyph" && field(n, "order").is_some_and(|s| !real(s.trim_ascii())) {
        out.error(n, 6020510, "Compartment order must be a double.");
    }
    if tag == "speciesReferenceGlyph"
        && field(n, "role").is_some_and(|s| {
            !matches!(
                s,
                "substrate"
                    | "product"
                    | "sidesubstrate"
                    | "sideproduct"
                    | "modifier"
                    | "activator"
                    | "inhibitor"
                    | "undefined"
            )
        })
    {
        out.error(n, 6021012, "Unknown species reference glyph role.");
    }
    let key = match tag {
        "textGlyph" => "graphicalObject",
        "speciesReferenceGlyph" => "speciesGlyph",
        "referenceGlyph" => "glyph",
        _ => return,
    };
    if let Some(id) = field(n, key) {
        if !valid_sid(id) {
            out.error(n, base + 10, format!("Invalid {key} identifier."));
        }
        if index
            .graphical
            .get(&(layout, id))
            .is_none_or(|&kind| key == "speciesGlyph" && kind != "speciesGlyph")
        {
            out.error(
                n,
                base + 11,
                format!("Unknown {key} '{id}' in this layout."),
            );
        }
    }
}

pub(super) fn check(model: Node, out: &mut Report) {
    let mut index = Index {
        ids: super::global_ids(model, LAYOUT),
        ..Index::default()
    };
    let mut lists = 0;
    for child in model
        .children()
        .filter(|n| n.tag_name().namespace() == Some(LAYOUT))
    {
        if child.has_tag_name("listOfLayouts") {
            lists += 1;
        }
        if !child.has_tag_name("listOfLayouts") || lists > 1 {
            out.error(
                child,
                6020201,
                "Only one listOfLayouts is permitted on a model.",
            );
        }
    }
    let mut layout = model.id();
    for n in elements(model) {
        if let Some(id) = attr(n, "metaid") {
            index.meta.insert(id, n.id());
        }
        let ns = n.tag_name().namespace();
        let kind = n.tag_name().name();
        if ns == Some(LAYOUT) {
            if kind == "layout" {
                layout = n.id();
            }
            let Some(id) = field(n, "id") else { continue };
            if !valid_sid(id) {
                out.error(n, 6010302, "Invalid Layout identifier.");
            }
            if GLYPHS.contains(&kind) {
                index.graphical.insert((layout, id), kind);
            }
            if index.ids.insert(id, n).is_some() {
                out.error(n, 6010301, format!("Duplicate Layout identifier '{id}'."));
            }
        }
    }
    layout = model.id();
    for n in elements(model).filter(|n| n.tag_name().namespace() == Some(LAYOUT)) {
        if n.has_tag_name("layout") {
            layout = n.id();
        }
        check_node(n, layout, &index, out);
    }
}
