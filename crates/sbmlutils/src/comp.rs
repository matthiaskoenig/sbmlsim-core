//! The object model of the package of hierarchical model composition, `comp`: reading, editing
//! and writing a document without touching its XML.
//!
//! A [`CompDocument`] owns an SBML Level 3 document. Its models are the main model
//! ([`ModelId::Main`]) and the model definitions of the document ([`ModelId::Definition`]).
//! The constructs of the package are plain values which are read from and written to a model:
//!
//! | Construct | Value | Read | Edit |
//! | --- | --- | --- | --- |
//! | `comp:modelDefinition` | the id | [`CompDocument::model_definitions`] | [`CompDocument::add_model_definition`], [`CompDocument::remove_model_definition`] |
//! | `comp:externalModelDefinition` | [`ExternalModelDefinition`] | [`CompDocument::external_model_definitions`] | [`CompDocument::add_external_model_definition`], [`CompDocument::remove_external_model_definition`] |
//! | `comp:submodel` | [`Submodel`] | [`CompDocument::submodels`] | [`CompDocument::add_submodel`], [`CompDocument::remove_submodel`] |
//! | `comp:deletion` | [`Deletion`] | [`Submodel::deletions`] | [`CompDocument::add_deletion`], [`CompDocument::remove_deletion`] |
//! | `comp:port` | [`Port`] | [`CompDocument::ports`] | [`CompDocument::add_port`], [`CompDocument::remove_port`] |
//! | `comp:replacedElement` | [`ReplacedElement`] | [`CompDocument::replaced_elements`] | [`CompDocument::add_replaced_element`], [`CompDocument::remove_replaced_element`] |
//! | `comp:replacedBy` | [`ReplacedBy`] | [`CompDocument::replaced_by`] | [`CompDocument::set_replaced_by`] |
//! | `comp:sBaseRef` | [`SBaseRef`] | the `reference` of each value | the `reference` of each value |
//!
//! An edit is checked when it is made: an id which is taken, a reference to a model, a
//! submodel, a port or an element which does not exist is refused with
//! [`Error::Request`](crate::Error::Request) and leaves the document as it was.
//! [`CompDocument::remove_element`] does not remove what refers to an element;
//! [`CompDocument::check`] lists the references of the whole document which do not resolve.
//!
//! Next to the package the document offers the editing of SBML core a composition needs: the
//! attributes of a model and of its elements, copying an element or the unit definitions of a
//! model into another model, adding a minimal element, removing an element and prefixing the
//! meta ids of a model. An element is named by a [`Target`].
//!
//! The references of a model are followed where an edit needs them:
//! [`CompDocument::references`] and [`CompDocument::formula_ids`] read them,
//! [`CompDocument::rename_id`], [`CompDocument::rename_unit_definition`] and
//! [`CompDocument::rename_meta_id`] rename with all references,
//! [`CompDocument::remove_id_prefix`] takes the prefixes of a flattening off again, and
//! [`CompDocument::remove_with_dependents`] removes elements with what depends on them. The
//! notes, the annotation with the history and the math of an element are read and written as
//! text or as typed values ([`CompDocument::notes`], [`CompDocument::annotation_data`],
//! [`CompDocument::history`], [`CompDocument::math`]), and [`CompDocument::set_version`]
//! converts a document of Version 1 to Version 2.
//!
//! A document which is read and written keeps its content: elements, attributes, namespaces
//! and their prefixes, notes, annotations, comments, whitespace and the elements of other
//! packages. Elements which are added are laid out with one line per element in a document
//! which is laid out that way.
//!
//! ```
//! use sbmlsim_utils::comp::{CompDocument, ModelId, Port, ReplacedElement, SBaseRef, Submodel, Target};
//! use std::collections::HashMap;
//!
//! // a member with a port, as a document of its own
//! let mut member = CompDocument::new(2)?;
//! member.set_model_attribute(ModelId::Main, "id", Some("liver"))?;
//! member.add_element(ModelId::Main, "parameter", "k", &[("value", "1")])?;
//! let port = Port { id: "k_port".into(), reference: SBaseRef::id("k"), ..Port::default() };
//! member.add_port(ModelId::Main, &port)?;
//! let member = CompDocument::parse(&member.to_xml())?;
//! assert_eq!(member.ports(ModelId::Main)?, [port]);
//!
//! // a document which instantiates the member and replaces its parameter
//! let mut doc = CompDocument::new(2)?;
//! doc.add_model_definition(&member, ModelId::Main, "liver__model", None)?;
//! let submodel = Submodel {
//!     id: "liver".into(),
//!     model_ref: "liver__model".into(),
//!     ..Submodel::default()
//! };
//! doc.add_submodel(ModelId::Main, &submodel)?;
//! doc.add_element(ModelId::Main, "parameter", "k", &[("value", "2")])?;
//! let replaced = ReplacedElement {
//!     submodel_ref: "liver".into(),
//!     reference: SBaseRef::port("k_port"),
//!     ..ReplacedElement::default()
//! };
//! doc.add_replaced_element(ModelId::Main, Target::Id("k"), &replaced)?;
//! assert!(doc.check().is_empty());
//!
//! let flat = doc.flatten(&HashMap::new())?;
//! assert_eq!(flat.matches("<parameter ").count(), 1);
//! # Ok::<(), sbmlsim_utils::Error>(())
//! ```

mod parts;
mod refs;
mod tree;

pub use refs::{Participant, PrefixRemoval, Reference, Removal};

use crate::{Error, Result, valid_sid};
use std::collections::{HashMap, HashSet};
use std::fmt;
use tree::{Element, Node};

/// The namespace of Version 1 of the package for SBML Level 3 Version 1 and 2.
pub const COMP_NS: &str = "http://www.sbml.org/sbml/level3/version1/comp/version1";

const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";
const RDF_NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

/// The deepest nesting of `comp:sBaseRef` which is followed.
const MAX_REF_DEPTH: usize = 64;

/// The lists of a model of SBML core in the order of the specification, with their elements.
const CORE_LISTS: [(&str, &[&str]); 10] = [
    ("listOfFunctionDefinitions", &["functionDefinition"]),
    ("listOfUnitDefinitions", &["unitDefinition"]),
    ("listOfCompartments", &["compartment"]),
    ("listOfSpecies", &["species"]),
    ("listOfParameters", &["parameter"]),
    ("listOfInitialAssignments", &["initialAssignment"]),
    (
        "listOfRules",
        &["assignmentRule", "rateRule", "algebraicRule"],
    ),
    ("listOfConstraints", &["constraint"]),
    ("listOfReactions", &["reaction"]),
    ("listOfEvents", &["event"]),
];

fn request(message: impl Into<String>) -> Error {
    Error::Request(message.into())
}

/// A model of a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelId<'a> {
    /// The model of the document, `<model>`.
    Main,
    /// The model definition of the document with this id, `<comp:modelDefinition>`.
    Definition(&'a str),
}

impl fmt::Display for ModelId<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModelId::Main => f.write_str("the model of the document"),
            ModelId::Definition(id) => write!(f, "the model definition '{id}'"),
        }
    }
}

impl ModelId<'_> {
    /// The nesting of the model element in the document.
    fn depth(self) -> usize {
        match self {
            ModelId::Main => 1,
            ModelId::Definition(_) => 2,
        }
    }
}

/// An element of a model, by what names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target<'a> {
    /// The element with this `id`: a compartment, a species, a parameter, a reaction, a
    /// function definition, an event, a species reference, and in Level 3 Version 2 any other
    /// element with an id. Unit definitions and local parameters have namespaces of their own.
    Id(&'a str),
    /// The element with this `metaid`.
    MetaId(&'a str),
    /// The unit definition with this id.
    UnitDefinition(&'a str),
    /// The assignment rule or the rate rule of this variable.
    Rule(&'a str),
    /// The initial assignment of this symbol.
    InitialAssignment(&'a str),
}

impl fmt::Display for Target<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Target::Id(id) => write!(f, "element with the id '{id}'"),
            Target::MetaId(id) => write!(f, "element with the metaid '{id}'"),
            Target::UnitDefinition(id) => write!(f, "unit definition '{id}'"),
            Target::Rule(id) => write!(f, "rule of '{id}'"),
            Target::InitialAssignment(id) => write!(f, "initial assignment of '{id}'"),
        }
    }
}

/// A reference to an element of a model, `SBaseRef` of the specification: exactly one of the
/// four references, and in [`SBaseRef::sbase_ref`] the reference into the submodel it names.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SBaseRef {
    /// `comp:portRef`, a port of the model.
    pub port_ref: Option<String>,
    /// `comp:idRef`, the id of an element of the model.
    pub id_ref: Option<String>,
    /// `comp:unitRef`, the id of a unit definition of the model.
    pub unit_ref: Option<String>,
    /// `comp:metaIdRef`, the metaid of an element of the model.
    pub meta_id_ref: Option<String>,
    /// `comp:sBaseRef`, the reference into the submodel this reference names.
    pub sbase_ref: Option<Box<SBaseRef>>,
}

impl SBaseRef {
    /// A reference to the port with this id.
    pub fn port(id: impl Into<String>) -> Self {
        Self {
            port_ref: Some(id.into()),
            ..Self::default()
        }
    }

    /// A reference to the element with this id.
    pub fn id(id: impl Into<String>) -> Self {
        Self {
            id_ref: Some(id.into()),
            ..Self::default()
        }
    }

    /// A reference to the unit definition with this id.
    pub fn unit(id: impl Into<String>) -> Self {
        Self {
            unit_ref: Some(id.into()),
            ..Self::default()
        }
    }

    /// A reference to the element with this metaid.
    pub fn meta_id(id: impl Into<String>) -> Self {
        Self {
            meta_id_ref: Some(id.into()),
            ..Self::default()
        }
    }

    /// This reference, which names a submodel, with a reference into that submodel.
    pub fn nested(mut self, inner: SBaseRef) -> Self {
        self.sbase_ref = Some(Box::new(inner));
        self
    }

    fn references(&self) -> Vec<(&'static str, &str)> {
        [
            ("portRef", &self.port_ref),
            ("idRef", &self.id_ref),
            ("unitRef", &self.unit_ref),
            ("metaIdRef", &self.meta_id_ref),
        ]
        .into_iter()
        .filter_map(|(name, value)| value.as_deref().map(|value| (name, value)))
        .collect()
    }
}

/// A port of a model, `comp:port`: the interface to one of its elements.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Port {
    /// `comp:id`, unique among the ports of the model.
    pub id: String,
    /// `comp:name`.
    pub name: Option<String>,
    /// `metaid`.
    pub meta_id: Option<String>,
    /// The element of the model: an id, a unit or a metaid, never a port.
    pub reference: SBaseRef,
}

