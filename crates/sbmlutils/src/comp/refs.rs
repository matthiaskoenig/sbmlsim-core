//! The references of a model and what follows them: who names an id, renaming an id, a unit
//! definition or a meta id with its references, removing the prefix a flattening gave the ids,
//! and removing elements with what depends on them.

use super::tree::{Element, Node};
use super::{
    COMP_NS, CompDocument, Index, MATHML_NS, MAX_REF_DEPTH, ModelElement, ModelId, Port, Target,
    check_sid, comp_attr, comp_sbase, owned, read_element, read_port, read_ref, request, search,
    set_core_attr, valid_meta_id, walk, walk_mut,
};
use crate::{Error, Result};
use std::collections::{BTreeSet, HashMap, HashSet};

/// The base units of SBML, which a unit definition cannot be named after.
const BASE_UNITS: [&str; 35] = [
    "ampere",
    "avogadro",
    "becquerel",
    "candela",
    "coulomb",
    "dimensionless",
    "farad",
    "gram",
    "gray",
    "henry",
    "hertz",
    "item",
    "joule",
    "katal",
    "kelvin",
    "kilogram",
    "litre",
    "lumen",
    "lux",
    "metre",
    "mole",
    "newton",
    "ohm",
    "pascal",
    "radian",
    "second",
    "siemens",
    "sievert",
    "steradian",
    "tesla",
    "volt",
    "watt",
    "weber",
    "liter",
    "meter",
];

/// A reference to an element of a model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// The element which holds the reference: an element of a list of the model (the reaction
    /// of a species reference or of a kinetic law, the event of an event assignment), a port
    /// or a submodel of the package, or the model itself, with the kind `model`.
    pub element: ModelElement,
    /// How the element refers: the name of the attribute, such as `compartment`, `species`,
    /// `variable`, `units` or `comp:idRef`, or `math` for a formula.
    pub via: String,
}

/// A participant of a reaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    /// `reactant`, `product` or `modifier`.
    pub role: String,
    /// The id of the species.
    pub species: String,
    /// The id of the species reference.
    pub id: Option<String>,
}

/// What [`CompDocument::remove_with_dependents`] removed from a model.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Removal {
    /// The elements which were removed, the named ones first and then their dependents in the
    /// order they were found.
    pub elements: Vec<ModelElement>,
    /// The ports of the removed elements, which were removed with them.
    pub ports: Vec<Port>,
}

/// What [`CompDocument::remove_id_prefix`] renamed in a model, each as the old and the new
/// name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrefixRemoval {
    /// The ids of the elements.
    pub ids: Vec<(String, String)>,
    /// The ids of the unit definitions.
    pub unit_definitions: Vec<(String, String)>,
    /// The unit definitions which were removed as identical to another one, with the id of the
    /// one which is kept.
    pub merged_unit_definitions: Vec<(String, String)>,
    /// The meta ids.
    pub meta_ids: Vec<(String, String)>,
    /// The meta ids which keep their prefix, since the document has their name without it.
    pub kept_meta_ids: Vec<String>,
}

/// What a reference names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Space {
    Id,
    Unit,
    MetaId,
}

/// Where the name of a reference is written in its element.
#[derive(Debug, Clone, Copy)]
enum Slot {
    /// The attribute at a position.
    Attr(usize),
    /// The text of a `ci`, the child at a position.
    Text(usize),
}

/// One reference of a model.
#[derive(Debug, Clone)]
struct Site {
    /// The path from the model to the element of a list which holds the reference.
    owner: Vec<usize>,
    /// The path from the model to the element with the name.
    path: Vec<usize>,
    slot: Slot,
    space: Space,
    via: String,
    value: String,
}

/// The attribute of an element of SBML core which is a reference, and to what.
fn core_reference(element: &str, attribute: &str) -> Option<Space> {
    let id = match element {
        "species" => matches!(attribute, "compartment" | "conversionFactor"),
        "model" | "modelDefinition" => attribute == "conversionFactor",
        "reaction" => attribute == "compartment",
        "speciesReference" | "modifierSpeciesReference" => attribute == "species",
        "assignmentRule" | "rateRule" | "eventAssignment" => attribute == "variable",
        "initialAssignment" => attribute == "symbol",
        _ => false,
    };
    let unit = match element {
        "compartment" | "parameter" | "localParameter" => attribute == "units",
        "species" => attribute == "substanceUnits",
        "model" | "modelDefinition" => matches!(
            attribute,
            "substanceUnits"
                | "timeUnits"
                | "volumeUnits"
                | "areaUnits"
                | "lengthUnits"
                | "extentUnits"
        ),
        _ => false,
    };
    if id {
        Some(Space::Id)
    } else if unit {
        Some(Space::Unit)
    } else {
        None
    }
}

/// The attribute of the package `comp` which is a reference into the model of its element.
fn comp_reference(element: &str, attribute: &str) -> Option<Space> {
    match (element, attribute) {
        ("port", "idRef")
        | ("submodel", "timeConversionFactor" | "extentConversionFactor")
        | ("replacedElement", "conversionFactor") => Some(Space::Id),
        ("port", "unitRef") => Some(Space::Unit),
        ("port", "metaIdRef") => Some(Space::MetaId),
        _ => None,
    }
}

/// The attribute of the package `fbc` which names an element of the model.
fn fbc_reference(element: &str, attribute: &str) -> bool {
    matches!(
        (element, attribute),
        ("reaction", "lowerFluxBound" | "upperFluxBound")
            | ("fluxObjective" | "fluxBound", "reaction")
    )
}

