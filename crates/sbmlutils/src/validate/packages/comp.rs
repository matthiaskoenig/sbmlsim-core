//! Structural comp rules, with independent symbol tables for each definition.
//! Follow modelRef edges by index, using only caller-supplied source text.
use super::{COMP, Element, Report, attr, children, elements, items, reference, unique_list};
use crate::valid_sid;
use roxmltree::{Node, NodeId};
use std::collections::{HashMap, HashSet};

mod external;
use super::super::units::{self, Dim};

fn structure(n: Node, out: &mut Report) {
    let (attrs, items, child, empty) = match n.tag_name().name() {
        "listOfReplacedElements" => (1020103, 1020102, "replacedElement", 1020104),
        "listOfModelDefinitions" => (1020209, 1020207, "modelDefinition", 1020206),
        "listOfExternalModelDefinitions" => (1020210, 1020208, "externalModelDefinition", 1020206),
        "listOfSubmodels" => (1020505, 1020503, "submodel", 1020502),
        "listOfPorts" => (1020506, 1020504, "port", 1020502),
        "listOfDeletions" => (1020606, 1020605, "deletion", 1020604),
        "externalModelDefinition" => (1020301, 1020302, "", 0),
        "submodel" => (1020601, 1020602, "listOfDeletions", 0),
        "sbaseRef" => {
            out.warning(n, 1020711, "Use sBaseRef instead of deprecated sbaseRef.");
            return;
        }
        _ => return,
    };
    let core = n.document().root_element().tag_name().namespace();
    let v2 = attr(n.document().root_element(), "version") == Some("2");
    let list = empty != 0;
    for a in n.attributes() {
        if a.namespace().is_none() || a.namespace() == core {
            if !matches!(a.name(), "metaid" | "sboTerm")
                && !(v2 && matches!(a.name(), "id" | "name"))
            {
                out.error(n, attrs, format!("Unexpected Core attribute {}.", a.name()));
            }
        } else if a.namespace() == Some(COMP) {
            let allowed = match n.tag_name().name() {
                "externalModelDefinition" => {
                    matches!(a.name(), "id" | "name" | "source" | "modelRef" | "md5")
                }
                "submodel" => matches!(
                    a.name(),
                    "id" | "name" | "modelRef" | "timeConversionFactor" | "extentConversionFactor"
                ),
                _ => false,
            };
            if !allowed {
                out.error(
                    n,
                    if list {
                        attrs
                    } else if attrs == 1020301 {
                        1020303
                    } else {
                        1020607
                    },
                    format!("Unexpected comp attribute {}.", a.name()),
                );
            }
        }
    }
    let mut found = false;
    for c in n.children().filter(Node::is_element) {
        if c.has_tag_name((COMP, child)) {
            found = true;
        } else if c.tag_name().namespace() == Some(COMP)
            || (c.tag_name().namespace() == core
                && !matches!(c.tag_name().name(), "annotation" | "notes"))
        {
            out.error(c, items, "Unexpected child of comp element.");
        }
    }
    if list && !found {
        out.error(n, empty, "Empty comp list.");
    }
}

fn replacement(n: Node, source: Node, target: Node, s: &Scope, t: &Scope, out: &mut Report) {
    let by = n.has_tag_name((COMP, "replacedBy"));
    let (old, new) = if by {
        (source, target)
    } else {
        (target, source)
    };
    if (different_class(new, old) && !old.has_tag_name("parameter"))
        || (out.options.specification
            && old.has_tag_name((COMP, "deletion")) != new.has_tag_name((COMP, "deletion")))
    {
        out.error(n, 1021201, "Incompatible replacement class.");
    }
    if !out.options.specification {
        return;
    }
    for a in old.attributes() {
        let code = match (a.namespace(), a.name()) {
            (None, "id") => 1021202,
            (None, "metaid") => 1021203,
            (Some(ns), "id") if ns != COMP => 1021204,
            _ => continue,
        };
        if !new
            .attributes()
            .any(|b| b.name() == a.name() && b.namespace() == a.namespace())
        {
            out.error(
                n,
                code,
                "Replacement must preserve the corresponding identifier attribute.",
            );
        }
    }
    if !out.options.units_consistency {
        return;
    }
    let mut mismatch = source.has_tag_name("compartment")
        && target.has_tag_name("compartment")
        && attr(source, "spatialDimensions")
            .and_then(|v| v.parse::<f64>().ok())
            .zip(attr(target, "spatialDimensions").and_then(|v| v.parse::<f64>().ok()))
            .is_some_and(|(x, y)| x != y);
    if let Some(&left) = attr(source, "id").and_then(|id| s.dimensions.get(id))
        && let Some(&right) = attr(target, "id").and_then(|id| t.dimensions.get(id))
    {
        let converted = match field(n, "conversionFactor") {
            None => Some(right),
            Some(id) => s
                .dimensions
                .get(id)
                .and_then(|factor| right.combine(*factor, 1)),
        };
        mismatch = converted.is_some_and(|value| !left.compatible(value));
    }
    if mismatch {
        out.warning(
            n,
            1010501,
            "Incompatible units on a replacement after conversion.",
        );
    }
}

