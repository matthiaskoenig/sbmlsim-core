//! The flattening of the package of hierarchical model composition, `comp`.
//!
//! A document of `comp` composes its model of submodels, each an instance of a model definition
//! of the document (`<comp:modelDefinition>`) or of a model of another document
//! (`<comp:externalModelDefinition>`), whose elements are deleted (`<comp:deletion>`), replaced
//! by an element of the model which contains them (`<comp:replacedElement>`) or replace one of
//! it (`<comp:replacedBy>`), and whose time and extent are converted
//! (`comp:timeConversionFactor`, `comp:extentConversionFactor`). The flattened model is the one
//! model of SBML core which means the same, the one the specification of the package describes
//! and libSBML's `CompFlatteningConverter` writes:
//!
//! - Every submodel is flattened first, then the ids of its elements (the ids of the elements of
//!   SBML, the ids of the unit definitions and the meta ids) get the id of the submodel and two
//!   underscores as prefix (`sub__x`, `outer__inner__x` for a submodel of a submodel), the ones
//!   libSBML gives them. A local parameter keeps its id, which is local to its kinetic law.
//! - An element a deletion names is removed with everything in it.
//! - An element a `<comp:replacedElement>` of an element of the containing model names is
//!   removed, and every reference to it names the replacing element instead. With a
//!   `comp:conversionFactor` the replaced element is the replacing one divided by the factor:
//!   a math which reads it reads `replacing / factor`, and an assignment to it (a rule, an
//!   initial assignment, an event assignment) assigns its math times the factor.
//! - An element of the containing model with a `<comp:replacedBy>` is removed, and the element of
//!   the submodel which replaces it takes its id and, when the removed element has one, its
//!   meta id.
//! - A replacement is of the class of the element it replaces, where a parameter and a local
//!   parameter are one class; only a parameter is also replaced by a compartment, a species,
//!   a reaction or a species reference. Another replacement is refused.
//! - An annotation follows the meta id of its element (`rdf:about`), and the flattened
//!   document keeps the namespace prefixes of its sources (`rdf`, `bqbiol`, `distrib`, ...).
//! - With a `comp:timeConversionFactor` the time of the submodel is the one of the containing
//!   model divided by the factor: the symbol `time` reads `time / factor`, a rate rule and the
//!   rate of a reaction are divided by it, the delay of an event and of the function `delay` are
//!   multiplied by it and `rateOf` is multiplied by it. With a `comp:extentConversionFactor` the
//!   rate of every reaction of the submodel is multiplied by the factor. A math of the submodel
//!   which reads the rate of a reaction of the submodel reads it in the units of the submodel,
//!   converted back. The conversions follow the replacements: an element of the containing
//!   model which replaces one of the submodel is in the units of the containing model, so a
//!   reaction of it which replaces one of the submodel is read as it is, or converted by the
//!   `comp:conversionFactor` of its replacement (the cases 01178 to 01183 of the SBML Test
//!   Suite).
//! - The flattened model has the attributes of the model of the document only. What the
//!   species and compartments of a submodel inherit from the attributes of its model is
//!   written on them: the conversion factor and the units of substance of a species, and the
//!   units of a compartment of three, two or one dimensions. An element with a value of its
//!   own keeps it, and an element of a submodel of the submodel inherits from its own model.
//! - The model of the document keeps its attributes, but for those a species or a compartment
//!   of a submodel would take which has no value from its own model. Such an attribute is
//!   written on the species and compartments of the model of the document and removed from
//!   it, so the element of the submodel stays without the value. libSBML lets the element take
//!   the attribute instead. The units of time and of extent of the model are always kept.
//!
//! A reference names an element of a submodel by its id, its meta id, the id of a unit
//! definition or a port of the submodel, and an element of a submodel of the submodel by a
//! `<comp:sBaseRef>` in it; a reference to an element which was replaced is a reference to its
//! replacement. A document without the package is never touched: [`uses_comp`] is checked first.
//!
//! The flattening works on the XML: the document is read into a tree of elements, flattened and
//! written again as SBML core, which the reader then reads as any document. An external model
//! definition is the document its `comp:source` names, which [`crate::read_with`] reads with a
//! function of the caller; [`crate::read`] has none and refuses it.

use std::collections::{HashMap, HashSet};

use crate::ReadError;
use crate::math::{DELAY_URL, MATHML_NS, RATEOF_URL, TIME_URL};
use crate::model::is_sbml_ns;

/// The beginning of the namespace URI of every version of the package.
pub(crate) const COMP_NS: &str = "http://www.sbml.org/sbml/level3/version1/comp/";

/// The namespace of the attributes `xml:*`, which is declared by XML itself.
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// The namespace of RDF, whose `rdf:about` names the element an annotation describes.
const RDF_NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

/// The deepest nesting of submodels, which also stops a model which contains itself.
const MAX_DEPTH: usize = 64;

/// The lists of a model of SBML core, in the order of the specification.
const LISTS: [&str; 10] = [
    "listOfFunctionDefinitions",
    "listOfUnitDefinitions",
    "listOfCompartments",
    "listOfSpecies",
    "listOfParameters",
    "listOfInitialAssignments",
    "listOfRules",
    "listOfConstraints",
    "listOfReactions",
    "listOfEvents",
];

/// The function which gives the text of the document of an external model definition, by its
/// source relative to the document which is read.
pub(crate) type Sources<'a> = &'a dyn Fn(&str) -> Result<String, String>;

fn err(message: impl Into<String>) -> ReadError {
    ReadError::Xml(format!("comp: {}", message.into()))
}

fn is_comp(ns: Option<&str>) -> bool {
    ns.is_some_and(|ns| ns.starts_with(COMP_NS))
}

/// Whether a document uses the package: it requires it or has an element or an attribute of its
/// namespace.
pub(crate) fn uses_comp(doc: &roxmltree::Document) -> bool {
    doc.root_element().descendants().any(|n| {
        n.is_element()
            && (is_comp(n.tag_name().namespace()) || n.attributes().any(|a| is_comp(a.namespace())))
    })
}

#[derive(Debug, Clone)]
struct Attr {
    ns: Option<String>,
    /// The prefix the source wrote, which the flattened document keeps.
    prefix: Option<String>,
    name: String,
    value: String,
}

/// An element of the tree, with the handle which names it while the model is flattened.
#[derive(Debug, Clone)]
struct El {
    ns: Option<String>,
    /// The prefix the source wrote, which the flattened document keeps.
    prefix: Option<String>,
    name: String,
    /// The namespace declarations the source wrote on this element: prefix and URI.
    decls: Vec<(Option<String>, String)>,
    attrs: Vec<Attr>,
    children: Vec<Item>,
    handle: usize,
}

#[derive(Debug, Clone)]
enum Item {
    El(El),
    Text(String),
}

impl El {
    fn from_xml(n: roxmltree::Node) -> El {
        let xml = n.document().input_text();
        let prefix = |qname: &str| qname.split_once(':').map(|(prefix, _)| prefix.to_string());
        let qname = xml[n.range().start + 1..]
            .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
            .next()
            .unwrap_or_default();
        let inherited: Vec<(Option<&str>, &str)> = n
            .parent_element()
            .map(|parent| parent.namespaces().map(|d| (d.name(), d.uri())).collect())
            .unwrap_or_default();
        El {
            // `xmlns=""` takes an element out of the default namespace
            ns: n
                .tag_name()
                .namespace()
                .filter(|uri| !uri.is_empty())
                .map(str::to_string),
            prefix: prefix(qname),
            name: n.tag_name().name().to_string(),
            decls: n
                .namespaces()
                .filter(|d| !inherited.contains(&(d.name(), d.uri())))
                .map(|d| (d.name().map(str::to_string), d.uri().to_string()))
                .collect(),
            attrs: n
                .attributes()
                .map(|a| Attr {
                    ns: a.namespace().map(str::to_string),
                    prefix: prefix(&xml[a.range_qname()]),
                    name: a.name().to_string(),
                    value: a.value().to_string(),
                })
                .collect(),
            children: n
                .children()
                .filter_map(|c| {
                    if c.is_element() {
                        Some(Item::El(El::from_xml(c)))
                    } else if c.is_text() {
                        c.text().map(|t| Item::Text(t.to_string()))
                    } else {
                        None
                    }
                })
                .collect(),
            handle: 0,
        }
    }