/// A deletion of an element of a submodel, `comp:deletion`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Deletion {
    /// `comp:id`, in the namespace of the ids of the containing model.
    pub id: Option<String>,
    /// `comp:name`.
    pub name: Option<String>,
    /// `metaid`.
    pub meta_id: Option<String>,
    /// The element of the model of the submodel.
    pub reference: SBaseRef,
}

/// An instance of a model in another model, `comp:submodel`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Submodel {
    /// `comp:id`, in the namespace of the ids of the containing model.
    pub id: String,
    /// `comp:name`.
    pub name: Option<String>,
    /// `metaid`.
    pub meta_id: Option<String>,
    /// `comp:modelRef`, a model definition or an external model definition of the document.
    pub model_ref: String,
    /// `comp:timeConversionFactor`, a parameter of the containing model.
    pub time_conversion_factor: Option<String>,
    /// `comp:extentConversionFactor`, a parameter of the containing model.
    pub extent_conversion_factor: Option<String>,
    /// The deletions, in the order of the document.
    pub deletions: Vec<Deletion>,
}

/// An element of a submodel which an element of the containing model replaces,
/// `comp:replacedElement`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReplacedElement {
    /// `comp:submodelRef`, a submodel of the containing model.
    pub submodel_ref: String,
    /// The element of the model of the submodel; empty with [`ReplacedElement::deletion`].
    pub reference: SBaseRef,
    /// `comp:deletion`, a deletion of the submodel, in place of a reference.
    pub deletion: Option<String>,
    /// `comp:conversionFactor`, a parameter of the containing model.
    pub conversion_factor: Option<String>,
}

/// The element of a submodel which replaces an element of the containing model,
/// `comp:replacedBy`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReplacedBy {
    /// `comp:submodelRef`, a submodel of the containing model.
    pub submodel_ref: String,
    /// The element of the model of the submodel.
    pub reference: SBaseRef,
}

/// A model of another document, `comp:externalModelDefinition`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExternalModelDefinition {
    /// `comp:id`, unique among the models of the document.
    pub id: String,
    /// `comp:name`.
    pub name: Option<String>,
    /// `comp:source`, the location of the document.
    pub source: String,
    /// `comp:modelRef`, a model of that document; its main model without.
    pub model_ref: Option<String>,
    /// `comp:md5`, the checksum of that document.
    pub md5: Option<String>,
}

/// An element of one of the lists of a model.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModelElement {
    /// The name of the element in SBML, such as `species` or `assignmentRule`.
    pub kind: String,
    /// `id`.
    pub id: Option<String>,
    /// `metaid`.
    pub meta_id: Option<String>,
    /// `name`.
    pub name: Option<String>,
    /// The `variable` of a rule or the `symbol` of an initial assignment.
    pub variable: Option<String>,
}

/// A package a document declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// The prefix of the namespace of the package.
    pub prefix: String,
    /// The namespace of the package.
    pub uri: String,
    /// The `required` attribute of the package.
    pub required: bool,
}

fn comp_attr<'a>(element: &'a Element, name: &str) -> Option<&'a str> {
    element.attr_ns(COMP_NS, name)
}

/// The id or the name of an element of the package: `comp:id`, or `id` of `SBase`, which
/// libSBML writes without the prefix in a document of Level 3 Version 2.
fn comp_sbase<'a>(element: &'a Element, name: &str) -> Option<&'a str> {
    comp_attr(element, name).or_else(|| element.attr(name))
}

fn owned(value: Option<&str>) -> Option<String> {
    value.map(str::to_owned)
}

fn read_ref(element: &Element) -> SBaseRef {
    SBaseRef {
        port_ref: owned(comp_attr(element, "portRef")),
        id_ref: owned(comp_attr(element, "idRef")),
        unit_ref: owned(comp_attr(element, "unitRef")),
        meta_id_ref: owned(comp_attr(element, "metaIdRef")),
        sbase_ref: element
            .child(COMP_NS, "sBaseRef")
            .map(|inner| Box::new(read_ref(inner))),
    }
}

fn read_port(element: &Element) -> Port {
    Port {
        id: comp_sbase(element, "id").unwrap_or_default().to_owned(),
        name: owned(comp_sbase(element, "name")),
        meta_id: owned(element.attr("metaid")),
        reference: read_ref(element),
    }
}

fn read_deletion(element: &Element) -> Deletion {
    Deletion {
        id: owned(comp_sbase(element, "id")),
        name: owned(comp_sbase(element, "name")),
        meta_id: owned(element.attr("metaid")),
        reference: read_ref(element),
    }
}

fn read_submodel(element: &Element) -> Submodel {
    Submodel {
        id: comp_sbase(element, "id").unwrap_or_default().to_owned(),
        name: owned(comp_sbase(element, "name")),
        meta_id: owned(element.attr("metaid")),
        model_ref: comp_attr(element, "modelRef")
            .unwrap_or_default()
            .to_owned(),
        time_conversion_factor: owned(comp_attr(element, "timeConversionFactor")),
        extent_conversion_factor: owned(comp_attr(element, "extentConversionFactor")),
        deletions: element
            .child(COMP_NS, "listOfDeletions")
            .into_iter()
            .flat_map(Element::elements)
            .filter(|e| e.is(COMP_NS, "deletion"))
            .map(read_deletion)
            .collect(),
    }
}

fn read_replaced_element(element: &Element) -> ReplacedElement {
    ReplacedElement {
        submodel_ref: comp_attr(element, "submodelRef")
            .unwrap_or_default()
            .to_owned(),
        reference: read_ref(element),
        deletion: owned(comp_attr(element, "deletion")),
        conversion_factor: owned(comp_attr(element, "conversionFactor")),
    }
}

fn read_replaced_by(element: &Element) -> ReplacedBy {
    ReplacedBy {
        submodel_ref: comp_attr(element, "submodelRef")
            .unwrap_or_default()
            .to_owned(),
        reference: read_ref(element),
    }
}

fn read_external(element: &Element) -> ExternalModelDefinition {
    ExternalModelDefinition {
        id: comp_sbase(element, "id").unwrap_or_default().to_owned(),
        name: owned(comp_sbase(element, "name")),
        source: comp_attr(element, "source").unwrap_or_default().to_owned(),
        model_ref: owned(comp_attr(element, "modelRef")),
        md5: owned(comp_attr(element, "md5")),
    }
}

fn read_element(element: &Element) -> ModelElement {
    ModelElement {
        kind: element.name.clone(),
        id: owned(element.attr("id")),
        meta_id: owned(element.attr("metaid")),
        name: owned(element.attr("name")),
        variable: owned(element.attr("variable").or_else(|| element.attr("symbol"))),
    }
}

/// The writer of the elements of the package, with the prefix of its namespace.
struct Writer<'a>(&'a str);

impl Writer<'_> {
    fn element(&self, name: &str) -> Element {
        Element::new(COMP_NS, Some(self.0), name)
    }

    fn set(&self, element: &mut Element, name: &str, value: Option<&str>) {
        if value.is_some() {
            element.set_attr(Some((COMP_NS, Some(self.0))), name, value);
        }
    }

    fn reference(&self, element: &mut Element, reference: &SBaseRef) {
        self.set(element, "portRef", reference.port_ref.as_deref());
        self.set(element, "idRef", reference.id_ref.as_deref());
        self.set(element, "unitRef", reference.unit_ref.as_deref());
        self.set(element, "metaIdRef", reference.meta_id_ref.as_deref());
        if let Some(inner) = &reference.sbase_ref {
            let mut child = self.element("sBaseRef");
            self.reference(&mut child, inner);
            child_push(element, child);
        }
    }

    fn port(&self, port: &Port) -> Element {
        let mut element = self.element("port");
        element.set_attr(None, "metaid", port.meta_id.as_deref());
        self.set(&mut element, "id", Some(&port.id));
        self.set(&mut element, "name", port.name.as_deref());
        self.reference(&mut element, &port.reference);
        element
    }

    fn deletion(&self, deletion: &Deletion) -> Element {
        let mut element = self.element("deletion");
        element.set_attr(None, "metaid", deletion.meta_id.as_deref());
        self.set(&mut element, "id", deletion.id.as_deref());
        self.set(&mut element, "name", deletion.name.as_deref());
        self.reference(&mut element, &deletion.reference);
        element
    }

    fn submodel(&self, submodel: &Submodel) -> Element {
        let mut element = self.element("submodel");
        element.set_attr(None, "metaid", submodel.meta_id.as_deref());
        self.set(&mut element, "id", Some(&submodel.id));
        self.set(&mut element, "name", submodel.name.as_deref());
        self.set(&mut element, "modelRef", Some(&submodel.model_ref));
        self.set(
            &mut element,
            "timeConversionFactor",
            submodel.time_conversion_factor.as_deref(),
        );
        self.set(
            &mut element,
            "extentConversionFactor",
            submodel.extent_conversion_factor.as_deref(),
        );
        if !submodel.deletions.is_empty() {
            let mut list = self.element("listOfDeletions");
            for deletion in &submodel.deletions {
                child_push(&mut list, self.deletion(deletion));
            }
            child_push(&mut element, list);
        }
        element
    }

    fn replaced_element(&self, replaced: &ReplacedElement) -> Element {
        let mut element = self.element("replacedElement");
        self.set(&mut element, "submodelRef", Some(&replaced.submodel_ref));
        self.set(&mut element, "deletion", replaced.deletion.as_deref());
        self.set(
            &mut element,
            "conversionFactor",
            replaced.conversion_factor.as_deref(),
        );
        self.reference(&mut element, &replaced.reference);
        element
    }

    fn replaced_by(&self, replaced: &ReplacedBy) -> Element {
        let mut element = self.element("replacedBy");
        self.set(&mut element, "submodelRef", Some(&replaced.submodel_ref));
        self.reference(&mut element, &replaced.reference);
        element
    }

    fn external(&self, definition: &ExternalModelDefinition) -> Element {
        let mut element = self.element("externalModelDefinition");
        self.set(&mut element, "id", Some(&definition.id));
        self.set(&mut element, "name", definition.name.as_deref());
        self.set(&mut element, "source", Some(&definition.source));
        self.set(&mut element, "modelRef", definition.model_ref.as_deref());
        self.set(&mut element, "md5", definition.md5.as_deref());
        element
    }
}

fn child_push(parent: &mut Element, child: Element) {
    parent.children.push(Node::Element(child));
}

fn skipped(element: &Element) -> bool {
    matches!(element.name.as_str(), "notes" | "annotation" | "math")
}

/// What the references of a model can name.
#[derive(Default)]
struct Index<'a> {
    ids: HashSet<&'a str>,
    meta_ids: HashSet<&'a str>,
    units: HashSet<&'a str>,
    ports: HashMap<&'a str, &'a Element>,
    submodels: HashMap<&'a str, &'a Element>,
    /// The ids which are stated more than once, each with what it names.
    duplicates: Vec<(&'static str, &'a str)>,
}

