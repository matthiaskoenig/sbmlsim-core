use super::{Element, Report, a, bad, member};
use std::collections::HashMap;

use flate2::bufread::{GzDecoder, ZlibDecoder};
use std::io::Read;

fn split(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_ascii_whitespace() || matches!(c, ',' | ';'))
        .filter(|s| !s.is_empty())
}

fn tokens<'a>(n: Element<'a>, decoded: Option<&'a str>) -> impl Iterator<Item = &'a str> {
    decoded
        .into_iter()
        .chain(
            n.children()
                .filter(move |c| decoded.is_none() && c.is_text())
                .filter_map(|c| c.text()),
        )
        .flat_map(split)
}

// Spatial specifies gzip. Some producers (including the libSBML test
// corpus) use zlib framing and signed decimal bytes instead.
fn inflate(bytes: &[u8], available: &mut usize) -> Result<Vec<u8>, &'static str> {
    let mut output = Vec::new();
    let mut input = bytes;
    let gzip = bytes.starts_with(&[0x1f, 0x8b]);
    let limit = *available as u64 + 1;
    let result = if gzip {
        GzDecoder::new(&mut input)
            .take(limit)
            .read_to_end(&mut output)
    } else {
        ZlibDecoder::new(&mut input)
            .take(limit)
            .read_to_end(&mut output)
    };
    let exceeded = output.len() > *available;
    *available = available.saturating_sub(output.len());
    if exceeded {
        return Err("decompression limit exceeded");
    }
    if result.is_err() || !input.is_empty() || output.is_empty() {
        return Err("corrupt compressed array");
    }
    Ok(output)
}

#[derive(Default)]
pub(super) struct Arrays {
    inflated: usize,
    // Check bounds even when the point list follows the indexed geometry.
    coordinates: HashMap<roxmltree::NodeId, usize>,
    indices: Vec<(roxmltree::NodeId, usize)>,
}

impl Arrays {
    pub(super) fn bounds(&self, model: Element, dim: usize, r: &mut Report) {
        if dim == 0 {
            return;
        }
        for &(id, largest) in &self.indices {
            if let Some(n) = model.document().get_node(id)
                && let Some(g) = n.parent_element().and_then(|list| list.parent_element())
                && let Some(values) = self.coordinates.get(&g.id())
                && largest >= values / dim
            {
                bad(r, n, 1222155, "point outside coordinate array");
            }
        }
    }
}

fn integer(n: Element, key: &str, rule: u32, out: &mut Report) -> Option<usize> {
    let s = a(n, key)?;
    let v = s
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|v| *v > 0 && *v <= i32::MAX as usize);
    if v.is_none() {
        bad(out, n, rule, key);
    }
    v
}

pub(super) fn check(n: Element, kind: u32, dim: usize, arrays: &mut Arrays, r: &mut Report) {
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
    let base = match kind {
        16 => 1221653,
        21 => 1222150,
        _ => 1224050,
    };
    let decoded;
    let mut text = None;
    if compressed {
        let bytes = tokens(n, None)
            .map(|s| {
                let b = s.parse::<i16>().ok()?;
                (-128..=255).contains(&b).then_some(b as u8)
            })
            .collect::<Option<Vec<_>>>();
        let count = bytes
            .as_ref()
            .map(Vec::len)
            .unwrap_or_else(|| tokens(n, None).count());
        if length.is_some_and(|l| l != count) {
            bad(r, n, base + 1, "compressed array length");
        }
        let Some(bytes) = bytes else {
            bad(
                r,
                n,
                match kind {
                    16 => 1221658,
                    21 => 1222106,
                    _ => 1224056,
                },
                "compressed stream",
            );
            return;
        };
        let mut available = crate::MAX_INPUT - arrays.inflated;
        let result = inflate(&bytes, &mut available);
        arrays.inflated = crate::MAX_INPUT - available;
        match result {
            Ok(raw) => decoded = raw,
            Err(reason) => {
                if reason == "decompression limit exceeded" {
                    if !r.skipped.contains(&"Spatial decompression limit") {
                        r.skipped.push("Spatial decompression limit");
                    }
                } else {
                    bad(r, n, compression_rule, reason);
                }
                return;
            }
        }
        // Historical uint8 sampled fields store raw octets. Every octet
        // is valid for this type, but the grid size must still match.
        if kind == 16 && ty == "uint8" && (!decoded.is_ascii() || decoded.contains(&0)) {
            sample_count(n, decoded.len(), r);
            return;
        }
        let Ok(payload) = std::str::from_utf8(&decoded) else {
            bad(r, n, compression_rule, "compressed numeric text");
            return;
        };
        text = Some(payload);
    }
    let mut count = 0usize;
    let mut invalid = false;
    let mut fractional = false;
    let mut negative = false;
    let mut overflow = false;
    let mut largest = 0.;
    for text in tokens(n, text) {
        count += 1;
        if let Ok(value) = text.parse::<f64>() {
            fractional |= value.fract() != 0.;
            negative |= value < 0.;
            // The Spatial reference range excludes nonzero subnormal floats.
            overflow |= value.abs() > f64::from(f32::MAX)
                || (value != 0. && value.abs() < f64::from(f32::MIN_POSITIVE));
            largest = f64::max(largest, value);
        } else {
            invalid = true;
        }
    }
    if !compressed && length.is_some_and(|l| count != l) {
        bad(r, n, base, "array length");
    }
    if kind == 16 {
        sample_count(n, count, r);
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
        if !count.is_multiple_of(3) {
            bad(r, n, 1222152, "triangle count");
        }
        if fractional || negative || invalid {
            bad(r, n, 1222154, "point index");
            return;
        }
        if count > 0 {
            arrays.indices.push((n.id(), largest as usize));
        }
        mesh(n, text, r);
        return;
    }
    if kind == 40
        && let Some(parent) = n.parent_element()
    {
        arrays.coordinates.insert(parent.id(), count);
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

fn sample_count(n: Element, count: usize, r: &mut Report) {
    let product = ["numSamples1", "numSamples2", "numSamples3"]
        .into_iter()
        .filter_map(|k| a(n, k))
        .try_fold(1usize, |total, s| total.checked_mul(s.trim().parse().ok()?));
    if a(n, "numSamples1").is_some() && product != Some(count) {
        bad(r, n, 1221608, "sample grid size");
    }
}

fn mesh(n: Element, text: Option<&str>, r: &mut Report) {
    // Two incident triangles must traverse their common edge in opposite directions.
    let mut faces = std::collections::HashSet::new();
    let mut duplicate = false;
    let mut edges = HashMap::<(usize, usize), (bool, bool)>::new();
    // These values have already passed the non-negative integer check.
    // Use the same numeric grammar for e.g. 1.0 and 1e0.
    let mut indices = tokens(n, text).filter_map(|s| s.parse::<f64>().ok().map(|v| v as usize));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn streams_share_a_bounded_output_budget() {
        let mut writer = flate2::write::GzEncoder::new(Vec::new(), Default::default());
        writer.write_all(&[b'0'; 64]).unwrap();
        let data = writer.finish().unwrap();
        let mut available = 100;
        assert_eq!(inflate(&data, &mut available).unwrap().len(), 64);
        assert_eq!(available, 36);
        assert_eq!(
            inflate(&data, &mut available).unwrap_err(),
            "decompression limit exceeded"
        );
        assert_eq!(available, 0);
    }
}