    fn new(ns: &str, name: &str) -> El {
        El {
            ns: Some(ns.to_string()),
            prefix: None,
            name: name.to_string(),
            decls: Vec::new(),
            attrs: Vec::new(),
            children: Vec::new(),
            handle: 0,
        }
    }

    fn is_core(&self, name: &str) -> bool {
        self.name == name && self.ns.as_deref().is_some_and(is_sbml_ns)
    }

    fn is_comp(&self, name: &str) -> bool {
        self.name == name && is_comp(self.ns.as_deref())
    }

    fn is_math(&self) -> bool {
        self.name == "math" && self.ns.as_deref() == Some(MATHML_NS)
    }

    /// An attribute of no namespace, the attributes of SBML core.
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.ns.is_none() && a.name == name)
            .map(|a| a.value.as_str())
    }

    fn remove_attr(&mut self, name: &str) {
        self.attrs.retain(|a| a.ns.is_some() || a.name != name);
    }

    fn set_attr(&mut self, name: &str, value: &str) {
        match self
            .attrs
            .iter_mut()
            .find(|a| a.ns.is_none() && a.name == name)
        {
            Some(a) => a.value = value.to_string(),
            None => self.attrs.push(Attr {
                ns: None,
                prefix: None,
                name: name.to_string(),
                value: value.to_string(),
            }),
        }
    }

    /// An attribute of the package, whose namespace is the one of `comp`.
    fn comp_attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| is_comp(a.ns.as_deref()) && a.name == name)
            .map(|a| a.value.as_str())
    }

    /// The id of an element of the package: `comp:id` of SBML Level 3 Version 1, or `id` of
    /// `SBase` of core, which libSBML writes without the prefix in a document of Level 3
    /// Version 2 (`<comp:submodel id="A" comp:modelRef="m"/>`).
    fn comp_id(&self) -> Option<&str> {
        self.comp_attr("id").or_else(|| self.attr("id"))
    }

    fn elements(&self) -> impl Iterator<Item = &El> {
        self.children.iter().filter_map(|c| match c {
            Item::El(e) => Some(e),
            Item::Text(_) => None,
        })
    }

    fn elements_mut(&mut self) -> impl Iterator<Item = &mut El> {
        self.children.iter_mut().filter_map(|c| match c {
            Item::El(e) => Some(e),
            Item::Text(_) => None,
        })
    }

    fn child_comp(&self, name: &str) -> Option<&El> {
        self.elements().find(|e| e.is_comp(name))
    }

    /// The text of the element, trimmed, the name of a `<ci>`.
    fn text(&self) -> String {
        self.children
            .iter()
            .filter_map(|c| match c {
                Item::Text(t) => Some(t.as_str()),
                Item::El(_) => None,
            })
            .collect::<String>()
            .trim()
            .to_string()
    }

    fn set_text(&mut self, text: &str) {
        self.children = vec![Item::Text(text.to_string())];
    }

    // Charge before expanding children. Repeated instantiations consume the
    // budget even when replacements later remove the copied elements.
    fn charge(&self, remaining: &mut usize, prefix: usize) -> Result<(), ReadError> {
        let mut size = 128 + self.name.len() + prefix;
        for a in &self.attrs {
            size += 64 + a.name.len() + a.value.len() + prefix;
        }
        for item in &self.children {
            match item {
                Item::Text(t) => size += t.len(),
                Item::El(e) => e.charge(remaining, prefix)?,
            }
        }
        *remaining = remaining
            .checked_sub(size)
            .ok_or_else(|| err("model expansion limit exceeded"))?;
        Ok(())
    }

    /// Gives every element a handle of its own.
    fn number(&mut self, next: &mut usize) {
        *next += 1;
        self.handle = *next;
        for e in self.elements_mut() {
            e.number(next);
        }
    }

    /// Whether the element is a math, an annotation or the notes: what is below is no element
    /// of the model, so no reference of the package resolves to it (see [`Scope::collect`] and
    /// [`collect_replacements`]) and the search of a handle does not descend into it.
    fn is_opaque(&self) -> bool {
        self.is_math() || matches!(self.name.as_str(), "annotation" | "notes")
    }

    fn find(&self, handle: usize) -> Option<&El> {
        if self.handle == handle {
            return Some(self);
        }
        if self.is_opaque() {
            return None;
        }
        self.elements().find_map(|e| e.find(handle))
    }

    fn find_mut(&mut self, handle: usize) -> Option<&mut El> {
        if self.handle == handle {
            return Some(self);
        }
        if self.is_opaque() {
            return None;
        }
        self.elements_mut().find_map(|e| e.find_mut(handle))
    }

    /// Whether the element is a list of SBML which lost its last member. In Level 3 Version 1
    /// such a list is removed with its last member; unrelated lists and metadata stay.
    fn is_emptied_list(&self) -> bool {
        self.name.starts_with("listOf")
            && self.ns.as_deref().is_some_and(is_sbml_ns)
            && self
                .children
                .iter()
                .all(|c| matches!(c, Item::Text(t) if t.trim().is_empty()))
    }

    /// Removes the element of a handle below this one, `false` when there is none.
    fn remove(&mut self, handle: usize) -> bool {
        if self.is_opaque() {
            return false;
        }
        for i in 0..self.children.len() {
            let Item::El(child) = &mut self.children[i] else {
                continue;
            };
            if child.handle == handle {
                self.children.remove(i);
                return true;
            }
            if child.remove(handle) {
                if child.is_emptied_list() {
                    self.children.remove(i);
                }
                return true;
            }
        }
        false
    }

    /// Removes the element at the end of a path of handles below this one, see [`Parents`],
    /// `false` when the path leads to none.
    fn remove_at(&mut self, path: &[usize]) -> bool {
        let Some((first, rest)) = path.split_first() else {
            return false;
        };
        for i in 0..self.children.len() {
            let Item::El(child) = &mut self.children[i] else {
                continue;
            };
            if child.handle != *first {
                continue;
            }
            if rest.is_empty() {
                self.children.remove(i);
                return true;
            }
            if child.remove_at(rest) {
                if child.is_emptied_list() {
                    self.children.remove(i);
                }
                return true;
            }
        }
        false
    }

    /// The element at the end of a path of handles below this one, see [`Parents`].
    fn at(&self, path: &[usize]) -> Option<&El> {
        let Some((first, rest)) = path.split_first() else {
            return Some(self);
        };
        self.elements()
            .filter(|e| e.handle == *first)
            .find_map(|e| e.at(rest))
    }

    fn at_mut(&mut self, path: &[usize]) -> Option<&mut El> {
        let Some((first, rest)) = path.split_first() else {
            return Some(self);
        };
        self.elements_mut()
            .filter(|e| e.handle == *first)
            .find_map(|e| e.at_mut(rest))
    }

    /// Removes the elements and attributes of the package.
    fn strip_comp(&mut self) {
        self.attrs.retain(|a| !is_comp(a.ns.as_deref()));
        self.decls.retain(|(_, uri)| !is_comp(Some(uri)));
        self.children
            .retain(|c| !matches!(c, Item::El(e) if is_comp(e.ns.as_deref())));
        for e in self.elements_mut() {
            e.strip_comp();
        }
    }

    /// Moves the elements and attributes of every namespace of SBML core into `core`, the one
    /// of the document which is read, so that the elements of a document of another version
    /// (an external model definition) are read as elements of SBML core.
    fn move_to_core(&mut self, core: &str) {
        if self.ns.as_deref().is_some_and(is_sbml_ns) {
            self.ns = Some(core.to_string());
        }
        for a in &mut self.attrs {
            if a.ns.as_deref().is_some_and(is_sbml_ns) {
                a.ns = Some(core.to_string());
            }
        }
        for (_, uri) in &mut self.decls {
            if is_sbml_ns(uri) {
                *uri = core.to_string();
            }
        }
        for e in self.elements_mut() {
            e.move_to_core(core);
        }
    }

    /// Writes the element with the prefixes and the namespace declarations of its source. A
    /// namespace which no declaration in scope names with the prefix of an element or
    /// attribute, as in an element of a model definition whose document declares it on the
    /// root, is declared where it is used.
    fn write(&self, scope: &mut Namespaces, out: &mut String) {
        let mark = scope.len();
        scope.extend(self.decls.iter().cloned());
        let mut prefix = self.prefix.clone();
        if bound(scope, prefix.as_deref()) != self.ns.as_deref() {
            let own = scope[mark..].iter().any(|(p, _)| *p == prefix);
            match &self.ns {
                Some(uri) if own => {
                    prefix = Some(prefix_of(scope, uri).unwrap_or_else(|| {
                        let prefix = fresh(scope);
                        scope.push((Some(prefix.clone()), uri.clone()));
                        prefix
                    }));
                }
                Some(uri) => scope.push((prefix.clone(), uri.clone())),
                None => {
                    prefix = None;
                    scope.push((None, String::new()));
                }
            }
        }
        let mut names = Vec::with_capacity(self.attrs.len());
        for a in &self.attrs {
            names.push(match a.ns.as_deref() {
                None => None,
                Some(XML_NS) => Some("xml".to_string()),
                Some(uri) => Some(
                    a.prefix
                        .clone()
                        .filter(|p| bound(scope, Some(p)) == Some(uri))
                        .or_else(|| prefix_of(scope, uri))
                        .unwrap_or_else(|| {
                            let prefix = a
                                .prefix
                                .clone()
                                .filter(|p| {
                                    !scope[mark..].iter().any(|(q, _)| q.as_ref() == Some(p))
                                })
                                .unwrap_or_else(|| fresh(scope));
                            scope.push((Some(prefix.clone()), uri.to_string()));
                            prefix
                        }),
                ),
            });
        }
        let qname = match &prefix {
            Some(prefix) => format!("{prefix}:{}", self.name),
            None => self.name.clone(),
        };
        out.push('<');
        out.push_str(&qname);
        for (prefix, uri) in &scope[mark..] {
            match prefix {
                Some(prefix) => {
                    out.push_str(" xmlns:");
                    out.push_str(prefix);
                }
                None => out.push_str(" xmlns"),
            }
            out.push_str("=\"");
            escape(uri, out);
            out.push('"');
        }
        for (a, prefix) in self.attrs.iter().zip(&names) {
            out.push(' ');
            if let Some(prefix) = prefix {
                out.push_str(prefix);
                out.push(':');
            }
            out.push_str(&a.name);
            out.push_str("=\"");
            escape(&a.value, out);
            out.push('"');
        }
        if self.children.is_empty() {
            out.push_str("/>");
        } else {
            out.push('>');
            for c in &self.children {
                match c {
                    Item::El(e) => e.write(scope, out),
                    Item::Text(t) => escape(t, out),
                }
            }
            out.push_str("</");
            out.push_str(&qname);
            out.push('>');
        }
        scope.truncate(mark);
    }
}

