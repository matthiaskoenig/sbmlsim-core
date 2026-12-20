//! Render v1 vocabulary shared by local and global layout extensions.
use super::{Report, elements, real};
use roxmltree::Node;
use std::collections::HashSet;

const NS: &str = "http://www.sbml.org/sbml/level3/version1/render/version1";
const LAYOUT: &str = "http://www.sbml.org/sbml/level3/version1/layout/version1";
const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";

// A RelAbsVector may contain a number, a percentage, or both. Signs
// inside scientific notation belong to the number, not to the separator.
fn vector(s: &str) -> bool {
    let number = |x: &str| x.trim().parse::<f64>().is_ok_and(f64::is_finite);
    let Some(value) = s.trim().strip_suffix('%') else {
        return number(s);
    };
    if number(value) {
        return true;
    }
    let v = value.trim();
    let mut prev = ' ';
    for (i, c) in v.char_indices() {
        if i > 0
            && (c.is_ascii_whitespace() || matches!(c, '+' | '-') && !matches!(prev, 'e' | 'E'))
        {
            return number(&v[..i]) && number(&v[i..]);
        }
        prev = c;
    }
    false
}

fn member(field: &str, fields: &str) -> bool {
    fields.split_ascii_whitespace().any(|key| key == field)
}

fn shape(tag: &str) -> (u32, &'static str, &'static str) {
    match tag {
        "listOfRenderInformation" | "listOfLocalRenderInformation" => {
            (1320300, "", "versionMajor versionMinor defaultValues")
        }
        "listOfGlobalRenderInformation" => (1320400, "", "versionMajor versionMinor"),
        "renderInformation" => (
            1322900,
            "id",
            "name programName programVersion referenceRenderInformation backgroundColor",
        ),
        "colorDefinition" => (1320500, "id value", "name"),
        "linearGradient" => (1321400, "id", "name spreadMethod x1 y1 z1 x2 y2 z2"),
        "radialGradient" => (1321800, "id", "name spreadMethod cx cy cz r fx fy fz"),
        "stop" => (1321000, "offset stop-color", ""),
        "style" => (1322800, "", "id name roleList typeList idList"),
        "lineEnding" => (1321300, "id", "enableRotationalMapping"),
        "g" => (1321100, "", "startHead endHead"),
        "ellipse" => (1320600, "cx cy rx", "ratio cz ry"),
        "image" => (1321200, "href x y width height", "z"),
        "polygon" => (1321700, "", ""),
        "rectangle" => (1321900, "x y width height", "ratio z rx ry rX rY"),
        "curve" => (1322100, "", "startHead endHead"),
        "element" => (
            1322200,
            "x y",
            "z basePoint1_x basePoint1_y basePoint1_z basePoint2_x basePoint2_y basePoint2_z",
        ),
        "text" => (1322300, "x y", "z"),
        "defaultValues" => (
            1323000,
            "",
            "backgroundColor spreadMethod fill fill-rule stroke stroke-width startHead endHead enableRotationalMapping linearGradient_x1 linearGradient_y1 linearGradient_z1 linearGradient_x2 linearGradient_y2 linearGradient_z2 radialGradient_cx radialGradient_cy radialGradient_cz radialGradient_r radialGradient_fx radialGradient_fy radialGradient_fz default_z",
        ),
        _ => (0, "", ""),
    }
}

fn vector_rule(tag: &str, key: &str) -> Option<u32> {
    let (start, fields) = match tag {
        "ellipse" => (1320604, "cx cy rx - cz ry"),
        "rectangle" => (1321904, "x y width height - z rx ry"),
        "image" => (1321205, "x y width height - z"),
        "text" => (1322304, "x y - - - - - z font-size"),
        "g" => (1321112, "font-size"),
        "defaultValues" => (
            1323018,
            "linearGradient_x1 linearGradient_y1 linearGradient_z1 linearGradient_x2 linearGradient_y2 linearGradient_z2 radialGradient_cx radialGradient_cy radialGradient_cz radialGradient_r radialGradient_fx radialGradient_fy radialGradient_fz default_z font-size",
        ),
        "stop" => (1321005, "offset"),
        "linearGradient" => (1321404, "x1 y1 z1 x2 y2 z2"),
        "radialGradient" => (1321804, "cx cy cz r fx fy fz"),
        "element" if key.starts_with("basePoint") => (
            1322004,
            "basePoint1_x basePoint1_y basePoint2_x basePoint2_y basePoint1_z basePoint2_z",
        ),
        "element" => (1322204, "x y z"),
        _ => return None,
    };
    let key = match key {
        "rX" => "rx",
        "rY" => "ry",
        k => k,
    };
    fields
        .split_ascii_whitespace()
        .position(|k| k == key)
        .map(|pos| start + pos as u32)
}