impl<'a> Index<'a> {
    fn of(model: &'a Element) -> Self {
        let mut index = Self::default();
        if let Some(meta_id) = model.attr("metaid") {
            index.meta_ids.insert(meta_id);
        }
        for element in model.elements() {
            index.collect(element, false);
        }
        index
    }

    fn collect(&mut self, element: &'a Element, local: bool) {
        if skipped(element) {
            return;
        }
        if let Some(meta_id) = element.attr("metaid") {
            self.meta_ids.insert(meta_id);
        }
        if element.ns.as_deref() == Some(COMP_NS) {
            let id = comp_sbase(element, "id");
            match (element.name.as_str(), id) {
                ("port", Some(id)) => {
                    if self.ports.insert(id, element).is_some() {
                        self.duplicates.push(("port", id));
                    }
                }
                ("submodel", Some(id)) => {
                    self.submodels.insert(id, element);
                    self.id(id);
                }
                ("deletion", Some(id)) => self.id(id),
                _ => {}
            }
        } else if let Some(id) = element.attr("id") {
            if element.name == "unitDefinition" {
                if !self.units.insert(id) {
                    self.duplicates.push(("unit definition", id));
                }
            } else if !local && element.name != "localParameter" {
                self.id(id);
            }
        }
        let local = local || element.name == "listOfLocalParameters";
        for child in element.elements() {
            self.collect(child, local);
        }
    }

    fn id(&mut self, id: &'a str) {
        if !self.ids.insert(id) {
            self.duplicates.push(("id", id));
        }
    }

    /// The submodel a reference names, which a reference into it needs.
    fn submodel(&self, reference: &SBaseRef) -> Option<&'a Element> {
        if let Some(id) = &reference.id_ref {
            return self.submodels.get(id.as_str()).copied();
        }
        if let Some(meta_id) = &reference.meta_id_ref {
            return self
                .submodels
                .values()
                .find(|s| s.attr("metaid") == Some(meta_id))
                .copied();
        }
        let port = self.ports.get(reference.port_ref.as_deref()?)?;
        self.submodel(&SBaseRef {
            sbase_ref: None,
            ..read_ref(port)
        })
    }
}

fn hit(element: &Element, target: Target, local: bool) -> bool {
    match target {
        Target::Id(id) => {
            !local
                && element.ns.as_deref() != Some(COMP_NS)
                && !matches!(element.name.as_str(), "unitDefinition" | "localParameter")
                && element.attr("id") == Some(id)
        }
        Target::MetaId(id) => element.attr("metaid") == Some(id),
        Target::UnitDefinition(id) => {
            element.name == "unitDefinition" && element.attr("id") == Some(id)
        }
        Target::Rule(variable) => {
            matches!(element.name.as_str(), "assignmentRule" | "rateRule")
                && element.attr("variable") == Some(variable)
        }
        Target::InitialAssignment(symbol) => {
            element.name == "initialAssignment" && element.attr("symbol") == Some(symbol)
        }
    }
}

/// The positions of the nodes from an element down to the target.
fn search(element: &Element, target: Target, local: bool, path: &mut Vec<usize>) -> bool {
    for (index, node) in element.children.iter().enumerate() {
        let Node::Element(child) = node else { continue };
        if skipped(child) {
            continue;
        }
        path.push(index);
        if hit(child, target, local)
            || search(
                child,
                target,
                local || child.name == "listOfLocalParameters",
                path,
            )
        {
            return true;
        }
        path.pop();
    }
    false
}

fn walk<'a>(mut element: &'a Element, path: &[usize]) -> &'a Element {
    for &index in path {
        element = element.at(index);
    }
    element
}

fn walk_mut<'a>(mut element: &'a mut Element, path: &[usize]) -> &'a mut Element {
    for &index in path {
        element = element.at_mut(index);
    }
    element
}

fn valid_meta_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn check_sid(what: &str, id: &str) -> Result<()> {
    if valid_sid(id) {
        Ok(())
    } else {
        Err(request(format!("'{id}' is no valid id of {what}")))
    }
}

/// The order of the children of a model: notes, annotation, the lists of core, the lists of
/// the package, and what other packages add.
fn rank(core: &str, element: &Element) -> usize {
    let name = element.name.as_str();
    if element.ns.as_deref() == Some(core) {
        match name {
            "notes" => 0,
            "annotation" => 1,
            _ => CORE_LISTS
                .iter()
                .position(|(list, _)| *list == name)
                .map_or(14, |position| position + 2),
        }
    } else if element.ns.as_deref() == Some(COMP_NS) {
        match name {
            "listOfSubmodels" => 12,
            "listOfPorts" => 13,
            _ => 14,
        }
    } else {
        14
    }
}

/// The meta ids of an element and of the elements in it, with a prefix: the attribute, the
/// `rdf:about` of the annotation of the element and the ports which name the element.
fn prefix_meta_ids(element: &mut Element, prefix: &str) {
    let mut renamed = HashSet::new();
    element.visit_mut(&mut |e| {
        let Some(old) = e.attr("metaid").map(str::to_owned) else {
            return;
        };
        set_core_attr(e, "metaid", Some(&format!("{prefix}{old}")));
        renamed.insert(old);
    });
    if let Some(ports) = element.child_mut(COMP_NS, "listOfPorts") {
        for port in ports.elements_mut() {
            if let Some(old) = comp_attr(port, "metaIdRef").filter(|old| renamed.contains(*old)) {
                let new = format!("{prefix}{old}");
                for attr in &mut port.attrs {
                    if attr.ns.as_deref() == Some(COMP_NS) && attr.name == "metaIdRef" {
                        attr.value.clone_from(&new);
                    }
                }
            }
        }
    }
}

/// Set or remove an attribute of SBML core. With a new `metaid` the `rdf:about` of the
/// annotation of the element follows, as the annotation describes the element by its metaid.
fn set_core_attr(element: &mut Element, name: &str, value: Option<&str>) {
    if name == "metaid"
        && let Some(new) = value
        && let Some(old) = element.attr("metaid")
        && old != new
    {
        let about = format!("#{old}");
        if let Some(annotation) = element.elements_mut().find(|c| c.name == "annotation") {
            rdf_about(annotation, &about, new);
        }
    }
    element.set_attr(None, name, value);
}

/// Rename `rdf:about="#old"` everywhere in an annotation.
fn rdf_about(element: &mut Element, about: &str, new: &str) {
    for attr in &mut element.attrs {
        if attr.ns.as_deref() == Some(RDF_NS) && attr.name == "about" && attr.value == about {
            attr.value = format!("#{new}");
        }
    }
    for child in element.elements_mut() {
        rdf_about(child, about, new);
    }
}

/// An SBML Level 3 document with the object model of the package `comp`.
#[derive(Debug, Clone)]
pub struct CompDocument {
    before: Vec<Node>,
    root: Element,
    after: Vec<Node>,
    /// The namespace of SBML core of the document.
    core: String,
    /// Whether the document is laid out with one line per element.
    indent: bool,
}

/// Lay out the text of an XML document, with `indent` spaces per level of nesting (2 is what
/// libSBML writes). Only whitespace changes, and only where it carries no meaning:
///
/// - An element which holds elements, comments or processing instructions and no text gets
///   one line per child, indented by its nesting. The whitespace between its children is
///   replaced; blank lines go.
/// - An empty element is written `<a/>`. An element which holds text only stays on one line
///   with its text as it is.
/// - The tokens `ci`, `cn` and `csymbol` of MathML are written as libSBML writes them, with
///   their text between single spaces: `<ci> x </ci>` and
///   `<cn type="e-notation"> 1 <sep/> 3 </cn>`. MathML ignores the whitespace around the text
///   of a token.
/// - Mixed content, which is text next to elements, is written as it is, with everything in
///   it.
/// - In XHTML, the content of notes and messages, an element is only laid out when all its
///   children are block elements such as `body`, `div`, `p`, `ul`, `li`, `table` and `tr`,
///   around which whitespace is not rendered. A paragraph with text or with inline elements
///   is written as it is, and so is the content of `pre`, `script`, `style` and `textarea`.
/// - An element with `xml:space="preserve"` is written as it is, with everything in it.
///
/// Elements, their order and their nesting, attributes and their order, namespace
/// declarations and prefixes, text, numbers and comments are kept: the math is not nested
/// again and no number is formatted. The XML declaration and the newline at the end are the
/// ones of [`CompDocument::to_xml`]. The result is a fixed point: laying it out again gives
/// the same text. The document needs not be one of SBML.
pub fn pretty_xml(xml: &str, indent: u8) -> Result<String> {
    let tree::Parsed {
        before,
        root,
        after,
    } = tree::parse(xml)?;
    Ok(tree::write_pretty(&before, &root, &after, indent))
}

impl CompDocument {
    /// A new document of SBML Level 3 with the package enabled and an empty model.
    pub fn new(version: u32) -> Result<Self> {
        if !matches!(version, 1 | 2) {
            return Err(Error::Unsupported(format!(
                "SBML Level 3 Version {version}; Version 1 and 2 are supported"
            )));
        }
        let core = format!("http://www.sbml.org/sbml/level3/version{version}/core");
        let mut root = Element::new(&core, None, "sbml");
        root.decls.push((None, core.clone()));
        root.set_attr(None, "level", Some("3"));
        root.set_attr(None, "version", Some(&version.to_string()));
        let model = root.sibling("model");
        root.insert(None, model, 0, true);
        let mut document = Self {
            before: Vec::new(),
            root,
            after: Vec::new(),
            core,
            indent: true,
        };
        document.enable_comp();
        Ok(document)
    }

    /// Read a document of SBML Level 3 Version 1 or 2, with or without the package.
    pub fn parse(xml: &str) -> Result<Self> {
        let tree::Parsed {
            before,
            root,
            after,
        } = tree::parse(xml)?;
        let core = match (root.attr("level"), root.attr("version")) {
            (Some("3"), Some(version @ ("1" | "2"))) => {
                format!("http://www.sbml.org/sbml/level3/version{version}/core")
            }
            _ => {
                return Err(Error::Unsupported(
                    "the object model of comp reads SBML Level 3 Version 1 and 2".into(),
                ));
            }
        };
        if !root.is(&core, "sbml") {
            return Err(Error::Invalid(format!(
                "the root element is no <sbml> of the namespace {core}"
            )));
        }
        let indent = root
            .children
            .iter()
            .any(|node| matches!(node, Node::Text(text) if text.contains('\n')));
        Ok(Self {
            before,
            root,
            after,
            core,
            indent,
        })
    }

    /// The text of the document.
    pub fn to_xml(&self) -> String {
        tree::write(&self.before, &self.root, &self.after)
    }

