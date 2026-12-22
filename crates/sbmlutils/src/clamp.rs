//! The ideal clamp of a species as an edit of its model.
//!
//! A clamp holds a species on a target while the model keeps running, and
//! reports the rate of the infusion which that takes. For a species `S` the
//! edit adds, with every other byte of the document as it is:
//!
//! - the parameter `S__clamp`, the switch of the clamp (0 off, 1 on),
//! - the parameter `S__clamp_slope`, the rate of change of the target: of the
//!   concentration for a target `[S]`, of the amount for a target `S`,
//! - the reaction `S__clamp_rate`, which gives `S` what holds it on its
//!   target: `S__clamp * (slope - net)`, where `net` is the rate the other
//!   reactions of the model change `S` with.
//!
//! With the switch on, the rate of `S` is the slope of the target whatever
//! the model does, so `S` stays where a change of the simulation put it, and
//! the rate of the reaction is the infusion which is needed (negative for a
//! removal). With the switch off the reaction is zero and the model is the
//! one it was. The result is an ordinary system of differential equations:
//! the constraint of the clamp is differentiated once by construction, so no
//! algebraic equation is left to solve.
use crate::{Document, Error, Result, extensions::escape, valid_sid};
use roxmltree::Node;
use sbmlsim_sbml::math::MATHML_NS;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::ops::Range;

type Element<'a> = Node<'a, 'a>;

/// The lists of a model of Level 3 in the order of its schema.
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

fn invalid(message: impl Into<String>) -> Error {
    Error::Request(message.into())
}

fn child<'a>(parent: Element<'a>, ns: &str, name: &str) -> Option<Element<'a>> {
    parent.children().find(|n| n.has_tag_name((ns, name)))
}

fn core<'a>(node: Element<'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.namespace().is_none() && a.name() == name)
        .map(|a| a.value())
}

/// The id of the switch of the clamp of a species.
pub fn switch_id(species: &str) -> String {
    format!("{species}__clamp")
}

/// The id of the slope of the target of the clamp of a species.
pub fn slope_id(species: &str) -> String {
    format!("{species}__clamp_slope")
}

/// The id of the reaction of the clamp of a species, whose rate is the infusion.
pub fn rate_id(species: &str) -> String {
    format!("{species}__clamp_rate")
}

/// A target as it is given: `S` holds the amount, `[S]` the concentration.
struct Target<'a> {
    species: &'a str,
    concentration: bool,
}

impl<'a> Target<'a> {
    fn parse(text: &'a str) -> Result<Self> {
        let (species, concentration) = match text.strip_prefix('[') {
            Some(rest) => (
                rest.strip_suffix(']').ok_or_else(|| {
                    invalid(format!(
                        "The clamp target '{text}' is no species 'S' or concentration '[S]'."
                    ))
                })?,
                true,
            ),
            None => (text, false),
        };
        if !valid_sid(species) {
            return Err(invalid(format!(
                "The clamp target '{text}' is no species 'S' or concentration '[S]'."
            )));
        }
        Ok(Self {
            species,
            concentration,
        })
    }
}

/// What the edit reads of the model.
struct Model<'a> {
    node: Element<'a>,
    ns: &'a str,
    /// The elements of the lists of the model and the species references, by id.
    ids: HashSet<&'a str>,
    elements: HashMap<&'a str, Element<'a>>,
    /// What an assignment rule or a rate rule determines.
    ruled: HashMap<&'a str, &'static str>,
    /// The assignment rules by their variable.
    assignments: HashMap<&'a str, Element<'a>>,
    /// What a rate rule or an event assignment changes in time.
    moved: HashSet<&'a str>,
    /// What an initial assignment, a rule or an event assignment sets.
    assigned: HashSet<&'a str>,
    units: HashMap<&'a str, Element<'a>>,
    reactions: Vec<Element<'a>>,
}

