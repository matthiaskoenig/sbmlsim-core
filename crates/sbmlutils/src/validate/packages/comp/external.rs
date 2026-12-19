//! Index the supplied document graph once. Names are relative to the document
//! declaring the external definition. Never use a filesystem or URL resolver.
use super::{COMP, Element, HashMap, HashSet, Hierarchy, Report, Scope, attr, field, items};
use roxmltree::Document;
use sbmlsim_sbml::comp_source_path;

pub(super) fn uri(s: &str) -> bool {
    if s.is_empty() || s.matches('#').count() > 1 || s.bytes().any(|b| b.is_ascii_control()) {
        return false;
    }
    let path = s.split(['?', '#']).next().unwrap();
    let mut rest = path;
    if let Some((scheme, tail)) = path.split_once(':')
        && !scheme.contains('/')
    {
        if !scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            || !scheme
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"+.-".contains(&c))
        {
            return false;
        }
        rest = tail;
    }
    if let Some(host) = rest.strip_prefix("//") {
        let (authority, suffix) = host.split_once('/').unwrap_or((host, ""));
        let (user, host) = authority.rsplit_once('@').unwrap_or(("", authority));
        if user.contains(['[', ']']) || suffix.contains(['[', ']']) {
            return false;
        }
        if let Some(ip) = host.strip_prefix('[') {
            return ip.split_once(']').is_some_and(|(address, port)| {
                address.parse::<std::net::Ipv6Addr>().is_ok()
                    && (port.is_empty()
                        || port
                            .strip_prefix(':')
                            .is_some_and(|s| s.bytes().all(|c| c.is_ascii_digit())))
            });
        }
    }
    !rest.contains(['[', ']'])
}

fn definitions(root: Element) -> impl Iterator<Item = Element> {
    items(
        root,
        COMP,
        "listOfExternalModelDefinitions",
        "externalModelDefinition",
    )
}

pub(super) fn load<'a>(
    root: Element,
    sources: Option<&'a HashMap<String, String>>,
) -> HashMap<String, Document<'a>> {
    let mut docs = HashMap::new();
    let Some(sources) = sources else { return docs };
    let mut seen = HashSet::new();
    let mut queue = vec![];
    let mut enqueue = |base: &str, n: Element, queue: &mut Vec<String>| {
        if let Some(path) = field(n, "source") {
            let path = comp_source_path(base, path);
            if sources.contains_key(&path) && seen.insert(path.clone()) {
                queue.push(path);
            }
        }
    };
    for n in definitions(root) {
        enqueue("", n, &mut queue);
    }
    while let Some(path) = queue.pop() {
        if let Ok(doc) = crate::parse_xml(&sources[&path]) {
            for n in definitions(doc.root_element()) {
                enqueue(&path, n, &mut queue);
            }
            docs.insert(path, doc);
        }
    }
    docs
}

pub(super) fn link<'a>(
    root: Element<'a>,
    docs: &'a HashMap<String, Document>,
    sources: Option<&HashMap<String, String>>,
    h: &mut Hierarchy<'a>,
    out: &mut Report,
) {
    // Diagnostic positions in the public report always belong to the caller's
    // XML. Source-local reader findings are not offsets in that document.
    let mut scratch = Report::new(out.options);
    let mut models = HashMap::new();
    let mut primary = HashMap::new();
    let mut paths = HashMap::new();
    let mut documents = HashMap::new();
    for (path, doc) in docs {
        let r = doc.root_element();
        documents.insert(path.as_str(), r);
        paths.insert(r, path.as_str());
        let Ok(core) = super::super::super::core_namespace(r) else {
            continue;
        };
        for model in r
            .children()
            .filter(|n| n.has_tag_name((core, "model")))
            .chain(items(r, COMP, "listOfModelDefinitions", "modelDefinition"))
        {
            if model.has_tag_name((core, "model")) {
                primary.insert(r, model);
            }
            if let Some(id) = attr(model, "id") {
                models.insert((r, id), model);
            }
        }
        for def in definitions(r) {
            if let Some(id) = field(def, "id") {
                models.insert((r, id), def);
            }
        }
    }
    // Each pending definition carries a position in the original document
    // for findings from the external chain. Resolve aliases iteratively and
    // index a model only once even when many submodels instantiate it.
    let mut cache = HashMap::new();
    let mut indices = HashMap::new();
    let mut pending: Vec<_> = definitions(root).map(|n| (n, n)).collect();
    let mut visited = HashSet::new();
    while let Some((def, anchor)) = pending.pop() {
        if !visited.insert(def) {
            continue;
        }
        let r = def.document().root_element();
        let mut current = def;
        let mut seen = HashSet::new();
        let target = loop {
            if !current.has_tag_name((COMP, "externalModelDefinition")) {
                break Some(current);
            }
            if let Some(target) = cache.get(&current) {
                break *target;
            }
            if !seen.insert(current) {
                out.error(anchor, 1020310, "Circular external model definitions.");
                break None;
            }
            let Some(name) = field(current, "source") else {
                break None;
            };
            let base = paths
                .get(&current.document().root_element())
                .copied()
                .unwrap_or("");
            let path = comp_source_path(base, name);
            let Some(&next) = documents.get(path.as_str()) else {
                if sources.is_some_and(|s| s.contains_key(&path)) {
                    out.error(
                        anchor,
                        1020304,
                        "External source is not a well-formed Level 3 document.",
                    );
                } else {
                    out.error(
                        anchor,
                        1090101,
                        format!("External model source not supplied: {path}"),
                    );
                }
                break None;
            };
            if super::super::super::core_namespace(next).is_err() {
                out.error(anchor, 1020304, "External model must be SBML Level 3.");
                break None;
            }
            let target = if let Some(id) = field(current, "modelRef") {
                models.get(&(next, id))
            } else {
                primary.get(&next)
            };
            let Some(&model) = target else {
                out.error(
                    anchor,
                    if field(current, "modelRef").is_some() {
                        1020305
                    } else {
                        1090102
                    },
                    "No matching external model.",
                );
                break None;
            };
            current = model;
        };
        for alias in seen {
            cache.insert(alias, target);
        }
        let Some(model) = target else { continue };
        let scope = *indices.entry(model).or_insert_with(|| {
            let parent = model.document().root_element();
            let index = h.scopes.len();
            let scope = Scope::index(
                model,
                parent.tag_name().namespace().unwrap_or_default(),
                &mut scratch,
            );
            for &sub in &scope.submodels {
                if let Some(id) = field(sub, "modelRef")
                    && let Some(&target) = models.get(&(parent, id))
                {
                    pending.push((target, anchor));
                }
            }
            h.scopes.push(scope);
            index
        });
        if let Some(id) = field(def, "id").or_else(|| attr(def, "id")) {
            h.models.insert((r, id), scope);
        }
    }
}