fn field<'a>(n: Element<'a>, key: &str) -> Option<&'a str> {
    super::package_field(n, COMP, key)
}

fn required(n: Node, key: &str, code: u32, out: &mut Report) {
    if field(n, key).is_none() {
        out.error(n, code, format!("Missing comp:{key}."));
    }
}

fn syntax(n: Node, out: &mut Report) {
    for a in n.attributes().filter(|a| {
        a.namespace() == Some(COMP) || (a.namespace().is_none() && super::core_field(n, a.name()))
    }) {
        let code = match a.name() {
            "id" => 1010304,
            "modelRef" if n.has_tag_name((COMP, "externalModelDefinition")) => 1020308,
            "modelRef" => 1020608,
            "submodelRef" => 1010308,
            "deletion" => 1010309,
            "conversionFactor" => 1010310,
            "timeConversionFactor" => 1020613,
            "extentConversionFactor" => 1020614,
            "portRef" => 1020706,
            "idRef" => 1020707,
            "unitRef" => 1020708,
            "metaIdRef" => {
                if !super::super::numeric::valid_metaid(a.value()) {
                    out.error(n, 1020709, "Invalid XML ID syntax for comp:metaIdRef.");
                }
                continue;
            }
            _ => continue,
        };
        if !valid_sid(a.value()) {
            out.error(
                n,
                code,
                format!("Invalid comp:{} identifier: {}", a.name(), a.value()),
            );
        }
    }
}

type Table<'a> = HashMap<&'a str, Element<'a>>;

#[derive(Default)]
struct Scope<'a> {
    unknown: bool,
    dimensions: HashMap<&'a str, Dim>,
    objects: Table<'a>,
    metas: Table<'a>,
    units: Table<'a>,
    ports: Table<'a>,
    submodels: Vec<Element<'a>>,
    subs: Table<'a>,
    params: HashSet<&'a str>,
    deletions: HashSet<(NodeId, &'a str)>,
    references: Vec<Element<'a>>,
}