    /// The text of the document laid out, with `indent` spaces per level of nesting, see
    /// [`pretty_xml`]. The document itself keeps its whitespace.
    pub fn to_xml_pretty(&self, indent: u8) -> String {
        tree::write_pretty(&self.before, &self.root, &self.after, indent)
    }

    /// The flattened model as a document of SBML core, see [`crate::flatten`]. `sources` has
    /// the text of the documents of the external model definitions by their source.
    pub fn flatten(&self, sources: &HashMap<String, String>) -> Result<String> {
        crate::flatten(&self.to_xml(), sources)
    }

    /// The flattened model laid out, with `indent` spaces per level of nesting, see
    /// [`pretty_xml`].
    pub fn flatten_pretty(&self, sources: &HashMap<String, String>, indent: u8) -> Result<String> {
        pretty_xml(&self.flatten(sources)?, indent)
    }

    /// The version of SBML Level 3 of the document.
    pub fn version(&self) -> u32 {
        if self.core.ends_with("version1/core") {
            1
        } else {
            2
        }
    }

    // ---- packages ----

    /// The packages the document declares, in the order of the document.
    pub fn packages(&self) -> Vec<Package> {
        self.root
            .decls
            .iter()
            .filter_map(|(prefix, uri)| {
                let required = self.root.attr_ns(uri, "required")?;
                Some(Package {
                    prefix: prefix.clone()?,
                    uri: uri.clone(),
                    required: matches!(required, "true" | "1"),
                })
            })
            .collect()
    }

    /// Declare a package with its `required` attribute. A package which is declared keeps its
    /// prefix and gets the value of `required`.
    pub fn enable_package(&mut self, prefix: &str, uri: &str, required: bool) -> Result<()> {
        let declared = self
            .root
            .decls
            .iter()
            .find(|(p, u)| p.is_some() && u == uri)
            .and_then(|(p, _)| p.clone());
        let prefix = match declared {
            Some(prefix) => prefix,
            None => {
                if !valid_sid(prefix) {
                    return Err(request(format!("'{prefix}' is no prefix of a package")));
                }
                if self
                    .root
                    .decls
                    .iter()
                    .any(|(p, _)| p.as_deref() == Some(prefix))
                {
                    return Err(request(format!(
                        "the prefix '{prefix}' names another namespace of the document"
                    )));
                }
                self.root
                    .decls
                    .push((Some(prefix.to_owned()), uri.to_owned()));
                prefix.to_owned()
            }
        };
        self.root.set_attr(
            Some((uri, Some(&prefix))),
            "required",
            Some(if required { "true" } else { "false" }),
        );
        Ok(())
    }

    /// Whether the document declares the package `comp`.
    pub fn has_comp(&self) -> bool {
        self.root.decls.iter().any(|(_, uri)| uri == COMP_NS)
    }

    /// Declare the package `comp` and give the prefix of its namespace. Every edit which adds
    /// an element of the package does so.
    fn enable_comp(&mut self) -> String {
        let prefix = |root: &Element| {
            root.decls
                .iter()
                .find(|(prefix, uri)| prefix.is_some() && uri == COMP_NS)
                .and_then(|(prefix, _)| prefix.clone())
        };
        if let Some(prefix) = prefix(&self.root) {
            if self.root.attr_ns(COMP_NS, "required").is_none() {
                self.root
                    .set_attr(Some((COMP_NS, Some(&prefix))), "required", Some("true"));
            }
            return prefix;
        }
        let free = (0..)
            .map(|k| {
                if k == 0 {
                    "comp".to_owned()
                } else {
                    format!("comp{k}")
                }
            })
            .find(|p| !self.root.decls.iter().any(|(q, _)| q.as_ref() == Some(p)))
            .expect("an unused prefix");
        self.root.decls.push((Some(free.clone()), COMP_NS.into()));
        self.root
            .set_attr(Some((COMP_NS, Some(&free))), "required", Some("true"));
        free
    }

    /// Declare the packages and namespaces of a document whose elements are copied into this
    /// one, so that they are declared once on the root.
    fn adopt_namespaces(&mut self, source: &CompDocument) {
        for (prefix, uri) in &source.root.decls {
            if prefix.is_some() && !self.root.decls.iter().any(|(p, u)| p == prefix || u == uri) {
                self.root.decls.push((prefix.clone(), uri.clone()));
            }
        }
        // the `required` attribute of every package of the source
        for attr in &source.root.attrs {
            let Some(uri) = &attr.ns else { continue };
            if attr.name == "required" && self.root.attr_ns(uri, &attr.name).is_none() {
                self.root.attrs.push(attr.clone());
            }
        }
    }

    fn same_version(&self, source: &CompDocument) -> Result<()> {
        if self.core == source.core {
            Ok(())
        } else {
            Err(Error::Unsupported(format!(
                "the documents differ in their version of SBML Level 3 ({} and {}): convert one \
                 first",
                source.version(),
                self.version()
            )))
        }
    }

    // ---- models ----

    fn model(&self, model: ModelId) -> Result<&Element> {
        match model {
            ModelId::Main => self.root.child(&self.core, "model"),
            ModelId::Definition(id) => {
                self.root
                    .child(COMP_NS, "listOfModelDefinitions")
                    .and_then(|list| {
                        list.elements()
                            .find(|e| e.is(COMP_NS, "modelDefinition") && e.attr("id") == Some(id))
                    })
            }
        }
        .ok_or_else(|| request(format!("the document has no {}", Missing(model))))
    }

    fn model_mut(&mut self, model: ModelId) -> Result<&mut Element> {
        match model {
            ModelId::Main => self.root.child_mut(&self.core, "model"),
            ModelId::Definition(id) => self
                .root
                .child_mut(COMP_NS, "listOfModelDefinitions")
                .and_then(|list| {
                    list.elements_mut()
                        .find(|e| e.is(COMP_NS, "modelDefinition") && e.attr("id") == Some(id))
                }),
        }
        .ok_or_else(|| request(format!("the document has no {}", Missing(model))))
    }

    /// The ids of the model definitions, in the order of the document.
    pub fn model_definitions(&self) -> Vec<String> {
        self.root
            .child(COMP_NS, "listOfModelDefinitions")
            .into_iter()
            .flat_map(Element::elements)
            .filter(|e| e.is(COMP_NS, "modelDefinition"))
            .filter_map(|e| owned(e.attr("id")))
            .collect()
    }

    /// The external model definitions, in the order of the document.
    pub fn external_model_definitions(&self) -> Vec<ExternalModelDefinition> {
        self.root
            .child(COMP_NS, "listOfExternalModelDefinitions")
            .into_iter()
            .flat_map(Element::elements)
            .filter(|e| e.is(COMP_NS, "externalModelDefinition"))
            .map(read_external)
            .collect()
    }

    /// The model a `comp:modelRef` names: a model definition, or `None` in the option for an
    /// external model definition, whose document is not at hand.
    fn referenced(&self, id: &str) -> Option<Option<&Element>> {
        if let Ok(model) = self.model(ModelId::Definition(id)) {
            return Some(Some(model));
        }
        self.external_model_definitions()
            .iter()
            .any(|definition| definition.id == id)
            .then_some(None)
    }

    fn check_model_id(&self, id: &str) -> Result<()> {
        check_sid("a model", id)?;
        let main = self
            .model(ModelId::Main)
            .ok()
            .and_then(|model| model.attr("id"));
        if main == Some(id) || self.referenced(id).is_some() {
            return Err(request(format!(
                "the document has a model with the id '{id}'"
            )));
        }
        Ok(())
    }

    /// The meta ids of the document.
    fn meta_ids(&self) -> HashSet<&str> {
        let mut ids = HashSet::new();
        self.root.visit(&mut |e| {
            if let Some(id) = e.attr("metaid") {
                ids.insert(id);
            }
        });
        ids
    }

    fn check_meta_id(&self, id: &str) -> Result<()> {
        if !valid_meta_id(id) {
            return Err(request(format!("'{id}' is no valid metaid")));
        }
        if self.meta_ids().contains(id) {
            return Err(request(format!(
                "the document has an element with the metaid '{id}'"
            )));
        }
        Ok(())
    }

    /// The list of the root with this name, which is created after the model.
    fn root_list(&mut self, name: &str) -> &mut Element {
        let prefix = self.enable_comp();
        let position = match self.root.position(|e| e.is(COMP_NS, name)) {
            Some(position) => position,
            None => {
                let before = (name == "listOfModelDefinitions")
                    .then(|| {
                        self.root
                            .position(|e| e.is(COMP_NS, "listOfExternalModelDefinitions"))
                    })
                    .flatten();
                let list = Writer(&prefix).element(name);
                self.root.insert(before, list, 0, self.indent);
                self.root
                    .position(|e| e.is(COMP_NS, name))
                    .expect("the list which was added")
            }
        };
        self.root.at_mut(position)
    }

    fn remove_root_item(&mut self, list: &str, item: &str, id: &str) -> Result<Element> {
        let missing = || request(format!("the document has no {item} '{id}'"));
        let list_position = self
            .root
            .position(|e| e.is(COMP_NS, list))
            .ok_or_else(missing)?;
        let list = self.root.at_mut(list_position);
        let position = list
            .position(|e| e.is(COMP_NS, item) && comp_sbase(e, "id") == Some(id))
            .ok_or_else(missing)?;
        let removed = list.remove(position);
        if list.elements().next().is_none() {
            self.root.remove(list_position);
        }
        Ok(removed)
    }

    /// Add a model of another document as a model definition with the id `id`. The model
    /// keeps everything it has, its submodels and ports included; the model definitions its
    /// submodels name are not copied with it. With `meta_id_prefix` every metaid of the model
    /// gets the prefix (see [`CompDocument::prefix_meta_ids`]), which keeps the meta ids of
    /// the document unique when a model is added more than once.
    pub fn add_model_definition(
        &mut self,
        source: &CompDocument,
        source_model: ModelId,
        id: &str,
        meta_id_prefix: Option<&str>,
    ) -> Result<()> {
        self.same_version(source)?;
        self.check_model_id(id)?;
        let mut definition = source.model(source_model)?.clone();
        if let Some(prefix) = meta_id_prefix {
            prefix_meta_ids(&mut definition, prefix);
        }
        let taken = self.meta_ids();
        let mut collision = None;
        let mut seen = HashSet::new();
        definition.visit(&mut |e| {
            if let Some(meta_id) = e.attr("metaid")
                && (taken.contains(meta_id) || !seen.insert(meta_id))
            {
                collision.get_or_insert(meta_id);
            }
        });
        if let Some(meta_id) = collision {
            return Err(request(format!(
                "the document has an element with the metaid '{meta_id}' of the model: add the \
                 model with a prefix of its meta ids"
            )));
        }
        let prefix = self.enable_comp();
        definition.ns = Some(COMP_NS.into());
        definition.prefix = Some(prefix);
        definition.name = "modelDefinition".into();
        definition.set_attr(None, "id", Some(id));
        if self.indent {
            definition.layout(2);
        }
        self.adopt_namespaces(source);
        let indent = self.indent;
        self.root_list("listOfModelDefinitions")
            .insert(None, definition, 1, indent);
        Ok(())
    }

