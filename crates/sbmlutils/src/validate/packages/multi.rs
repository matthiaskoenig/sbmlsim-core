//! Multistate, multicomponent and multicompartment species (Multi v1).
use super::{
    Element, MULTI as NS, Report, attr, children, elements, global_ids, items, package_attributes,
    package_children, unique_list, valid_sid,
};
use roxmltree::Node;
use sbmlsim_sbml::math::MATHML_NS;
use std::collections::{HashMap, HashSet};

fn field<'a>(n: Element<'a>, key: &str) -> Option<&'a str> {
    super::package_field(n, NS, key)
}

fn list(n: Node, out: &mut Report) {
    let (attrs, child, empty, allowed): (u32, u32, u32, &[&str]) = match n.tag_name().name() {
        "listOfSpeciesTypes" => (
            7020203,
            7020204,
            7020202,
            &["speciesType", "bindingSiteSpeciesType"],
        ),
        "listOfCompartmentReferences" => (7020308, 7020309, 7020307, &["compartmentReference"]),
        "listOfSpeciesFeatureTypes" => (7020408, 7020407, 7020405, &["speciesFeatureType"]),
        "listOfSpeciesTypeInstances" => (7020411, 7020410, 7020405, &["speciesTypeInstance"]),
        "listOfSpeciesTypeComponentIndexes" => {
            (7020414, 7020413, 7020405, &["speciesTypeComponentIndex"])
        }
        "listOfInSpeciesTypeBonds" => (7020417, 7020416, 7020405, &["inSpeciesTypeBond"]),
        "listOfPossibleSpeciesFeatureValues" => {
            (7020606, 7020607, 7020608, &["possibleSpeciesFeatureValue"])
        }
        "listOfSpeciesFeatures" => (
            7021206,
            7021209,
            7021203,
            &["speciesFeature", "subListOfSpeciesFeatures"],
        ),
        "listOfOutwardBindingSites" => (7021204, 7021205, 7021203, &["outwardBindingSite"]),
        "listOfSpeciesFeatureValues" => (7021409, 7021410, 7021408, &["speciesFeatureValue"]),
        "listOfSpeciesTypeComponentMapsInProduct" => (
            7021802,
            7021803,
            7021801,
            &["speciesTypeComponentMapInProduct"],
        ),
        _ => return,
    };
    package_attributes(n, NS, &[], attrs, attrs, out);
    package_children(n, NS, allowed, child, child, out);
    if out.options.specification
        && !n
            .children()
            .any(|c| c.tag_name().namespace() == Some(NS) && allowed.contains(&c.tag_name().name()))
    {
        out.error(n, empty, "A Multi list must contain at least one item.");
    }
}