impl<'a> Scope<'a> {
    fn index(m: Element<'a>, core: &'a str, out: &mut Report) -> Self {
        let mut scope = Self::default();
        if out.options.specification {
            scope.unknown = m.document().root_element().attributes().any(|a| {
                a.name() == "required"
                    && a.namespace()
                        .is_some_and(|ns| !super::NAMESPACES.contains(&ns))
            });
            if out.options.units_consistency {
                scope.dimensions = units::replacement_units(m, out.options);
            }
        }
        for tag in ["listOfPorts", "listOfSubmodels"] {
            unique_list(m, COMP, tag, 1020501, out);
        }
        let mut replacement_lists = HashSet::new();
        let mut replaced_parents = HashSet::new();
        // FBC v3 stores key-value pairs in annotations, but exposes them as
        // addressable SBase objects. Keep all other annotation markup opaque.
        const PAIRS: &str = "http://sbml.org/fbc/keyvaluepair";
        let fbc3 = m
            .document()
            .root_element()
            .namespaces()
            .any(|ns| ns.uri() == super::FBC3);
        for n in elements(m) {
            if fbc3 {
                for annotation in children(n, core, "annotation") {
                    for pair in items(annotation, PAIRS, "listOfKeyValuePairs", "keyValuePair") {
                        if let Some(id) = attr(pair, "id") {
                            scope.objects.entry(id).or_insert(pair);
                        }
                        if let Some(meta) = attr(pair, "metaid") {
                            scope.metas.entry(meta).or_insert(pair);
                        }
                    }
                }
            }
            if n == m {
                continue;
            }
            if let Some(id) = attr(n, "metaid").or_else(|| {
                n.attributes()
                    .find(|a| a.name() == "metaid")
                    .map(|a| a.value())
            }) {
                scope.metas.insert(id, n);
            }
            let tag = n.tag_name();
            if tag.namespace() == Some(COMP) {
                syntax(n, out);
                if out.options.specification {
                    structure(n, out);
                }
                match tag.name() {
                    "listOfReplacedElements" => {
                        if let Some(parent) = n.parent_element()
                            && !replacement_lists.insert(parent.id())
                        {
                            out.error(
                                n,
                                1020101,
                                "Multiple lists of replaced elements on one object.",
                            );
                        }
                    }
                    "submodel" => {
                        unique_list(n, COMP, "listOfDeletions", 1020603, out);
                        scope.submodels.push(n);
                        required(n, "id", 1020607, out);
                        required(n, "modelRef", 1020607, out);
                        if let Some(id) = field(n, "id") {
                            scope.subs.insert(id, n);
                        }
                    }
                    "port" => {
                        required(n, "id", 1020803, out);
                        if let Some(id) = field(n, "id")
                            && scope.ports.insert(id, n).is_some()
                        {
                            out.error(n, 1010303, format!("Duplicate port id: {id}"));
                        }
                        scope.references.push(n);
                        continue;
                    }
                    "deletion" => {
                        if let Some(id) = field(n, "id")
                            && let Some(sub) = grandparent(n)
                        {
                            scope.deletions.insert((sub.id(), id));
                        }
                        scope.references.push(n);
                    }
                    "replacedElement" => scope.references.push(n),
                    "replacedBy" => {
                        if let Some(parent) = n.parent_element()
                            && !replaced_parents.insert(parent.id())
                        {
                            out.error(n, 1020105, "Multiple replacedBy elements on one object.");
                        }
                        scope.references.push(n);
                    }
                    _ => {}
                }
            }
            if n.has_tag_name((core, "localParameter")) {
                continue;
            }
            if n.has_tag_name((core, "unitDefinition")) {
                if let Some(id) = attr(n, "id") {
                    scope.units.insert(id, n);
                }
                continue;
            }
            if n.has_tag_name((core, "parameter"))
                && let Some(id) = attr(n, "id")
            {
                scope.params.insert(id);
            }
            // Recognize IDs from other extension namespaces conservatively.
            for id in n
                .attributes()
                .filter(|a| a.name() == "id")
                .map(|a| a.value())
            {
                // An object can carry the same id in both Core and comp.
                if let Some(prev) = scope.objects.insert(id, n)
                    && prev != n
                    && (tag.namespace() == Some(COMP)
                        || prev.tag_name().namespace() == Some(COMP)
                        || (tag.namespace() == Some(core)
                            && prev.tag_name().namespace() == Some(core)))
                {
                    out.error(n, 1010301, format!("Duplicate comp component id: {id}"));
                }
            }
        }
        scope
    }
}

fn grandparent(n: Element) -> Option<Element> {
    n.parent_element()?.parent_element()
}

struct Hierarchy<'a> {
    scopes: Vec<Scope<'a>>,
    models: HashMap<(Element<'a>, &'a str), usize>,
}

impl<'a> Hierarchy<'a> {
    fn target(&self, sub: Element<'a>) -> Option<usize> {
        self.models
            .get(&(sub.document().root_element(), field(sub, "modelRef")?))
            .copied()
    }