/// The namespace declarations in scope while a document is written: prefix and URI.
type Namespaces = Vec<(Option<String>, String)>;

/// The namespace a prefix names in the scope; an empty URI takes the declaration back.
fn bound<'a>(scope: &'a Namespaces, prefix: Option<&str>) -> Option<&'a str> {
    scope
        .iter()
        .rev()
        .find(|(p, _)| p.as_deref() == prefix)
        .map(|(_, uri)| uri.as_str())
        .filter(|uri| !uri.is_empty())
}

/// A prefix which names `uri` in the scope, for an attribute, which needs one.
fn prefix_of(scope: &Namespaces, uri: &str) -> Option<String> {
    scope
        .iter()
        .rev()
        .filter_map(|(prefix, bound_uri)| prefix.as_deref().filter(|_| bound_uri == uri))
        .find(|prefix| bound(scope, Some(prefix)) == Some(uri))
        .map(str::to_string)
}

fn fresh(scope: &Namespaces) -> String {
    (0..)
        .map(|k| format!("ns{k}"))
        .find(|prefix| bound(scope, Some(prefix)).is_none())
        .expect("an unused prefix")
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
}

// the math the flattening writes

fn ci(name: &str) -> El {
    let mut e = El::new(MATHML_NS, "ci");
    e.set_text(name);
    e
}

fn apply(op: &str, args: Vec<El>) -> El {
    let mut e = El::new(MATHML_NS, "apply");
    e.children.push(Item::El(El::new(MATHML_NS, op)));
    e.children.extend(args.into_iter().map(Item::El));
    e
}

fn csymbol_url(e: &El) -> Option<&str> {
    (e.name == "csymbol" && e.ns.as_deref() == Some(MATHML_NS))
        .then(|| e.attr("definitionURL"))
        .flatten()
}

/// Replaces the expression of a `<math>` by a function of it.
fn wrap(math: &mut El, f: impl FnOnce(El) -> El) {
    if let Some(Item::El(expression)) = math.children.iter_mut().find(|c| matches!(c, Item::El(_)))
    {
        let inner = std::mem::replace(expression, El::new(MATHML_NS, "none"));
        *expression = f(inner);
    }
}

/// A reference to an element of a model: an `<comp:sBaseRef>` and the attributes it shares with
/// a port, a deletion, a replaced element and a replacement.
#[derive(Debug, Clone)]
struct Ref {
    kind: RefKind,
    value: String,
    /// The reference into the submodel the reference names.
    child: Option<Box<Ref>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum RefKind {
    Id,
    MetaId,
    Unit,
    Port,
}

impl Ref {
    fn of(e: &El) -> Result<Ref, ReadError> {
        let found: Vec<(RefKind, &str)> = [
            (RefKind::Id, "idRef"),
            (RefKind::MetaId, "metaIdRef"),
            (RefKind::Unit, "unitRef"),
            (RefKind::Port, "portRef"),
        ]
        .into_iter()
        .filter_map(|(kind, name)| e.comp_attr(name).map(|value| (kind, value)))
        .collect();
        let [(kind, value)] = found.as_slice() else {
            return Err(err(format!(
                "a <{}> names its element by one of idRef, metaIdRef, unitRef and portRef, it \
                 has {}",
                e.name,
                found.len()
            )));
        };
        let child = match e.child_comp("sBaseRef") {
            Some(child) => Some(Box::new(Ref::of(child)?)),
            None => None,
        };
        Ok(Ref {
            kind: *kind,
            value: (*value).to_string(),
            child,
        })
    }
}

/// What the references of the containing model can name in a flattened model: its elements and
/// the ones of its submodels, by the identifiers of the model definition.
#[derive(Debug, Default)]
struct Scope {
    ids: HashMap<String, usize>,
    metaids: HashMap<String, usize>,
    units: HashMap<String, usize>,
    ports: HashMap<String, Ref>,
    submodels: HashMap<String, Scope>,
    /// The submodels by their meta ids.
    submodel_metaids: HashMap<String, String>,
    /// The ids of the elements the deletions of a submodel removed, by the submodel and the
    /// deletion.
    deleted: HashMap<(String, String), Option<String>>,
}

impl Scope {
    /// The scope of the elements of a model, before any of its submodels is flattened.
    fn of(model: &El) -> Scope {
        let mut scope = Scope::default();
        for e in model.elements() {
            scope.collect(e, false);
        }
        scope
    }