fn value_rule(tag: &str, key: &str, value: &str, base: u32) -> Option<u32> {
    let defaults = tag == "defaultValues";
    let font = match tag {
        "text" => 1322307,
        "g" => 1321108,
        _ => 1323011,
    };
    Some(match key {
        "versionMajor" | "versionMinor" if value.trim().parse::<u32>().is_err() => {
            base + if key == "versionMajor" { 6 } else { 7 }
        }
        "ratio" if !real(value) => {
            if tag == "ellipse" {
                1320607
            } else {
                1321908
            }
        }
        "enableRotationalMapping" if !matches!(value, "true" | "false" | "1" | "0") => {
            if defaults {
                1323017
            } else {
                1321305
            }
        }
        "stroke-width" if !real(value) => {
            if defaults {
                1323009
            } else {
                1322605
            }
        }
        "fill-rule" if !matches!(value, "nonzero" | "evenodd") => {
            if defaults {
                1323007
            } else {
                1322705
            }
        }
        "spreadMethod" if !matches!(value, "pad" | "reflect" | "repeat") => {
            if defaults {
                1323005
            } else {
                1320906
            }
        }
        "font-weight" if !matches!(value, "normal" | "bold") => font,
        "font-style" if !matches!(value, "normal" | "italic") => font + 1,
        "text-anchor" if !matches!(value, "start" | "middle" | "end") => font + 2,
        "vtext-anchor" if !matches!(value, "top" | "middle" | "bottom" | "baseline") => font + 3,
        _ => return vector_rule(tag, key).filter(|_| !vector(value)),
    })
}

fn attributes(n: Node, core_code: u32, out: &mut Report) {
    let tag = n.tag_name().name();
    let (base, required, allowed) = shape(tag);
    let drawing = matches!(
        tag,
        "g" | "image" | "polygon" | "rectangle" | "ellipse" | "curve" | "text"
    );
    let code = base
        + if matches!(base, 1320300 | 1320400) {
            5
        } else {
            3
        };
    for k in required.split_ascii_whitespace() {
        if super::package_field(n, NS, k).is_none() {
            out.error(
                n,
                code,
                format!("Required render attribute '{k}' is absent."),
            );
        }
    }
    if tag == "element"
        && n.attribute((XSI, "type"))
            .is_some_and(|s| s.rsplit(':').next() == Some("RenderCubicBezier"))
    {
        for k in [
            "basePoint1_x",
            "basePoint1_y",
            "basePoint2_x",
            "basePoint2_y",
        ] {
            if super::package_field(n, NS, k).is_none() {
                out.error(
                    n,
                    1322003,
                    format!("Missing control point coordinate '{k}'."),
                );
            }
        }
    }
    for a in n.attributes() {
        let key = a.name();
        if a.namespace().is_none()
            || a.namespace() == n.document().root_element().tag_name().namespace()
        {
            if !matches!(key, "metaid" | "sboTerm") && !super::core_field(n, key) {
                out.error(
                    n,
                    core_code,
                    format!("Unexpected Core attribute '{key}' on render:{tag}."),
                );
            }
            continue;
        }
        if a.namespace() != Some(NS) {
            continue;
        }
        let inherited = drawing
            && (matches!(key, "transform" | "id" | "name")
                || tag != "image" && matches!(key, "stroke" | "stroke-width" | "stroke-dasharray")
                || matches!(tag, "ellipse" | "rectangle" | "polygon" | "g")
                    && matches!(key, "fill" | "fill-rule"))
            || matches!(tag, "text" | "g" | "defaultValues")
                && matches!(
                    key,
                    "font-family"
                        | "font-size"
                        | "font-style"
                        | "font-weight"
                        | "text-anchor"
                        | "vtext-anchor"
                );
        if !inherited && !member(key, required) && !member(key, allowed) {
            out.error(
                n,
                if base == 0 { core_code } else { code },
                format!("Unexpected render attribute '{key}' on {tag}."),
            );
        } else if let Some(rule) = value_rule(tag, key, a.value(), base) {
            out.error(n, rule, format!("Invalid value for render:{key} on {tag}."));
        }
    }
}