fn is_fbc(ns: &str) -> bool {
    ns.starts_with("http://www.sbml.org/sbml/level3/version1/fbc/")
}

/// The text of a `ci` with the position of its text node.
fn ci_text(element: &Element) -> Option<(usize, &str)> {
    element
        .children
        .iter()
        .enumerate()
        .find_map(|(index, node)| match node {
            Node::Text(text) if !text.trim().is_empty() => Some((index, text.trim())),
            _ => None,
        })
}

struct Collector<'a> {
    core: &'a str,
    sites: Vec<Site>,
}

impl Collector<'_> {
    fn owner(path: &[usize]) -> Vec<usize> {
        path[..path.len().min(2)].to_vec()
    }

    fn push(&mut self, path: &[usize], slot: Slot, space: Space, via: String, value: &str) {
        self.sites.push(Site {
            owner: Self::owner(path),
            path: path.to_vec(),
            slot,
            space,
            via,
            value: value.to_owned(),
        });
    }

    /// The references of an element and of the elements in it. `locals` are the ids of the
    /// local parameters of the kinetic law the element is in, which hide the ids of the model.
    fn element(&mut self, element: &Element, path: &mut Vec<usize>, locals: &[&str]) {
        for (index, attr) in element.attrs.iter().enumerate() {
            let found = match attr.ns.as_deref() {
                None if element.ns.as_deref() != Some(COMP_NS)
                    || element.name == "modelDefinition" =>
                {
                    core_reference(&element.name, &attr.name).map(|space| (space, String::new()))
                }
                Some(COMP_NS) => {
                    comp_reference(&element.name, &attr.name).map(|space| (space, "comp:".into()))
                }
                Some(ns) if is_fbc(ns) && fbc_reference(&element.name, &attr.name) => {
                    Some((Space::Id, "fbc:".into()))
                }
                _ => None,
            };
            if let Some((space, prefix)) = found {
                let via = format!("{prefix}{}", attr.name);
                self.push(path, Slot::Attr(index), space, via, &attr.value);
            }
        }
        let own: Vec<&str>;
        let locals = if element.name == "kineticLaw" {
            own = element
                .elements()
                .filter(|list| {
                    matches!(
                        list.name.as_str(),
                        "listOfLocalParameters" | "listOfParameters"
                    )
                })
                .flat_map(Element::elements)
                .filter_map(|parameter| parameter.attr("id"))
                .collect();
            &own[..]
        } else {
            locals
        };
        for (index, node) in element.children.iter().enumerate() {
            let Node::Element(child) = node else { continue };
            if matches!(child.name.as_str(), "notes" | "annotation") {
                continue;
            }
            path.push(index);
            if child.is(MATHML_NS, "math") {
                self.math(child, path, locals, &mut Vec::new());
            } else {
                self.element(child, path, locals);
            }
            path.pop();
        }
    }

    /// The names of a formula: the `ci` which are no argument of a lambda and no local
    /// parameter, and the units of its numbers.
    fn math<'e>(
        &mut self,
        element: &'e Element,
        path: &mut Vec<usize>,
        locals: &[&str],
        bound: &mut Vec<&'e str>,
    ) {
        match element.name.as_str() {
            "ci" => {
                if let Some((index, name)) = ci_text(element)
                    && !bound.contains(&name)
                    && !locals.contains(&name)
                {
                    self.push(path, Slot::Text(index), Space::Id, "math".into(), name);
                }
                return;
            }
            "cn" => {
                for (index, attr) in element.attrs.iter().enumerate() {
                    if attr.name == "units" && attr.ns.as_deref() == Some(self.core) {
                        self.push(
                            path,
                            Slot::Attr(index),
                            Space::Unit,
                            "math".into(),
                            &attr.value,
                        );
                    }
                }
                return;
            }
            "annotation" | "annotation-xml" => return,
            _ => {}
        }
        let mark = bound.len();
        if element.name == "lambda" {
            bound.extend(
                element
                    .elements()
                    .filter(|bvar| bvar.name == "bvar")
                    .flat_map(Element::elements)
                    .filter_map(|ci| ci_text(ci).map(|(_, name)| name)),
            );
        }
        for (index, node) in element.children.iter().enumerate() {
            let Node::Element(child) = node else { continue };
            if child.name == "bvar" {
                continue;
            }
            path.push(index);
            self.math(child, path, locals, bound);
            path.pop();
        }
        bound.truncate(mark);
    }
}

/// The references of a model.
fn sites(model: &Element, core: &str) -> Vec<Site> {
    let mut collector = Collector {
        core,
        sites: Vec::new(),
    };
    collector.element(model, &mut Vec::new(), &[]);
    collector.sites
}

/// Write a new name where a reference is.
fn write_site(model: &mut Element, site: &Site, new: &str) {
    let element = walk_mut(model, &site.path);
    match site.slot {
        Slot::Attr(index) => element.attrs[index].value = new.to_owned(),
        Slot::Text(index) => {
            if let Node::Text(text) = &mut element.children[index] {
                let start = text.len() - text.trim_start().len();
                let end = text.trim_end().len();
                text.replace_range(start..end, new);
            }
        }
    }
}

/// The element which holds a reference, as the caller sees it.
fn read_owner(model: &Element, owner: &[usize]) -> ModelElement {
    let element = walk(model, owner);
    if owner.is_empty() {
        return ModelElement {
            kind: "model".into(),
            ..read_element(element)
        };
    }
    if element.ns.as_deref() == Some(COMP_NS) {
        return ModelElement {
            id: owned(comp_sbase(element, "id")),
            name: owned(comp_sbase(element, "name")),
            ..read_element(element)
        };
    }
    read_element(element)
}