    /// Remove a model definition. The submodels which name it are left as they are.
    pub fn remove_model_definition(&mut self, id: &str) -> Result<()> {
        self.remove_root_item("listOfModelDefinitions", "modelDefinition", id)
            .map(drop)
    }

    /// Add an external model definition.
    pub fn add_external_model_definition(
        &mut self,
        definition: &ExternalModelDefinition,
    ) -> Result<()> {
        self.check_model_id(&definition.id)?;
        if definition.source.is_empty() {
            return Err(request("an external model definition needs a source"));
        }
        let element = Writer(&self.enable_comp()).external(definition);
        let indent = self.indent;
        self.root_list("listOfExternalModelDefinitions")
            .insert(None, element, 1, indent);
        Ok(())
    }

    /// Remove an external model definition. The submodels which name it are left as they are.
    pub fn remove_external_model_definition(
        &mut self,
        id: &str,
    ) -> Result<ExternalModelDefinition> {
        self.remove_root_item(
            "listOfExternalModelDefinitions",
            "externalModelDefinition",
            id,
        )
        .map(|element| read_external(&element))
    }

    /// An attribute of SBML core of a model, such as `id`, `name`, `metaid`, `substanceUnits`
    /// or `conversionFactor`.
    pub fn model_attribute(&self, model: ModelId, name: &str) -> Result<Option<String>> {
        Ok(owned(self.model(model)?.attr(name)))
    }

    /// Set an attribute of SBML core of a model, or remove it with `None`. A new id is not
    /// written into the submodels which name the model.
    pub fn set_model_attribute(
        &mut self,
        model: ModelId,
        name: &str,
        value: Option<&str>,
    ) -> Result<()> {
        let current = self.model(model)?.attr(name);
        if let Some(value) = value.filter(|value| current != Some(*value)) {
            match name {
                "id" => self.check_model_id(value)?,
                "metaid" => self.check_meta_id(value)?,
                _ => {}
            }
        }
        if value.is_none() && name == "id" && matches!(model, ModelId::Definition(_)) {
            return Err(request("a model definition needs an id"));
        }
        check_attribute(name)?;
        set_core_attr(self.model_mut(model)?, name, value);
        Ok(())
    }

    /// Give every metaid of a model a prefix: of the model and of the elements in it, with
    /// the `rdf:about` of their annotations and the `comp:metaIdRef` of the ports of the
    /// model. References from other models to the meta ids are not renamed.
    pub fn prefix_meta_ids(&mut self, model: ModelId, prefix: &str) -> Result<()> {
        let mut renamed = self.model(model)?.clone();
        prefix_meta_ids(&mut renamed, prefix);
        let mut own = HashSet::new();
        self.model(model)?.visit(&mut |e| {
            if let Some(id) = e.attr("metaid") {
                own.insert(id);
            }
        });
        let taken = self.meta_ids();
        let mut problem = None;
        renamed.visit(&mut |e| {
            if let Some(id) = e.attr("metaid") {
                if !valid_meta_id(id) {
                    problem.get_or_insert(format!("'{id}' is no valid metaid"));
                } else if taken.contains(id) && !own.contains(id) {
                    problem.get_or_insert(format!(
                        "the document has an element with the metaid '{id}'"
                    ));
                }
            }
        });
        if let Some(problem) = problem {
            return Err(request(problem));
        }
        *self.model_mut(model)? = renamed;
        Ok(())
    }

    // ---- elements of SBML core ----

    fn path(&self, model: ModelId, target: Target) -> Result<Vec<usize>> {
        let mut path = Vec::new();
        if search(self.model(model)?, target, false, &mut path) {
            Ok(path)
        } else {
            Err(request(format!("{model} has no {target}")))
        }
    }

    /// The elements of the lists of a model, in the order of the document: unit definitions,
    /// compartments, species, parameters, rules and so on.
    pub fn elements(&self, model: ModelId) -> Result<Vec<ModelElement>> {
        Ok(self
            .model(model)?
            .elements()
            .filter(|list| rank(&self.core, list) < 12 && list.name.starts_with("listOf"))
            .flat_map(Element::elements)
            .filter(|e| !skipped(e))
            .map(read_element)
            .collect())
    }

    /// An element of a model, or `None` when the model has none which the target names.
    pub fn element(&self, model: ModelId, target: Target) -> Result<Option<ModelElement>> {
        let model_element = self.model(model)?;
        let mut path = Vec::new();
        Ok(search(model_element, target, false, &mut path)
            .then(|| read_element(walk(model_element, &path))))
    }

    /// An attribute of SBML core of an element, such as `compartment` of a species.
    pub fn attribute(&self, model: ModelId, target: Target, name: &str) -> Result<Option<String>> {
        let path = self.path(model, target)?;
        Ok(owned(walk(self.model(model)?, &path).attr(name)))
    }

    /// Set an attribute of SBML core of an element, or remove it with `None`. A new `id` must
    /// be free in the model and a new `metaid` in the document. The annotation of the element
    /// follows its metaid; what else refers to the old id or metaid is not renamed.
    pub fn set_attribute(
        &mut self,
        model: ModelId,
        target: Target,
        name: &str,
        value: Option<&str>,
    ) -> Result<()> {
        check_attribute(name)?;
        let path = self.path(model, target)?;
        let model_element = self.model(model)?;
        let element = walk(model_element, &path);
        if let Some(value) = value.filter(|value| element.attr(name) != Some(*value)) {
            match name {
                "id" => {
                    let index = Index::of(model_element);
                    let (what, taken) = if element.name == "unitDefinition" {
                        ("a unit definition", index.units.contains(value))
                    } else {
                        ("an element", index.ids.contains(value))
                    };
                    check_sid(what, value)?;
                    if taken {
                        return Err(request(format!("{model} has {what} with the id '{value}'")));
                    }
                }
                "metaid" => self.check_meta_id(value)?,
                _ => {}
            }
        }
        set_core_attr(walk_mut(self.model_mut(model)?, &path), name, value);
        Ok(())
    }

    /// A new element of SBML core in the namespace and with the prefix of the root.
    fn core_element(&self, name: &str) -> Element {
        self.root.sibling(name)
    }

    /// The list of a model with this name, which is created at its place in the model.
    fn model_list(&mut self, model: ModelId, list: Element) -> Result<&mut Element> {
        let indent = self.indent;
        let core = self.core.clone();
        let model_element = self.model_mut(model)?;
        let same = |e: &Element| e.ns == list.ns && e.name == list.name;
        let position = match model_element.position(same) {
            Some(position) => position,
            None => {
                let own = rank(&core, &list);
                let before = model_element.position(|e| rank(&core, e) > own);
                let (ns, name) = (list.ns.clone(), list.name.clone());
                model_element.insert(before, list, model.depth(), indent);
                model_element
                    .position(|e| e.ns == ns && e.name == name)
                    .expect("the list which was added")
            }
        };
        Ok(model_element.at_mut(position))
    }

    fn add_to_list(&mut self, model: ModelId, list: Element, mut element: Element) -> Result<()> {
        let indent = self.indent;
        if indent {
            element.layout(model.depth() + 2);
        }
        self.model_list(model, list)?
            .insert(None, element, model.depth() + 1, indent);
        Ok(())
    }

    /// Add a minimal element to a model: a `compartment`, a `species`, a `parameter`, a
    /// `reaction` or a `functionDefinition` with the id `id`, the attributes `attributes` and
    /// the attributes SBML requires at the value which says the least (`constant="true"` of a
    /// compartment and a parameter, `reversible="false"` of a reaction, and so on). A species
    /// needs its `compartment` among the attributes. Such an element is the placeholder which
    /// an element of a submodel replaces ([`CompDocument::set_replaced_by`]).
    pub fn add_element(
        &mut self,
        model: ModelId,
        kind: &str,
        id: &str,
        attributes: &[(&str, &str)],
    ) -> Result<()> {
        let defaults: &[(&str, &str)] = match kind {
            "compartment" | "parameter" => &[("constant", "true")],
            "species" => &[
                ("hasOnlySubstanceUnits", "false"),
                ("boundaryCondition", "false"),
                ("constant", "false"),
            ],
            "reaction" if self.version() == 1 => &[("reversible", "false"), ("fast", "false")],
            "reaction" => &[("reversible", "false")],
            "functionDefinition" => &[],
            _ => {
                return Err(Error::Unsupported(format!(
                    "a minimal <{kind}>: compartment, species, parameter, reaction and \
                     functionDefinition are supported"
                )));
            }
        };
        check_sid("an element", id)?;
        if Index::of(self.model(model)?).ids.contains(id) {
            return Err(request(format!(
                "{model} has an element with the id '{id}'"
            )));
        }
        let mut element = self.core_element(kind);
        element.set_attr(None, "id", Some(id));
        for (name, value) in attributes {
            check_attribute(name)?;
            match *name {
                "id" => return Err(request("the id is given as the id of the element")),
                "metaid" => self.check_meta_id(value)?,
                _ => {}
            }
            element.set_attr(None, name, Some(value));
        }
        for (name, value) in defaults {
            if element.attr(name).is_none() {
                element.set_attr(None, name, Some(value));
            }
        }
        if kind == "species" && element.attr("compartment").is_none() {
            return Err(request("a species needs the attribute 'compartment'"));
        }
        if kind == "functionDefinition" && self.version() == 1 {
            // Version 1 requires the math of a function definition
            let mut math = Element::new(MATHML_NS, None, "math");
            math.decls.push((None, MATHML_NS.into()));
            let mut lambda = math.sibling("lambda");
            child_push(&mut lambda, math.sibling("notanumber"));
            child_push(&mut math, lambda);
            child_push(&mut element, math);
        }
        let list = self.core_element(list_of(kind).expect("a kind with a list"));
        self.add_to_list(model, list, element)
    }