    fn collect(&mut self, e: &El, local: bool) {
        if e.is_math() || matches!(e.name.as_str(), "annotation" | "notes") {
            return;
        }
        if is_comp(e.ns.as_deref()) {
            match e.name.as_str() {
                "submodel" => {
                    if let (Some(id), Some(metaid)) = (e.comp_id(), e.attr("metaid")) {
                        self.submodel_metaids
                            .insert(metaid.to_string(), id.to_string());
                    }
                }
                "port" => {
                    if let (Some(id), Ok(reference)) = (e.comp_id(), Ref::of(e)) {
                        self.ports.insert(id.to_string(), reference);
                    }
                }
                "listOfSubmodels" | "listOfPorts" => {}
                _ => return,
            }
            for c in e.elements() {
                self.collect(c, local);
            }
            return;
        }
        if let Some(metaid) = e.attr("metaid") {
            self.metaids.insert(metaid.to_string(), e.handle);
        }
        if let Some(id) = e.attr("id") {
            if e.is_core("unitDefinition") {
                self.units.insert(id.to_string(), e.handle);
            } else if !local && !e.is_core("localParameter") {
                self.ids.insert(id.to_string(), e.handle);
            }
        }
        let local = local || e.is_core("listOfLocalParameters");
        for c in e.elements() {
            self.collect(c, local);
        }
    }
}

/// Writes the values the species and compartments of a model inherit from its attributes on
/// the elements: the conversion factor and the units of substance of a species, and the units
/// of a compartment of three, two or one dimensions. The flattened model has the attributes of
/// the model of the document only, so the elements of a submodel carry what they inherited. It
/// is called before the submodels of the model are merged into it, whose elements inherit from
/// their own model, and before the renaming, which renames the references on the elements.
fn inline_model_defaults(model: &mut El) {
    let default = |name: &str| model.attr(name).map(str::to_string);
    let factor = default("conversionFactor");
    let substance = default("substanceUnits");
    let sizes = [
        (1.0, default("lengthUnits")),
        (2.0, default("areaUnits")),
        (3.0, default("volumeUnits")),
    ];
    for list in model.elements_mut() {
        if list.is_core("listOfSpecies") {
            for species in list.elements_mut().filter(|e| e.is_core("species")) {
                for (name, value) in [
                    ("conversionFactor", &factor),
                    ("substanceUnits", &substance),
                ] {
                    if let Some(value) = value
                        && species.attr(name).is_none()
                    {
                        species.set_attr(name, value);
                    }
                }
            }
        } else if list.is_core("listOfCompartments") {
            for compartment in list.elements_mut().filter(|e| e.is_core("compartment")) {
                let dimensions = compartment
                    .attr("spatialDimensions")
                    .and_then(|d| d.trim().parse::<f64>().ok());
                let units = sizes
                    .iter()
                    .find(|(d, _)| Some(*d) == dimensions)
                    .and_then(|(_, units)| units.as_deref());
                if let Some(units) = units
                    && compartment.attr("units").is_none()
                {
                    compartment.set_attr("units", units);
                }
            }
        }
    }
}

/// The attributes of a model its species and compartments inherit.
const INHERITED: [&str; 5] = [
    "conversionFactor",
    "substanceUnits",
    "volumeUnits",
    "areaUnits",
    "lengthUnits",
];

/// Whether a species or a compartment of a flattened submodel has no value of its own for an
/// attribute of [`INHERITED`], so that it would take the one of the model it is merged into.
/// The values of its own model are on its elements already, see [`inline_model_defaults`].
fn takes_model_default(instance: &El, attribute: &str) -> bool {
    let (list, own, dimensions) = match attribute {
        "conversionFactor" => ("listOfSpecies", "conversionFactor", None),
        "substanceUnits" => ("listOfSpecies", "substanceUnits", None),
        "volumeUnits" => ("listOfCompartments", "units", Some(3.0)),
        "areaUnits" => ("listOfCompartments", "units", Some(2.0)),
        _ => ("listOfCompartments", "units", Some(1.0)),
    };
    instance
        .elements()
        .filter(|l| l.is_core(list))
        .flat_map(El::elements)
        .any(|e| {
            e.attr(own).is_none()
                && dimensions.is_none_or(|d| {
                    e.attr("spatialDimensions")
                        .and_then(|v| v.trim().parse::<f64>().ok())
                        == Some(d)
                })
        })
}

/// The renaming of identifiers: of the elements of SBML (`SId`) and of the unit definitions.
#[derive(Default)]
struct Renaming {
    sids: HashMap<String, String>,
    units: HashMap<String, String>,
}

/// The attributes of SBML core which name an element of the model, by the elements which have
/// them.
fn sid_ref(element: &str, attribute: &str) -> bool {
    matches!(
        (element, attribute),
        ("species" | "reaction", "compartment")
            | ("species" | "model", "conversionFactor")
            | ("speciesReference" | "modifierSpeciesReference", "species")
            | ("initialAssignment", "symbol")
            | (
                "assignmentRule" | "rateRule" | "eventAssignment",
                "variable"
            )
            | ("compartment", "outside")
    )
}

/// The attributes of SBML core which name a unit.
fn unit_ref(element: &str, attribute: &str) -> bool {
    matches!(
        (element, attribute),
        ("compartment" | "parameter" | "localParameter", "units")
            | ("species" | "model", "substanceUnits")
            | (
                "model",
                "timeUnits" | "extentUnits" | "volumeUnits" | "areaUnits" | "lengthUnits"
            )
    )
}

impl Renaming {
    fn sid<'a>(&'a self, id: &'a str) -> &'a str {
        self.sids.get(id).map_or(id, String::as_str)
    }

    fn unit<'a>(&'a self, id: &'a str) -> &'a str {
        self.units.get(id).map_or(id, String::as_str)
    }

    /// Renames the definitions and the references of a tree, the math included.
    fn apply(&self, e: &mut El) {
        if matches!(e.name.as_str(), "annotation" | "notes") {
            return;
        }
        if e.is_math() {
            self.math(e, &HashSet::new());
            return;
        }
        let element = e.name.clone();
        let core = e.ns.as_deref().is_some_and(is_sbml_ns);
        let uncertainty = matches!(element.as_str(), "uncertParameter" | "uncertSpan")
            && e.ns
                .as_deref()
                .is_some_and(|ns| ns.starts_with(crate::uncertainty::DISTRIB_NS));
        for a in &mut e.attrs {
            let renamed = if uncertainty && a.ns == e.ns {
                match a.name.as_str() {
                    "units" => self.unit(&a.value),
                    "var" | "varLower" | "varUpper" => self.sid(&a.value),
                    _ => continue,
                }
            } else if a.ns.is_some() || !core {
                continue;
            } else if a.name == "id" {
                match element.as_str() {
                    "unitDefinition" => self.unit(&a.value),
                    "localParameter" => continue,
                    _ => self.sid(&a.value),
                }
            } else if sid_ref(&element, &a.name) {
                self.sid(&a.value)
            } else if unit_ref(&element, &a.name) {
                self.unit(&a.value)
            } else {
                continue;
            };
            a.value = renamed.to_string();
        }
        if e.is_core("kineticLaw") {
            // the math of a kinetic law reads its local parameters before the model
            let locals: HashSet<String> = e
                .elements()
                .filter(|c| c.is_core("listOfLocalParameters") || c.is_core("listOfParameters"))
                .flat_map(|list| list.elements().filter_map(|p| p.attr("id")))
                .map(str::to_string)
                .collect();
            for c in e.elements_mut() {
                if c.is_math() {
                    self.math(c, &locals);
                } else {
                    self.apply(c);
                }
            }
            return;
        }
        for c in e.elements_mut() {
            self.apply(c);
        }
    }

    fn math(&self, e: &mut El, shadowed: &HashSet<String>) {
        if e.name == "ci" {
            let name = e.text();
            if !shadowed.contains(&name)
                && let Some(renamed) = self.sids.get(&name)
            {
                e.set_text(renamed);
            }
            return;
        }
        if e.name == "cn" {
            for a in &mut e.attrs {
                if a.name == "units" && a.ns.as_deref().is_some_and(is_sbml_ns) {
                    a.value = self.unit(&a.value).to_string();
                }
            }
            return;
        }
        if e.name == "lambda" {
            let mut shadowed = shadowed.clone();
            for bvar in e.elements().filter(|c| c.name == "bvar") {
                shadowed.extend(bvar.elements().filter(|c| c.name == "ci").map(El::text));
            }
            for c in e.elements_mut() {
                self.math(c, &shadowed);
            }
            return;
        }
        for c in e.elements_mut() {
            self.math(c, shadowed);
        }
    }
}

/// The renamings of the replacements of a model which the tree has yet to take.
///
/// A replacement makes every reference to the replaced element a reference to the element which
/// replaces it. Renaming the tree for each replacement walks the whole model once per
/// replacement, which is quadratic in the size of a composed model. The renamings are composed
/// here instead: the tree keeps the names it had after the last [`Pending::flush`] and
/// `renaming` maps each of them to the name it has by now, so one walk renames the tree for all
/// replacements.
#[derive(Default)]
struct Pending {
    /// The names the tree still holds, by kind, and the names they have by now.
    renaming: Renaming,
    /// The inverse of `renaming.sids`: the names of the tree by the name they have by now.
    sid_sources: HashMap<String, Vec<String>>,
    /// The inverse of `renaming.units`.
    unit_sources: HashMap<String, Vec<String>>,
}

impl Pending {
    /// The id an element has by now. The id of a local parameter is never renamed, see
    /// [`Renaming::apply`], so the tree holds it.
    fn id(&self, e: &El) -> Option<String> {
        e.attr("id").map(|id| {
            if e.is_core("localParameter") {
                id.to_string()
            } else if e.is_core("unitDefinition") {
                self.renaming.unit(id).to_string()
            } else {
                self.renaming.sid(id).to_string()
            }
        })
    }