impl<'a> Model<'a> {
    fn new(node: Element<'a>, ns: &'a str) -> Self {
        let mut model = Self {
            node,
            ns,
            ids: HashSet::new(),
            elements: HashMap::new(),
            ruled: HashMap::new(),
            assignments: HashMap::new(),
            moved: HashSet::new(),
            assigned: HashSet::new(),
            units: HashMap::new(),
            reactions: Vec::new(),
        };
        let core_children = |parent: Element<'a>| {
            parent
                .children()
                .filter(move |n| n.tag_name().namespace() == Some(ns))
        };
        for list in core_children(node) {
            for element in core_children(list) {
                let kind = element.tag_name().name();
                if kind == "unitDefinition" {
                    if let Some(id) = core(element, "id") {
                        model.units.insert(id, element);
                    }
                    continue;
                }
                if let Some(id) = core(element, "id") {
                    model.ids.insert(id);
                    model.elements.insert(id, element);
                }
                match kind {
                    "initialAssignment" => {
                        model.assigned.extend(core(element, "symbol"));
                    }
                    "assignmentRule" | "rateRule" => {
                        if let Some(variable) = core(element, "variable") {
                            let rate = kind == "rateRule";
                            model.ruled.insert(
                                variable,
                                if rate {
                                    "a rate rule"
                                } else {
                                    "an assignment rule"
                                },
                            );
                            model.assigned.insert(variable);
                            if rate {
                                model.moved.insert(variable);
                            } else {
                                model.assignments.insert(variable, element);
                            }
                        }
                    }
                    "event" => {
                        for assignment in element
                            .descendants()
                            .filter(|n| n.has_tag_name((ns, "eventAssignment")))
                        {
                            if let Some(variable) = core(assignment, "variable") {
                                model.assigned.insert(variable);
                                model.moved.insert(variable);
                            }
                        }
                    }
                    "reaction" => {
                        model.reactions.push(element);
                        model.ids.extend(
                            element
                                .descendants()
                                .filter(|n| n.tag_name().namespace() == Some(ns))
                                .filter(|n| {
                                    matches!(
                                        n.tag_name().name(),
                                        "speciesReference" | "modifierSpeciesReference"
                                    )
                                })
                                .filter_map(|n| core(n, "id")),
                        );
                    }
                    _ => {}
                }
            }
        }
        model
    }

    /// Whether the value of an element can change in the time of a simulation.
    ///
    /// The target of a rate rule or of an event assignment, a species which
    /// reactions change, the rate of a reaction, and what an assignment rule
    /// computes from one of these, from the time or from a delay. A value
    /// which only a change of a simulation sets does not change in time.
    fn changes_in_time(&self, id: &'a str, seen: &mut HashSet<&'a str>) -> bool {
        if !seen.insert(id) {
            return false;
        }
        if self.moved.contains(id) {
            return true;
        }
        if let Some(rule) = self.assignments.get(id) {
            return rule.descendants().any(|n| {
                if n.has_tag_name((MATHML_NS, "csymbol")) {
                    // the time, a delay and a rate of change; not the constant of Avogadro
                    return !n
                        .attribute("definitionURL")
                        .is_some_and(|url| url.ends_with("/avogadro"));
                }
                n.has_tag_name((MATHML_NS, "ci"))
                    && n.text()
                        .is_some_and(|text| self.changes_in_time(text.trim(), seen))
            });
        }
        let Some(element) = self.elements.get(id) else {
            return false;
        };
        let fixed = |key| core(*element, key).is_some_and(|v| v.trim() == "true");
        match element.tag_name().name() {
            "reaction" => true,
            "species" => !(fixed("constant") || fixed("boundaryCondition")),
            _ => false,
        }
    }

    /// The units of a unit: of its definition, or the base unit it names.
    ///
    /// `sign` is the sign of the exponents, `-1.0` for a unit of the
    /// denominator.
    fn unit_factors(&self, unit: &str, sign: f64, out: &mut String) -> Result<()> {
        let Some(definition) = self.units.get(unit) else {
            write!(
                out,
                r#"<unit kind="{}" exponent="{sign}" scale="0" multiplier="1"/>"#,
                escape(unit)
            )
            .unwrap();
            return Ok(());
        };
        for factor in definition
            .descendants()
            .filter(|n| n.has_tag_name((self.ns, "unit")))
        {
            let kind = core(factor, "kind")
                .ok_or_else(|| Error::Invalid(format!("A unit of '{unit}' has no kind.")))?;
            let exponent: f64 = core(factor, "exponent")
                .unwrap_or("1")
                .trim()
                .parse()
                .map_err(|_| {
                    Error::Invalid(format!("A unit of '{unit}' has no number as exponent."))
                })?;
            write!(
                out,
                r#"<unit kind="{}" exponent="{}" scale="{}" multiplier="{}"/>"#,
                escape(kind),
                sign * exponent,
                escape(core(factor, "scale").unwrap_or("0")),
                escape(core(factor, "multiplier").unwrap_or("1")),
            )
            .unwrap();
        }
        Ok(())
    }

    /// The unit of the size of a compartment, `None` if the model states none.
    fn size_unit(&self, compartment: Element<'a>) -> Option<&'a str> {
        core(compartment, "units").or_else(|| {
            let key = match core(compartment, "spatialDimensions")?.trim() {
                "3" | "3.0" => "volumeUnits",
                "2" | "2.0" => "areaUnits",
                "1" | "1.0" => "lengthUnits",
                _ => return None,
            };
            core(self.node, key)
        })
    }
}