/// A reference of the package from a model into the model of one of its submodels: a
/// deletion, a replaced element, a `replacedBy`, or a `comp:sBaseRef` in one of them.
struct Remote {
    /// The model which holds the reference: `None` for the main model.
    holder: Option<String>,
    /// The path from the holder to the element of the reference.
    path: Vec<usize>,
    /// The id of the model definition the reference names an element of.
    model: String,
}

fn set_comp_value(element: &mut Element, name: &str, new: &str) {
    for attr in &mut element.attrs {
        if attr.ns.as_deref() == Some(COMP_NS) && attr.name == name {
            new.clone_into(&mut attr.value);
        }
    }
}

/// Whether two unit definitions have the same units: kind, exponent, scale and multiplier of
/// each, in any order.
fn same_units(a: &Element, b: &Element) -> bool {
    fn units(definition: &Element) -> Vec<(String, [String; 3])> {
        let number = |value: Option<&str>| match value.map(str::trim) {
            Some(text) => text
                .parse::<f64>()
                .map_or_else(|_| text.to_owned(), |number| format!("{number:e}")),
            None => String::new(),
        };
        let mut units: Vec<_> = definition
            .elements()
            .filter(|list| list.name == "listOfUnits")
            .flat_map(Element::elements)
            .filter(|unit| unit.name == "unit")
            .map(|unit| {
                (
                    unit.attr("kind").unwrap_or_default().to_owned(),
                    [
                        number(unit.attr("exponent")),
                        number(unit.attr("scale")),
                        number(unit.attr("multiplier")),
                    ],
                )
            })
            .collect();
        units.sort();
        units
    }
    units(a) == units(b)
}

/// The name without the prefixes it starts with, however many of them.
fn strip<'a>(mut name: &'a str, prefixes: &[&str]) -> &'a str {
    while let Some(rest) = prefixes
        .iter()
        .filter(|prefix| !prefix.is_empty())
        .find_map(|prefix| name.strip_prefix(prefix))
        .filter(|rest| !rest.is_empty())
    {
        name = rest;
    }
    name
}

/// The names of the elements which are removed from a model.
#[derive(Default)]
struct Names {
    ids: HashSet<String>,
    units: HashSet<String>,
    meta_ids: HashSet<String>,
}

impl Names {
    /// Take the names of an element and of the elements in it.
    fn take(&mut self, element: &Element) {
        element.visit(&mut |inner| {
            if let Some(meta_id) = inner.attr("metaid") {
                self.meta_ids.insert(meta_id.to_owned());
            }
            match (inner.name.as_str(), inner.attr("id")) {
                ("localParameter" | "unit", _) | (_, None) => {}
                ("unitDefinition", Some(id)) => {
                    self.units.insert(id.to_owned());
                }
                (_, Some(id)) => {
                    self.ids.insert(id.to_owned());
                }
            }
        });
    }
}

fn describe(element: &ModelElement) -> String {
    match (&element.id, &element.variable) {
        (Some(id), _) => format!("the {} '{id}'", element.kind),
        (None, Some(variable)) => format!("the {} of '{variable}'", element.kind),
        (None, None) => format!("the {}", element.kind),
    }
}

impl CompDocument {
    // ---- references ----

    /// The ids the formulas of an element name, sorted: the math of a rule, an initial
    /// assignment, a constraint or a function definition, the kinetic law of a reaction, and
    /// the trigger, the delay, the priority and the assignments of an event. The arguments of
    /// a function definition and the local parameters of a kinetic law are no ids of the
    /// model and are left out.
    pub fn formula_ids(&self, model: ModelId, target: Target) -> Result<Vec<String>> {
        let path = self.path(model, target)?;
        let element = walk(self.model(model)?, &path);
        let mut collector = Collector {
            core: &self.core,
            sites: Vec::new(),
        };
        collector.element(element, &mut Vec::new(), &[]);
        let ids: BTreeSet<String> = collector
            .sites
            .into_iter()
            .filter(|site| site.space == Space::Id && site.via == "math")
            .map(|site| site.value)
            .collect();
        Ok(ids.into_iter().collect())
    }

    /// Who refers to an element of a model, in the order of the document: with
    /// [`Target::Id`] the attributes and formulas which name the id, with
    /// [`Target::UnitDefinition`] the units, and with [`Target::MetaId`] the ports which name
    /// the meta id. The references are the ones of SBML core, of the package and the flux
    /// bounds and objectives of `fbc`, in this model; what other models of the document name
    /// through a submodel is checked by [`CompDocument::check`].
    pub fn references(&self, model: ModelId, target: Target) -> Result<Vec<Reference>> {
        let (space, name) = match target {
            Target::Id(id) => (Space::Id, id),
            Target::UnitDefinition(id) => (Space::Unit, id),
            Target::MetaId(id) => (Space::MetaId, id),
            Target::Rule(_) | Target::InitialAssignment(_) => {
                return Err(request(format!(
                    "{target} has no references: a rule or an initial assignment is not named"
                )));
            }
        };
        let model_element = self.model(model)?;
        Ok(sites(model_element, &self.core)
            .into_iter()
            .filter(|site| site.space == space && site.value == name)
            .map(|site| Reference {
                element: read_owner(model_element, &site.owner),
                via: site.via,
            })
            .collect())
    }