    /// The class of an element, with the id it has by now.
    fn class(&self, e: &El) -> Class {
        let mut class = Class::of(e);
        if let Some(id) = self.id(e) {
            class.id = id;
        }
        class
    }

    /// Makes every name which is `old` by now `new`.
    fn rename(&mut self, old: &str, new: &str, unit: bool) {
        if old == new {
            return;
        }
        let (names, sources) = if unit {
            (&mut self.renaming.units, &mut self.unit_sources)
        } else {
            (&mut self.renaming.sids, &mut self.sid_sources)
        };
        // the names of the tree which are `old` by now: the ones renamed to it, and `old`
        // itself unless it was renamed away
        let mut renamed = sources.remove(old).unwrap_or_default();
        if !names.contains_key(old) {
            renamed.push(old.to_string());
        }
        for name in &renamed {
            names.insert(name.clone(), new.to_string());
        }
        sources.entry(new.to_string()).or_default().extend(renamed);
    }

    /// Renames the tree, which holds the names it has by now afterwards.
    fn flush(&mut self, model: &mut El) {
        if !self.renaming.sids.is_empty() || !self.renaming.units.is_empty() {
            self.renaming.apply(model);
        }
        *self = Pending::default();
    }

    /// Makes the references to `old` references to `new`; with a conversion factor a math reads
    /// `new / factor` and an assignment assigns its math times the factor.
    fn replace_references(
        &mut self,
        model: &mut El,
        old: &str,
        new: &str,
        factor: Option<&str>,
        unit: bool,
    ) {
        if let Some(factor) = factor
            && !unit
        {
            // the math is rewritten by the name the element has by now
            self.flush(model);
            replace_ci(model, old, &|x| apply("divide", vec![x, ci(factor)]));
            scale_assignments(model, old, factor);
        }
        self.rename(old, new, unit);
    }
}

/// Replaces every `<ci>` of a name outside the local scopes (the local parameters of a kinetic
/// law and the arguments of a function) by a math of it.
fn replace_ci(e: &mut El, name: &str, by: &dyn Fn(El) -> El) {
    fn math(e: &mut El, name: &str, by: &dyn Fn(El) -> El) {
        if e.name == "lambda"
            && e.elements()
                .filter(|c| c.name == "bvar")
                .flat_map(El::elements)
                .any(|c| c.text() == name)
        {
            return;
        }
        for c in &mut e.children {
            if let Item::El(child) = c {
                if child.name == "ci" && child.text() == name {
                    let original = std::mem::replace(child, El::new(MATHML_NS, "none"));
                    *child = by(original);
                } else {
                    math(child, name, by);
                }
            }
        }
    }
    if matches!(e.name.as_str(), "annotation" | "notes") {
        return;
    }
    if e.is_math() {
        math(e, name, by);
        return;
    }
    if e.is_core("kineticLaw")
        && e.elements()
            .filter(|c| c.is_core("listOfLocalParameters") || c.is_core("listOfParameters"))
            .flat_map(El::elements)
            .any(|p| p.attr("id") == Some(name))
    {
        return;
    }
    for c in e.elements_mut() {
        replace_ci(c, name, by);
    }
}

/// Multiplies the math of every assignment to `variable` (rules, initial assignments and event
/// assignments) by `factor`.
fn scale_assignments(e: &mut El, variable: &str, factor: &str) {
    if matches!(e.name.as_str(), "annotation" | "notes") || e.is_math() {
        return;
    }
    let target = match e.name.as_str() {
        "assignmentRule" | "rateRule" | "eventAssignment" => e.attr("variable"),
        "initialAssignment" => e.attr("symbol"),
        _ => None,
    };
    if target == Some(variable) {
        for math in e.elements_mut().filter(|c| c.is_math()) {
            wrap(math, |x| apply("times", vec![x, ci(factor)]));
        }
        return;
    }
    for c in e.elements_mut() {
        scale_assignments(c, variable, factor);
    }
}

/// The conversion of the time and the extent of a submodel, see the module.
struct Conversion<'a> {
    time: Option<&'a str>,
    extent: Option<&'a str>,
    /// The ids of the reactions of the submodel, whose rates a math of the submodel reads in
    /// its units.
    reactions: HashSet<String>,
}

impl Conversion<'_> {
    fn apply(&self, e: &mut El) {
        if matches!(e.name.as_str(), "annotation" | "notes") {
            return;
        }
        if e.is_math() {
            for c in e.elements_mut() {
                self.math(c);
            }
            return;
        }
        let name = e.name.clone();
        for c in e.elements_mut() {
            self.apply(c);
        }
        let (time, extent) = (self.time, self.extent);
        for math in e.elements_mut().filter(|c| c.is_math()) {
            match name.as_str() {
                "rateRule" => {
                    if let Some(time) = time {
                        wrap(math, |x| apply("divide", vec![x, ci(time)]));
                    }
                }
                "kineticLaw" => {
                    if let Some(extent) = extent {
                        wrap(math, |x| apply("times", vec![x, ci(extent)]));
                    }
                    if let Some(time) = time {
                        wrap(math, |x| apply("divide", vec![x, ci(time)]));
                    }
                }
                "delay" => {
                    if let Some(time) = time {
                        wrap(math, |x| apply("times", vec![x, ci(time)]));
                    }
                }
                _ => {}
            }
        }
    }

    /// Converts a math, inside out: the time, the delays, `rateOf` and the rates of the
    /// reactions it reads.
    fn math(&self, e: &mut El) {
        for c in e.elements_mut() {
            self.math(c);
        }
        let time = self.time;
        if e.name == "ci" && self.reactions.contains(&e.text()) {
            // the rate of a reaction of the submodel in the units of the submodel
            let mut rate = std::mem::replace(e, El::new(MATHML_NS, "none"));
            if let Some(time) = time {
                rate = apply("times", vec![rate, ci(time)]);
            }
            if let Some(extent) = self.extent {
                rate = apply("divide", vec![rate, ci(extent)]);
            }
            *e = rate;
            return;
        }
        if csymbol_url(e) == Some(TIME_URL) {
            if let Some(time) = time {
                let symbol = std::mem::replace(e, El::new(MATHML_NS, "none"));
                *e = apply("divide", vec![symbol, ci(time)]);
            }
            return;
        }
        if e.name != "apply" {
            return;
        }
        let Some(time) = time else { return };
        let head = e.elements().next().and_then(csymbol_url);
        if head == Some(DELAY_URL) {
            // the delay, the second argument
            if let Some(Item::El(delay)) = e
                .children
                .iter_mut()
                .filter(|c| matches!(c, Item::El(_)))
                .nth(2)
            {
                let inner = std::mem::replace(delay, El::new(MATHML_NS, "none"));
                *delay = apply("times", vec![inner, ci(time)]);
            }
        } else if head == Some(RATEOF_URL) {
            let rate = std::mem::replace(e, El::new(MATHML_NS, "none"));
            *e = apply("times", vec![rate, ci(time)]);
        }
    }
}

/// A document of the composition: the main one or the one of an external model definition.
struct Doc {
    root: El,
    /// The directory of the document relative to the main one, empty or ending with `/`.
    base: String,
}

impl Doc {
    fn definitions(&self, list: &str) -> impl Iterator<Item = &El> {
        self.root
            .elements()
            .filter(move |e| e.is_comp(list))
            .flat_map(El::elements)
    }

    fn model(&self) -> Option<&El> {
        self.root.elements().find(|e| e.is_core("model"))
    }
}

/// Joins a relative source to the directory of the document which names it.
fn join(base: &str, source: &str) -> String {
    if source.contains("://") || source.starts_with('/') {
        return source.to_string();
    }
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in source.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|p| *p != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// Resolve an external model name relative to its containing document.
/// This is a purely lexical operation on keys in a caller-supplied source map.
pub fn comp_source_path(document: &str, source: &str) -> String {
    join(&directory(document), source)
}

fn directory(path: &str) -> String {
    match path.rfind('/') {
        Some(k) => path[..=k].to_string(),
        None => String::new(),
    }
}

struct Flattener<'a> {
    sources: Option<Sources<'a>>,
    /// The namespace of SBML core of the document which is read.
    core: String,
    docs: Vec<Doc>,
    /// The documents by their path, read once.
    paths: HashMap<String, usize>,
    next: usize,
    // Optional work budget for validation of untrusted, potentially exponential trees.
    remaining: Option<usize>,
    prefix_bytes: usize,
    /// The element which replaced an element, by their handles.
    replaced: HashMap<usize, usize>,
    /// The models being flattened, by their document and id, which stops a cycle.
    stack: Vec<(usize, String)>,
}

