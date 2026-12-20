//! Spatial Processes v1. Resolve references within one model at a time.
//! Array validation reads the text stream without allocating declared lengths.
use super::{Element, Report, SPATIAL as NS, elements, real};
use crate::valid_sid;
use std::collections::{HashMap, HashSet};

const AXES: [&str; 3] = ["cartesianX", "cartesianY", "cartesianZ"];
const DEFINITIONS: &str =
    "analyticGeometry sampledFieldGeometry csGeometry parametricGeometry mixedGeometry";
const NODES: &str =
    "csgTranslation csgRotation csgScale csgHomogeneousTransformation csgPrimitive csgSetOperator";
const TRANSPORT: &str =
    "diffusionCoefficient advectionCoefficient spatialSymbolReference boundaryCondition";

fn member(list: &str, s: &str) -> bool {
    list.split_ascii_whitespace().any(|k| k == s)
}
fn a<'a>(n: Element<'a>, key: &str) -> Option<&'a str> {
    n.attribute((NS, key)).or_else(|| n.attribute(key))
}
fn yes(n: Element, key: &str) -> bool {
    matches!(a(n, key), Some("true" | "1"))
}
fn number(n: Element, key: &str) -> Option<f64> {
    a(n, key)?.trim().parse().ok()
}
fn tag(n: Element<'_>) -> &str {
    n.tag_name().name()
}
fn children(n: Element) -> impl Iterator<Item = Element> {
    n.children()
        .filter(|c| c.tag_name().namespace() == Some(NS))
}
fn bad(r: &mut Report, n: Element, code: u32, s: &str) {
    r.error(n, code, format!("Invalid {s} on spatial:{}.", tag(n)))
}

// Each Spatial class reserves a block of rule numbers. The first three
// describe inherited attributes, inherited children, and Spatial attributes.
fn class(name: &str) -> Option<(u32, &'static str, &'static str)> {
    Some(match name {
        "domainType" => (7, "id spatialDimensions", "name"),
        "domain" => (8, "id domainType", "name"),
        "interiorPoint" => (9, "coord1", "coord2 coord3"),
        "boundaryMin" | "boundaryMax" => (10, "id value", "name"),
        "adjacentDomains" => (11, "id domain1 domain2", "name"),
        "compartmentMapping" => (13, "id domainType unitSize", "name"),
        "coordinateComponent" => (14, "id type", "name unit"),
        "sampledFieldGeometry" => (15, "sampledField", ""),
        "sampledField" => (
            16,
            "id dataType numSamples1 interpolationType compression samplesLength",
            "name numSamples2 numSamples3",
        ),
        "sampledVolume" => (17, "id domainType", "name sampledValue minValue maxValue"),
        "analyticGeometry" => (18, "", ""),
        "analyticVolume" => (19, "id functionType domainType", "ordinal name"),
        "parametricGeometry" => (20, "", ""),
        "parametricObject" => (
            21,
            "id polygonType domainType pointIndexLength compression",
            "name dataType",
        ),
        "csGeometry" => (22, "", ""),
        "csgObject" => (23, "id domainType", "name ordinal"),
        "csgTranslation" => (26, "translateX", "translateY translateZ"),
        "csgRotation" => (27, "rotateX rotateAngleInRadians", "rotateY rotateZ"),
        "csgScale" => (28, "scaleX", "scaleY scaleZ"),
        "csgHomogeneousTransformation" => (29, "", ""),
        "forwardTransformation" | "reverseTransformation" => {
            (30, "components componentsLength", "")
        }
        "csgPrimitive" => (31, "primitiveType", ""),
        "csgSetOperator" => (32, "operationType", "complementA complementB"),
        "spatialSymbolReference" => (33, "spatialRef", ""),
        "diffusionCoefficient" => (
            34,
            "variable type",
            "coordinateReference1 coordinateReference2",
        ),
        "advectionCoefficient" => (35, "variable coordinate", ""),
        "boundaryCondition" => (36, "variable type", "coordinateBoundary boundaryDomainType"),
        "geometry" => (37, "coordinateSystem", "id"),
        "mixedGeometry" => (38, "", ""),
        "ordinalMapping" => (39, "geometryDefinition ordinal", ""),
        "spatialPoints" => (40, "compression arrayDataLength", "id name dataType"),
        _ => return None,
    })
}