    /// Copy an element of a list of a model into the same list of another model: a
    /// compartment, a species, a parameter, a unit definition, a rule and so on, with all it
    /// has. `source` is the document of the model `source_model`, this document with `None`.
    /// The copy gets the id `id` and the metaid `meta_id` where they are given, and its
    /// annotation follows the metaid. It does not
    /// keep the `comp:replacedElement`s and the `comp:replacedBy` of the element, which name
    /// submodels of the model it is from. What the copy refers to, such as the compartment
    /// of a species, is not copied with it: set it with [`CompDocument::set_attribute`].
    pub fn copy_element(
        &mut self,
        source: Option<&CompDocument>,
        source_model: ModelId,
        target: Target,
        model: ModelId,
        id: Option<&str>,
        meta_id: Option<&str>,
    ) -> Result<()> {
        if let Some(source) = source {
            self.same_version(source)?;
        }
        let (list, mut element) = {
            let source = source.unwrap_or(self);
            let path = source.path(source_model, target)?;
            let model_element = source.model(source_model)?;
            let list = walk(model_element, &path[..path.len() - 1]);
            if path.len() != 2 || rank(&source.core, list) >= 12 {
                return Err(Error::Unsupported(format!(
                    "the {target} is no element of a list of the model, which is what can be \
                     copied"
                )));
            }
            (list.sibling(&list.name), walk(model_element, &path).clone())
        };
        element.children.retain(|node| {
            !matches!(node, Node::Element(e) if e.is(COMP_NS, "listOfReplacedElements")
                || e.is(COMP_NS, "replacedBy"))
        });
        if let Some(id) = id {
            element.set_attr(None, "id", Some(id));
        }
        if let Some(meta_id) = meta_id {
            set_core_attr(&mut element, "metaid", Some(meta_id));
        }
        self.check_copy(model, &element)?;
        if let Some(source) = source {
            self.adopt_namespaces(source);
        }
        self.add_to_list(model, list, element)
    }

    /// Whether an element can be added to a model: its id is free in the model and its meta
    /// ids are free in the document.
    fn check_copy(&self, model: ModelId, element: &Element) -> Result<()> {
        let index = Index::of(self.model(model)?);
        if let Some(id) = element.attr("id") {
            let (what, taken) = if element.name == "unitDefinition" {
                ("a unit definition", index.units.contains(id))
            } else {
                ("an element", index.ids.contains(id))
            };
            check_sid(what, id)?;
            if taken {
                return Err(request(format!("{model} has {what} with the id '{id}'")));
            }
        }
        let taken = self.meta_ids();
        let mut problem = None;
        element.visit(&mut |e| {
            if let Some(id) = e.attr("metaid") {
                if !valid_meta_id(id) {
                    problem.get_or_insert(format!("'{id}' is no valid metaid"));
                } else if taken.contains(id) {
                    problem.get_or_insert(format!(
                        "the document has an element with the metaid '{id}': give the copy a \
                         metaid of its own"
                    ));
                }
            }
        });
        problem.map_or(Ok(()), |problem| Err(request(problem)))
    }

    /// Copy the unit definitions of a model which the model `model` does not have by their id,
    /// and give the ids of the copies. `source` is the document of the model `source_model`,
    /// this document with `None`. With `meta_id_prefix` the meta ids of the copies get the
    /// prefix.
    pub fn copy_unit_definitions(
        &mut self,
        source: Option<&CompDocument>,
        source_model: ModelId,
        model: ModelId,
        meta_id_prefix: Option<&str>,
    ) -> Result<Vec<String>> {
        if let Some(source) = source {
            self.same_version(source)?;
        }
        let (list, definitions) = {
            let source = source.unwrap_or(self);
            let index = Index::of(self.model(model)?);
            let Some(list) = source
                .model(source_model)?
                .child(&source.core, "listOfUnitDefinitions")
            else {
                return Ok(Vec::new());
            };
            let mut seen = HashSet::new();
            let definitions: Vec<Element> = list
                .elements()
                .filter(|e| {
                    e.name == "unitDefinition"
                        && e.attr("id")
                            .is_some_and(|id| !index.units.contains(id) && seen.insert(id))
                })
                .cloned()
                .collect();
            (list.sibling(&list.name), definitions)
        };
        let mut copied = Vec::new();
        let mut taken: HashSet<String> = self.meta_ids().into_iter().map(str::to_owned).collect();
        let mut elements = Vec::new();
        for mut definition in definitions {
            if let Some(prefix) = meta_id_prefix {
                prefix_meta_ids(&mut definition, prefix);
            }
            let mut problem = None;
            definition.visit(&mut |e| {
                if let Some(id) = e.attr("metaid")
                    && !taken.insert(id.to_owned())
                {
                    problem.get_or_insert(format!(
                        "the document has an element with the metaid '{id}' of a unit \
                         definition: copy the unit definitions with a prefix of their meta ids"
                    ));
                }
            });
            if let Some(problem) = problem {
                return Err(request(problem));
            }
            copied.push(definition.attr("id").unwrap_or_default().to_owned());
            elements.push(definition);
        }
        if let Some(source) = source {
            self.adopt_namespaces(source);
        }
        for element in elements {
            self.add_to_list(model, list.clone(), element)?;
        }
        Ok(copied)
    }

    /// Remove an element of a model, and its list when it was the last element of it. What
    /// refers to the element is left as it is: its rules, the ports which name it and so on.
    pub fn remove_element(&mut self, model: ModelId, target: Target) -> Result<()> {
        let path = self.path(model, target)?;
        let (&last, parents) = path.split_last().expect("a path to an element");
        let model_element = self.model_mut(model)?;
        let parent = walk_mut(model_element, parents);
        parent.remove(last);
        if let Some((&list, parents)) = parents.split_last()
            && parent.name.starts_with("listOf")
            && parent.elements().next().is_none()
        {
            walk_mut(model_element, parents).remove(list);
        }
        Ok(())
    }

    // ---- references ----

    /// Whether a reference names an element of a model, and through `comp:sBaseRef` an
    /// element of its submodels.
    fn resolve(
        &self,
        model: &Element,
        reference: &SBaseRef,
        depth: usize,
    ) -> std::result::Result<(), String> {
        if depth > MAX_REF_DEPTH {
            return Err(format!(
                "a reference is nested deeper than {MAX_REF_DEPTH} submodels"
            ));
        }
        let index = Index::of(model);
        let [(kind, value)] = reference.references()[..] else {
            return Err(format!(
                "a reference names its element by exactly one of portRef, idRef, unitRef and \
                 metaIdRef, it has {}",
                reference.references().len()
            ));
        };
        let found = match kind {
            "portRef" => index.ports.contains_key(value),
            "idRef" => index.ids.contains(value),
            "unitRef" => index.units.contains(value),
            _ => index.meta_ids.contains(value),
        };
        let what = match kind {
            "portRef" => "port",
            "idRef" => "element with the id",
            "unitRef" => "unit definition",
            _ => "element with the metaid",
        };
        let name = model.attr("id").unwrap_or_default();
        if !found {
            return Err(format!("the model '{name}' has no {what} '{value}'"));
        }
        let Some(inner) = &reference.sbase_ref else {
            return Ok(());
        };
        let Some(submodel) = index.submodel(reference) else {
            return Err(format!(
                "the {what} '{value}' of the model '{name}' is no submodel, which a nested \
                 reference needs"
            ));
        };
        let model_ref = comp_attr(submodel, "modelRef").unwrap_or_default();
        match self.referenced(model_ref) {
            Some(Some(model)) => self.resolve(model, inner, depth + 1),
            Some(None) => Ok(()),
            None => Err(format!("the document has no model '{model_ref}'")),
        }
    }

    /// Whether a reference names an element of the model of a submodel of `model`.
    fn resolve_in_submodel(
        &self,
        model: &Element,
        submodel: &str,
        reference: &SBaseRef,
    ) -> std::result::Result<(), String> {
        let index = Index::of(model);
        let Some(submodel_element) = index.submodels.get(submodel) else {
            return Err(format!(
                "the model '{}' has no submodel '{submodel}'",
                model.attr("id").unwrap_or_default()
            ));
        };
        let model_ref = comp_attr(submodel_element, "modelRef").unwrap_or_default();
        match self.referenced(model_ref) {
            Some(Some(model)) => self.resolve(model, reference, 0),
            Some(None) => Ok(()),
            None => Err(format!("the document has no model '{model_ref}'")),
        }
    }

    fn check_parameter(&self, model: ModelId, what: &str, id: Option<&str>) -> Result<()> {
        let model_element = self.model(model)?;
        match id {
            Some(id)
                if !model_element
                    .child(&self.core, "listOfParameters")
                    .into_iter()
                    .flat_map(Element::elements)
                    .any(|p| p.attr("id") == Some(id)) =>
            {
                Err(request(format!(
                    "{model} has no parameter '{id}' for the {what}"
                )))
            }
            _ => Ok(()),
        }
    }

    // ---- ports ----

    /// The ports of a model, in the order of the document.
    pub fn ports(&self, model: ModelId) -> Result<Vec<Port>> {
        Ok(self
            .model(model)?
            .child(COMP_NS, "listOfPorts")
            .into_iter()
            .flat_map(Element::elements)
            .filter(|e| e.is(COMP_NS, "port"))
            .map(read_port)
            .collect())
    }

    /// Add a port to a model. The id of the port must be free among the ports of the model
    /// and the element it names must exist.
    pub fn add_port(&mut self, model: ModelId, port: &Port) -> Result<()> {
        check_sid("a port", &port.id)?;
        let model_element = self.model(model)?;
        if Index::of(model_element)
            .ports
            .contains_key(port.id.as_str())
        {
            return Err(request(format!("{model} has a port '{}'", port.id)));
        }
        if port.reference.port_ref.is_some() {
            return Err(request(format!(
                "the port '{}' names another port: a port names an element by idRef, unitRef \
                 or metaIdRef",
                port.id
            )));
        }
        self.resolve(model_element, &port.reference, 0)
            .map_err(|problem| request(format!("the port '{}': {problem}", port.id)))?;
        if let Some(other) = self
            .ports(model)?
            .into_iter()
            .find(|other| other.reference == port.reference)
        {
            return Err(request(format!(
                "the port '{}' names the same element as the port '{}'",
                other.id, port.id
            )));
        }
        if let Some(meta_id) = &port.meta_id {
            self.check_meta_id(meta_id)?;
        }
        let writer = Writer(&self.enable_comp());
        let (list, element) = (writer.element("listOfPorts"), writer.port(port));
        self.add_to_list(model, list, element)
    }

    /// Remove a port of a model and give it back. What refers to the port is left as it is.
    pub fn remove_port(&mut self, model: ModelId, id: &str) -> Result<Port> {
        self.remove_comp_item(model, "listOfPorts", "port", id)
            .map(|element| read_port(&element))
    }

    fn remove_comp_item(
        &mut self,
        model: ModelId,
        list: &str,
        item: &str,
        id: &str,
    ) -> Result<Element> {
        let missing = || request(format!("{model} has no {item} '{id}'"));
        let model_element = self.model_mut(model)?;
        let list_position = model_element
            .position(|e| e.is(COMP_NS, list))
            .ok_or_else(missing)?;
        let list = model_element.at_mut(list_position);
        let position = list
            .position(|e| e.is(COMP_NS, item) && comp_sbase(e, "id") == Some(id))
            .ok_or_else(missing)?;
        let removed = list.remove(position);
        if list.elements().next().is_none() {
            model_element.remove(list_position);
        }
        Ok(removed)
    }

