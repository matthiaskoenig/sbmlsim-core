//! Controlled RDF shared by the document reader, annotation queries and editor.
//! Match namespace URIs, never the prefixes chosen by the author.

use crate::elements;
use roxmltree::Node;
use sbmlsim_document::CvTerm;

pub const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub const BIO: &str = "http://biomodels.net/biology-qualifiers/";
pub const MODEL: &str = "http://biomodels.net/model-qualifiers/";

/// A description belongs to its enclosing SBase only on an exact local match.
pub fn target(node: Node, id: &str) -> bool {
    !id.is_empty()
        && node.has_tag_name((RDF, "Description"))
        && node
            .attribute((RDF, "about"))
            .and_then(|v| v.strip_prefix('#'))
            == Some(id)
}

pub(crate) fn description<'a, 'i>(annotation: Node<'a, 'i>, id: &str) -> Option<Node<'a, 'i>> {
    elements(annotation)
        .filter(|n| n.has_tag_name((RDF, "RDF")))
        .flat_map(elements)
        .find(|n| target(*n, id))
}

/// A direct BioModels qualifier and its RDF bag. The editor checks separately
/// whether replacing this property would discard any unmanaged content.
pub struct Property<'a, 'i> {
    pub bag: Node<'a, 'i>,
    pub prefix: &'static str,
    pub name: &'i str,
}

/// Recognize a BioModels property independently of the chosen XML prefixes.
pub fn property<'a, 'i>(node: Node<'a, 'i>) -> Option<Property<'a, 'i>> {
    let tag = node.tag_name();
    let prefix = match tag.namespace()? {
        BIO => "bqbiol",
        MODEL => "bqmodel",
        _ => return None,
    };
    let bag = elements(node).find(|n| n.has_tag_name((RDF, "Bag")))?;
    Some(Property {
        bag,
        prefix,
        name: tag.name(),
    })
}

/// Text between bag members (including inline labels) is not a resource.
pub fn resource<'a>(item: Node<'a, '_>) -> Option<&'a str> {
    if !item.has_tag_name((RDF, "li")) {
        return None;
    }
    item.attribute((RDF, "resource"))
        .filter(|s| !s.trim().is_empty())
}

impl<'a> Property<'a, '_> {
    fn resources(&self) -> impl Iterator<Item = &'a str> {
        elements(self.bag).filter_map(resource)
    }

    fn wire_name(&self) -> String {
        let group = if self.prefix == "bqbiol" {
            "BQB"
        } else {
            "BQM"
        };
        let suffix = match self.name {
            "is" => "IS",
            "hasPart" => "HAS_PART",
            "isPartOf" => "IS_PART_OF",
            "isVersionOf" => "IS_VERSION_OF",
            "hasVersion" => "HAS_VERSION",
            "isHomologTo" => "IS_HOMOLOG_TO",
            "isDescribedBy" => "IS_DESCRIBED_BY",
            "isEncodedBy" => "IS_ENCODED_BY",
            "encodes" => "ENCODES",
            "occursIn" => "OCCURS_IN",
            "hasProperty" => "HAS_PROPERTY",
            "isPropertyOf" => "IS_PROPERTY_OF",
            "hasTaxon" => "HAS_TAXON",
            "isDerivedFrom" => "IS_DERIVED_FROM",
            "isInstanceOf" => "IS_INSTANCE_OF",
            "hasInstance" => "HAS_INSTANCE",
            _ => "UNKNOWN",
        };
        format!("{group}_{suffix}")
    }
}

pub(crate) fn term(node: Node) -> Option<CvTerm> {
    let prop = property(node)?;
    let qualifier = prop.wire_name();
    let resources: Vec<_> = prop.resources().map(str::to_owned).collect();
    let nested: Vec<_> = elements(prop.bag).filter_map(term).collect();
    if resources.is_empty() && nested.is_empty() {
        return None;
    }
    Some(CvTerm {
        qualifier,
        resources,
        nested,
    })
}

/// Visit direct resources in SBML source order without parsing math or
/// resolving external documents. An annotation is a leaf for SBML traversal:
/// application XML and nested statements are not additional SBase objects.
pub fn visit_resources(
    root: Node,
    mut visit: impl FnMut(Node, &str, &str, &str),
) -> Result<(), crate::ReadError> {
    let (level, _) = crate::document::header(root)?;
    let core = root.tag_name().namespace();
    let mut stack = vec![root];
    while let Some(owner) = stack.pop() {
        let ns = owner.tag_name().namespace();
        if ns != core && !ns.is_some_and(|s| s.starts_with("http://www.sbml.org/sbml/level3/")) {
            continue;
        }
        stack.extend(owner.children().rev().filter(|n| {
            n.is_element() && !matches!(n.tag_name().name(), "notes" | "math" | "annotation")
        }));
        let Some(desc) = owner
            .attribute("metaid")
            .and_then(|id| description(crate::document::child(owner, "annotation")?, id))
        else {
            continue;
        };
        let attr = |name| {
            owner
                .attribute(name)
                .or_else(|| owner.attribute((ns?, name)))
        };
        let name = attr("name").unwrap_or_default();
        // The annotation report has historically exposed SBase.getId(), which
        // aliases assignment and rule IDs to their targets even in Level 3 v2.
        // Leave the authored Element.id in the document reader unchanged.
        let id = match owner.tag_name().name() {
            "initialAssignment" => attr("symbol"),
            "assignmentRule" | "rateRule" | "eventAssignment" => attr("variable"),
            "algebraicRule" => None,
            _ if level == 1 => Some(name),
            _ => attr("id"),
        }
        .unwrap_or_default();
        for prop in elements(desc).filter_map(property) {
            for uri in prop.resources() {
                visit(owner, id, name, uri);
            }
        }
    }
    Ok(())
}