fn structure(n: Node, out: &mut Report) {
    let tag = n.tag_name().name();
    let (base, required, allowed, nested): (u32, &[&str], &[&str], &[&str]) = match tag {
        "speciesType" | "bindingSiteSpeciesType" => (
            7020400,
            &["id"],
            &["id", "name", "compartment"],
            &[
                "listOfSpeciesFeatureTypes",
                "listOfSpeciesTypeInstances",
                "listOfSpeciesTypeComponentIndexes",
                "listOfInSpeciesTypeBonds",
            ],
        ),
        "speciesFeatureType" => (
            7020600,
            &["id", "occur"],
            &["id", "name", "occur"],
            &["listOfPossibleSpeciesFeatureValues"],
        ),
        "possibleSpeciesFeatureValue" => (7020700, &["id"], &["id", "name", "numericValue"], &[]),
        "speciesTypeInstance" => (
            7020800,
            &["id", "speciesType"],
            &["id", "name", "speciesType", "compartmentReference"],
            &[],
        ),
        "speciesTypeComponentIndex" => (
            7020900,
            &["id", "component"],
            &["id", "name", "component", "identifyingParent"],
            &[],
        ),
        "inSpeciesTypeBond" => (
            7021100,
            &["bindingSite1", "bindingSite2"],
            &["id", "name", "bindingSite1", "bindingSite2"],
            &[],
        ),
        "outwardBindingSite" => (
            7021300,
            &["component"],
            &["id", "name", "bindingStatus", "component"],
            &[],
        ),
        "speciesFeature" => (
            7021400,
            &["speciesFeatureType", "occur"],
            &["id", "name", "occur", "component", "speciesFeatureType"],
            &["listOfSpeciesFeatureValues"],
        ),
        "speciesFeatureValue" => (7021500, &["value"], &["value"], &[]),
        "speciesTypeComponentMapInProduct" => (
            7021900,
            &["reactant", "reactantComponent", "productComponent"],
            &[
                "id",
                "name",
                "reactant",
                "reactantComponent",
                "productComponent",
            ],
            &[],
        ),
        "compartmentReference" => (
            7022000,
            &["compartment"],
            &["id", "name", "compartment"],
            &[],
        ),
        "subListOfSpeciesFeatures" => {
            package_attributes(
                n,
                NS,
                &["id", "name", "relation", "component"],
                7021210,
                7021207,
                out,
            );
            package_children(n, NS, &["speciesFeature"], 7021211, 7021211, out);
            if !matches!(field(n, "relation"), Some("and" | "or" | "not")) {
                out.error(n, 7021208, "Invalid relation for a sublist of features.");
            }
            if children(n, NS, "speciesFeature").take(2).count() < 2 {
                out.error(
                    n,
                    7021216,
                    "A feature sublist requires at least two features.",
                );
            }
            return;
        }
        _ => return list(n, out),
    };
    package_attributes(n, NS, allowed, base + 1, base + 3, out);
    package_children(n, NS, nested, base + 2, base + 2, out);
    for key in required {
        if field(n, key).is_none() {
            out.unset(n, key, base + 3, true);
        }
    }
    if let Some(raw) = field(n, "occur")
        && raw
            .parse::<u32>()
            .ok()
            .is_none_or(|v| out.options.specification && v == 0)
    {
        out.error(
            n,
            if tag == "speciesFeatureType" {
                7020604
            } else {
                7021405
            },
            "Expected a positive integer occurrence count.",
        );
        out.unset(n, "occur", base + 3, false);
    }
    if tag == "outwardBindingSite" {
        match field(n, "bindingStatus") {
            None if out.options.specification => out.error(n, 7021303, "Missing bindingStatus."),
            Some("bound" | "unbound" | "either") | None => {}
            _ => out.error(n, 7021304, "Invalid bindingStatus."),
        }
    }
    if matches!(tag, "speciesType" | "bindingSiteSpeciesType") {
        for (i, key) in nested.iter().enumerate() {
            unique_list(n, NS, key, 7020406 + 3 * i as u32, out);
        }
        if tag == "bindingSiteSpeciesType"
            && children(n, NS, "listOfSpeciesTypeInstances")
                .next()
                .is_some()
        {
            out.error(n, 7020501, "A binding site cannot contain type instances.");
        }
    } else if matches!(tag, "speciesFeatureType" | "speciesFeature")
        && match children(n, NS, nested[0]).count() {
            0 => out.options.specification || tag == "speciesFeatureType",
            1 => false,
            _ => true,
        }
    {
        out.error(
            n,
            if tag == "speciesFeatureType" {
                7020605
            } else {
                7021407
            },
            "Expected exactly one feature value list.",
        );
    }
}