    /// The reactants, products and modifiers of a reaction, in the order of the document.
    pub fn participants(&self, model: ModelId, reaction: &str) -> Result<Vec<Participant>> {
        let path = self.path(model, Target::Id(reaction))?;
        let element = walk(self.model(model)?, &path);
        if element.name != "reaction" {
            return Err(request(format!("{model}: '{reaction}' is no reaction")));
        }
        Ok(element
            .elements()
            .filter_map(|list| {
                let role = match list.name.as_str() {
                    "listOfReactants" => "reactant",
                    "listOfProducts" => "product",
                    "listOfModifiers" => "modifier",
                    _ => return None,
                };
                Some(list.elements().filter_map(move |reference| {
                    Some(Participant {
                        role: role.into(),
                        species: reference.attr("species")?.to_owned(),
                        id: owned(reference.attr("id")),
                    })
                }))
            })
            .flatten()
            .collect())
    }

    /// The references of the package of every model into the models of its submodels.
    fn remotes(&self) -> Vec<Remote> {
        let mut remotes = Vec::new();
        let mut models: Vec<(Option<String>, &Element)> = Vec::new();
        if let Ok(model) = self.model(ModelId::Main) {
            models.push((None, model));
        }
        for id in self.model_definitions() {
            if let Ok(model) = self.model(ModelId::Definition(&id)) {
                models.push((Some(id), model));
            }
        }
        for (holder, model) in models {
            let index = Index::of(model);
            self.remotes_in(
                model,
                &index,
                None,
                holder.as_deref(),
                &mut Vec::new(),
                &mut remotes,
            );
        }
        remotes
    }

    fn remotes_in(
        &self,
        element: &Element,
        index: &Index,
        submodel: Option<&str>,
        holder: Option<&str>,
        path: &mut Vec<usize>,
        remotes: &mut Vec<Remote>,
    ) {
        for (position, node) in element.children.iter().enumerate() {
            let Node::Element(child) = node else { continue };
            if super::skipped(child) {
                continue;
            }
            path.push(position);
            let named = if child.is(COMP_NS, "replacedElement") || child.is(COMP_NS, "replacedBy") {
                comp_attr(child, "submodelRef")
                    .and_then(|id| index.submodels.get(id))
                    .and_then(|submodel| comp_attr(submodel, "modelRef"))
            } else if child.is(COMP_NS, "deletion") {
                submodel
            } else {
                None
            };
            if let Some(model_ref) = named {
                self.remote_chain(child, model_ref, holder, path, 0, remotes);
            } else {
                let submodel = if child.is(COMP_NS, "submodel") {
                    comp_attr(child, "modelRef")
                } else {
                    submodel
                };
                self.remotes_in(child, index, submodel, holder, path, remotes);
            }
            path.pop();
        }
    }

    fn remote_chain(
        &self,
        element: &Element,
        model_ref: &str,
        holder: Option<&str>,
        path: &mut Vec<usize>,
        depth: usize,
        remotes: &mut Vec<Remote>,
    ) {
        remotes.push(Remote {
            holder: holder.map(str::to_owned),
            path: path.clone(),
            model: model_ref.to_owned(),
        });
        let Some(position) = element.position(|child| child.is(COMP_NS, "sBaseRef")) else {
            return;
        };
        if depth >= MAX_REF_DEPTH {
            return;
        }
        let Some(Some(model)) = self.referenced(model_ref) else {
            return;
        };
        let Some(next) = Index::of(model)
            .submodel(&read_ref(element))
            .and_then(|submodel| comp_attr(submodel, "modelRef"))
        else {
            return;
        };
        path.push(position);
        self.remote_chain(element.at(position), next, holder, path, depth + 1, remotes);
        path.pop();
    }

    /// Rename what the other models of the document name in a model through their submodels.
    fn rename_remotes(
        &mut self,
        model: ModelId,
        attribute: &str,
        renames: &HashMap<String, String>,
    ) {
        let ModelId::Definition(id) = model else {
            return;
        };
        for remote in self
            .remotes()
            .into_iter()
            .filter(|remote| remote.model == id)
        {
            let holder = match &remote.holder {
                Some(id) => self.model_mut(ModelId::Definition(id)),
                None => self.model_mut(ModelId::Main),
            };
            let Ok(holder) = holder else { continue };
            let element = walk_mut(holder, &remote.path);
            if let Some(new) = comp_attr(element, attribute).and_then(|old| renames.get(old)) {
                set_comp_value(element, attribute, new);
            }
        }
    }

    // ---- renaming ----

    /// Rename an element of a model with every reference to its id: the attributes of SBML
    /// core (the compartment of a species, the species of a reaction, the variable of a rule,
    /// a conversion factor and so on), the formulas, the ports and conversion factors of the
    /// package, the flux bounds and objectives of `fbc`, and what the other models of the
    /// document name in this model through a submodel. The new id must be free in the model.
    pub fn rename_id(&mut self, model: ModelId, id: &str, new: &str) -> Result<()> {
        self.rename_ids(model, &[(id, new)])
    }

