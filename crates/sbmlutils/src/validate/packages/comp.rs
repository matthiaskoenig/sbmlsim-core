//! Structural comp rules, with independent symbol tables for each definition.
//! Follow modelRef edges by index. Never expand an instance or access a source.
use super::{COMP, Element, Report, attr, children, elements, items, reference, unique_list};
use crate::valid_sid;
use roxmltree::{Node, NodeId};
use std::collections::{HashMap, HashSet};

fn field<'a>(n: Element<'a>, key: &str) -> Option<&'a str> {
    n.attribute((COMP, key))
}

fn required(n: Node, key: &str, code: u32, out: &mut Report) {
    if field(n, key).is_none() {
        out.error(n, code, format!("Missing comp:{key}."));
    }
}

fn syntax(n: Node, out: &mut Report) {
    for a in n.attributes().filter(|a| a.namespace() == Some(COMP)) {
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
    fn index(m: Element<'a>, core: &str, out: &mut Report) -> Self {
        let mut scope = Self::default();
        for tag in ["listOfPorts", "listOfSubmodels"] {
            unique_list(m, COMP, tag, 1020501, out);
        }
        let mut replacement_lists = HashSet::new();
        let mut replaced_parents = HashSet::new();
        for n in elements(m).skip(1) {
            if let Some(id) = attr(n, "metaid") {
                scope.metas.insert(id, n);
            }
            let tag = n.tag_name();
            if tag.namespace() == Some(COMP) {
                syntax(n, out);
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
    models: HashMap<&'a str, usize>,
}

impl<'a> Hierarchy<'a> {
    fn target(&self, sub: Element) -> Option<usize> {
        self.models.get(field(sub, "modelRef")?).copied()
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
                        if by { None } else { grandparent(n) },
                    )
                }
            };
            let mut step = n;
            let mut code = base;
            loop {
                let target = self.resolve(owner, step, code, out);
                let mut nested = children(step, COMP, "sBaseRef");
                let Some(next) = nested.next() else {
                    if let Some(target) = target {
                        if tag == "port" && step == n && !exported.insert(target.id()) {
                            out.error(n, 1020804, "Multiple ports expose the same object.");
                        }
                        if let Some(source) = source {
                            if step == n && !replaced.insert((field(n, "submodelRef"), target.id()))
                            {
                                out.error(
                                    n,
                                    1021010,
                                    "Several replacements reference the same object.",
                                );
                            }
                            if different_class(source, target) {
                                out.error(
                                    n,
                                    1021201,
                                    "Replacement must reference the same SBML class.",
                                );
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
            if target.is_none() {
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

pub(super) fn check(root: Node, model: Node, report: &mut Report) {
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
    for m in std::iter::once(model).chain(items(
        root,
        COMP,
        "listOfModelDefinitions",
        "modelDefinition",
    )) {
        if let Some(id) = attr(m, "id")
            && hierarchy
                .models
                .insert(id, hierarchy.scopes.len())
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
        required(n, "id", 1020303, report);
        required(n, "source", 1020303, report);
        if let Some(id) = field(n, "id")
            && (!external.insert(id) || hierarchy.models.contains_key(id))
        {
            report.error(n, 1010302, format!("Duplicate model id: {id}"));
        }
    }
    let mut edges = vec![Vec::new(); hierarchy.scopes.len()];
    for (i, s) in hierarchy.scopes.iter().enumerate() {
        for &sub in &s.submodels {
            if let Some(id) = field(sub, "modelRef") {
                match hierarchy.target(sub) {
                    Some(j) if i == j => report.error(
                        sub,
                        1020616,
                        "Submodel directly references its enclosing model.",
                    ),
                    Some(j) => edges[i].push((j, sub)),
                    None if !external.contains(id) => {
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
        hierarchy.check(i, report);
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