fn compartments<'a>(model: Element<'a>, out: &mut Report) -> HashSet<&'a str> {
    let core = model.document().root_element().tag_name().namespace();
    let nodes: Vec<_> = model
        .children()
        .filter(|n| n.tag_name().namespace() == core && n.has_tag_name("listOfCompartments"))
        .flat_map(|n| n.children())
        .filter(|n| n.tag_name().namespace() == core && n.has_tag_name("compartment"))
        .collect();
    let ids: HashMap<_, _> = nodes
        .iter()
        .enumerate()
        .filter_map(|(i, &n)| Some((attr(n, "id")?, i)))
        .collect();
    let mut references = HashSet::new();
    let mut edges = vec![Vec::new(); nodes.len()];
    let is_type = |n| matches!(field(n, "isType"), Some("true" | "1"));
    for (i, &n) in nodes.iter().enumerate() {
        unique_list(n, NS, "listOfCompartmentReferences", 7020306, out);
        for a in n.attributes().filter(|a| a.namespace() == Some(NS)) {
            if !matches!(a.name(), "isType" | "compartmentType") {
                out.error(n, 7020301, "Invalid Multi compartment attribute.");
            }
        }
        match field(n, "isType") {
            None => out.unset(n, "isType", 7020303, true),
            Some("true" | "1" | "false" | "0") => {}
            _ => {
                out.error(n, 7020302, "isType must be Boolean.");
                out.unset(n, "isType", 7020303, false);
            }
        }
        if is_type(n) && field(n, "compartmentType").is_some() {
            out.error(n, 7020305, "A type cannot itself have a compartmentType.");
        }
        let mut seen = HashMap::new();
        for r in items(n, NS, "listOfCompartmentReferences", "compartmentReference") {
            let rid = field(r, "id");
            if let Some(id) = rid {
                references.insert(id);
            }
            let Some(name) = field(r, "compartment") else {
                out.error(r, 7022004, "Missing target compartment.");
                continue;
            };
            if let Some(prev) = seen.insert(name, rid)
                && (prev.is_none() || rid.is_none())
            {
                out.error(
                    r,
                    7022005,
                    "Repeated compartment references require identifiers.",
                );
            }
            if let Some(&j) = ids.get(name) {
                if is_type(nodes[j]) != is_type(n) {
                    out.error(r, 7020304, "Parent and target must agree on isType.");
                }
                edges[i].push((j, r));
            } else {
                out.error(r, 7022004, "Unresolved compartment.");
            }
        }
    }
    // Compute strongly connected components with two iterative passes.
    let mut reverse = vec![Vec::new(); nodes.len()];
    let mut visited = vec![false; nodes.len()];
    let mut order = Vec::new();
    let mut stack = Vec::new();
    for start in 0..nodes.len() {
        if visited[start] {
            continue;
        }
        stack.push((start, 0));
        visited[start] = true;
        while let Some((i, next)) = stack.last_mut() {
            let Some(&(j, _)) = edges[*i].get(*next) else {
                order.push(*i);
                stack.pop();
                continue;
            };
            *next += 1;
            reverse[j].push(*i);
            if !visited[j] {
                visited[j] = true;
                stack.push((j, 0));
            }
        }
    }
    let mut component = vec![None; nodes.len()];
    let mut pending = Vec::new();
    for start in order.into_iter().rev() {
        if component[start].is_some() {
            continue;
        }
        pending.push(start);
        while let Some(i) = pending.pop() {
            if component[i].is_none() {
                component[i] = Some(start);
                pending.extend(reverse[i].iter().copied());
            }
        }
    }
    for (i, refs) in edges.iter().enumerate() {
        for &(j, r) in refs {
            if component[i] == component[j] {
                out.error(r, 7022006, "Circular compartment reference.");
            }
        }
    }
    references
}

fn references(n: Node, out: &mut Report) {
    let (base, keys): (u32, &[&str]) = match n.tag_name().name() {
        "speciesType" | "bindingSiteSpeciesType" => (7010311, &["compartment"]),
        "possibleSpeciesFeatureValue" => (7010312, &["numericValue"]),
        "speciesTypeInstance" => (7010313, &["speciesType", "compartmentReference"]),
        "speciesTypeComponentIndex" => (7010315, &["component", "identifyingParent"]),
        "inSpeciesTypeBond" => (7010317, &["bindingSite1", "bindingSite2"]),
        "species" => (7010319, &["speciesType"]),
        "outwardBindingSite" => (7010320, &["component"]),
        "speciesFeature" => (7010321, &["speciesFeatureType", "component"]),
        "speciesFeatureValue" => (7010323, &["value"]),
        "speciesReference" | "modifierSpeciesReference" => (7010324, &["compartmentReference"]),
        "speciesTypeComponentMapInProduct" => (
            7010325,
            &["reactant", "reactantComponent", "productComponent"],
        ),
        "compartment" => (7010328, &["compartmentType"]),
        "compartmentReference" => (7010329, &["compartment"]),
        _ => return,
    };
    for (i, key) in keys.iter().enumerate() {
        if field(n, key).is_some_and(|v| !valid_sid(v)) {
            out.persistent_id_error(
                n,
                base + i as u32,
                format!("Invalid Multi identifier reference '{key}'."),
            );
        }
    }
}