    /// Rename elements of a model at once, see [`CompDocument::rename_id`]; each pair is the
    /// id and the new id. The names are exchanged in one step, so ids can be swapped. Two
    /// elements which would get one id are refused, and nothing is renamed.
    pub fn rename_ids(&mut self, model: ModelId, renames: &[(&str, &str)]) -> Result<()> {
        let model_element = self.model(model)?;
        let index = Index::of(model_element);
        let map: HashMap<String, String> = renames
            .iter()
            .filter(|(old, new)| old != new)
            .map(|(old, new)| ((*old).to_owned(), (*new).to_owned()))
            .collect();
        let mut taken: HashSet<&str> = index
            .ids
            .iter()
            .copied()
            .filter(|id| !map.contains_key(*id))
            .collect();
        let mut paths = Vec::new();
        for (old, new) in renames.iter().filter(|(old, new)| old != new) {
            let mut path = Vec::new();
            if !search(model_element, Target::Id(old), false, &mut path) {
                return Err(request(format!("{model} has no {}", Target::Id(old))));
            }
            check_sid("an element", new)?;
            if !taken.insert(new) {
                return Err(request(format!(
                    "{model}: '{old}' cannot be renamed to '{new}', which another element has \
                     or gets as its id"
                )));
            }
            paths.push((path, *new));
        }
        let found = sites(model_element, &self.core);
        // a local parameter with the new name would hide the renamed element in its kinetic law
        for site in found.iter().filter(|site| site.via == "math") {
            if let Some(new) = map.get(&site.value)
                && site.space == Space::Id
                && let Some(law) = (0..site.path.len())
                    .map(|length| walk(model_element, &site.path[..length]))
                    .find(|element| element.name == "kineticLaw")
                && law
                    .elements()
                    .filter(|list| list.name == "listOfLocalParameters")
                    .flat_map(Element::elements)
                    .any(|parameter| parameter.attr("id") == Some(new))
            {
                return Err(request(format!(
                    "{model}: '{}' cannot be renamed to '{new}', which is a local parameter of \
                     a kinetic law which reads it",
                    site.value
                )));
            }
        }
        let model_element = self.model_mut(model)?;
        for site in found.iter().filter(|site| site.space == Space::Id) {
            if let Some(new) = map.get(&site.value) {
                write_site(model_element, site, new);
            }
        }
        for (path, new) in paths {
            walk_mut(model_element, &path).set_attr(None, "id", Some(new));
        }
        self.rename_remotes(model, "idRef", &map);
        Ok(())
    }

    /// Rename a unit definition of a model with every reference to it: the units of the
    /// model, of compartments, species and parameters, of the numbers of the formulas, of the
    /// ports, and what the other models of the document name in this model through a
    /// submodel.
    pub fn rename_unit_definition(&mut self, model: ModelId, id: &str, new: &str) -> Result<()> {
        if id == new {
            self.path(model, Target::UnitDefinition(id))?;
            return Ok(());
        }
        let model_element = self.model(model)?;
        let index = Index::of(model_element);
        let mut path = Vec::new();
        if !search(model_element, Target::UnitDefinition(id), false, &mut path) {
            return Err(request(format!(
                "{model} has no {}",
                Target::UnitDefinition(id)
            )));
        }
        check_sid("a unit definition", new)?;
        if index.units.contains(new) || BASE_UNITS.contains(&new) {
            return Err(request(format!(
                "{model}: the unit definition '{id}' cannot be renamed to '{new}', which is a \
                 unit of the model"
            )));
        }
        self.redirect_unit(model, id, new)?;
        walk_mut(self.model_mut(model)?, &path).set_attr(None, "id", Some(new));
        Ok(())
    }

    /// Make every reference to a unit definition one to another unit.
    fn redirect_unit(&mut self, model: ModelId, id: &str, new: &str) -> Result<()> {
        let found = sites(self.model(model)?, &self.core);
        let model_element = self.model_mut(model)?;
        for site in found
            .iter()
            .filter(|site| site.space == Space::Unit && site.value == id)
        {
            write_site(model_element, site, new);
        }
        let map = HashMap::from([(id.to_owned(), new.to_owned())]);
        self.rename_remotes(model, "unitRef", &map);
        Ok(())
    }

    /// Whether two unit definitions of a model are identical: the same units with the same
    /// kind, exponent, scale and multiplier, in any order. Units which are only equivalent,
    /// such as `1000 * gram` and `kilogram`, are not identical.
    pub fn identical_unit_definitions(&self, model: ModelId, a: &str, b: &str) -> Result<bool> {
        let model_element = self.model(model)?;
        let first = walk(model_element, &self.path(model, Target::UnitDefinition(a))?);
        let second = walk(model_element, &self.path(model, Target::UnitDefinition(b))?);
        Ok(same_units(first, second))
    }

    /// Remove a unit definition which is identical to another one of the model, and make
    /// every reference to it one to the other. Unit definitions which differ are refused.
    pub fn merge_unit_definitions(
        &mut self,
        model: ModelId,
        duplicate: &str,
        kept: &str,
    ) -> Result<()> {
        if duplicate == kept {
            return Err(request(format!(
                "{model}: the unit definition '{kept}' cannot be merged into itself"
            )));
        }
        if !self.identical_unit_definitions(model, duplicate, kept)? {
            return Err(request(format!(
                "{model}: the unit definitions '{duplicate}' and '{kept}' differ"
            )));
        }
        self.redirect_unit(model, duplicate, kept)?;
        self.remove_element(model, Target::UnitDefinition(duplicate))
    }

    /// Rename a meta id of a model with what refers to it: the annotation of its element
    /// (`rdf:about`), the ports which name it, and what the other models of the document name
    /// in this model through a submodel. The new meta id must be free in the document.
    pub fn rename_meta_id(&mut self, model: ModelId, meta_id: &str, new: &str) -> Result<()> {
        let model_element = self.model(model)?;
        if model_element.attr("metaid") != Some(meta_id) {
            self.path(model, Target::MetaId(meta_id))?;
        }
        if meta_id == new {
            return Ok(());
        }
        self.check_meta_id(new)?;
        self.rename_meta_ids(
            model,
            &HashMap::from([(meta_id.to_owned(), new.to_owned())]),
        )
    }