    fn check(&self, index: usize, out: &mut Report) {
        let s = &self.scopes[index];
        let mut exported = HashSet::new();
        let mut replaced = HashSet::new();
        for &n in &s.references {
            let tag = n.tag_name().name();
            let (mut owner, base, source) = match tag {
                "port" => (Some(index), 1020801, None),
                "deletion" => (
                    grandparent(n).and_then(|sub| self.target(sub)),
                    1020901,
                    None,
                ),
                _ => {
                    let by = tag == "replacedBy";
                    let base = if by { 1021101 } else { 1021001 };
                    required(n, "submodelRef", base + 2, out);
                    let sub = field(n, "submodelRef").and_then(|id| s.subs.get(id).copied());
                    if sub.is_none() && field(n, "submodelRef").is_some() {
                        out.error(n, base + 3, "Unresolved submodelRef in enclosing model.");
                    }
                    if !by {
                        reference(
                            n,
                            COMP,
                            "conversionFactor",
                            1021006,
                            |id| s.params.contains(id),
                            out,
                        );
                        if let Some(id) = field(n, "deletion") {
                            if let Some(sub) = sub
                                && !s.deletions.contains(&(sub.id(), id))
                            {
                                out.error(
                                    n,
                                    1021005,
                                    format!("Unresolved deletion in submodel: {id}"),
                                );
                            }
                            if field(n, "conversionFactor").is_some() {
                                out.error(
                                    n,
                                    1021011,
                                    "Cannot combine deletion and conversionFactor.",
                                );
                            }
                        }
                    }
                    (
                        sub.and_then(|sub| self.target(sub)),
                        base,
                        if by {
                            n.parent_element()
                        } else {
                            grandparent(n)
                        },
                    )
                }
            };
            let mut step = n;
            let mut code = base;
            loop {
                let target = self.resolve(owner, step, code, out);
                let mut nested =
                    children(step, COMP, "sBaseRef").chain(children(step, COMP, "sbaseRef"));
                let Some(next) = nested.next() else {
                    if let Some(target) = target {
                        if tag == "port" && step == n && !exported.insert(target.id()) {
                            out.error(n, 1020804, "Multiple ports expose the same object.");
                        }
                        if let Some(source) = source {
                            if tag == "replacedElement"
                                && step == n
                                && !replaced.insert((field(n, "submodelRef"), target.id()))
                            {
                                out.error(
                                    n,
                                    1021010,
                                    "Several replacements reference the same object.",
                                );
                            }
                            if let Some(index) = owner {
                                replacement(n, source, target, s, &self.scopes[index], out);
                            }
                        }
                    }
                    break;
                };
                if nested.next().is_some() {
                    out.error(step, 1020710, "Only one nested sBaseRef is allowed.");
                }
                if owner.is_some()
                    && !target.is_some_and(|t| {
                        t.has_tag_name((COMP, "submodel")) || t.has_tag_name((COMP, "port"))
                    })
                {
                    out.error(
                        step,
                        1020705,
                        "A nested sBaseRef must descend through a submodel.",
                    );
                }
                owner = target.and_then(|t| self.target(t));
                step = next;
                code = 1020712;
            }
        }
    }

    fn resolve(
        &self,
        owner: Option<usize>,
        step: Element,
        base: u32,
        out: &mut Report,
    ) -> Option<Element<'a>> {
        let mut count = usize::from(
            step.has_tag_name((COMP, "replacedElement")) && field(step, "deletion").is_some(),
        );
        let mut target = None;
        for (key, code) in [
            ("portRef", 1020701),
            ("idRef", 1020702),
            ("unitRef", 1020703),
            ("metaIdRef", 1020704),
        ] {
            let Some(id) = field(step, key) else { continue };
            if key == "portRef" && step.has_tag_name((COMP, "port")) {
                out.error(step, 1020803, "A port cannot have portRef.");
                continue;
            }
            count += 1;
            let Some(index) = owner else { continue };
            let s = &self.scopes[index];
            let table = match key {
                "idRef" => &s.objects,
                "unitRef" => &s.units,
                "metaIdRef" => &s.metas,
                _ => &s.ports,
            };
            target = table.get(id).copied();
            // A direct port is an alias in this same scope. Its own validation
            // reports missing objects. Never recursively expand port chains.
            if key == "portRef"
                && let Some(port) = target
                && children(port, COMP, "sBaseRef").next().is_none()
                && let Some(object) = field(port, "idRef")
                    .and_then(|id| s.objects.get(id))
                    .or_else(|| field(port, "metaIdRef").and_then(|id| s.metas.get(id)))
                    .or_else(|| field(port, "unitRef").and_then(|id| s.units.get(id)))
            {
                target = Some(*object);
            }
            if s.unknown
                && matches!(key, "idRef" | "metaIdRef")
                && target.is_none_or(|t| {
                    t.tag_name().namespace().is_some_and(|ns| {
                        Some(ns) != t.document().root_element().tag_name().namespace()
                            && !super::NAMESPACES.contains(&ns)
                    })
                })
            {
                out.warning(
                    step,
                    if key == "idRef" { 1090115 } else { 1090116 },
                    "Reference may point into an unsupported package.",
                );
            } else if target.is_none() {
                out.error(
                    step,
                    code,
                    format!("Unresolved {key} in referenced model: {id}"),
                );
            }
        }
        if count == 0 {
            out.error(step, base, "Missing comp target reference.");
        }
        if count > 1 {
            out.error(step, base + 1, "Expected only one comp target reference.");
        }
        target
    }
}

// The replacement rules permit exceptions, including parameters replacing
// species references. Only compare classes known to be incompatible.
fn different_class(a: Node, b: Node) -> bool {
    let plain = |n: Node| {
        matches!(
            n.tag_name().name(),
            "parameter" | "species" | "compartment" | "reaction"
        )
    };
    plain(a) && plain(b) && a.tag_name() != b.tag_name()
}

