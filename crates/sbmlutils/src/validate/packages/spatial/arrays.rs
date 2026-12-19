use super::{Element, Report, a, bad, children, member, tag};
use std::collections::HashMap;

fn tokens(n: Element<'_>) -> impl Iterator<Item = &str> {
    n.children()
        .filter(|c| c.is_text())
        .filter_map(|c| c.text())
        .flat_map(|text| text.split(|c: char| c.is_ascii_whitespace() || matches!(c, ',' | ';')))
        .filter(|s| !s.is_empty())
}
fn integer(n: Element, key: &str, rule: u32, out: &mut Report) -> Option<usize> {
    let s = a(n, key)?;
    let v = s.trim().parse::<usize>().ok();
    if v.is_none() {
        bad(out, n, rule, key);
    }
    v
}

pub(super) fn check(n: Element, kind: u32, dim: usize, r: &mut Report) {
    let (key, rule, compression_rule, type_rule) = match kind {
        16 => ("samplesLength", 1221609, 1221607, 1221604),
        21 => ("pointIndexLength", 1222107, 1222108, 1222110),
        _ => ("arrayDataLength", 1224006, 1224004, 1224008),
    };
    let length = integer(n, key, rule, r);
    let compressed = a(n, "compression") == Some("deflated");
    if !compressed && a(n, "compression") != Some("uncompressed") {
        bad(r, n, compression_rule, "compression");
    }
    let ty = a(n, "dataType").unwrap_or(if kind == 21 { "uint" } else { "double" });
    let unsigned = member("uint uint8 uint16 uint32", ty);
    if !unsigned && (kind == 21 || !member("int float double", ty)) {
        bad(r, n, type_rule, "dataType");
    }
    if kind == 16 {
        if a(n, "interpolationType").is_some_and(|s| !member("nearestNeighbor linear", s)) {
            bad(r, n, 1221606, "interpolation type");
        }
        for (i, key) in ["numSamples1", "numSamples2", "numSamples3"]
            .iter()
            .enumerate()
        {
            integer(n, key, [1221605, 1221611, 1221612][i], r);
            if (1..=3).contains(&dim) && a(n, key).is_some() != (i < dim) {
                bad(r, n, 1221649 + dim as u32, "sample dimensions");
            }
        }
    }
    let mut count = 0usize;
    let mut invalid = false;
    let mut fractional = false;
    let mut negative = false;
    let mut overflow = false;
    let mut largest = 0.;
    for text in tokens(n) {
        count += 1;
        if let Ok(value) = text.parse::<f64>() {
            fractional |= value.fract() != 0.;
            negative |= value < 0.;
            overflow |= value.abs() > f64::from(f32::MAX)
                || (value != 0. && value.abs() < f64::from(f32::MIN_POSITIVE));
            largest = f64::max(largest, value);
        } else {
            invalid = true;
        }
    }
    let base = match kind {
        16 => 1221653,
        21 => 1222150,
        _ => 1224050,
    };
    if length.is_some_and(|l| count != l) {
        bad(r, n, base + u32::from(compressed), "array length");
    }
    if invalid {
        bad(
            r,
            n,
            match kind {
                16 => 1221608,
                21 => 1222106,
                _ => 1224005,
            },
            "array value",
        );
    }
    if kind == 21 {
        if a(n, "polygonType") != Some("triangle") {
            bad(r, n, 1222104, "polygon type");
        }
        if compressed {
            return;
        }
        if !count.is_multiple_of(3) {
            bad(r, n, 1222152, "triangle count");
        }
        if fractional || negative || invalid {
            bad(r, n, 1222154, "point index");
            return;
        }
        if let Some(points) = n
            .parent_element()
            .and_then(|x| x.parent_element())
            .and_then(|g| children(g).find(|p| tag(*p) == "spatialPoints"))
            && !yes_compressed(points)
            && dim > 0
            && let Some(values) = a(points, "arrayDataLength").and_then(|s| s.parse::<usize>().ok())
            && largest >= (values / dim) as f64
        {
            bad(r, n, 1222155, "point outside coordinate array");
        }
        mesh(n, r);
        return;
    }
    if compressed {
        if fractional || invalid {
            bad(
                r,
                n,
                if kind == 16 { 1221658 } else { 1224056 },
                "compressed stream",
            );
        }
        return;
    }
    if kind == 40 && dim != 0 && !count.is_multiple_of(dim) {
        bad(r, n, 1224052, "point dimensions");
    }
    let type_code = if kind == 16 { 1221655 } else { 1224053 };
    if ty == "float" && overflow {
        bad(r, n, type_code, "float range");
    }
    if unsigned && negative {
        bad(r, n, type_code + 1, "unsigned sample");
    }
    if (unsigned || ty == "int") && fractional {
        bad(r, n, type_code + 2, "integer sample");
    }
}

fn yes_compressed(n: Element) -> bool {
    a(n, "compression") == Some("deflated")
}

fn mesh(n: Element, r: &mut Report) {
    // Two incident triangles must traverse their common edge in opposite directions.
    let mut faces = std::collections::HashSet::new();
    let mut duplicate = false;
    let mut edges = HashMap::<(usize, usize), (bool, bool)>::new();
    let mut indices = tokens(n).filter_map(|s| s.parse::<usize>().ok());
    let mut orientation = false;
    let mut repeated = false;
    while let (Some(a), Some(b), Some(c)) = (indices.next(), indices.next(), indices.next()) {
        let mut face = [a, b, c];
        face.sort_unstable();
        duplicate |= !faces.insert(face);
        for (i, j) in [(a, b), (b, c), (c, a)] {
            if edges.len() >= 1_000_000 {
                if !r.skipped.contains(&"mesh topology work limit") {
                    r.skipped.push("mesh topology work limit");
                }
                return;
            }
            edges
                .entry((i.min(j), i.max(j)))
                .and_modify(|(forward, paired)| {
                    repeated |= *paired;
                    orientation |= *forward == (i < j);
                    *paired = true;
                })
                .or_insert((i < j, false));
        }
    }
    if orientation {
        r.warning(n, 1222156, "Triangle winding should be consistent.");
    }
    if duplicate {
        bad(r, n, 1222157, "repeated triangle");
    }
    if repeated {
        bad(r, n, 1222158, "edge shared by more than two triangles");
    }
}