    /// Rename meta ids of a model, which are checked by the caller.
    fn rename_meta_ids(&mut self, model: ModelId, renames: &HashMap<String, String>) -> Result<()> {
        let found = sites(self.model(model)?, &self.core);
        let model_element = self.model_mut(model)?;
        for site in found.iter().filter(|site| site.space == Space::MetaId) {
            if let Some(new) = renames.get(&site.value) {
                write_site(model_element, site, new);
            }
        }
        model_element.visit_mut(&mut |element| {
            if let Some(new) = element.attr("metaid").and_then(|old| renames.get(old)) {
                set_core_attr(element, "metaid", Some(new));
            }
        });
        self.rename_remotes(model, "metaIdRef", renames);
        Ok(())
    }

    /// Give the elements of the lists of a model which have an id and no meta id the meta id
    /// `<prefix><id>`, and get the ids of these elements. `kinds` names the elements, such as
    /// `species` or `reaction`; without kinds every element with an id gets one. The package
    /// needs a meta id on an element which replaces one with a meta id.
    pub fn add_meta_ids(
        &mut self,
        model: ModelId,
        prefix: &str,
        kinds: &[&str],
    ) -> Result<Vec<String>> {
        let ids: Vec<String> = self
            .elements(model)?
            .into_iter()
            .filter(|element| element.meta_id.is_none())
            .filter(|element| kinds.is_empty() || kinds.contains(&element.kind.as_str()))
            .filter_map(|element| {
                let unit = element.kind == "unitDefinition";
                // a unit definition is named in another namespace than the other elements
                element.id.filter(|_| !unit || !kinds.is_empty())
            })
            .collect();
        let mut taken: HashSet<String> = self.meta_ids().into_iter().map(str::to_owned).collect();
        for id in &ids {
            let meta_id = format!("{prefix}{id}");
            if !valid_meta_id(&meta_id) {
                return Err(request(format!("'{meta_id}' is no valid metaid")));
            }
            if !taken.insert(meta_id.clone()) {
                return Err(request(format!(
                    "the document has an element with the metaid '{meta_id}'"
                )));
            }
        }
        let units = kinds.contains(&"unitDefinition");
        let model_element = self.model_mut(model)?;
        for list in model_element.elements_mut() {
            for element in list.elements_mut() {
                let unit = element.name == "unitDefinition";
                if element.ns.as_deref() == Some(COMP_NS)
                    || element.attr("metaid").is_some()
                    || (unit && !units)
                    || !(kinds.is_empty() || kinds.contains(&element.name.as_str()))
                {
                    continue;
                }
                if let Some(id) = element.attr("id").filter(|id| ids.iter().any(|i| i == id)) {
                    let meta_id = format!("{prefix}{id}");
                    element.set_attr(None, "metaid", Some(&meta_id));
                }
            }
        }
        Ok(ids)
    }

    /// Remove the prefixes from the ids, the ids of the unit definitions and the meta ids of a
    /// model, with their references: what the flattening of a composition calls
    /// `<submodel>__x` is `x` again. A name loses every prefix it starts with, so
    /// `outer__inner__x` becomes `x` with the prefixes `outer__` and `inner__`.
    ///
    /// - The ids of the elements of the lists of the model are renamed as by
    ///   [`CompDocument::rename_ids`]. Two elements which would get one id, or an id another
    ///   element has, are refused.
    /// - Unit definitions which get one id are merged when they are identical
    ///   ([`CompDocument::identical_unit_definitions`]) and refused when they differ.
    /// - A meta id whose name without the prefix is taken in the document keeps its prefix.
    ///
    /// A refused removal leaves the document as it was.
    pub fn remove_id_prefix(&mut self, model: ModelId, prefixes: &[&str]) -> Result<PrefixRemoval> {
        let mut next = self.clone();
        let removal = next.strip_prefixes(model, prefixes)?;
        *self = next;
        Ok(removal)
    }