/// The additions of one clamp.
#[derive(Default)]
struct Additions {
    units: String,
    parameters: String,
    reactions: String,
}

/// The term of a species reference in the net rate of its species.
fn stoichiometry(model: &Model, reference: Element, species: &str) -> Result<String> {
    let id = core(reference, "id");
    let value = core(reference, "stoichiometry");
    match (id, value) {
        (Some(id), _) if value.is_none() || model.assigned.contains(id) => {
            Ok(format!("<ci>{}</ci>", escape(id)))
        }
        (_, Some(value)) => {
            let number: f64 = value.trim().parse().map_err(|_| {
                Error::Invalid(format!(
                    "The stoichiometry '{value}' of '{species}' is no number."
                ))
            })?;
            Ok(format!("<cn>{number}</cn>"))
        }
        (None, None) => Err(Error::Invalid(format!(
            "A reaction has '{species}' without a stoichiometry."
        ))),
        (Some(_), None) => unreachable!(),
    }
}

/// The rate the reactions of the model change a species with, `None` without one.
fn net_rate(model: &Model, species: &str) -> Result<Option<String>> {
    let mut terms = Vec::new();
    for reaction in &model.reactions {
        if child(*reaction, model.ns, "kineticLaw").is_none() {
            continue;
        }
        let mut participants = Vec::new();
        for (list, negative) in [("listOfReactants", true), ("listOfProducts", false)] {
            participants.extend(
                child(*reaction, model.ns, list)
                    .into_iter()
                    .flat_map(|l| l.children())
                    .filter(|n| n.has_tag_name((model.ns, "speciesReference")))
                    .filter(|n| core(*n, "species") == Some(species))
                    .map(|n| (n, negative)),
            );
        }
        if participants.is_empty() {
            continue;
        }
        let id = core(*reaction, "id")
            .ok_or_else(|| Error::Invalid(format!("A reaction of '{species}' has no id.")))?;
        for (reference, negative) in participants {
            let factor = stoichiometry(model, reference, species)?;
            let mut term = if factor == "<cn>1</cn>" {
                format!("<ci>{}</ci>", escape(id))
            } else {
                format!("<apply><times/>{factor}<ci>{}</ci></apply>", escape(id))
            };
            if negative {
                term = format!("<apply><minus/>{term}</apply>");
            }
            terms.push(term);
        }
    }
    Ok(match terms.len() {
        0 => None,
        1 => terms.pop(),
        _ => Some(format!("<apply><plus/>{}</apply>", terms.concat())),
    })
}