    // ---- submodels ----

    /// The submodels of a model with their deletions, in the order of the document.
    pub fn submodels(&self, model: ModelId) -> Result<Vec<Submodel>> {
        Ok(self
            .model(model)?
            .child(COMP_NS, "listOfSubmodels")
            .into_iter()
            .flat_map(Element::elements)
            .filter(|e| e.is(COMP_NS, "submodel"))
            .map(read_submodel)
            .collect())
    }

    fn check_deletion(
        &self,
        model: ModelId,
        model_ref: &str,
        deletion: &Deletion,
        taken: &mut HashSet<String>,
    ) -> Result<()> {
        if let Some(id) = &deletion.id {
            check_sid("a deletion", id)?;
            if !taken.insert(id.clone()) {
                return Err(request(format!(
                    "{model} has an element with the id '{id}'"
                )));
            }
        }
        if let Some(Some(definition)) = self.referenced(model_ref) {
            self.resolve(definition, &deletion.reference, 0)
                .map_err(|problem| request(format!("a deletion: {problem}")))?;
        } else if deletion.reference.references().len() != 1 {
            return Err(request(
                "a deletion names its element by exactly one of portRef, idRef, unitRef and \
                 metaIdRef",
            ));
        }
        Ok(())
    }

    /// Add a submodel with its deletions to a model. Its id must be free in the model, the
    /// model it instantiates must be a model definition or an external model definition of
    /// the document, and its deletions must name elements of that model.
    pub fn add_submodel(&mut self, model: ModelId, submodel: &Submodel) -> Result<()> {
        check_sid("a submodel", &submodel.id)?;
        let model_element = self.model(model)?;
        let mut taken: HashSet<String> = Index::of(model_element)
            .ids
            .iter()
            .map(|id| (*id).to_owned())
            .collect();
        if !taken.insert(submodel.id.clone()) {
            return Err(request(format!(
                "{model} has an element with the id '{}'",
                submodel.id
            )));
        }
        if self.referenced(&submodel.model_ref).is_none() {
            return Err(request(format!(
                "the document has no model definition '{}' for the submodel '{}'",
                submodel.model_ref, submodel.id
            )));
        }
        if model == ModelId::Definition(&submodel.model_ref) {
            return Err(request(format!(
                "the submodel '{}' instantiates the model which contains it",
                submodel.id
            )));
        }
        self.check_parameter(
            model,
            "time conversion factor",
            submodel.time_conversion_factor.as_deref(),
        )?;
        self.check_parameter(
            model,
            "extent conversion factor",
            submodel.extent_conversion_factor.as_deref(),
        )?;
        for deletion in &submodel.deletions {
            self.check_deletion(model, &submodel.model_ref, deletion, &mut taken)?;
        }
        let mut meta_ids = HashSet::new();
        for meta_id in submodel
            .meta_id
            .iter()
            .chain(submodel.deletions.iter().filter_map(|d| d.meta_id.as_ref()))
        {
            self.check_meta_id(meta_id)?;
            if !meta_ids.insert(meta_id) {
                return Err(request(format!("the metaid '{meta_id}' is given twice")));
            }
        }
        let writer = Writer(&self.enable_comp());
        let (list, element) = (writer.element("listOfSubmodels"), writer.submodel(submodel));
        self.add_to_list(model, list, element)
    }

    /// Remove a submodel of a model and give it back. The replacements which name the
    /// submodel are left as they are.
    pub fn remove_submodel(&mut self, model: ModelId, id: &str) -> Result<Submodel> {
        self.remove_comp_item(model, "listOfSubmodels", "submodel", id)
            .map(|element| read_submodel(&element))
    }

    fn submodel_position(&self, model: ModelId, id: &str) -> Result<(usize, usize)> {
        let model_element = self.model(model)?;
        model_element
            .position(|e| e.is(COMP_NS, "listOfSubmodels"))
            .and_then(|list| {
                let position = model_element
                    .at(list)
                    .position(|e| e.is(COMP_NS, "submodel") && comp_sbase(e, "id") == Some(id))?;
                Some((list, position))
            })
            .ok_or_else(|| request(format!("{model} has no submodel '{id}'")))
    }

    /// Add a deletion to a submodel of a model. It must name an element of the model the
    /// submodel instantiates.
    pub fn add_deletion(
        &mut self,
        model: ModelId,
        submodel: &str,
        deletion: &Deletion,
    ) -> Result<()> {
        let (list, position) = self.submodel_position(model, submodel)?;
        let model_element = self.model(model)?;
        let model_ref = comp_attr(model_element.at(list).at(position), "modelRef")
            .unwrap_or_default()
            .to_owned();
        let mut taken = Index::of(model_element)
            .ids
            .iter()
            .map(|id| (*id).to_owned())
            .collect();
        self.check_deletion(model, &model_ref, deletion, &mut taken)?;
        if let Some(meta_id) = &deletion.meta_id {
            self.check_meta_id(meta_id)?;
        }
        let writer = Writer(&self.enable_comp());
        let mut element = writer.deletion(deletion);
        let indent = self.indent;
        let depth = model.depth() + 2;
        let submodel = self.model_mut(model)?.at_mut(list).at_mut(position);
        let deletions = match submodel.position(|e| e.is(COMP_NS, "listOfDeletions")) {
            Some(deletions) => deletions,
            None => {
                submodel.insert(None, writer.element("listOfDeletions"), depth, indent);
                submodel
                    .position(|e| e.is(COMP_NS, "listOfDeletions"))
                    .expect("the list which was added")
            }
        };
        if indent {
            element.layout(depth + 2);
        }
        submodel
            .at_mut(deletions)
            .insert(None, element, depth + 1, indent);
        Ok(())
    }

    /// Remove the deletion at `index` among the deletions of a submodel and give it back.
    pub fn remove_deletion(
        &mut self,
        model: ModelId,
        submodel: &str,
        index: usize,
    ) -> Result<Deletion> {
        let (list, position) = self.submodel_position(model, submodel)?;
        let element = self.model_mut(model)?.at_mut(list).at_mut(position);
        remove_nth(element, "listOfDeletions", "deletion", index)
            .map(|element| read_deletion(&element))
            .ok_or_else(|| {
                request(format!(
                    "the submodel '{submodel}' has no deletion at {index}"
                ))
            })
    }

    // ---- replacements ----

    /// The elements of submodels which an element of a model replaces, in the order of the
    /// document.
    pub fn replaced_elements(
        &self,
        model: ModelId,
        target: Target,
    ) -> Result<Vec<ReplacedElement>> {
        let path = self.path(model, target)?;
        Ok(walk(self.model(model)?, &path)
            .child(COMP_NS, "listOfReplacedElements")
            .into_iter()
            .flat_map(Element::elements)
            .filter(|e| e.is(COMP_NS, "replacedElement"))
            .map(read_replaced_element)
            .collect())
    }

    /// Check a replacement of an element of a submodel by `holder`, or with `by` of `holder`
    /// by an element of a submodel: the reference resolves and the classes fit.
    fn check_replacement(
        &self,
        model: ModelId,
        holder: &[usize],
        submodel: &str,
        reference: &SBaseRef,
        by: bool,
    ) -> Result<()> {
        let model_element = self.model(model)?;
        self.resolve_in_submodel(model_element, submodel, reference)
            .and_then(|()| {
                self.check_class(
                    model_element,
                    walk(model_element, holder),
                    submodel,
                    reference,
                    by,
                )
            })
            .map_err(|problem| request(format!("a replacement: {problem}")))
    }