pub(super) fn check(model: Element, out: &mut Report) {
    unique_list(model, NS, "listOfSpeciesTypes", 7020201, out);
    let refs = compartments(model, out);
    let mut ids = global_ids(model, NS);
    let mut local = HashSet::new();
    let mut lists = HashSet::new();
    let mut redundant = HashSet::new();
    let mut reported = HashSet::new();
    for n in elements(model).filter(|n| n.tag_name().namespace() == Some(NS)) {
        structure(n, out);
        // Keep identifiers from a second, forbidden list out of the model's scopes.
        let tag = n.tag_name().name();
        if tag.starts_with("listOf") && !lists.insert((n.parent().map(|p| p.id()), tag)) {
            redundant.insert(n.id());
        }
        if !redundant.is_empty() && n.ancestors().any(|a| redundant.contains(&a.id())) {
            continue;
        }

        if let Some(id) = field(n, "id") {
            if !valid_sid(id) {
                out.persistent_id_error(n, 7010302, "Invalid Multi identifier.");
            }
            let code = match n.tag_name().name() {
                "speciesType" | "bindingSiteSpeciesType" | "possibleSpeciesFeatureValue" => 7010301,
                "speciesTypeInstance" => 7010304,
                "speciesTypeComponentIndex" => 7010305,
                "inSpeciesTypeBond" => 7010306,
                "speciesFeatureType" => 7010307,
                "subListOfSpeciesFeatures" => 7010308,
                "speciesFeature" => 7010309,
                "compartmentReference" => 7010310,
                _ => continue,
            };
            let duplicate = if code == 7010301 {
                if let std::collections::hash_map::Entry::Vacant(slot) = ids.entry(id) {
                    slot.insert(n);
                    false
                } else {
                    true
                }
            } else {
                let owner = n.ancestors().skip(1).find(|a| {
                    matches!(
                        a.tag_name().name(),
                        "speciesType" | "bindingSiteSpeciesType" | "species" | "compartment"
                    )
                });
                let scope = if matches!(code, 7010308 | 7010309) {
                    7010308
                } else {
                    code
                };
                let key = (owner.map(|a| a.id()), scope, id);
                !local.insert(key) && reported.insert(key)
            };
            if duplicate && out.options.identifier_consistency {
                out.error(n, code, format!("Repeated Multi identifier '{id}'."));
            }
        }
    }
    let types = Types::index(model);
    for n in elements(model) {
        let core = model.document().root_element().tag_name().namespace();
        if n.tag_name().namespace() == core || n.tag_name().namespace() == Some(NS) {
            references(n, out);
        }
        if n.tag_name().namespace() == core {
            match n.tag_name().name() {
                "species" => types.validate_species(n, out),
                "reaction" => types.reaction(n, &ids, out),
                "speciesReference" | "modifierSpeciesReference" => {
                    if n.attributes()
                        .any(|a| a.namespace() == Some(NS) && a.name() != "compartmentReference")
                    {
                        out.error(n, 7021701, "Unexpected Multi species reference attribute.");
                    }
                    if field(n, "compartmentReference").is_some_and(|id| !refs.contains(id)) {
                        out.error(n, 7021702, "Unknown compartment reference.");
                    }
                }
                _ => {}
            }
        } else if n.tag_name().namespace() == Some(NS) {
            match n.tag_name().name() {
                "speciesType" | "bindingSiteSpeciesType" => {
                    if field(n, "compartment").is_some_and(|id| {
                        !ids.get(id).is_some_and(|v| v.has_tag_name("compartment"))
                    }) {
                        out.error(n, 7020404, "Unknown compartment.");
                    }
                    types.validate_type(n, out);
                }
                "intraSpeciesReaction" => {
                    let core = n.document().root_element().tag_name().namespace();
                    if n.attributes().any(|a| {
                        a.namespace() == Some(NS)
                            || ((a.namespace().is_none() || a.namespace() == core)
                                && !matches!(
                                    a.name(),
                                    "id" | "name"
                                        | "sboTerm"
                                        | "metaid"
                                        | "fast"
                                        | "reversible"
                                        | "compartment"
                                ))
                    }) {
                        out.error(
                            n,
                            7021601,
                            "Unexpected attribute on an intra-species reaction.",
                        );
                    }
                    if n.children().any(|c| {
                        c.is_element()
                            && c.tag_name().namespace() == core
                            && !matches!(
                                c.tag_name().name(),
                                "annotation"
                                    | "notes"
                                    | "listOfReactants"
                                    | "listOfProducts"
                                    | "listOfModifiers"
                                    | "kineticLaw"
                            )
                    }) {
                        out.error(n, 7021602, "Unexpected child on an intra-species reaction.");
                    }
                    types.reaction(n, &ids, out);
                }
                "possibleSpeciesFeatureValue"
                    if field(n, "numericValue").is_some_and(|id| {
                        !ids.get(id).is_some_and(|v| v.has_tag_name("parameter"))
                    }) =>
                {
                    out.error(n, 7020704, "The numeric value must reference a parameter.")
                }
                "speciesTypeInstance" => {
                    if field(n, "speciesType").is_some_and(|id| !types.names.contains(id)) {
                        out.error(n, 7020805, "Unknown species type instance target.");
                    }
                    if field(n, "compartmentReference").is_some_and(|id| !refs.contains(id)) {
                        out.error(n, 7020806, "Unknown compartment reference.");
                    }
                }
                _ => {}
            }
        }
    }
}