    fn strip_prefixes(&mut self, model: ModelId, prefixes: &[&str]) -> Result<PrefixRemoval> {
        let mut removal = PrefixRemoval::default();
        let elements = self.elements(model)?;

        // unit definitions: the first of a name takes it, an identical one is merged into it
        let units: Vec<&str> = elements
            .iter()
            .filter(|element| element.kind == "unitDefinition")
            .filter_map(|element| element.id.as_deref())
            .collect();
        let mut holder: HashMap<&str, &str> = units
            .iter()
            .filter(|id| strip(id, prefixes) == **id)
            .map(|id| (*id, *id))
            .collect();
        let mut renamed = Vec::new();
        for id in &units {
            let stripped = strip(id, prefixes);
            if stripped == *id {
                continue;
            }
            match holder.get(stripped) {
                Some(kept) => {
                    if !self.identical_unit_definitions(model, id, kept)? {
                        return Err(request(format!(
                            "{model}: the unit definitions '{kept}' and '{id}' differ but get \
                             the one id '{stripped}'"
                        )));
                    }
                    removal
                        .merged_unit_definitions
                        .push(((*id).to_owned(), stripped.to_owned()));
                }
                None => {
                    holder.insert(stripped, id);
                    renamed.push((*id, stripped));
                }
            }
        }
        for (duplicate, stripped) in &removal.merged_unit_definitions.clone() {
            let kept = holder[stripped.as_str()];
            self.merge_unit_definitions(model, duplicate, kept)?;
        }
        for (id, stripped) in renamed {
            self.rename_unit_definition(model, id, stripped)?;
            removal
                .unit_definitions
                .push((id.to_owned(), stripped.to_owned()));
        }

        // ids
        let renames: Vec<(&str, &str)> = elements
            .iter()
            .filter(|element| element.kind != "unitDefinition")
            .filter_map(|element| element.id.as_deref())
            .map(|id| (id, strip(id, prefixes)))
            .filter(|(id, stripped)| id != stripped)
            .collect();
        let model_element = self.model(model)?;
        let index = Index::of(model_element);
        let mut count: HashMap<&str, usize> = HashMap::new();
        for (_, new) in &renames {
            *count.entry(new).or_default() += 1;
        }
        let renamed: HashSet<&str> = renames.iter().map(|(old, _)| *old).collect();
        let mut collisions: Vec<String> = renames
            .iter()
            .filter_map(|(old, new)| {
                if index.ids.contains(new) && !renamed.contains(new) {
                    Some(format!("'{old}' and '{new}'"))
                } else if count[new] > 1 {
                    Some(format!("'{old}'"))
                } else {
                    None
                }
            })
            .collect();
        if !collisions.is_empty() {
            collisions.sort();
            return Err(request(format!(
                "{model}: elements which differ get one id without their prefix: {}",
                collisions.join(", ")
            )));
        }
        self.rename_ids(model, &renames)?;
        removal.ids = renames
            .iter()
            .map(|(old, new)| ((*old).to_owned(), (*new).to_owned()))
            .collect();

        // meta ids
        let mut taken: HashSet<String> = self.meta_ids().into_iter().map(str::to_owned).collect();
        let mut meta_ids = Vec::new();
        self.model(model)?.visit(&mut |element| {
            if let Some(meta_id) = element.attr("metaid") {
                meta_ids.push(meta_id.to_owned());
            }
        });
        let mut map = HashMap::new();
        for old in meta_ids {
            let new = strip(&old, prefixes).to_owned();
            if new == old {
                continue;
            }
            if taken.contains(&new) || !valid_meta_id(&new) {
                removal.kept_meta_ids.push(old);
                continue;
            }
            taken.remove(&old);
            taken.insert(new.clone());
            removal.meta_ids.push((old.clone(), new.clone()));
            map.insert(old, new);
        }
        self.rename_meta_ids(model, &map)?;
        Ok(removal)
    }

    // ---- removal ----

    /// Remove elements of a model with what depends on them, and get what was removed:
    ///
    /// - the species of a removed compartment,
    /// - the reactions with a removed species as reactant, product or modifier, or in a removed
    ///   compartment,
    /// - the rules and initial assignments of a removed element, and the ones whose formula
    ///   names one, each with the parameter it defines,
    /// - the parameters which only the removed elements used: they were named before and are
    ///   named by nothing now, and no rule defines them,
    /// - the ports of the removed elements.
    ///
    /// What stays must not depend on what is removed. The removal is refused, and the
    /// document left as it was, when a rule which names a removed element defines a
    /// compartment or a species which stays, when a kinetic law, an event, a function
    /// definition, a constraint or a conversion factor which stays names a removed element,
    /// and when another model of the document names one through a submodel.
    pub fn remove_with_dependents(
        &mut self,
        model: ModelId,
        targets: &[Target],
    ) -> Result<Removal> {
        let mut next = self.clone();
        let removal = next.remove_closure(model, targets)?;
        let before: HashSet<String> = self.check().into_iter().collect();
        if let Some(problem) = next.check().into_iter().find(|p| !before.contains(p)) {
            return Err(request(format!(
                "the removal leaves a reference of the package without its element: {problem}"
            )));
        }
        *self = next;
        Ok(removal)
    }