pub(super) fn check(
    root: Node,
    model: Option<Node>,
    sources: Option<&HashMap<String, String>>,
    report: &mut Report,
) {
    // A nested document checked by the outer source graph has no secondary
    // resolver. Validate its local scope without re-entering the graph.
    let resolve = sources.is_some_and(|s| report.options.specification || !s.is_empty());
    if report.options.specification {
        for n in root
            .children()
            .filter(|n| n.tag_name().namespace() == Some(COMP))
        {
            structure(n, report);
        }
    }
    let docs = if resolve {
        external::load(root, sources)
    } else {
        HashMap::new()
    };
    unique_list(root, COMP, "listOfModelDefinitions", 1020205, report);
    unique_list(
        root,
        COMP,
        "listOfExternalModelDefinitions",
        1020211,
        report,
    );
    let core = root.tag_name().namespace().unwrap();
    let mut hierarchy = Hierarchy {
        models: HashMap::new(),
        scopes: Vec::new(),
    };
    for m in model.into_iter().chain(items(
        root,
        COMP,
        "listOfModelDefinitions",
        "modelDefinition",
    )) {
        if let Some(id) = attr(m, "id")
            && hierarchy
                .models
                .insert((root, id), hierarchy.scopes.len())
                .is_some()
        {
            report.error(m, 1010302, format!("Duplicate model id: {id}"));
        }
        hierarchy.scopes.push(Scope::index(m, core, report));
    }
    let mut external = HashSet::new();
    for n in items(
        root,
        COMP,
        "listOfExternalModelDefinitions",
        "externalModelDefinition",
    ) {
        syntax(n, report);
        if report.options.specification {
            structure(n, report);
            if field(n, "source").is_some_and(|v| !external::uri(v)) {
                report.error(n, 1020307, "Invalid comp:source URI.");
            }
            if field(n, "md5").is_some_and(|v| external::checksum(v).is_none()) {
                report.error(n, 1020309, "Invalid MD5 syntax.");
            }
        }
        required(n, "id", 1020303, report);
        required(n, "source", 1020303, report);
        if let Some(id) = field(n, "id")
            && (!external.insert(id) || hierarchy.models.contains_key(&(root, id)))
        {
            report.error(n, 1010302, format!("Duplicate model id: {id}"));
        }
    }
    let local = hierarchy.scopes.len();
    if resolve {
        external::link(root, &docs, sources, &mut hierarchy, report);
    }
    let mut edges = vec![Vec::new(); hierarchy.scopes.len()];
    for (i, s) in hierarchy.scopes.iter().enumerate() {
        for &sub in &s.submodels {
            if i >= local {
                if let Some(j) = hierarchy.target(sub) {
                    edges[i].push((j, root));
                }
                continue;
            }
            if let Some(id) = field(sub, "modelRef") {
                match hierarchy.target(sub) {
                    Some(j) if i == j => report.error(
                        sub,
                        1020616,
                        "Submodel directly references its enclosing model.",
                    ),
                    Some(j) => edges[i].push((j, sub)),
                    None if resolve || !external.contains(id) => {
                        report.error(sub, 1020615, format!("Unresolved submodel modelRef: {id}"))
                    }
                    None => {}
                }
            }
            for (key, code) in [
                ("timeConversionFactor", 1020622),
                ("extentConversionFactor", 1020623),
            ] {
                reference(sub, COMP, key, code, |id| s.params.contains(id), report);
            }
        }
        if i < local {
            hierarchy.check(i, report);
        }
    }
    cycles(&edges, report);
}

// Explicit DFS stack keeps deep and shared hierarchies linear in the input.
fn cycles(edges: &[Vec<(usize, Node)>], report: &mut Report) {
    let mut state = vec![0; edges.len()];
    for first in 0..edges.len() {
        if state[first] != 0 {
            continue;
        }
        state[first] = 1;
        let mut stack = vec![(first, 0)];
        while let Some((i, next)) = stack.last_mut() {
            let Some(&(j, n)) = edges[*i].get(*next) else {
                state[*i] = 2;
                stack.pop();
                continue;
            };
            *next += 1;
            match state[j] {
                0 => {
                    state[j] = 1;
                    stack.push((j, 0));
                }
                1 => report.error(n, 1020617, "Circular submodel reference."),
                _ => {}
            }
        }
    }
}