    /// The element a reference names in a model, through its ports and its submodels; `None`
    /// for a reference which does not resolve or leads into an external model definition.
    fn named<'a>(
        &'a self,
        model: &'a Element,
        reference: &SBaseRef,
        depth: usize,
    ) -> Option<&'a Element> {
        if depth > MAX_REF_DEPTH {
            return None;
        }
        if let Some(inner) = &reference.sbase_ref {
            let submodel = Index::of(model).submodel(reference)?;
            let next = self.referenced(comp_attr(submodel, "modelRef")?)??;
            return self.named(next, inner, depth + 1);
        }
        if let Some(port) = &reference.port_ref {
            let port = *Index::of(model).ports.get(port.as_str())?;
            let reference = read_ref(port);
            return reference
                .port_ref
                .is_none()
                .then(|| self.named(model, &reference, depth + 1))?;
        }
        let target = match (
            &reference.id_ref,
            &reference.unit_ref,
            &reference.meta_id_ref,
        ) {
            (Some(id), _, _) => {
                if let Some(submodel) = Index::of(model).submodels.get(id.as_str()) {
                    return Some(submodel);
                }
                Target::Id(id)
            }
            (_, Some(id), _) => Target::UnitDefinition(id),
            (_, _, Some(id)) => {
                if model.attr("metaid") == Some(id) {
                    return Some(model);
                }
                Target::MetaId(id)
            }
            _ => return None,
        };
        let mut path = Vec::new();
        search(model, target, false, &mut path).then(|| walk(model, &path))
    }

    /// The rule 21201 of the package, as libSBML checks it: a replacement is of the class of
    /// the element it replaces, where a parameter and a local parameter are one class, and a
    /// parameter is also replaced by what has a value of its own, a compartment, a species, a
    /// reaction or a species reference.
    fn check_class<'a>(
        &'a self,
        model: &'a Element,
        holder: &'a Element,
        submodel: &str,
        reference: &SBaseRef,
        by: bool,
    ) -> std::result::Result<(), String> {
        let named = Index::of(model)
            .submodels
            .get(submodel)
            .and_then(|submodel| comp_attr(submodel, "modelRef"))
            .and_then(|model_ref| self.referenced(model_ref).flatten())
            .and_then(|definition| self.named(definition, reference, 0));
        let Some(named) = named else {
            return Ok(());
        };
        let (replacing, replaced) = if by { (named, holder) } else { (holder, named) };
        let core = Some(self.core.as_str());
        // a parameter and a local parameter are one class
        let local =
            |element: &Element| element.name == "localParameter" && element.ns.as_deref() == core;
        let class = |element: &'a Element| {
            if local(element) {
                "parameter"
            } else {
                &element.name
            }
        };
        let same = class(replacing) == class(replaced) && replacing.ns == replaced.ns;
        let valued = replaced.ns.as_deref() == core
            && replaced.name == "parameter"
            && replacing.ns.as_deref() == core
            && matches!(
                replacing.name.as_str(),
                "compartment" | "species" | "reaction" | "speciesReference"
            );
        if same || valued {
            return Ok(());
        }
        let id = |element: &Element| {
            element
                .attr("id")
                .or_else(|| element.attr("metaid"))
                .unwrap_or_default()
                .to_owned()
        };
        Err(format!(
            "the {} '{}' cannot replace the {} '{}' of the submodel '{submodel}': a replacement \
             is of the class of the element it replaces, or a compartment, a species, a reaction \
             or a species reference for a parameter",
            replacing.name,
            id(replacing),
            replaced.name,
            id(replaced)
        ))
    }

    /// Let an element of a model replace an element of one of its submodels. The submodel
    /// must exist and the reference must name an element of its model, or the replacement a
    /// deletion of the submodel.
    pub fn add_replaced_element(
        &mut self,
        model: ModelId,
        target: Target,
        replaced: &ReplacedElement,
    ) -> Result<()> {
        let path = self.path(model, target)?;
        match &replaced.deletion {
            Some(deletion) => {
                if !replaced.reference.references().is_empty() {
                    return Err(request(
                        "a replaced element names a deletion or an element, not both",
                    ));
                }
                let submodels = self.submodels(model)?;
                let submodel = submodels
                    .iter()
                    .find(|s| s.id == replaced.submodel_ref)
                    .ok_or_else(|| {
                        request(format!(
                            "{model} has no submodel '{}'",
                            replaced.submodel_ref
                        ))
                    })?;
                if !submodel
                    .deletions
                    .iter()
                    .any(|d| d.id.as_deref() == Some(deletion))
                {
                    return Err(request(format!(
                        "the submodel '{}' has no deletion '{deletion}'",
                        submodel.id
                    )));
                }
            }
            None => self.check_replacement(
                model,
                &path,
                &replaced.submodel_ref,
                &replaced.reference,
                false,
            )?,
        }
        self.check_parameter(
            model,
            "conversion factor",
            replaced.conversion_factor.as_deref(),
        )?;
        let writer = Writer(&self.enable_comp());
        let mut element = writer.replaced_element(replaced);
        let indent = self.indent;
        let depth = model.depth() + path.len();
        let owner = walk_mut(self.model_mut(model)?, &path);
        let list = match owner.position(|e| e.is(COMP_NS, "listOfReplacedElements")) {
            Some(list) => list,
            None => {
                let before = owner.position(|e| e.is(COMP_NS, "replacedBy"));
                owner.insert(
                    before,
                    writer.element("listOfReplacedElements"),
                    depth,
                    indent,
                );
                owner
                    .position(|e| e.is(COMP_NS, "listOfReplacedElements"))
                    .expect("the list which was added")
            }
        };
        if indent {
            element.layout(depth + 2);
        }
        owner.at_mut(list).insert(None, element, depth + 1, indent);
        Ok(())
    }

    /// Remove the replaced element at `index` among the ones of an element and give it back.
    pub fn remove_replaced_element(
        &mut self,
        model: ModelId,
        target: Target,
        index: usize,
    ) -> Result<ReplacedElement> {
        let path = self.path(model, target)?;
        let owner = walk_mut(self.model_mut(model)?, &path);
        remove_nth(owner, "listOfReplacedElements", "replacedElement", index)
            .map(|element| read_replaced_element(&element))
            .ok_or_else(|| request(format!("the {target} has no replaced element at {index}")))
    }

    /// The element of a submodel which replaces an element of a model.
    pub fn replaced_by(&self, model: ModelId, target: Target) -> Result<Option<ReplacedBy>> {
        let path = self.path(model, target)?;
        Ok(walk(self.model(model)?, &path)
            .child(COMP_NS, "replacedBy")
            .map(read_replaced_by))
    }

    /// Let an element of a submodel replace an element of a model, or with `None` remove the
    /// replacement. The submodel must exist and the reference must name an element of its
    /// model.
    pub fn set_replaced_by(
        &mut self,
        model: ModelId,
        target: Target,
        replaced_by: Option<&ReplacedBy>,
    ) -> Result<()> {
        let path = self.path(model, target)?;
        if let Some(replaced_by) = replaced_by {
            self.check_replacement(
                model,
                &path,
                &replaced_by.submodel_ref,
                &replaced_by.reference,
                true,
            )?;
        }
        let element = replaced_by.map(|replaced_by| {
            let mut element = Writer(&self.enable_comp()).replaced_by(replaced_by);
            if self.indent {
                element.layout(model.depth() + path.len() + 1);
            }
            element
        });
        let indent = self.indent;
        let depth = model.depth() + path.len();
        let owner = walk_mut(self.model_mut(model)?, &path);
        if let Some(position) = owner.position(|e| e.is(COMP_NS, "replacedBy")) {
            owner.remove(position);
        }
        if let Some(element) = element {
            owner.insert(None, element, depth, indent);
        }
        Ok(())
    }

    // ---- checks ----

    /// The references of the package which do not resolve, in the whole document: models and
    /// submodels which do not exist, ports, deletions and replacements which name no element,
    /// replacements between elements of different classes, and ids which are stated twice. An empty list says the composition is closed, not that
    /// the document is valid SBML, which [`crate::validate`] checks.
    pub fn check(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut models: Vec<(String, &Element)> = Vec::new();
        if let Ok(model) = self.model(ModelId::Main) {
            models.push((ModelId::Main.to_string(), model));
        }
        let definitions = self.model_definitions();
        for id in &definitions {
            if let Ok(model) = self.model(ModelId::Definition(id)) {
                models.push((ModelId::Definition(id).to_string(), model));
            }
        }
        let mut model_ids = HashSet::new();
        let main = models
            .first()
            .and_then(|(_, model)| model.attr("id"))
            .map(str::to_owned);
        for id in main
            .into_iter()
            .chain(definitions.iter().cloned())
            .chain(self.external_model_definitions().into_iter().map(|d| d.id))
        {
            if !model_ids.insert(id.clone()) {
                problems.push(format!("the document has two models with the id '{id}'"));
            }
        }
        for (name, model) in models {
            let index = Index::of(model);
            for (what, id) in &index.duplicates {
                problems.push(format!("{name} states the {what} '{id}' twice"));
            }
            let mut report = |problem: String| problems.push(format!("{name}: {problem}"));
            let mut named: Vec<SBaseRef> = Vec::new();
            for port in model
                .child(COMP_NS, "listOfPorts")
                .into_iter()
                .flat_map(Element::elements)
                .map(read_port)
            {
                if named.contains(&port.reference) {
                    report(format!(
                        "the port '{}' names an element another port names",
                        port.id
                    ));
                }
                named.push(port.reference);
            }
            for (id, port) in &index.ports {
                let reference = read_ref(port);
                if reference.port_ref.is_some() {
                    report(format!("the port '{id}' names another port"));
                } else if let Err(problem) = self.resolve(model, &reference, 0) {
                    report(format!("the port '{id}': {problem}"));
                }
            }
            for (id, submodel) in &index.submodels {
                let submodel = read_submodel(submodel);
                if self.referenced(&submodel.model_ref).is_none() {
                    report(format!(
                        "the submodel '{id}': the document has no model '{}'",
                        submodel.model_ref
                    ));
                    continue;
                }
                for deletion in &submodel.deletions {
                    if let Err(problem) = self.resolve_in_submodel(model, id, &deletion.reference) {
                        report(format!("a deletion of the submodel '{id}': {problem}"));
                    }
                }
            }
            model.visit(&mut |element| {
                let (submodel, reference, deletion) = if element.is(COMP_NS, "replacedElement") {
                    let replaced = read_replaced_element(element);
                    (replaced.submodel_ref, replaced.reference, replaced.deletion)
                } else if element.is(COMP_NS, "replacedBy") {
                    let replaced = read_replaced_by(element);
                    (replaced.submodel_ref, replaced.reference, None)
                } else {
                    return;
                };
                let Some(submodel_element) = index.submodels.get(submodel.as_str()) else {
                    report(format!(
                        "a replacement names the submodel '{submodel}', which does not exist"
                    ));
                    return;
                };
                if let Some(deletion) = deletion {
                    if !read_submodel(submodel_element)
                        .deletions
                        .iter()
                        .any(|d| d.id.as_deref() == Some(&deletion))
                    {
                        report(format!(
                            "a replacement: the submodel '{submodel}' has no deletion \
                             '{deletion}'"
                        ));
                    }
                } else if let Err(problem) = self.resolve_in_submodel(model, &submodel, &reference)
                {
                    report(format!(
                        "a replacement in the submodel '{submodel}': {problem}"
                    ));
                }
            });
            // the classes of the replacements which resolve
            model.visit(&mut |holder| {
                for child in holder.elements() {
                    if child.is(COMP_NS, "listOfReplacedElements") {
                        for replaced in child
                            .elements()
                            .filter(|e| e.is(COMP_NS, "replacedElement"))
                            .map(read_replaced_element)
                            .filter(|replaced| replaced.deletion.is_none())
                        {
                            let (submodel, reference) =
                                (&replaced.submodel_ref, &replaced.reference);
                            if let Err(problem) =
                                self.check_class(model, holder, submodel, reference, false)
                            {
                                report(format!("a replacement: {problem}"));
                            }
                        }
                    } else if child.is(COMP_NS, "replacedBy") {
                        let replaced = read_replaced_by(child);
                        let (submodel, reference) = (&replaced.submodel_ref, &replaced.reference);
                        if let Err(problem) =
                            self.check_class(model, holder, submodel, reference, true)
                        {
                            report(format!("a replacement: {problem}"));
                        }
                    }
                }
            });
        }
        problems.sort();
        problems
    }
}

/// A model which is missing, as an error names it.
struct Missing<'a>(ModelId<'a>);

impl fmt::Display for Missing<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            ModelId::Main => f.write_str("model"),
            ModelId::Definition(id) => write!(f, "model definition '{id}'"),
        }
    }
}

/// The list of a model which holds the elements of a kind.
fn list_of(kind: &str) -> Option<&'static str> {
    CORE_LISTS
        .iter()
        .find(|(_, kinds)| kinds.contains(&kind))
        .map(|(list, _)| *list)
}

/// The name of an attribute of SBML core: no prefix and no namespace declaration.
fn check_attribute(name: &str) -> Result<()> {
    if valid_sid(name) && name != "xmlns" {
        Ok(())
    } else {
        Err(request(format!("'{name}' is no attribute of SBML core")))
    }
}

/// Remove the `index`th item of a list of the package in an element, and the list with its
/// last item.
fn remove_nth(owner: &mut Element, list: &str, item: &str, index: usize) -> Option<Element> {
    let list_position = owner.position(|e| e.is(COMP_NS, list))?;
    let list = owner.at_mut(list_position);
    let position = list
        .children
        .iter()
        .enumerate()
        .filter(|(_, node)| matches!(node, Node::Element(e) if e.is(COMP_NS, item)))
        .map(|(position, _)| position)
        .nth(index)?;
    let removed = list.remove(position);
    if list.elements().next().is_none() {
        owner.remove(list_position);
    }
    Some(removed)
}