fn list(n: Element) -> Option<(u32, u32, &'static str)> {
    Some(match tag(n) {
        "listOfCoordinateComponents" => (1223706, 1223712, "coordinateComponent"),
        "listOfDomainTypes" => (1223707, 1223713, "domainType"),
        "listOfDomains" => (1223708, 1223714, "domain"),
        "listOfAdjacentDomains" => (1223709, 1223715, "adjacentDomains"),
        "listOfGeometryDefinitions"
            if n.parent_element()
                .is_some_and(|p| tag(p) == "mixedGeometry") =>
        {
            (1223804, 1223806, DEFINITIONS)
        }
        "listOfGeometryDefinitions" => (1223710, 1223716, DEFINITIONS),
        "listOfSampledFields" => (1223711, 1223717, "sampledField"),
        "listOfInteriorPoints" => (1220807, 1220808, "interiorPoint"),
        "listOfSampledVolumes" => (1221506, 1221507, "sampledVolume"),
        "listOfAnalyticVolumes" => (1221804, 1221805, "analyticVolume"),
        "listOfParametricObjects" => (1222004, 1222005, "parametricObject"),
        "listOfCSGObjects" => (1222204, 1222205, "csgObject"),
        "listOfCSGNodes" => (1223208, 1223209, NODES),
        "listOfOrdinalMappings" => (1223805, 1223807, "ordinalMapping"),
        _ => return None,
    })
}
fn cardinality(n: Element, allowed: &str, code: u32, r: &mut Report) {
    let mut seen = HashSet::new();
    for c in children(n) {
        if !member(allowed, tag(c)) || !seen.insert(tag(c)) {
            bad(r, c, code, "child element or multiplicity");
        }
    }
}
fn fields(n: Element, kind: u32, required: &str, optional: &str, r: &mut Report) {
    let base = 1220000 + kind * 100;
    let definition = member(DEFINITIONS, tag(n));
    let csg = member(NODES, tag(n));
    let inherited = if definition {
        1221200
    } else if csg {
        1222400
    } else {
        base
    };
    for k in required.split_whitespace() {
        if a(n, k).is_none() {
            bad(r, n, base + 3, k);
        }
    }
    if definition {
        for k in ["id", "isActive"] {
            if a(n, k).is_none() {
                bad(r, n, 1221203, k);
            }
        }
        if a(n, "isActive").is_some_and(|s| !matches!(s, "true" | "false" | "0" | "1")) {
            bad(r, n, 1221204, "isActive");
        }
    }
    for f in n.attributes() {
        let k = f.name();
        if f.namespace().is_none() && matches!(k, "metaid" | "sboTerm") {
            continue;
        }
        if f.namespace().is_some_and(|ns| ns != NS) {
            continue;
        }
        if (definition || csg) && matches!(k, "id" | "name")
            || definition && k == "isActive"
            || member(required, k)
            || member(optional, k)
        {
            continue;
        }
        let code = if f.namespace().is_none() {
            inherited + 1
        } else if definition || csg {
            inherited + 3
        } else {
            base + 3
        };
        bad(r, n, code, k);
    }
    let allowed = match kind {
        8 => "listOfInteriorPoints",
        14 => "boundaryMin boundaryMax",
        15 => "listOfSampledVolumes",
        18 => "listOfAnalyticVolumes",
        20 => "spatialPoints listOfParametricObjects",
        22 => "listOfCSGObjects",
        23 | 26..=28 => NODES,
        29 => {
            "forwardTransformation csgTranslation csgRotation csgScale csgHomogeneousTransformation csgPrimitive csgSetOperator"
        }
        32 => "listOfCSGNodes",
        37 => {
            "listOfCoordinateComponents listOfDomainTypes listOfDomains listOfAdjacentDomains listOfGeometryDefinitions listOfSampledFields"
        }
        38 => "listOfGeometryDefinitions listOfOrdinalMappings",
        _ => "",
    };
    let code = base
        + match kind {
            18 | 20 | 22 | 29 | 38 => 3,
            26..=28 => 50,
            _ => 4,
        };
    cardinality(n, allowed, code, r);
    if n.children().any(|c| {
        c.is_element()
            && c.tag_name().namespace() == n.document().root_element().tag_name().namespace()
            && !matches!(tag(c), "notes" | "annotation")
    }) {
        bad(r, n, inherited + 2, "Core content");
    }
    if matches!(kind, 23 | 26..=29) && children(n).filter(|c| member(NODES, tag(*c))).count() > 1 {
        bad(r, n, code, "CSG operands");
    }
    if kind == 29 && !children(n).any(|c| tag(c) == "forwardTransformation") {
        bad(r, n, code, "missing forward transformation");
    }
}
#[derive(Default)]
struct Index<'a> {
    arrays: arrays::Arrays,
    objects: HashMap<&'a str, Element<'a>>,
    assigned: HashSet<&'a str>,
    dimensions: usize,
    symbols: HashSet<&'a str>,
    axes: HashMap<&'a str, (u16, u16)>,
    advection: HashSet<(&'a str, &'a str)>,
    conditions: HashSet<(&'a str, &'a str)>,
    mappings: HashMap<&'a str, (f64, Element<'a>)>,
}
impl<'a> Index<'a> {
    fn check(&mut self, n: Element<'a>, kind: u32, r: &mut Report) {
        let dim = self.dimensions;
        let check = |key: &str, rule: u32, allowed: &str, r: &mut Report| {
            if let Some(v) = a(n, key) {
                let ok = match allowed {
                    "integer" => v.trim().parse::<i32>().is_ok(),
                    "double" => real(v.trim()),
                    _ => member(allowed, v),
                };
                if !ok {
                    bad(r, n, rule, key);
                }
            }
        };
        let reference = |key: &str, rule: u32, types: &str, r: &mut Report| {
            if let Some(id) = a(n, key)
                && !self
                    .objects
                    .get(id)
                    .is_some_and(|obj| member(types, tag(*obj)))
            {
                bad(r, n, rule, key);
            }
        };
        match kind {
            7 => {
                check("spatialDimensions", 1220704, "integer", r);
                if let Some(d) = number(n, "spatialDimensions")
                    && (1..=3).contains(&dim)
                    && !(d == dim as f64 || d + 1. == dim as f64)
                {
                    bad(r, n, 1220753 - dim as u32, "domain dimension");
                }
            }
            8 => reference("domainType", 1220805, "domainType", r),
            9 => {
                for (i, key) in ["coord1", "coord2", "coord3"].iter().enumerate() {
                    check(key, 1220904 + i as u32, "double", r);
                }
                let count = if a(n, "coord3").is_some() {
                    3
                } else if a(n, "coord2").is_some() {
                    2
                } else {
                    1
                };
                if (1..=3).contains(&dim) && (dim != count || dim >= 2 && a(n, "coord2").is_none())
                {
                    bad(r, n, 1220949 + dim as u32, "coordinate count");
                }
            }
            10 => check("value", 1221004, "double", r),
            11 => {
                reference("domain1", 1221104, "domain", r);
                reference("domain2", 1221105, "domain", r);
                if a(n, "domain1") == a(n, "domain2") {
                    bad(r, n, 1221150, "adjacent domain pair");
                }
            }
            13 => {
                reference("domainType", 1221304, "domainType", r);
                check("unitSize", 1221305, "double", r);
                if let Some((id, size)) = a(n, "domainType").zip(number(n, "unitSize")) {
                    let domain_dim = self
                        .objects
                        .get(id)
                        .and_then(|d| number(*d, "spatialDimensions"));
                    let comp_dim = n
                        .parent_element()
                        .and_then(|c| number(c, "spatialDimensions"));
                    if comp_dim.is_none() || comp_dim == domain_dim {
                        if !(0.0..=1.0).contains(&size) {
                            r.warning(n, 1221350, "unitSize should be between zero and one.");
                        }
                        self.mappings.entry(id).or_insert((0., n)).0 += size;
                    }
                }
            }
            14 => {
                check("type", 1221405, "cartesianX cartesianY cartesianZ", r);
                if let Some(id) = a(n, "unit")
                    && !crate::decode::UNIT_KINDS.contains(&id)
                {
                    reference("unit", 1221407, "unitDefinition", r);
                }
                let bound = |key| {
                    children(n)
                        .find(|c| tag(*c) == key)
                        .and_then(|b| number(b, "value"))
                };
                match (bound("boundaryMin"), bound("boundaryMax")) {
                    (Some(lo), Some(hi)) if lo > hi => bad(r, n, 1221050, "coordinate bounds"),
                    (None, _) | (_, None) => bad(r, n, 1221404, "boundary pair"),
                    _ => {}
                }
            }
            15 => reference("sampledField", 1221505, "sampledField", r),
            16 | 21 | 40 => {
                if kind == 21 {
                    reference("domainType", 1222105, "domainType", r);
                }
                arrays::check(n, kind, dim, &mut self.arrays, r);
            }
            17 => {
                reference("domainType", 1221704, "domainType", r);
                for (i, k) in ["sampledValue", "minValue", "maxValue"].iter().enumerate() {
                    check(k, 1221706 + i as u32, "double", r);
                }
                match (
                    number(n, "sampledValue"),
                    number(n, "minValue"),
                    number(n, "maxValue"),
                ) {
                    (Some(_), None, None) => {}
                    (None, Some(lo), Some(hi)) => {
                        if lo > hi {
                            bad(r, n, 1221751, "sample interval");
                        }
                    }
                    _ => bad(r, n, 1221750, "sample value or interval"),
                }
            }
            19 => {
                if r.options.specification
                    && n.children()
                        .filter(|m| m.has_tag_name((sbmlsim_sbml::math::MATHML_NS, "math")))
                        .count()
                        != 1
                {
                    bad(r, n, 1221904, "expected one analytic expression");
                }
                check("functionType", 1221905, "layered", r);
                reference("domainType", 1221906, "domainType", r);
                check("ordinal", 1221908, "integer", r);
            }
            20 if dim == 1 => bad(r, n, 1222050, "one-dimensional parametric geometry"),
            23 => {
                reference("domainType", 1222305, "domainType", r);
                check("ordinal", 1222307, "integer", r);
            }
            26..=28 => {
                let base = 1220000 + kind * 100;
                let fields = match kind {
                    26 => ["translateX", "translateY", "translateZ"],
                    27 => ["rotateX", "rotateY", "rotateZ"],
                    _ => ["scaleX", "scaleY", "scaleZ"],
                };
                if kind == 27 {
                    check("rotateAngleInRadians", 1222705, "double", r);
                }
                for (i, k) in fields.iter().enumerate() {
                    check(
                        k,
                        base + 4 + i as u32 + u32::from(kind == 27 && i > 0),
                        "double",
                        r,
                    );
                    if i == 0 || dim == 0 {
                        continue;
                    }
                    match (i < dim, a(n, k).is_some()) {
                        (true, false) => bad(r, n, base + 50 + i as u32, k),
                        (false, true) => bad(r, n, base + 52 + i as u32, k),
                        _ => {}
                    }
                }
                if kind == 27 && dim == 3 && fields.iter().all(|k| number(n, k) == Some(0.)) {
                    bad(r, n, 1222755, "zero rotation axis");
                }
            }
            30 => {
                if let Some(s) = a(n, "components") {
                    if s.split([',', ';', ' ', '\n', '\r', '\t'])
                        .filter(|v| !v.is_empty())
                        .any(|s| !real(s))
                    {
                        bad(r, n, 1223004, "matrix value");
                    }
                    if s.split([',', ';', ' ', '\n', '\r', '\t'])
                        .filter(|v| !v.is_empty())
                        .count()
                        != 16
                    {
                        bad(r, n, 1223051, "matrix size");
                    }
                }
                check("componentsLength", 1223005, "integer", r);
                if a(n, "componentsLength") != Some("16") {
                    bad(r, n, 1223050, "matrix length");
                }
            }
            31 => {
                check(
                    "primitiveType",
                    1223104,
                    "sphere cube cylinder cone circle square",
                    r,
                );
                match a(n, "primitiveType") {
                    Some("circle" | "square") if dim == 1 => {
                        bad(r, n, 1223151, "two-dimensional primitive")
                    }
                    Some("sphere" | "cube" | "cylinder" | "cone") if dim < 3 => {
                        bad(r, n, 1223150, "three-dimensional primitive")
                    }
                    _ => {}
                }
            }
            32 => {
                check("operationType", 1223205, "union intersection difference", r);
                let targets = [a(n, "complementA"), a(n, "complementB")];
                let diff = a(n, "operationType") == Some("difference");
                if diff && targets.contains(&None) {
                    bad(r, n, 1223250, "difference complements");
                }
                if !diff && targets.iter().any(Option::is_some) {
                    bad(r, n, 1223251, "unexpected complement");
                }
                let ids: Vec<_> = children(n)
                    .filter(|c| tag(*c) == "listOfCSGNodes")
                    .flat_map(children)
                    .map(|child| a(child, "id"))
                    .collect();
                if diff && ids.len() != 2 {
                    bad(r, n, 1223252, "difference operands");
                }
                if diff && (targets[0] == targets[1] || targets.iter().any(|v| !ids.contains(v))) {
                    bad(r, n, 1223253, "complement reference");
                }
                if ids.len() < 2 {
                    r.warning(n, 1223254, "Use at least two CSG operands.");
                }
            }
            33 => {
                reference(
                    "spatialRef",
                    1223304,
                    "compartmentMapping coordinateComponent boundaryMin boundaryMax domainType domain sampledField",
                    r,
                );
                if let Some(id) = a(n, "spatialRef") {
                    if !self.symbols.insert(id) {
                        bad(r, n, 1223350, "repeated spatialRef");
                    }
                    if let Some(target) = self.objects.get(id)
                        && let Some(p) = n.parent_element()
                    {
                        let set = a(p, "value").is_some()
                            || a(p, "id").is_some_and(|s| self.assigned.contains(s));
                        match tag(*target) {
                            "domain" if set => bad(r, n, 1220850, "assigned domain"),
                            "domainType" if set => bad(r, n, 1220753, "assigned domain type"),
                            "boundaryMin" | "boundaryMax" if !yes(p, "constant") => {
                                bad(r, n, 1221051, "nonconstant boundary")
                            }
                            _ => {}
                        }
                    }
                }
            }
            34..=36 => {
                let base = 1220000 + kind * 100;
                reference(
                    "variable",
                    base + 4,
                    if kind == 36 {
                        "species"
                    } else {
                        "species parameter"
                    },
                    r,
                );
                let Some(v) = a(n, "variable") else { return };
                if kind != 36 && n.parent_element().and_then(|p| a(p, "id")) == Some(v) {
                    bad(
                        r,
                        n,
                        if kind == 34 { 1223458 } else { 1223552 },
                        "self reference",
                    );
                }
                if kind == 36 {
                    check("type", 1223605, "Neumann Dirichlet", r);
                    reference("coordinateBoundary", 1223606, "boundaryMin boundaryMax", r);
                    reference("boundaryDomainType", 1223607, "domainType", r);
                    let x = a(n, "coordinateBoundary");
                    let y = a(n, "boundaryDomainType");
                    if x.is_some() == y.is_some() {
                        bad(r, n, 1223650, "boundary selection");
                    }
                    if let Some(id) = x.or(y)
                        && !self.conditions.insert((v, id))
                    {
                        bad(r, n, 1223651, "repeated boundary condition");
                    }
                } else if kind == 35 {
                    check("coordinate", 1223505, "cartesianX cartesianY cartesianZ", r);
                    if let Some(id) = a(n, "coordinate")
                        && !self.advection.insert((v, id))
                    {
                        bad(r, n, 1223551, "repeated advection coefficient");
                    }
                } else {
                    check("type", 1223405, "isotropic anisotropic tensor", r);
                    let mut bits = 0_u16;
                    for (i, k) in ["coordinateReference1", "coordinateReference2"]
                        .iter()
                        .enumerate()
                    {
                        check(k, 1223406 + i as u32, "cartesianX cartesianY cartesianZ", r);
                        if let Some(axis) = a(n, k).and_then(|v| AXES.iter().position(|&s| s == v))
                        {
                            if axis >= dim && axis > 0 {
                                bad(r, n, 1223454 + axis as u32, "coordinate dimension");
                            }
                            if bits & (1 << axis) != 0 {
                                bad(r, n, 1223454, "identical coordinate references");
                            }
                            bits |= 1 << axis;
                        }
                    }
                    let (axes, planes) = match a(n, "type") {
                        Some("isotropic") => {
                            if bits != 0 {
                                bad(r, n, 1223450, "isotropic axes");
                            }
                            (u16::MAX, u16::MAX)
                        }
                        Some("anisotropic") => {
                            if a(n, "coordinateReference1").is_none()
                                || a(n, "coordinateReference2").is_some()
                            {
                                bad(r, n, 1223452, "anisotropic axes");
                            }
                            (bits, 0)
                        }
                        Some("tensor") => {
                            if bits.count_ones() != 2 {
                                bad(r, n, 1223451, "tensor axes");
                            }
                            (0, 1 << bits)
                        }
                        _ => (0, 0),
                    };
                    let seen = self.axes.entry(v).or_default();
                    // An anisotropic axis conflicts with a tensor on a plane
                    // containing it. Different axes can coexist.
                    let intersects = |axes: u16, planes: u16| {
                        (1..8).any(|p| axes & p != 0 && planes & (1 << p) != 0)
                    };
                    if seen.0 & axes != 0
                        || seen.1 & planes != 0
                        || intersects(seen.0, planes)
                        || intersects(axes, seen.1)
                    {
                        bad(r, n, 1223457, "overlapping diffusion coefficients");
                    }
                    seen.0 |= axes;
                    seen.1 |= planes;
                }
            }
            37 => {
                check("coordinateSystem", 1223705, "cartesian", r);
                if !children(n).any(|c| tag(c) == "listOfCoordinateComponents") {
                    bad(r, n, 1223751, "missing coordinates");
                }
            }
            39 => {
                if let Some(id) = a(n, "geometryDefinition")
                    && !self.objects.get(id).is_some_and(|obj| {
                        member(DEFINITIONS, tag(*obj))
                            && obj.ancestors().nth(2) == n.ancestors().nth(2)
                    })
                {
                    bad(r, n, 1223904, "geometry outside mixed geometry");
                }
                check("ordinal", 1223905, "integer", r);
            }
            _ => {}
        }
    }
}