// Qualified names are resolved relative to their enclosing species type.
// Index each type once so repeated species do not walk the definition tree.
#[derive(Default)]
struct Types<'a> {
    components: HashMap<(&'a str, &'a str), Option<&'a str>>,
    values: HashSet<(roxmltree::NodeId, &'a str)>,
    features: HashMap<(&'a str, &'a str), Element<'a>>,
    nested: HashMap<&'a str, Vec<&'a str>>,
    bonds: HashSet<(&'a str, &'a str)>,
    sites: HashSet<&'a str>,
    names: HashSet<&'a str>,
}

impl<'a> Types<'a> {
    fn index(model: Element<'a>) -> Self {
        let mut this = Self::default();
        let mut definitions = HashMap::new();
        for n in children(model, NS, "listOfSpeciesTypes")
            .flat_map(|l| l.children())
            .filter(|n| {
                n.tag_name().namespace() == Some(NS)
                    && matches!(
                        n.tag_name().name(),
                        "speciesType" | "bindingSiteSpeciesType"
                    )
            })
        {
            let Some(name) = field(n, "id") else { continue };
            this.names.insert(name);
            if n.has_tag_name("bindingSiteSpeciesType") {
                this.sites.insert(name);
            }
            for item in n
                .children()
                .filter(|l| l.tag_name().namespace() == Some(NS))
                .flat_map(|l| l.children())
                .filter(|item| item.tag_name().namespace() == Some(NS))
            {
                if item.has_tag_name("inSpeciesTypeBond") {
                    for key in ["bindingSite1", "bindingSite2"] {
                        if let Some(site) = field(item, key) {
                            this.bonds.insert((name, site));
                        }
                    }
                }
                let Some(id) = field(item, "id") else {
                    continue;
                };
                match item.tag_name().name() {
                    "speciesTypeInstance" | "speciesTypeComponentIndex" => {
                        definitions.insert((name, id), item);
                        if let Some(target) = field(item, "speciesType") {
                            this.nested.entry(name).or_default().push(target);
                        }
                    }
                    "speciesFeatureType" => {
                        this.features.insert((name, id), item);
                        for value in items(
                            item,
                            NS,
                            "listOfPossibleSpeciesFeatureValues",
                            "possibleSpeciesFeatureValue",
                        ) {
                            if let Some(id) = field(value, "id") {
                                this.values.insert((item.id(), id));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        // Postorder evaluation of index aliases. An unfinished entry is None,
        // so cycles terminate without recursion or a depth limit. A parent index
        // selects the scope for resolving the subsequent component identifier.
        let mut pending = Vec::new();
        for &root in definitions.keys() {
            if this.components.contains_key(&root) {
                continue;
            }
            pending.push(root);
            while let Some(&(owner, id)) = pending.last() {
                let key = (owner, id);
                let node = definitions[&key];
                this.components.entry(key).or_insert(None);
                let mut target = field(node, "speciesType");
                if let Some(component) = field(node, "component") {
                    let mut scope = owner;
                    let mut unresolved = false;
                    for name in field(node, "identifyingParent")
                        .into_iter()
                        .chain([component])
                    {
                        if name == scope {
                            target = Some(scope);
                            continue;
                        }
                        let next = (scope, name);
                        if !this.components.contains_key(&next) && definitions.contains_key(&next) {
                            pending.push(next);
                            unresolved = true;
                            break;
                        }
                        let Some(next_scope) = this.direct(scope, name) else {
                            target = None;
                            break;
                        };
                        scope = next_scope;
                        target = Some(scope);
                    }
                    if unresolved {
                        continue;
                    }
                }
                this.components.insert(key, target);
                pending.pop();
            }
        }
        this
    }

    fn direct<'b>(&self, owner: &'b str, id: &'b str) -> Option<&'b str>
    where
        'a: 'b,
    {
        if owner == id {
            Some(owner)
        } else {
            self.components.get(&(owner, id)).copied().flatten()
        }
    }

    fn feature(&self, owner: &str, id: &str) -> Option<Element<'a>> {
        self.find_nested(owner, |name| self.features.get(&(name, id)).copied())
    }

    fn component<'b>(&self, owner: &'b str, id: &'b str) -> Option<&'b str>
    where
        'a: 'b,
    {
        self.find_nested(owner, |name| self.direct(name, id))
    }

    fn find_nested<'b, T: PartialEq>(
        &self,
        owner: &'b str,
        lookup: impl Fn(&'b str) -> Option<T>,
    ) -> Option<T>
    where
        'a: 'b,
    {
        if let Some(value) = lookup(owner) {
            return Some(value);
        }
        // An unqualified reference must resolve to one declaration.
        // Sibling types may use the same local ID. Never let their XML
        // order determine which set of feature values is legal.
        let mut pending = self.nested.get(owner)?.clone();
        let mut visited = HashSet::from([owner]);
        let mut found = None;
        while let Some(name) = pending.pop() {
            if !visited.insert(name) {
                continue;
            }
            if let Some(value) = lookup(name) {
                if found.as_ref().is_some_and(|previous| previous != &value) {
                    return None;
                }
                found = Some(value);
                continue;
            }
            if let Some(children) = self.nested.get(name) {
                pending.extend(children.iter().copied());
            }
        }
        found
    }

    fn validate_species(&self, n: Node, out: &mut Report) {
        if n.attributes()
            .any(|a| a.namespace() == Some(NS) && a.name() != "speciesType")
        {
            out.error(n, 7021201, "Unexpected Multi species attribute.");
        }
        let Some(owner) = field(n, "speciesType") else {
            for (list, code) in [
                ("listOfOutwardBindingSites", 7021213),
                ("listOfSpeciesFeatures", 7021214),
            ] {
                if children(n, NS, list).next().is_some() {
                    out.error(n, code, "A structured species must declare a species type.");
                }
            }
            return;
        };
        if !self.names.contains(owner) {
            out.error(n, 7021202, "Unknown species type.");
            return;
        }
        for site in items(n, NS, "listOfOutwardBindingSites", "outwardBindingSite") {
            if let Some(id) = field(site, "component") {
                if !self
                    .component(owner, id)
                    .is_some_and(|s| self.sites.contains(s))
                {
                    out.error(site, 7021305, "Outward binding requires a binding site.");
                }
                if self.bonds.contains(&(owner, id)) {
                    out.error(
                        site,
                        7021306,
                        "The component already participates in an internal bond.",
                    );
                }
            }
        }
        for list in children(n, NS, "listOfSpeciesFeatures") {
            for sub in std::iter::once(list).chain(children(list, NS, "subListOfSpeciesFeatures")) {
                let component = field(sub, "component").and_then(|id| self.component(owner, id));
                if field(sub, "component").is_some() && component.is_none() {
                    out.error(sub, 7021212, "Unknown feature sublist component.");
                }
                let mut repeated = false;
                for feature in children(sub, NS, "speciesFeature") {
                    let Some(key) = field(feature, "speciesFeatureType") else {
                        continue;
                    };
                    let specified = field(feature, "component")
                        .and_then(|id| self.component(owner, id))
                        .and_then(|name| self.feature(name, key));
                    let ty = specified.or_else(|| self.feature(component.unwrap_or(owner), key));
                    if ty.is_none() {
                        out.error(
                            feature,
                            7021404,
                            "Unknown or ambiguous feature type. Specify its component.",
                        );
                    }
                    if field(feature, "component").is_some() && specified.is_none() {
                        out.error(
                            feature,
                            7021406,
                            "The component does not declare this feature.",
                        );
                    }
                    if let Some(limit) = ty.and_then(|t| field(t, "occur")?.parse::<u32>().ok()) {
                        repeated |= limit > 1;
                        if field(feature, "occur")
                            .and_then(|s| s.parse::<u32>().ok())
                            .is_some_and(|count| count > limit)
                        {
                            out.error(
                                feature,
                                7021405,
                                "Feature occurrence exceeds the type limit.",
                            );
                        }
                    }
                    for value in items(
                        feature,
                        NS,
                        "listOfSpeciesFeatureValues",
                        "speciesFeatureValue",
                    ) {
                        let Some(id) = field(value, "value") else {
                            continue;
                        };
                        if !ty.is_some_and(|t| self.values.contains(&(t.id(), id))) {
                            out.error(value, 7021504, "Undeclared feature value.");
                        }
                    }
                }
                if repeated && field(sub, "relation").is_some_and(|s| s != "and") {
                    out.error(sub, 7021215, "Repeated features require the and relation.");
                }
            }
        }
    }

    fn validate_type(&self, n: Node, out: &mut Report) {
        let Some(owner) = field(n, "id") else {
            return;
        };
        for index in items(
            n,
            NS,
            "listOfSpeciesTypeComponentIndexes",
            "speciesTypeComponentIndex",
        ) {
            if let Some(parent) = field(index, "identifyingParent")
                && parent != owner
                && !self.components.contains_key(&(owner, parent))
            {
                out.error(index, 7020907, "Unknown identifying parent.");
                continue;
            }
            if field(index, "id").is_some_and(|id| self.direct(owner, id).is_none()) {
                out.error(index, 7020904, "Unknown species type component.");
            }
        }
        for bond in items(n, NS, "listOfInSpeciesTypeBonds", "inSpeciesTypeBond") {
            for (key, code) in [("bindingSite1", 7021104), ("bindingSite2", 7021105)] {
                if !field(bond, key)
                    .and_then(|id| self.component(owner, id))
                    .is_some_and(|target| self.sites.contains(target))
                {
                    out.error(bond, code, "Invalid binding site reference.");
                }
            }
            if field(bond, "bindingSite1").is_some()
                && field(bond, "bindingSite1") == field(bond, "bindingSite2")
            {
                out.error(
                    bond,
                    7021106,
                    "A bond requires two different binding sites.",
                );
            }
        }
    }

    fn reaction(&self, n: Node, ids: &HashMap<&str, Element>, out: &mut Report) {
        let core = n.document().root_element().tag_name().namespace();
        let mut reactants = HashMap::new();
        let mut references = HashSet::new();
        let mut products = Vec::new();
        for list in n.children().filter(|l| l.tag_name().namespace() == core) {
            for r in list
                .children()
                .filter(|r| r.has_tag_name("speciesReference") && r.tag_name().namespace() == core)
            {
                if let Some(id) = attr(r, "id") {
                    references.insert(id);
                    if list.has_tag_name("listOfReactants") {
                        reactants.insert(id, r);
                    }
                }
                if list.has_tag_name("listOfProducts") {
                    products.push(r);
                }
            }
        }
        for product in products {
            for map in items(
                product,
                NS,
                "listOfSpeciesTypeComponentMapsInProduct",
                "speciesTypeComponentMapInProduct",
            ) {
                let reactant = field(map, "reactant").and_then(|id| reactants.get(id).copied());
                if reactant.is_none() {
                    out.error(map, 7021904, "Unknown reactant reference.");
                }
                for (key, reference, code) in [
                    ("reactantComponent", reactant, 7021905),
                    ("productComponent", Some(product), 7021906),
                ] {
                    let Some(owner) = reference
                        .and_then(|r| attr(r, "species"))
                        .and_then(|name| ids.get(name))
                        .and_then(|species| field(*species, "speciesType"))
                    else {
                        continue;
                    };
                    if let Some(id) = field(map, key)
                        && self.component(owner, id).is_none()
                    {
                        out.error(map, code, "Unknown mapped component.");
                    }
                }
            }
        }
        for ci in n
            .children()
            .filter(|law| law.has_tag_name("kineticLaw"))
            .flat_map(|l| l.children())
            .filter(|m| m.has_tag_name((MATHML_NS, "math")))
            .flat_map(|m| m.descendants())
            .filter(|c| c.has_tag_name((MATHML_NS, "ci")))
        {
            if field(ci, "speciesReference").is_some_and(|id| !references.contains(id)) {
                out.error(ci, 7010202, "Unknown reference in this reaction.");
            }
            if field(ci, "representationType").is_some_and(|v| !matches!(v, "sum" | "numericValue"))
            {
                out.error(ci, 7010203, "Unknown representation type.");
            }
            for a in ci.attributes().filter(|a| {
                a.namespace() == Some(NS)
                    && !matches!(a.name(), "speciesReference" | "representationType")
            }) {
                out.error(
                    ci,
                    7010201,
                    format!("Unexpected ci attribute '{}'.", a.name()),
                );
            }
        }
    }
}