impl Flattener<'_> {
    /// The model definition `id` of a document, with the document it is in.
    fn definition(&mut self, doc: usize, id: &str) -> Result<(usize, El), ReadError> {
        if let Some(model) = self.docs[doc]
            .definitions("listOfModelDefinitions")
            .find(|e| e.attr("id") == Some(id))
        {
            return Ok((doc, model.clone()));
        }
        let Some(external) = self.docs[doc]
            .definitions("listOfExternalModelDefinitions")
            .find(|e| e.comp_id() == Some(id))
        else {
            return Err(err(format!(
                "the model '{id}' of a submodel is no model definition of the document"
            )));
        };
        let source = external.comp_attr("source").ok_or_else(|| {
            err(format!(
                "the external model definition '{id}' has no comp:source"
            ))
        })?;
        let model_ref = external.comp_attr("modelRef").map(str::to_string);
        let path = join(&self.docs[doc].base, source);
        let other = self.document(&path, id)?;
        match model_ref {
            None => self.docs[other]
                .model()
                .cloned()
                .map(|model| (other, model))
                .ok_or_else(|| err(format!("the document '{path}' has no model"))),
            Some(model_ref) => {
                if let Some(model) = self.docs[other]
                    .model()
                    .filter(|m| m.attr("id") == Some(model_ref.as_str()))
                {
                    return Ok((other, model.clone()));
                }
                if self.stack.len() > MAX_DEPTH {
                    return Err(err("the external model definitions refer to each other"));
                }
                self.stack.push((other, format!("external {model_ref}")));
                let found = self.definition(other, &model_ref);
                self.stack.pop();
                found
            }
        }
    }

    /// The index of the document of a path, read once.
    fn document(&mut self, path: &str, id: &str) -> Result<usize, ReadError> {
        if let Some(&k) = self.paths.get(path) {
            return Ok(k);
        }
        let Some(sources) = self.sources else {
            return Err(err(format!(
                "the external model definition '{id}' is the document '{path}', which a read of \
                 one document cannot read; `read_with` reads it"
            )));
        };
        let text = sources(path).map_err(|message| {
            err(format!(
                "the document '{path}' of the external model definition '{id}': {message}"
            ))
        })?;
        if crate::deeper_than(&text, crate::MAX_XML_DEPTH).is_some() {
            return Err(err("external document exceeds the XML depth limit"));
        }
        let parsed = roxmltree::Document::parse(&text)
            .map_err(|e| err(format!("the document '{path}' is no XML: {e}")))?;
        let root = El::from_xml(parsed.root_element());
        if root.name != "sbml" {
            return Err(err(format!("the document '{path}' is no SBML")));
        }
        self.docs.push(Doc {
            root,
            base: directory(path),
        });
        self.paths.insert(path.to_string(), self.docs.len() - 1);
        Ok(self.docs.len() - 1)
    }

    /// The element a reference names in a scope, the replacement of a replaced one.
    fn resolve(&self, scope: &Scope, reference: &Ref) -> Result<usize, ReadError> {
        let handle = match (reference.kind, &reference.child) {
            (RefKind::Port, child) => {
                let port = scope.ports.get(&reference.value).ok_or_else(|| {
                    err(format!(
                        "the port '{}' is no port of the model",
                        reference.value
                    ))
                })?;
                if child.is_some() {
                    return Err(err(format!(
                        "the reference to the port '{}' has an sBaseRef",
                        reference.value
                    )));
                }
                return self.resolve(scope, port);
            }
            (RefKind::Id, Some(child)) => {
                let submodel = scope.submodels.get(&reference.value).ok_or_else(|| {
                    err(format!(
                        "'{}' with an sBaseRef is no submodel of the model",
                        reference.value
                    ))
                })?;
                return self.resolve(submodel, child);
            }
            (RefKind::MetaId, Some(child)) => {
                let submodel = scope
                    .submodel_metaids
                    .get(&reference.value)
                    .and_then(|id| scope.submodels.get(id))
                    .ok_or_else(|| {
                        err(format!(
                            "the meta id '{}' with an sBaseRef is no submodel of the model",
                            reference.value
                        ))
                    })?;
                return self.resolve(submodel, child);
            }
            (RefKind::Unit, Some(_)) => {
                return Err(err(format!(
                    "the reference to the unit '{}' has an sBaseRef",
                    reference.value
                )));
            }
            (RefKind::Id, None) => scope.ids.get(&reference.value).copied().ok_or_else(|| {
                if scope.submodels.contains_key(&reference.value) {
                    err(format!(
                        "the submodel '{}' as a whole is deleted or replaced, which is not \
                         supported",
                        reference.value
                    ))
                } else {
                    err(format!("'{}' is no element of the model", reference.value))
                }
            })?,
            (RefKind::MetaId, None) => {
                scope
                    .metaids
                    .get(&reference.value)
                    .copied()
                    .ok_or_else(|| {
                        err(format!(
                            "the meta id '{}' is no element of the model",
                            reference.value
                        ))
                    })?
            }
            (RefKind::Unit, None) => {
                scope.units.get(&reference.value).copied().ok_or_else(|| {
                    err(format!(
                        "'{}' is no unit definition of the model",
                        reference.value
                    ))
                })?
            }
        };
        let mut handle = handle;
        let mut steps = 0;
        while let Some(&next) = self.replaced.get(&handle) {
            handle = next;
            steps += 1;
            if steps > self.replaced.len() {
                return Err(err("the replacements of an element form a cycle"));
            }
        }
        Ok(handle)
    }

    /// Flattens a model of a document: its submodels, their deletions, conversions and
    /// replacements, see the module.
    fn flatten(&mut self, doc: usize, mut model: El) -> Result<(El, Scope), ReadError> {
        let id = model.attr("id").unwrap_or_default().to_string();
        if self.stack.iter().any(|(d, m)| *d == doc && *m == id) {
            return Err(err(format!("the model '{id}' contains itself")));
        }
        if self.stack.len() > MAX_DEPTH {
            return Err(err(format!(
                "the submodels are nested deeper than {MAX_DEPTH}"
            )));
        }
        self.stack.push((doc, id));
        let flattened = self
            .flatten_model(doc, &mut model)
            .map(|scope| (model, scope));
        self.stack.pop();
        flattened
    }

    fn flatten_model(&mut self, doc: usize, model: &mut El) -> Result<Scope, ReadError> {
        if let Some(remaining) = &mut self.remaining {
            model.charge(remaining, self.prefix_bytes)?;
        }
        model.number(&mut self.next);
        // the model of a submodel loses its attributes, so its elements carry them
        if self.stack.len() > 1 {
            inline_model_defaults(model);
        }
        let mut scope = Scope::of(model);

        let submodels: Vec<El> = model
            .child_comp("listOfSubmodels")
            .map(|list| {
                list.elements()
                    .filter(|e| e.is_comp("submodel"))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let mut instances = Vec::new();
        let mut conversions: Vec<(Vec<usize>, Option<String>, Option<String>)> = Vec::new();
        for submodel in &submodels {
            let sid = submodel
                .comp_id()
                .ok_or_else(|| err("a submodel has no id"))?
                .to_string();
            let model_ref = submodel
                .comp_attr("modelRef")
                .ok_or_else(|| err(format!("the submodel '{sid}' has no comp:modelRef")))?;
            let (definition_doc, definition) = self.definition(doc, model_ref)?;
            self.prefix_bytes += sid.len() + 2;
            let (mut instance, sub_scope) = self.flatten(definition_doc, definition)?;
            self.prefix_bytes -= sid.len() + 2;

            // the ids of the instance get the prefix of the submodel, the ones of the elements
            // the deletions remove as well, so a reference to a deleted element names the
            // element which replaces the deletion; the deletions come first, so that a math
            // which read a deleted local parameter reads the parameter of the model it shadowed
            let prefix = format!("{sid}__");
            let mut renaming = Renaming::default();
            let defined = Scope::of(&instance);
            for id in defined.ids.into_keys() {
                renaming.sids.insert(id.clone(), format!("{prefix}{id}"));
            }
            for id in defined.units.into_keys() {
                renaming.units.insert(id.clone(), format!("{prefix}{id}"));
            }
            if let Some(list) = submodel.child_comp("listOfDeletions") {
                for deletion in list.elements().filter(|e| e.is_comp("deletion")) {
                    let handle = self.resolve(&sub_scope, &Ref::of(deletion)?)?;
                    // an element inside an element which was deleted before is gone already
                    let Some(element) = instance.find(handle) else {
                        continue;
                    };
                    let deleted = element.attr("id").and_then(|id| {
                        if element.is_core("unitDefinition") {
                            renaming.units.get(id).cloned()
                        } else {
                            renaming.sids.get(id).cloned()
                        }
                    });
                    instance.remove(handle);
                    if let Some(deletion_id) = deletion.comp_id() {
                        scope
                            .deleted
                            .insert((sid.clone(), deletion_id.to_string()), deleted);
                    }
                }
            }
            renaming.apply(&mut instance);
            prefix_metaids(&mut instance, &prefix);

            // the conversions of time and extent, after the replacements: an element of the
            // model which replaces one of the submodel is in the units of the model
            let time = submodel.comp_attr("timeConversionFactor");
            let extent = submodel.comp_attr("extentConversionFactor");
            if time.is_some() || extent.is_some() {
                let items = instance
                    .elements()
                    .filter(|list| LISTS.contains(&list.name.as_str()))
                    .flat_map(El::elements)
                    .map(|e| e.handle)
                    .collect();
                conversions.push((items, time.map(str::to_string), extent.map(str::to_string)));
            }

            if let Some(metaid) = submodel.attr("metaid") {
                scope
                    .submodel_metaids
                    .insert(metaid.to_string(), sid.clone());
            }
            scope.submodels.insert(sid, sub_scope);
            instances.push(instance);
        }
        // the model of the document keeps its attributes, but for those an element of a
        // submodel would take which has no value from its own model: these are written on the
        // elements of the model of the document and removed from it
        if self.stack.len() == 1 {
            let taken: Vec<&str> = INHERITED
                .into_iter()
                .filter(|a| {
                    model.attr(a).is_some() && instances.iter().any(|i| takes_model_default(i, a))
                })
                .collect();
            if !taken.is_empty() {
                inline_model_defaults(model);
                for attribute in taken {
                    model.remove_attr(attribute);
                }
            }
        }
        for instance in instances {
            merge(model, instance, &self.core);
        }

        // the replacements of the elements of the submodels by the elements of the model
        let mut replacing: Vec<(usize, El)> = Vec::new();
        let mut replaced_by: Vec<(usize, El)> = Vec::new();
        collect_replacements(model, &mut replacing, &mut replaced_by);
        let mut pending = Pending::default();
        let parents = Parents::of(model);
        for (parent, replaced) in replacing {
            let submodel = replaced
                .comp_attr("submodelRef")
                .ok_or_else(|| err("a replaced element has no comp:submodelRef"))?
                .to_string();
            let sub_scope = scope
                .submodels
                .get(&submodel)
                .ok_or_else(|| err(format!("'{submodel}' of a replaced element is no submodel")))?;
            let factor = replaced.comp_attr("conversionFactor").map(str::to_string);
            // the element of the model which replaces, gone when it was replaced itself
            let Some(new) = parents.find(model, parent) else {
                continue;
            };
            let (new_id, new_unit) = (pending.id(new), new.is_core("unitDefinition"));
            let new_class = pending.class(new);
            if let Some(deletion) = replaced.comp_attr("deletion") {
                let deleted = scope
                    .deleted
                    .get(&(submodel.clone(), deletion.to_string()))
                    .ok_or_else(|| {
                        err(format!(
                            "'{deletion}' is no deletion of the submodel '{submodel}'"
                        ))
                    })?
                    .clone();
                if let (Some(old), Some(new)) = (deleted, new_id) {
                    pending.replace_references(model, &old, &new, factor.as_deref(), new_unit);
                }
                continue;
            }
            let handle = self.resolve(sub_scope, &Ref::of(&replaced)?)?;
            if handle == parent {
                continue;
            }
            let old = parents
                .find(model, handle)
                .ok_or_else(|| err("a replaced element is no element of the flattened model"))?;
            let (old_id, unit) = (pending.id(old), old.is_core("unitDefinition"));
            new_class.replaces(&pending.class(old), &submodel)?;
            parents.remove(model, handle);
            if let (Some(old), Some(new)) = (old_id, &new_id) {
                pending.replace_references(model, &old, new, factor.as_deref(), unit);
            }
            self.replaced.insert(handle, parent);
        }
        for (parent, replacement) in replaced_by {
            let submodel = replacement
                .comp_attr("submodelRef")
                .ok_or_else(|| err("a replacedBy has no comp:submodelRef"))?
                .to_string();
            let sub_scope = scope
                .submodels
                .get(&submodel)
                .ok_or_else(|| err(format!("'{submodel}' of a replacedBy is no submodel")))?;
            let handle = self.resolve(sub_scope, &Ref::of(&replacement)?)?;
            let Some(old) = parents.find(model, parent) else {
                continue;
            };
            let (held, id, metaid) = (
                old.attr("id").map(str::to_string),
                pending.id(old),
                old.attr("metaid").map(str::to_string),
            );
            let old_class = pending.class(old);
            let renamed = |e: &El| !e.is_core("localParameter");
            let old_kind = (renamed(old), old.is_core("unitDefinition"));
            let element = parents
                .find(model, handle)
                .ok_or_else(|| err("a replacement is no element of the flattened model"))?;
            pending.class(element).replaces(&old_class, &submodel)?;
            // the replacement takes the id as the tree holds it, which the pending renaming
            // makes the id as it is by now, like every reference to it; where the two ids are
            // not renamed alike, the tree is renamed first and takes the id as it is
            let alike = old_kind == (renamed(element), element.is_core("unitDefinition"));
            if !alike {
                pending.flush(model);
            }
            parents.remove(model, parent);
            let element = parents
                .find_mut(model, handle)
                .ok_or_else(|| err("a replacement is no element of the flattened model"))?;
            let unit = element.is_core("unitDefinition");
            let previous = pending.id(element);
            if let Some(id) = if alike { &held } else { &id } {
                element.set_attr("id", id);
            }
            // without one the replacement keeps its own, which its annotation names
            if let Some(metaid) = &metaid {
                set_metaid(element, metaid);
            }
            if let (Some(previous), Some(id)) = (previous, &id) {
                pending.replace_references(model, &previous, id, None, unit);
            }
            self.replaced.insert(parent, handle);
        }
        pending.flush(model);
        for (items, time, extent) in conversions {
            // the reactions of the submodel which were not replaced
            let reactions = items
                .iter()
                .filter_map(|&h| parents.find(model, h))
                .filter(|e| e.is_core("reaction"))
                .filter_map(|e| e.attr("id"))
                .map(str::to_string)
                .collect();
            let conversion = Conversion {
                time: time.as_deref(),
                extent: extent.as_deref(),
                reactions,
            };
            for handle in items {
                if let Some(element) = parents.find_mut(model, handle) {
                    conversion.apply(element);
                }
            }
        }
        model.strip_comp();
        Ok(scope)
    }
}

/// The parents of the elements of a model by their handles, as they were when it was built.
///
/// The replacements of a model look up, read and remove elements by their handles. A search of
/// the tree for each of them walks the whole model once per replacement, so the path from the
/// model to an element is read here instead. The tree is what holds the truth: a path which no
/// longer leads to the element (it was removed, or the tree changed since) falls back to the
/// search.
struct Parents(HashMap<usize, usize>);

impl Parents {
    fn of(model: &El) -> Parents {
        fn collect(e: &El, parents: &mut HashMap<usize, usize>) {
            if e.is_opaque() {
                return;
            }
            for c in e.elements() {
                parents.insert(c.handle, e.handle);
                collect(c, parents);
            }
        }
        let mut parents = HashMap::new();
        collect(model, &mut parents);
        Parents(parents)
    }

    /// The handles from below the model down to an element.
    fn path(&self, model: &El, handle: usize) -> Option<Vec<usize>> {
        let mut path = Vec::new();
        let mut at = handle;
        while at != model.handle {
            path.push(at);
            at = *self.0.get(&at)?;
            if path.len() > self.0.len() {
                return None;
            }
        }
        path.reverse();
        Some(path)
    }

    fn find<'a>(&self, model: &'a El, handle: usize) -> Option<&'a El> {
        self.path(model, handle)
            .and_then(|path| model.at(&path))
            .or_else(|| model.find(handle))
    }

    fn find_mut<'a>(&self, model: &'a mut El, handle: usize) -> Option<&'a mut El> {
        match self.path(model, handle) {
            Some(path) if model.at(&path).is_some() => model.at_mut(&path),
            _ => model.find_mut(handle),
        }
    }

    fn remove(&self, model: &mut El, handle: usize) -> bool {
        self.path(model, handle)
            .is_some_and(|path| model.remove_at(&path))
            || model.remove(handle)
    }
}

