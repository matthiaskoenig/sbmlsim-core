//! Groups v1. Resolve membership in model scope, including forward references.
use super::super::{numeric::valid_metaid, sbo};
use super::{
    Element, GROUPS as NS, Report, attr, children, elements, global_ids, package_attributes,
    package_children, unique_list, valid_sid,
};
use roxmltree::{Node, NodeId};
use std::collections::HashMap;

fn structure(n: Node, out: &mut Report) {
    match n.tag_name().name() {
        "listOfGroups" => {
            package_attributes(n, NS, &[], 4020204, 4020204, out);
            package_children(n, NS, &["group"], 4020203, 4020203, out);
            if children(n, NS, "group").next().is_none() {
                out.error(n, 4020202, "An explicit list of groups requires a group.");
            }
        }
        "group" => {
            package_attributes(n, NS, &["id", "name", "kind"], 4020301, 4020303, out);
            package_children(n, NS, &["listOfMembers"], 4020302, 4020304, out);
            unique_list(n, NS, "listOfMembers", 4020304, out);
            match n.attribute((NS, "kind")) {
                Some("classification" | "partonomy" | "collection") => {}
                None => out.unset(n, "kind", 4020303, true),
                _ => {
                    out.error(n, 4020305, "Unknown group kind.");
                    out.unset(n, "kind", 4020303, false);
                }
            }
        }
        "listOfMembers" => {
            package_attributes(n, NS, &["id", "name"], 4020309, 4020310, out);
            package_children(n, NS, &["member"], 4020308, 4020308, out);
            if children(n, NS, "member").next().is_none() {
                out.error(n, 4020307, "An explicit list of members requires a member.");
            }
        }
        "member" => {
            package_attributes(
                n,
                NS,
                &["id", "name", "idRef", "metaIdRef"],
                4020401,
                4020403,
                out,
            );
            package_children(n, NS, &[], 4020402, 4020403, out);
        }
        _ => {}
    }
}

pub(super) fn check(model: Element, out: &mut Report) {
    unique_list(model, NS, "listOfGroups", 4020201, out);
    for child in model
        .children()
        .filter(|n| n.tag_name().namespace() == Some(NS) && !n.has_tag_name("listOfGroups"))
    {
        out.error(child, 4020201, "Only listOfGroups may appear here.");
    }
    let mut ids = global_ids(model, NS);
    let mut meta = HashMap::new();
    let mut nodes = Vec::new();
    let mut indices = HashMap::new();
    for n in elements(model) {
        if let Some(id) = attr(n, "metaid") {
            meta.insert(id, n);
        }
        if n.tag_name().namespace() != Some(NS) {
            continue;
        }
        structure(n, out);
        if let Some(id) = super::package_field(n, NS, "id") {
            if !valid_sid(id) {
                out.persistent_id_error(n, 4010302, "Invalid Groups SId.");
            }
            if ids.contains_key(id) && out.options.identifier_consistency {
                out.error(n, 4010301, format!("Duplicate model identifier '{id}'."));
            }
            ids.entry(id).or_insert(n);
        }
        indices.insert(n.id(), nodes.len());
        nodes.push(n);
    }
    let mut edges = vec![Vec::new(); nodes.len()];
    let mut terms = HashMap::new();
    for (i, &n) in nodes.iter().enumerate() {
        if let Some(parent) = n.parent_element().and_then(|p| indices.get(&p.id())) {
            edges[*parent].push(i);
        }
        if !n.has_tag_name("member") {
            continue;
        }
        let (target, code) = match (n.attribute((NS, "idRef")), n.attribute((NS, "metaIdRef"))) {
            (Some(id), None) => {
                if !valid_sid(id) {
                    out.persistent_id_error(n, 4020407, "Invalid member idRef.");
                }
                (ids.get(id), 4020405)
            }
            (None, Some(id)) => {
                if !valid_metaid(id) {
                    out.persistent_id_error(n, 4020408, "Invalid member metaIdRef.");
                }
                (meta.get(id), 4020406)
            }
            _ => {
                out.error(n, 4020403, "A member needs exactly one idRef or metaIdRef.");
                continue;
            }
        };
        let Some(&target) = target else {
            out.error(n, code, "Unresolved group member.");
            continue;
        };
        if let Some(&j) = indices.get(&target.id()) {
            edges[i].push(j);
        }
        if out.options.sbo_consistency
            && let Some(list) = n.parent_element()
        {
            check_term(list, target, &mut terms, out);
        }
    }
    // Both containment and references are edges. A DFS back edge finds
    // self references, references to an ancestor and indirect cycles.
    let mut state = vec![0u8; nodes.len()];
    let mut stack = Vec::new();
    for start in 0..nodes.len() {
        if state[start] != 0 {
            continue;
        }
        stack.push((start, 0));
        state[start] = 1;
        while let Some((i, next)) = stack.last_mut() {
            let Some(&j) = edges[*i].get(*next) else {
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
                1 => out.error(nodes[*i], 4020313, "Circular group membership."),
                _ => {}
            }
        }
    }
}

fn check_term(list: Node, target: Node, terms: &mut HashMap<NodeId, u16>, out: &mut Report) {
    let branch = |node: Node| {
        attr(node, "sboTerm")
            .and_then(|s| s.strip_prefix("SBO:"))
            .and_then(|s| s.parse().ok())
            .and_then(sbo::branch)
    };
    let Some(current) = branch(list) else {
        return;
    };
    let other = if target.has_tag_name((NS, "listOfMembers")) {
        branch(target)
    } else {
        terms.insert(target.id(), current)
    };
    if other.is_some_and(|prior| prior != current && prior & current == 0) {
        out.warning(
            list,
            4020312,
            "Incompatible SBO classifications on overlapping member lists.",
        );
    }
}