fn children(n: Node, global: bool, out: &mut Report) {
    let tag = n.tag_name().name();
    let (core, content, allowed, repeated) = match tag {
        "listOfRenderInformation" | "listOfLocalRenderInformation" => {
            (1320304, 1320303, "renderInformation", true)
        }
        "listOfGlobalRenderInformation" => (1320404, 1320403, "renderInformation", true),
        "listOfColorDefinitions" => (1322914, 1322911, "colorDefinition", true),
        "listOfGradientDefinitions" => (1322915, 1322912, "linearGradient radialGradient", true),
        "listOfLineEndings" => (1322916, 1322913, "lineEnding", true),
        "listOfStyles" if global => (1320706, 1320705, "style", true),
        "listOfStyles" => (1321506, 1321505, "style", true),
        "listOfElements" if n.parent_element().is_some_and(|p| p.has_tag_name("curve")) => {
            (1322109, 1322108, "element", true)
        }
        "listOfElements" => (1321706, 1321705, "element", true),
        "renderInformation" => (
            1322901,
            1322904,
            "listOfStyles listOfColorDefinitions listOfGradientDefinitions listOfLineEndings",
            false,
        ),
        "style" => (1322801, 1322804, "g", false),
        "g" => (
            1321101,
            1321104,
            "ellipse polygon rectangle curve image text g",
            true,
        ),
        "lineEnding" => (1321301, 1321304, "g boundingBox", false),
        "polygon" => (1321701, 1321703, "listOfElements", false),
        "curve" => (1322101, 1322104, "listOfElements", false),
        "linearGradient" | "radialGradient" => (shape(tag).0 + 1, 1320904, "stop", true),
        _ => {
            let base = shape(tag).0;
            if base == 0 {
                return;
            }
            (base + 1, base + 2, "", false)
        }
    };
    attributes(n, core, out);
    let mut seen = HashSet::new();
    let mut populated = false;
    for child in n.children().filter(Node::is_element) {
        let key = child.tag_name().name();
        if child.tag_name().namespace() == n.document().root_element().tag_name().namespace() {
            // Older Render writers used unqualified drawing groups here.
            // Interpret the drawing attributes only within these groups.
            if key == "g" && matches!(tag, "lineEnding" | "style") {
                for a in child.attributes().filter(|a| a.namespace().is_none()) {
                    if let Some(rule) = value_rule("g", a.name(), a.value(), 1321100) {
                        out.error(
                            child,
                            rule,
                            format!("Invalid group attribute '{}'.", a.name()),
                        );
                    }
                }
            } else if !matches!(key, "annotation" | "notes") {
                out.error(
                    child,
                    if tag.starts_with("listOf") {
                        content
                    } else {
                        core + 1
                    },
                    format!("Unexpected Core child of render:{tag}."),
                );
            }
        } else if child.tag_name().namespace() == Some(NS)
            || child.has_tag_name((LAYOUT, "boundingBox"))
        {
            if !member(key, allowed) || (!repeated && !seen.insert(key)) {
                let code = if tag == "renderInformation" && key == "listOfStyles" {
                    if global { 1320703 } else { 1321503 }
                } else {
                    content
                };
                out.error(
                    child,
                    code,
                    format!("Unexpected or repeated {key} in render:{tag}."),
                );
            }
            populated = true;
        }
    }
    if tag.starts_with("listOf") && !populated {
        let code = match tag {
            "listOfStyles" if global => 1320704,
            "listOfStyles" => 1321504,
            "listOfGlobalRenderInformation" => 1320402,
            "listOfRenderInformation" | "listOfLocalRenderInformation" => 1320302,
            "listOfElements" if core == 1322109 => 1322107,
            "listOfElements" => 1321704,
            _ => 1322910,
        };
        out.error(n, code, format!("Empty render:{tag}."));
    }
}

pub(super) fn check(model: Node, report: &mut Report) {
    let mut identifiers = HashSet::new();
    let mut information = HashSet::new();
    let mut endings = HashSet::new();
    let mut global_end = 0;
    for n in elements(model) {
        if n.tag_name().namespace() == Some(LAYOUT)
            && (n.tag_name().name().ends_with("Glyph") || n.has_tag_name("graphicalObject"))
            && n.attributes()
                .any(|a| a.namespace() == Some(NS) && a.name() != "objectRole")
        {
            report.error(
                n,
                1320201,
                "Only render:objectRole is permitted on graphical objects.",
            );
        }
        if n.tag_name().namespace() != Some(NS) {
            continue;
        }
        if n.has_tag_name("listOfGlobalRenderInformation") {
            global_end = n.range().end;
        }
        let global = n.range().start < global_end;
        if global && n.has_tag_name("style") && n.attribute((NS, "idList")).is_some() {
            report.error(n, 1322803, "Only a local style may have an idList.");
        }
        children(n, global, report);
        if let Some(id) = super::package_field(n, NS, "id") {
            if !crate::valid_sid(id) {
                report.error(n, 1310302, "Render identifiers must be valid SIds.");
            } else if report.options.identifier_consistency && !identifiers.insert(id) {
                report.error(n, 1310301, format!("Duplicate Render identifier '{id}'."));
            }
            if n.has_tag_name("renderInformation") {
                information.insert(id);
            }
            if n.has_tag_name("lineEnding") {
                endings.insert(id);
            }
        }
    }
    for n in elements(model).filter(|n| n.tag_name().namespace() == Some(NS)) {
        if let Some(id) = n.attribute((NS, "referenceRenderInformation"))
            && !information.contains(id)
        {
            report.error(n, 1322908, format!("Unknown render information '{id}'."));
        }
        let base = match n.tag_name().name() {
            "g" => 1321105,
            "curve" => 1322105,
            "defaultValues" => 1323015,
            _ => continue,
        };
        for (k, code) in [("startHead", base), ("endHead", base + 1)] {
            if let Some(id) = super::package_field(n, NS, k)
                && id != "none"
                && !endings.contains(id)
            {
                report.error(n, code, format!("Unknown render line ending '{id}'."));
            }
        }
    }
}