/// What an element is, for the rule that a replacement is of the class of what it replaces.
struct Class {
    ns: Option<String>,
    name: String,
    id: String,
}

impl Class {
    fn of(e: &El) -> Class {
        Class {
            ns: e.ns.clone().filter(|ns| !is_sbml_ns(ns)),
            name: e.name.clone(),
            id: e
                .attr("id")
                .or_else(|| e.attr("metaid"))
                .unwrap_or_default()
                .to_string(),
        }
    }

    /// Whether an element of this class may replace one of `replaced`: an element of the same
    /// class, where a parameter and a local parameter are one, and for a parameter also what
    /// has a value of its own, a compartment, a species, a reaction or a species reference
    /// (the rule 21201 of the package, as libSBML checks it).
    fn replaces(&self, replaced: &Class, submodel: &str) -> Result<(), ReadError> {
        // a parameter and a local parameter are one class
        let class = |class: &Class| match (class.ns.is_none(), class.name.as_str()) {
            (true, "localParameter") => "parameter".to_string(),
            _ => class.name.clone(),
        };
        let same = self.ns == replaced.ns && class(self) == class(replaced);
        let valued = replaced.ns.is_none()
            && replaced.name == "parameter"
            && self.ns.is_none()
            && matches!(
                self.name.as_str(),
                "compartment" | "species" | "reaction" | "speciesReference"
            );
        if same || valued {
            return Ok(());
        }
        Err(err(format!(
            "the {} '{}' cannot replace the {} '{}' of the submodel '{submodel}': a replacement \
             is of the class of the element it replaces, or a compartment, a species, a reaction \
             or a species reference for a parameter",
            self.name, self.id, replaced.name, replaced.id
        )))
    }
}