fn add_clamp(model: &Model, version: &str, target: &Target, out: &mut Additions) -> Result<()> {
    let sid = target.species;
    let ns = model.ns;
    let species = model
        .elements
        .get(sid)
        .copied()
        .filter(|n| n.has_tag_name((ns, "species")))
        .ok_or_else(|| {
            invalid(format!(
                "'{sid}' is no species of the model, it cannot be clamped."
            ))
        })?;
    for (key, what) in [
        ("boundaryCondition", "a boundary condition"),
        ("constant", "constant"),
    ] {
        if core(species, key).is_some_and(|v| v.trim() == "true") {
            return Err(invalid(format!(
                "The species '{sid}' is {what}: no reaction changes it, so there is nothing to clamp; set it with a change."
            )));
        }
    }
    if let Some(rule) = model.ruled.get(sid) {
        return Err(invalid(format!(
            "The species '{sid}' is determined by {rule} of the model, it cannot be clamped."
        )));
    }
    let (switch, slope, rate) = (switch_id(sid), slope_id(sid), rate_id(sid));
    let unit = format!("{slope}_unit");
    for id in [&switch, &slope, &rate] {
        if model.ids.contains(id.as_str()) {
            return Err(invalid(format!(
                "The model has '{id}' already, which the clamp of '{sid}' adds."
            )));
        }
    }
    if model.units.contains_key(unit.as_str()) {
        return Err(invalid(format!(
            "The model has the unit '{unit}' already, which the clamp of '{sid}' adds."
        )));
    }
    let compartment_id = core(species, "compartment")
        .ok_or_else(|| Error::Invalid(format!("The species '{sid}' has no compartment.")))?;
    let mut target_rate = format!("<ci>{slope}</ci>");
    let mut size_unit = None;
    if target.concentration {
        let compartment = model
            .elements
            .get(compartment_id)
            .copied()
            .filter(|n| n.has_tag_name((ns, "compartment")))
            .ok_or_else(|| {
                Error::Invalid(format!(
                    "The compartment '{compartment_id}' of '{sid}' is missing."
                ))
            })?;
        if model.changes_in_time(compartment_id, &mut HashSet::new()) {
            return Err(invalid(format!(
                "The size of the compartment '{compartment_id}' of '{sid}' changes in time, so a clamp cannot hold the concentration '[{sid}]'; clamp the amount '{sid}'."
            )));
        }
        target_rate = format!(
            "<apply><times/>{target_rate}<ci>{}</ci></apply>",
            escape(compartment_id)
        );
        size_unit = Some(model.size_unit(compartment));
    }
    if let Some(factor) = core(species, "conversionFactor").or(core(model.node, "conversionFactor"))
    {
        target_rate = format!(
            "<apply><divide/>{target_rate}<ci>{}</ci></apply>",
            escape(factor)
        );
    }
    let substance = core(species, "substanceUnits").or(core(model.node, "substanceUnits"));
    let time = core(model.node, "timeUnits");
    let mut units = String::new();
    let stated = match (substance, time, size_unit) {
        (Some(substance), Some(time), None) => {
            model.unit_factors(substance, 1.0, &mut units)?;
            model.unit_factors(time, -1.0, &mut units)?;
            true
        }
        (Some(substance), Some(time), Some(Some(size))) => {
            model.unit_factors(substance, 1.0, &mut units)?;
            model.unit_factors(size, -1.0, &mut units)?;
            model.unit_factors(time, -1.0, &mut units)?;
            true
        }
        _ => false,
    };
    let what = if target.concentration {
        "concentration"
    } else {
        "amount"
    };
    let slope_units = if stated {
        write!(
            out.units,
            r#"<unitDefinition xmlns="{ns}" id="{unit}"><listOfUnits>{units}</listOfUnits></unitDefinition>"#
        )
        .unwrap();
        format!(r#" units="{unit}""#)
    } else {
        String::new()
    };
    write!(
        out.parameters,
        r#"<parameter xmlns="{ns}" id="{switch}" name="clamp of {sid} (0 off, 1 on)" value="0" units="dimensionless" constant="true"/><parameter xmlns="{ns}" id="{slope}" name="rate of change of the clamped {what} of {sid}" value="0"{slope_units} constant="true"/>"#
    )
    .unwrap();
    let held = match net_rate(model, sid)? {
        Some(net) => format!("<apply><minus/>{target_rate}{net}</apply>"),
        None => target_rate,
    };
    // Level 3 Version 1 requires the attribute `fast`, Version 2 deprecates it.
    let fast = if version == "1" {
        r#" fast="false""#
    } else {
        ""
    };
    write!(
        out.reactions,
        r#"<reaction xmlns="{ns}" id="{rate}" name="infusion of the clamp of {sid}" reversible="true"{fast} compartment="{}"><listOfProducts><speciesReference species="{sid}" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math xmlns="{MATHML_NS}"><apply><times/><ci>{switch}</ci>{held}</apply></math></kineticLaw></reaction>"#,
        escape(compartment_id)
    )
    .unwrap();
    Ok(())
}

fn qname(raw: &str) -> &str {
    raw[1..]
        .split([' ', '\t', '\n', '\r', '/', '>'])
        .next()
        .unwrap()
}

/// The edit which puts content into a list of the model, creating the list
/// at its place in the order of the schema when the model has none.
fn into_list(xml: &str, model: &Model, name: &str, content: &str) -> (Range<usize>, String) {
    if let Some(list) = child(model.node, model.ns, name) {
        return append(xml, list, content);
    }
    let created = format!(r#"<{name} xmlns="{}">{content}</{name}>"#, model.ns);
    let position = LISTS.iter().position(|l| *l == name).unwrap();
    let later = &LISTS[position + 1..];
    match model.node.children().find(|n| {
        n.is_element()
            && (n.tag_name().namespace() != Some(model.ns) || later.contains(&n.tag_name().name()))
    }) {
        Some(next) => {
            let pos = next.range().start;
            (pos..pos, created)
        }
        None => append(xml, model.node, &created),
    }
}

/// The edit which puts content at the end of an element.
fn append(xml: &str, node: Element, content: &str) -> (Range<usize>, String) {
    let span = node.range();
    let raw = &xml[span.clone()];
    if raw.ends_with("/>") {
        (
            span.end - 2..span.end,
            format!(">{content}</{}>", qname(raw)),
        )
    } else {
        let pos = span.start + raw.rfind("</").unwrap();
        (pos..pos, content.to_owned())
    }
}

/// Add the ideal clamp of species to a model of Level 3, see the module.
///
/// A target is the id of a species, `S`, whose amount the clamp holds, or
/// `[S]`, whose concentration it holds. Refused, naming the species: a target
/// which is no species, a species which is a boundary condition, constant or
/// determined by a rule, a concentration in a compartment whose size changes
/// in time (by a rate rule, an event or an assignment rule which reads what
/// changes in time), a species given twice, and a model which has one of the new ids
/// (`S__clamp`, `S__clamp_slope`, `S__clamp_rate`, the unit
/// `S__clamp_slope_unit`) already. No targets give the document as it is.
pub fn clamp(xml: &str, targets: &[String]) -> Result<String> {
    if targets.is_empty() {
        return Ok(xml.to_owned());
    }
    let document = Document::parse(xml.to_owned())?;
    let root = document.root();
    let ns = root.tag_name().namespace().unwrap_or_default();
    if root.attribute("level") != Some("3") {
        return Err(Error::Unsupported(
            "a clamp needs a model of SBML Level 3, whose math reads the rate of a reaction by its id".into(),
        ));
    }
    let version = root.attribute("version").unwrap_or("2");
    let node =
        child(root, ns, "model").ok_or_else(|| invalid("The document has no model to clamp."))?;
    let model = Model::new(node, ns);
    let mut additions = Additions::default();
    let mut clamped = HashSet::new();
    for text in targets {
        let target = Target::parse(text)?;
        if !clamped.insert(target.species) {
            return Err(invalid(format!(
                "The species '{}' is clamped twice.",
                target.species
            )));
        }
        add_clamp(&model, version, &target, &mut additions)?;
    }
    // In the order of the schema, which a stable sort keeps for the lists
    // which are created at one position.
    let mut edits = Vec::new();
    for (name, content) in [
        ("listOfUnitDefinitions", &additions.units),
        ("listOfParameters", &additions.parameters),
        ("listOfReactions", &additions.reactions),
    ] {
        if !content.is_empty() {
            edits.push(into_list(xml, &model, name, content));
        }
    }
    edits.sort_by_key(|(span, _)| span.start);
    let mut cursor = 0;
    let mut out = String::with_capacity(xml.len() + 4096);
    for (span, text) in edits {
        if span.start < cursor {
            return Err(Error::Invalid("overlapping SBML edits".into()));
        }
        out.push_str(&xml[cursor..span.start]);
        out.push_str(&text);
        cursor = span.end;
    }
    out.push_str(&xml[cursor..]);
    Ok(Document::parse(out)?.into_xml())
}