fn intervals(list: Element, r: &mut Report) {
    // Half-open intervals can touch. Sorting also lets us locate the last
    // preceding lower bound for each single sample without pairwise scans.
    let mut ranges = Vec::new();
    let mut singles = Vec::new();
    for n in children(list) {
        if let Some(v) = number(n, "sampledValue") {
            singles.push((v, n));
        }
        if let Some((lo, hi)) = number(n, "minValue").zip(number(n, "maxValue")) {
            ranges.push((lo, hi, n));
        }
    }
    ranges.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    singles.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut end = f64::NEG_INFINITY;
    for (lo, hi, n) in &mut ranges {
        if *lo < end {
            bad(r, *n, 1221754, "overlapping sample ranges");
        }
        end = end.max(*hi);
        *hi = end;
    }
    let mut previous = None;
    for (v, n) in singles {
        if previous == Some(v) {
            bad(r, n, 1221752, "duplicate sample value");
        }
        previous = Some(v);
        let right = ranges.partition_point(|(lo, _, _)| *lo <= v);
        if right > 0 && v < ranges[right - 1].1 {
            bad(r, n, 1221753, "sample inside another interval");
        }
    }
}

fn check_list(n: Element, rule: u32, attrs: u32, items: &str, out: &mut Report) {
    if n.attributes().any(|f| {
        !matches!(f.name(), "metaid" | "sboTerm") && f.namespace().is_none_or(|ns| ns == NS)
    }) {
        bad(out, n, attrs, "list attributes");
    }
    let mut ordinals = HashSet::new();
    let mut axes = Vec::new();
    let mut active = false;
    for child in children(n) {
        if !member(items, tag(child)) {
            bad(out, child, rule, "list item");
        }
        if let Some(value) = a(child, "ordinal").and_then(|v| v.parse::<i32>().ok())
            && !ordinals.insert(value)
        {
            let code = match tag(child) {
                "ordinalMapping" => 1223950,
                "analyticVolume" => 1221950,
                _ => 1222350,
            };
            bad(out, child, code, "duplicate ordinal");
        }
        active |= yes(child, "isActive");
        if tag(child) == "coordinateComponent" {
            axes.push(a(child, "type").unwrap_or(""));
        }
    }
    match tag(n) {
        "listOfCoordinateComponents" => {
            let count = axes.len();
            if !(1..=3).contains(&count) {
                bad(out, n, 1223751, "coordinate count");
            } else if AXES[..count].iter().any(|axis| !axes.contains(axis)) {
                bad(out, n, 1223751 + count as u32, "set of coordinate axes");
            }
        }
        "listOfSampledVolumes" => intervals(n, out),
        "listOfGeometryDefinitions" => {
            if n.parent_element()
                .is_some_and(|p| tag(p) == "mixedGeometry")
            {
                if active {
                    bad(out, n, 1223850, "active child of mixed geometry");
                }
            } else if !active {
                bad(out, n, 1221250, "no active definition");
            }
        }
        _ => {}
    }
}