    fn remove_closure(&mut self, model: ModelId, targets: &[Target]) -> Result<Removal> {
        /// The ids which are used as a value or a place: no rule or initial assignment by its
        /// variable and no port names one this way.
        fn used(model: &Element, found: &[Site]) -> HashSet<String> {
            found
                .iter()
                .filter(|site| site.space == Space::Id)
                .filter(|site| {
                    let owner = walk(model, &site.owner);
                    !(owner.is(COMP_NS, "port")
                        || matches!(
                            (owner.name.as_str(), site.via.as_str()),
                            ("assignmentRule" | "rateRule", "variable")
                                | ("initialAssignment", "symbol")
                        ) && site.path == site.owner)
                })
                .map(|site| site.value.clone())
                .collect()
        }

        let mut removal = Removal::default();
        let mut names = Names::default();
        let before = {
            let model_element = self.model(model)?;
            used(model_element, &sites(model_element, &self.core))
        };
        for target in targets {
            let path = self.path(model, *target)?;
            let element = walk(self.model(model)?, &path);
            removal.elements.push(read_element(element));
            names.take(element);
            self.remove_element(model, *target)?;
        }

        loop {
            let model_element = self.model(model)?;
            let found = sites(model_element, &self.core);
            let parameter = |id: &str| {
                let mut path = Vec::new();
                (search(model_element, Target::Id(id), false, &mut path)
                    && walk(model_element, &path).name == "parameter"
                    && path.len() == 2)
                    .then_some(path)
            };
            let mut doomed: BTreeSet<Vec<usize>> = BTreeSet::new();
            for site in found
                .iter()
                .filter(|site| site.space == Space::Id && names.ids.contains(&site.value))
            {
                let owner = walk(model_element, &site.owner);
                if owner.ns.as_deref() != Some(self.core.as_str()) || site.owner.len() != 2 {
                    continue;
                }
                match (owner.name.as_str(), site.via.as_str()) {
                    ("species", "compartment") | ("reaction", "compartment" | "species") => {
                        doomed.insert(site.owner.clone());
                    }
                    ("assignmentRule" | "rateRule" | "initialAssignment", _) => {
                        doomed.insert(site.owner.clone());
                        let variable = owner
                            .attr("variable")
                            .or_else(|| owner.attr("symbol"))
                            .unwrap_or_default();
                        if !names.ids.contains(variable) {
                            let Some(path) = parameter(variable) else {
                                return Err(request(format!(
                                    "{model}: the {} of '{variable}' names the removed '{}', \
                                     and '{variable}' stays in the model",
                                    owner.name, site.value
                                )));
                            };
                            doomed.insert(path);
                        }
                    }
                    _ => {}
                }
            }
            if doomed.is_empty() {
                // the parameters which only the removed elements used
                let now = used(model_element, &found);
                let ruled: HashSet<&str> = model_element
                    .elements()
                    .filter(|list| list.name == "listOfRules")
                    .flat_map(Element::elements)
                    .filter_map(|rule| rule.attr("variable"))
                    .collect();
                for id in before.iter().filter(|id| !now.contains(*id)) {
                    if !ruled.contains(id.as_str())
                        && let Some(path) = parameter(id)
                    {
                        doomed.insert(path);
                    }
                }
            }
            if doomed.is_empty() {
                break;
            }
            for path in &doomed {
                let element = walk(model_element, path);
                removal.elements.push(read_element(element));
                names.take(element);
            }
            let model_element = self.model_mut(model)?;
            // from the end, so that the positions of what is still to remove stay
            let mut emptied = BTreeSet::new();
            for path in doomed.iter().rev() {
                let list = model_element.at_mut(path[0]);
                list.remove(path[1]);
                if list.elements().next().is_none() {
                    emptied.insert(path[0]);
                }
            }
            for list in emptied.into_iter().rev() {
                model_element.remove(list);
            }
        }

        // the ports of what is gone, then what still names it
        let model_element = self.model(model)?;
        let found = sites(model_element, &self.core);
        let dangling = |site: &Site| match site.space {
            Space::Id => names.ids.contains(&site.value),
            Space::Unit => names.units.contains(&site.value),
            Space::MetaId => names.meta_ids.contains(&site.value),
        };
        let mut ports: BTreeSet<Vec<usize>> = BTreeSet::new();
        for site in found.iter().filter(|site| dangling(site)) {
            let owner = walk(model_element, &site.owner);
            if owner.is(COMP_NS, "port") && site.path == site.owner {
                ports.insert(site.owner.clone());
            } else {
                return Err(request(format!(
                    "{model}: {} names the removed '{}' through {}",
                    describe(&read_owner(model_element, &site.owner)),
                    site.value,
                    site.via
                )));
            }
        }
        removal.ports = ports
            .iter()
            .map(|path| read_port(walk(model_element, path)))
            .collect();
        let ids: Vec<String> = removal.ports.iter().map(|port| port.id.clone()).collect();
        for id in ids {
            self.remove_port(model, &id)?;
        }
        Ok(removal)
    }

    // ---- versions ----

    /// Convert the document to another version of SBML Level 3. A document of Version 1 is
    /// converted to Version 2: its elements move to the namespace of Version 2 and the
    /// reactions lose `fast="false"`, the one attribute Version 2 has not. A document with a
    /// fast reaction is not converted. The way back is not supported, since Version 2 has
    /// constructs Version 1 has not, and neither is another level.
    pub fn set_version(&mut self, version: u32) -> Result<()> {
        match (self.version(), version) {
            (from, to) if from == to => Ok(()),
            (1, 2) => {
                let mut fast = Vec::new();
                self.root.visit(&mut |element| {
                    if element.is(&self.core, "reaction")
                        && element.attr("fast").map(str::trim) == Some("true")
                    {
                        fast.push(element.attr("id").unwrap_or_default().to_owned());
                    }
                });
                if !fast.is_empty() {
                    return Err(Error::Unsupported(format!(
                        "the conversion of the fast reactions {fast:?} to SBML Level 3 \
                         Version 2, which has no fast reactions"
                    )));
                }
                let old = std::mem::replace(
                    &mut self.core,
                    "http://www.sbml.org/sbml/level3/version2/core".into(),
                );
                let new = self.core.clone();
                fn convert(element: &mut Element, old: &str, new: &str) {
                    if element.ns.as_deref() == Some(old) {
                        element.ns = Some(new.to_owned());
                        if element.name == "reaction" {
                            // Version 2 has no `fast`, which is checked to be false
                            element.set_attr(None, "fast", None);
                        }
                    }
                    for attr in &mut element.attrs {
                        if attr.ns.as_deref() == Some(old) {
                            attr.ns = Some(new.to_owned());
                        }
                    }
                    for (_, uri) in &mut element.decls {
                        if uri == old {
                            new.clone_into(uri);
                        }
                    }
                    for node in &mut element.children {
                        if let Node::Element(child) = node {
                            convert(child, old, new);
                        }
                    }
                }
                convert(&mut self.root, &old, &new);
                self.root.set_attr(None, "version", Some("2"));
                Ok(())
            }
            (from, to) => Err(Error::Unsupported(format!(
                "the conversion of SBML Level 3 Version {from} to Version {to}; a document of \
                 Version 1 is converted to Version 2"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_loses_every_prefix_it_starts_with() {
        assert_eq!(strip("a__b__x", &["a__", "b__"]), "x");
        assert_eq!(strip("b__a__b__x", &["a__", "b__"]), "x");
        assert_eq!(strip("x__a__y", &["a__"]), "x__a__y");
        // a name is never emptied
        assert_eq!(strip("a__", &["a__"]), "a__");
        assert_eq!(strip("a__a__", &["a__", ""]), "a__");
    }
}