/// Sets the meta id of an element. Its annotation describes the element by its meta id
/// (`rdf:about="#metaid"`) and follows it.
fn set_metaid(e: &mut El, metaid: &str) {
    fn about(e: &mut El, old: &str, new: &str) {
        for a in &mut e.attrs {
            if a.ns.as_deref() == Some(RDF_NS) && a.name == "about" && a.value == old {
                a.value = new.to_string();
            }
        }
        for c in e.elements_mut() {
            about(c, old, new);
        }
    }
    if let Some(old) = e.attr("metaid").map(|old| format!("#{old}")) {
        let new = format!("#{metaid}");
        for c in e.elements_mut().filter(|c| c.name == "annotation") {
            about(c, &old, &new);
        }
    }
    e.set_attr("metaid", metaid);
}

fn prefix_metaids(e: &mut El, prefix: &str) {
    if e.is_math() || matches!(e.name.as_str(), "annotation" | "notes") {
        return;
    }
    if let Some(metaid) = e.attr("metaid").map(|metaid| format!("{prefix}{metaid}")) {
        set_metaid(e, &metaid);
    }
    for c in e.elements_mut() {
        prefix_metaids(c, prefix);
    }
}

/// The replaced elements and the replacements of the elements of a model, by the handles of
/// the elements which have them.
fn collect_replacements(
    e: &El,
    replacing: &mut Vec<(usize, El)>,
    replaced_by: &mut Vec<(usize, El)>,
) {
    if e.is_math() || matches!(e.name.as_str(), "annotation" | "notes") {
        return;
    }
    for c in e.elements() {
        if c.is_comp("listOfReplacedElements") {
            for r in c.elements().filter(|r| r.is_comp("replacedElement")) {
                replacing.push((e.handle, r.clone()));
            }
        } else if c.is_comp("replacedBy") {
            replaced_by.push((e.handle, c.clone()));
        } else if !is_comp(c.ns.as_deref()) {
            collect_replacements(c, replacing, replaced_by);
        }
    }
}

/// Appends the elements of the lists of a flattened submodel to the lists of the model.
fn merge(model: &mut El, instance: El, core: &str) {
    for list in instance.children.into_iter().filter_map(|c| match c {
        Item::El(e)
            if LISTS.contains(&e.name.as_str()) && e.ns.as_deref().is_some_and(is_sbml_ns) =>
        {
            Some(e)
        }
        _ => None,
    }) {
        let mut items: Vec<Item> = list
            .children
            .into_iter()
            .filter(|c| matches!(c, Item::El(_)))
            .collect();
        for item in &mut items {
            if let Item::El(e) = item {
                e.move_to_core(core);
            }
        }
        let position = |name: &str| LISTS.iter().position(|l| *l == name).unwrap_or(LISTS.len());
        let target = match model
            .children
            .iter()
            .position(|c| matches!(c, Item::El(e) if e.is_core(&list.name)))
        {
            Some(k) => k,
            None => {
                let rank = position(&list.name);
                let at = model
                    .children
                    .iter()
                    .position(|c| match c {
                        Item::El(e) if e.ns.as_deref().is_some_and(is_sbml_ns) => {
                            LISTS.contains(&e.name.as_str()) && position(&e.name) > rank
                        }
                        Item::El(e) => is_comp(e.ns.as_deref()),
                        Item::Text(_) => false,
                    })
                    .unwrap_or(model.children.len());
                model
                    .children
                    .insert(at, Item::El(El::new(core, &list.name)));
                at
            }
        };
        if let Item::El(target) = &mut model.children[target] {
            target.children.extend(items);
        }
    }
}

/// Flattens a document which uses the package into the text of a document of SBML core.
pub(crate) fn flatten(
    doc: &roxmltree::Document,
    sources: Option<Sources>,
) -> Result<String, ReadError> {
    flatten_bounded(doc, sources, None)
}

pub(crate) fn flatten_bounded(
    doc: &roxmltree::Document,
    sources: Option<Sources>,
    remaining: Option<usize>,
) -> Result<String, ReadError> {
    let root = El::from_xml(doc.root_element());
    let core = root.ns.clone().unwrap_or_default();
    let model = root
        .elements()
        .find(|e| e.is_core("model"))
        .cloned()
        .ok_or_else(|| err("<sbml> without a <model>"))?;
    let mut flattener = Flattener {
        sources,
        core: core.clone(),
        docs: vec![Doc {
            root,
            base: String::new(),
        }],
        paths: HashMap::new(),
        next: 0,
        remaining,
        prefix_bytes: 0,
        replaced: HashMap::new(),
        stack: Vec::new(),
    };
    let (mut flat, _) = flattener.flatten(0, model)?;
    flat.move_to_core(&core);
    // the main document, which the model definitions were read from
    let mut root = flattener.docs.swap_remove(0).root;
    root.attrs.retain(|a| !is_comp(a.ns.as_deref()));
    root.decls.retain(|(_, uri)| !is_comp(Some(uri)));
    root.children
        .retain(|c| !matches!(c, Item::El(e) if is_comp(e.ns.as_deref())));
    for c in &mut root.children {
        if let Item::El(e) = c
            && e.is_core("model")
        {
            *e = flat;
            break;
        }
    }
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    root.write(&mut Namespaces::new(), &mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::join;

    #[test]
    fn a_source_is_joined_to_the_directory_of_its_document() {
        assert_eq!(join("", "a.xml"), "a.xml");
        assert_eq!(join("sub/", "a.xml"), "sub/a.xml");
        assert_eq!(join("sub/", "../a.xml"), "a.xml");
        assert_eq!(join("sub/", "./b/a.xml"), "sub/b/a.xml");
        assert_eq!(
            join("sub/", "http://example.org/a.xml"),
            "http://example.org/a.xml"
        );
    }
}