pub(super) fn check(model: Element, r: &mut Report) {
    let core = model.document().root_element().tag_name().namespace();
    let mut index = Index::default();
    for n in elements(model) {
        let ns = n.tag_name().namespace();
        if ns != Some(NS) && ns != core {
            continue;
        }
        if let Some(id) = a(n, "id") {
            if ns == Some(NS) && !valid_sid(id) {
                bad(r, n, 1210302, "spatial identifier");
            }
            if !matches!(tag(n), "localParameter" | "unitDefinition" | "model")
                && let Some(prev) = index.objects.insert(id, n)
                && ns == Some(NS)
                && prev.tag_name().namespace() == Some(NS)
            {
                bad(r, n, 1210301, "duplicate identifier");
            }
        }
        if n.has_tag_name((NS, "coordinateComponent")) {
            index.dimensions += 1;
        }
        if let Some(id) = match tag(n) {
            "assignmentRule" | "rateRule" | "eventAssignment" => a(n, "variable"),
            "initialAssignment" => a(n, "symbol"),
            _ => None,
        } {
            index.assigned.insert(id);
        }
        if tag(n) == "algebraicRule" {
            index.assigned.extend(
                n.descendants()
                    .filter(|x| x.has_tag_name(("http://www.w3.org/1998/Math/MathML", "ci")))
                    .filter_map(|x| x.text().map(str::trim)),
            );
        }
    }
    for n in elements(model) {
        if n.tag_name().namespace() == Some(NS)
            || (tag(n) == "spatialPoints"
                && n.parent_element()
                    .is_some_and(|p| p.has_tag_name((NS, "parametricGeometry"))))
        {
            if let Some((kind, req, opt)) = class(tag(n)) {
                fields(n, kind, req, opt, r);
                index.check(n, kind, r);
            } else if let Some((rule, attrs, items)) = list(n) {
                check_list(n, rule, attrs, items, r);
            } else {
                bad(r, n, 1210102, "unrecognized Spatial element");
            }
        } else if n.tag_name().namespace() == core || n == model {
            match tag(n) {
                "model" | "modelDefinition" => cardinality(n, "geometry", 1220201, r),
                "compartment" => cardinality(n, "compartmentMapping", 1220301, r),
                "parameter" => {
                    if children(n).count() > 1 || children(n).any(|c| !member(TRANSPORT, tag(c))) {
                        bad(r, n, 1220501, "parameter extension");
                    }
                }
                "species" | "reaction" => {
                    let (key, code) = if tag(n) == "species" {
                        ("isSpatial", 1220401)
                    } else {
                        ("isLocal", 1220601)
                    };
                    if (key == "isLocal" && a(n, key).is_none())
                        || n.attributes()
                            .any(|f| f.namespace() == Some(NS) && f.name() != key)
                    {
                        bad(r, n, code, "missing or unexpected Spatial attribute");
                    }
                    if a(n, key).is_some_and(|v| !matches!(v, "true" | "false" | "1" | "0")) {
                        bad(r, n, code + 1, key);
                    }
                    if yes(n, key) {
                        if key == "isLocal" && a(n, "compartment").is_none() {
                            bad(r, n, 1220650, "missing compartment");
                        }
                        if key == "isSpatial"
                            && let Some(c) =
                                a(n, "compartment").and_then(|id| index.objects.get(id))
                            && !children(*c).any(|x| tag(x) == "compartmentMapping")
                        {
                            bad(r, n, 1220450, "missing compartment mapping");
                        }
                    }
                }
                _ => {}
            }
        }
    }
    for (total, node) in index.mappings.values() {
        if (*total - 1.).abs() > 1e-10 {
            r.warning(*node, 1221351, "Compartment fractions should sum to one.");
        }
    }
    index.arrays.bounds(model, index.dimensions, r);
}

mod arrays;
