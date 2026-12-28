//! Strict projection of the representable Level 3 Core subset into the build schema.
//! The caller falls back to its full parser on any error, including extra metadata.
use crate::{Error, Result, extensions, parse_xml, valid_sid};
use roxmltree::Node;
use sbmlsim_sbml::math::MATHML_NS;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Build host values directly while walking the checked tree. A host may consume
/// each complete list item immediately unless packages still need its fields.
pub trait Projection {
    type Value;
    fn scalar(&self, value: impl Serialize) -> Result<Self::Value>;
    fn object(&self, fields: Vec<(&str, Self::Value)>) -> Result<Self::Value>;
    fn array(&self, items: Vec<Self::Value>) -> Result<Self::Value>;
    fn add_lists(&self, extensions: &mut Self::Value, lists: Self::Value) -> Result<()>;

    fn item(&self, _tag: &str, value: Self::Value) -> Result<Self::Value> {
        Ok(value)
    }

    fn formula(&self, mathml: &str, text: String) -> Result<Self::Value> {
        self.object(vec![
            ("mathml", self.scalar(mathml)?),
            ("formula", self.scalar(text)?),
        ])
    }
}

struct Json;

impl Projection for Json {
    type Value = Value;
    fn scalar(&self, value: impl Serialize) -> Result<Value> {
        serde_json::to_value(value).map_err(|e| Error::Invalid(e.to_string()))
    }
    fn object(&self, fields: Vec<(&str, Value)>) -> Result<Value> {
        Ok(Value::Object(
            fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        ))
    }
    fn array(&self, items: Vec<Value>) -> Result<Value> {
        Ok(Value::Array(items))
    }
    fn add_lists(&self, extensions: &mut Value, lists: Value) -> Result<()> {
        extensions["lists"] = lists;
        Ok(())
    }
}

type Fields<'a, P> = Vec<(&'a str, <P as Projection>::Value)>;

fn unsupported(context: &str) -> Error {
    Error::Unsupported(format!("cannot project {context} without loss"))
}

const MODEL_LISTS: &[(&str, &str, &str)] = &[
    ("listOfUnitDefinitions", "unitDefinition", "units"),
    ("listOfCompartments", "compartment", "compartments"),
    ("listOfSpecies", "species", "species"),
    ("listOfParameters", "parameter", "parameters"),
    (
        "listOfFunctionDefinitions",
        "functionDefinition",
        "functions",
    ),
    (
        "listOfInitialAssignments",
        "initialAssignment",
        "assignments",
    ),
    ("listOfRules", "rule", "rules"),
    ("listOfConstraints", "constraint", "constraints"),
    ("listOfReactions", "reaction", "reactions"),
    ("listOfEvents", "event", "events"),
];

/// The first set is mandatory. Any attribute outside both sets triggers fallback.
fn fields(tag: &str, version: u8) -> (&'static [&'static str], &'static [&'static str]) {
    match tag {
        "model" => (
            &["id"],
            &[
                "timeUnits",
                "lengthUnits",
                "areaUnits",
                "volumeUnits",
                "extentUnits",
                "substanceUnits",
                "conversionFactor",
            ],
        ),
        "unitDefinition" | "functionDefinition" => (&["id"], &[]),
        "unit" => (&["kind", "scale", "exponent", "multiplier"], &[]),
        "compartment" => (&["id", "constant"], &["size", "spatialDimensions", "units"]),
        "species" => (
            &[
                "id",
                "compartment",
                "constant",
                "boundaryCondition",
                "hasOnlySubstanceUnits",
            ],
            &[
                "initialAmount",
                "initialConcentration",
                "substanceUnits",
                "conversionFactor",
            ],
        ),
        "parameter" => (&["id", "constant"], &["value", "units"]),
        "localParameter" => (&["id"], &["value", "units"]),
        "initialAssignment" => (&["symbol"], &[]),
        "assignmentRule" | "rateRule" | "eventAssignment" => (&["variable"], &[]),
        "reaction" if version == 1 => (&["id", "reversible", "fast"], &["compartment"]),
        "reaction" => (&["id", "reversible"], &["compartment"]),
        "speciesReference" => (&["species", "stoichiometry", "constant"], &["id"]),
        "modifierSpeciesReference" => (&["species"], &["id"]),
        "event" => (&["useValuesFromTriggerTime"], &["id"]),
        "trigger" => (&["initialValue", "persistent"], &[]),
        _ => (&[], &[]),
    }
}

// All accepted attributes come from the closed vocabulary in fields().
fn key(name: &str) -> &str {
    match name {
        "metaid" => "meta_id",
        "sboTerm" => "sbo_term",
        "timeUnits" => "time_units",
        "lengthUnits" => "length_units",
        "areaUnits" => "area_units",
        "volumeUnits" => "volume_units",
        "extentUnits" => "extent_units",
        "substanceUnits" => "substance_units",
        "conversionFactor" => "conversion_factor",
        "spatialDimensions" => "spatial_dimensions",
        "boundaryCondition" => "boundary_condition",
        "hasOnlySubstanceUnits" => "has_only_substance_units",
        "initialAmount" => "initial_amount",
        "initialConcentration" => "initial_concentration",
        "initialValue" => "initial_value",
        "useValuesFromTriggerTime" => "use_values_from_trigger_time",
        _ => name,
    }
}

pub(crate) const UNIT_KINDS: &[&str] = &[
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
];

fn attribute<P: Projection>(out: &P, name: &str, value: &str) -> Result<P::Value> {
    let bad = || unsupported(name);
    match name {
        "name" if !value.is_empty() => out.scalar(value),
        // XML IDs also allow dots and hyphens after the first character.
        "metaid"
            if value.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && value
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.')) =>
        {
            out.scalar(value)
        }
        "kind" => {
            if !UNIT_KINDS.contains(&value) {
                return Err(bad());
            }
            out.scalar(value)
        }
        "sboTerm" => {
            let digits = value
                .strip_prefix("SBO:")
                .filter(|s| s.len() == 7 && s.bytes().all(|b| b.is_ascii_digit()))
                .ok_or_else(bad)?;
            out.scalar(digits.parse::<u32>().map_err(|_| bad())?)
        }
        "constant"
        | "boundaryCondition"
        | "hasOnlySubstanceUnits"
        | "reversible"
        | "fast"
        | "useValuesFromTriggerTime"
        | "initialValue"
        | "persistent" => match value {
            "true" | "1" => out.scalar(true),
            "false" | "0" => out.scalar(false),
            _ => Err(bad()),
        },
        "scale" => out.scalar(value.parse::<i32>().map_err(|_| bad())?),
        "value"
        | "initialAmount"
        | "initialConcentration"
        | "size"
        | "stoichiometry"
        | "spatialDimensions"
        | "multiplier"
        | "exponent" => {
            let number = value.parse::<f64>().map_err(|_| bad())?;
            if !number.is_finite() {
                return Err(bad());
            }
            out.scalar(number)
        }
        _ if valid_sid(value) => out.scalar(value),
        _ => Err(bad()),
    }
}

pub(crate) fn lists(tag: &str) -> &'static [(&'static str, &'static str, &'static str)] {
    match tag {
        "model" => MODEL_LISTS,
        "unitDefinition" => &[("listOfUnits", "unit", "factors")],
        "event" => &[("listOfEventAssignments", "eventAssignment", "assignments")],
        "kineticLaw" => &[(
            "listOfLocalParameters",
            "localParameter",
            "local_parameters",
        )],
        "reaction" => &[
            ("listOfReactants", "speciesReference", "reactants"),
            ("listOfProducts", "speciesReference", "products"),
            ("listOfModifiers", "modifierSpeciesReference", "modifiers"),
        ],
        _ => &[],
    }
}

struct Decoder<'a, P> {
    out: P,
    xml: &'a str,
    version: u8,
    packages: Option<extensions::Packages>,
    factory: bool,
    core: &'a str,
    ids: HashSet<&'a str>,
    meta_ids: HashSet<&'a str>,
    unit_ids: HashSet<&'a str>,
}

impl<'a, P: Projection> Decoder<'a, P> {
    fn attributes(&mut self, node: Node<'a, '_>) -> Result<Fields<'a, P>> {
        let tag = node.tag_name().name();
        let (required, optional) = match tag {
            "sbml" => (&["level", "version"][..], &[][..]),
            "speciesReference" if self.packages.is_some() => {
                (&["species", "constant"][..], &["id", "stoichiometry"][..])
            }
            _ => fields(tag, self.version),
        };
        // Every projected object except a Unit factor has metadata. L3V2
        // generalizes id and name to SBase, including rules and their peers.
        let metadata = tag != "unit" || self.packages.is_some();
        let named =
            required.contains(&"id") || optional.contains(&"id") || metadata && self.version == 2;
        let mut obj = Vec::with_capacity(node.attributes().len() + lists(tag).len() + 2);
        if let Some(packages) = &self.packages {
            let ext = extensions::read(self.xml, node, self.core, packages, 0)?;
            if !ext.is_empty() {
                if !metadata {
                    return Err(unsupported("unit factor metadata"));
                }
                obj.push(("extensions", self.out.scalar(ext)?));
            }
            if tag == "speciesReference" && !node.has_attribute("stoichiometry") {
                obj.push(("stoichiometry", self.out.scalar(())?));
            }
        }
        for attr in node.attributes() {
            if self.packages.is_some()
                && (attr.namespace().is_some()
                    || tag == "sbml" && matches!(attr.name(), "level" | "version"))
            {
                continue;
            }

            let name = attr.name();
            if attr.namespace().is_some()
                || !(required.contains(&name)
                    || optional.contains(&name)
                    || named && matches!(name, "id" | "name")
                    || metadata && matches!(name, "metaid" | "sboTerm"))
            {
                return Err(unsupported(name));
            }
            let raw = attr.value();
            let unique = match (name, tag) {
                ("metaid", _) => self.meta_ids.insert(raw),
                ("id", "unitDefinition") => self.unit_ids.insert(raw),
                ("id", "localParameter") => true,
                ("id", _) => self.ids.insert(raw),
                _ => true,
            };
            if !unique {
                return Err(unsupported("duplicate identifier"));
            }
            let value = if self.packages.is_some()
                && matches!(
                    name,
                    "value" | "size" | "initialAmount" | "initialConcentration"
                )
                && matches!(raw, "INF" | "-INF" | "NaN")
            {
                self.out.scalar(raw)?
            } else {
                attribute(&self.out, name, raw)?
            };
            if name == "fast" {
                if matches!(raw, "false" | "0") {
                    continue;
                }
                if self.packages.is_none() {
                    return Err(unsupported("fast reaction"));
                }
            }
            obj.push((key(name), value));
        }
        if required.iter().any(|name| {
            !node.has_attribute(*name)
                && !(self.packages.is_some() && tag == "model" && *name == "id")
        }) || (node.has_attribute("initialAmount") && node.has_attribute("initialConcentration"))
        {
            return Err(unsupported(tag));
        }
        Ok(obj)
    }

    // Keep the XML as-is. The host checks expression syntax and arity.
    fn supports_math_node(&self, node: Node, root: Node) -> bool {
        const TAGS: &[&str] = &[
            "math",
            "apply",
            "ci",
            "cn",
            "sep",
            "csymbol",
            "lambda",
            "bvar",
            "piecewise",
            "piece",
            "otherwise",
            "eq",
            "neq",
            "gt",
            "lt",
            "geq",
            "leq",
            "plus",
            "minus",
            "times",
            "divide",
            "power",
            "root",
            "abs",
            "exp",
            "ln",
            "log",
            "floor",
            "ceiling",
            "factorial",
            "and",
            "or",
            "xor",
            "not",
            "degree",
            "logbase",
            "sin",
            "cos",
            "tan",
            "sec",
            "csc",
            "cot",
            "sinh",
            "cosh",
            "tanh",
            "sech",
            "csch",
            "coth",
            "arcsin",
            "arccos",
            "arctan",
            "arcsec",
            "arccsc",
            "arccot",
            "arcsinh",
            "arccosh",
            "arctanh",
            "arcsech",
            "arccsch",
            "arccoth",
            "true",
            "false",
            "notanumber",
            "pi",
            "infinity",
            "exponentiale",
        ];
        let tag = node.tag_name().name();
        if node.tag_name().namespace() != Some(MATHML_NS)
            || !(TAGS.contains(&tag)
                || self.version == 2
                    && matches!(tag, "min" | "max" | "quotient" | "rem" | "implies"))
        {
            return false;
        }
        match tag {
            "ci" | "cn" if node.text().unwrap_or_default().trim().is_empty() => return false,
            "lambda" | "apply" | "bvar" | "piecewise" | "piece" | "otherwise" | "degree"
            | "logbase"
                if node.first_element_child().is_none() =>
            {
                return false;
            }
            "math" if node != root => return false,
            _ => {}
        }
        if tag == "csymbol"
            && self
                .packages
                .as_ref()
                .is_some_and(|p| p.contains_key("distrib"))
            && node
                .attribute("definitionURL")
                .is_some_and(|u| u.starts_with("http://www.sbml.org/sbml/symbols/distrib/"))
        {
            return true;
        }
        if tag == "csymbol"
            && !matches!(
                node.attribute("definitionURL"),
                Some(
                    "http://www.sbml.org/sbml/symbols/time"
                        | "http://www.sbml.org/sbml/symbols/delay"
                        | "http://www.sbml.org/sbml/symbols/avogadro"
                        | "http://www.sbml.org/sbml/symbols/rateOf"
                )
            )
        {
            return false;
        }
        node.attributes()
            .all(|a| match (tag, a.namespace(), a.name()) {
                ("cn", Some(ns), "units") => ns == self.core && valid_sid(a.value()),
                ("cn", None, "type") => {
                    matches!(a.value(), "real" | "integer" | "rational" | "e-notation")
                }
                ("csymbol", None, "definitionURL") => true,
                ("csymbol", None, "encoding") => a.value() == "text",
                _ => false,
            })
    }

    fn math(&self, math: Node, function: bool) -> Result<P::Value> {
        let mut expressions = math.children().filter(Node::is_element);
        let first = expressions
            .next()
            .ok_or_else(|| unsupported("empty MathML"))?;
        if expressions.next().is_some()
            || first.has_tag_name("lambda") != function
            || math
                .children()
                .any(|n| n.is_text() && !n.text().unwrap_or_default().trim().is_empty())
            || !math
                .descendants()
                .filter(Node::is_element)
                .all(|n| self.supports_math_node(n, math))
        {
            return Err(unsupported("MathML"));
        }
        let raw = extensions::fragment(self.xml, math)?;
        if self.packages.is_none() && matches!(raw, std::borrow::Cow::Owned(_)) {
            return Err(unsupported("inherited MathML namespace"));
        }
        if self.factory
            && let Ok(text) = crate::formula::infix_node(math)
        {
            return self.out.formula(&raw, text);
        }
        self.out.scalar(raw)
    }

    fn list(&mut self, list: Option<Node<'a, '_>>, item: &str) -> Result<Vec<P::Value>> {
        let mut values = Vec::new();
        if let Some(list) = list {
            if self.packages.is_none() && list.attributes().len() != 0
                || list.children().any(|n| {
                    !n.is_element() && (!n.is_text() || !n.text().unwrap_or("").trim().is_empty())
                })
            {
                return Err(unsupported("list metadata"));
            }
            let mut targets = HashSet::new();
            for node in list.children().filter(Node::is_element) {
                let tag = node.tag_name().name();
                if self.packages.is_some()
                    && (node.tag_name().namespace() == Some(self.core)
                        && matches!(tag, "notes" | "annotation")
                        || node
                            .tag_name()
                            .namespace()
                            .is_some_and(|s| s != self.core && s != MATHML_NS))
                {
                    continue;
                }
                let expected = if item == "rule" {
                    matches!(tag, "assignmentRule" | "rateRule" | "algebraicRule")
                } else {
                    tag == item
                };
                if !expected || node.tag_name().namespace() != Some(self.core) {
                    return Err(unsupported(tag));
                }
                let target = match tag {
                    "localParameter" => node.attribute("id"),
                    "initialAssignment" => node.attribute("symbol"),
                    "assignmentRule" | "rateRule" | "eventAssignment" => node.attribute("variable"),
                    _ => None,
                };
                if let Some(id) = target
                    && !targets.insert(id)
                {
                    return Err(unsupported("duplicate list target"));
                }
                let fields = self.object(node)?;
                let value = self.out.object(fields)?;
                values.push(if self.packages.as_ref().is_some_and(|p| p.is_empty()) {
                    self.out.item(tag, value)?
                } else {
                    value
                });
            }
            if values.is_empty() && (self.packages.is_none() || self.version != 2) {
                return Err(unsupported("empty list"));
            }
        }
        Ok(values)
    }

    fn object(&mut self, node: Node<'a, '_>) -> Result<Fields<'a, P>> {
        let tag = node.tag_name().name();
        let mut obj = self.attributes(node)?;
        let mut children = HashMap::new();
        for child in node.children().filter(Node::is_element) {
            let name = child.tag_name().name();
            if self.packages.is_some()
                && (matches!(name, "notes" | "annotation")
                    && child.tag_name().namespace() == Some(self.core)
                    || child
                        .tag_name()
                        .namespace()
                        .is_some_and(|s| s != self.core && s != MATHML_NS))
            {
                continue;
            }
            let ns = if name == "math" { MATHML_NS } else { self.core };
            if child.tag_name().namespace() != Some(ns) || children.insert(name, child).is_some() {
                return Err(unsupported(name));
            }
        }
        let mut list_metadata = Vec::new();
        for &(name, item, field) in lists(tag) {
            let list = children.remove(name);
            if tag == "unitDefinition" && list.is_none() {
                return Err(unsupported(tag));
            }
            let values = self.list(list, item)?;
            if let Some(list) = list
                && self.packages.is_some()
            {
                let info = self.attributes(list)?;
                // An explicit empty list in L3V2 must survive rebuilding.
                if !info.is_empty() || values.is_empty() {
                    list_metadata.push((name, self.out.object(info)?));
                }
            }
            obj.push((field, self.out.array(values)?));
        }
        if !list_metadata.is_empty() {
            let ext = if let Some(i) = obj.iter().position(|(key, _)| *key == "extensions") {
                &mut obj[i].1
            } else {
                obj.push(("extensions", self.out.object(Vec::new())?));
                &mut obj.last_mut().unwrap().1
            };
            self.out.add_lists(ext, self.out.object(list_metadata)?)?;
        }
        // Keep metadata on merged children separate from their parent's fields.
        let nested = match tag {
            "unit" => Some("metadata"),
            "kineticLaw" => Some("kinetic_law_metadata"),
            "trigger" => Some("trigger_metadata"),
            "delay" => Some("delay_metadata"),
            "priority" => Some("priority_metadata"),
            _ => None,
        };
        if let Some(key) = nested {
            let metadata: Vec<_> = obj
                .extract_if(.., |(k, _)| {
                    matches!(*k, "id" | "name" | "meta_id" | "sbo_term" | "extensions")
                })
                .collect();
            if !metadata.is_empty() {
                obj.push((key, self.out.object(metadata)?));
            }
        }
        match tag {
            "model" => {
                obj.push(("version", self.out.scalar(self.version)?));
            }
            "reaction" => {
                if let Some(law) = children.remove("kineticLaw") {
                    obj.extend(self.object(law)?);
                } else {
                    obj.push(("local_parameters", self.out.array(Vec::new())?));
                }
            }
            "event" => {
                let mut empty = Vec::new();
                for part in ["trigger", "delay", "priority"] {
                    if let Some(child) = children.remove(part) {
                        let mut nested = self.object(child)?;
                        if let Some(i) = nested.iter().position(|(key, _)| *key == "math") {
                            obj.push((part, nested.swap_remove(i).1));
                        } else {
                            empty.push(self.out.scalar(part)?);
                        }
                        obj.extend(nested);
                    } else if part == "trigger" && (self.version == 1 || self.packages.is_none()) {
                        return Err(unsupported("event without trigger"));
                    }
                }
                if !empty.is_empty() {
                    obj.push(("empty_math", self.out.array(empty)?));
                }
            }
            "initialAssignment" | "assignmentRule" | "rateRule" | "algebraicRule"
            | "eventAssignment" | "trigger" | "delay" | "priority" | "constraint"
            | "functionDefinition" | "kineticLaw"
                if self.packages.is_some()
                    && self.version == 2
                    && !children.contains_key("math") =>
            {
                if tag == "kineticLaw" {
                    obj.push(("empty_kinetic_law", self.out.scalar(true)?));
                }
                if let Some(kind) = tag.strip_suffix("Rule") {
                    obj.push(("kind", self.out.scalar(kind)?));
                }
            }
            "functionDefinition" | "initialAssignment" | "assignmentRule" | "rateRule"
            | "algebraicRule" | "kineticLaw" | "trigger" | "priority" | "delay"
            | "eventAssignment" | "constraint" => {
                let math = children
                    .remove("math")
                    .ok_or_else(|| unsupported("missing math"))?;
                obj.push(("math", self.math(math, tag == "functionDefinition")?));
                if tag == "functionDefinition" {
                    obj.push(("arguments", self.out.array(Vec::new())?));
                }
                if let Some(kind) = tag.strip_suffix("Rule") {
                    obj.push(("kind", self.out.scalar(kind)?));
                }
            }
            _ => {}
        }
        if let Some(name) = children.keys().next() {
            return Err(unsupported(name));
        }
        Ok(obj)
    }
}

/// Read a plain Level 3 model. The host validates SBML semantics and MathML.
pub fn decode(xml: &str) -> Result<Value> {
    project(xml, false, false)
}

/// Project supported package and metadata content into the extended build schema.
/// The strict decoder stays separate for callers that only consume Core fields.
pub fn document(xml: &str) -> Result<Value> {
    project(xml, true, false)
}

/// Project for the mutable factory. Each supported Core expression carries
/// both its original standalone MathML and the formula for display. Expressions
/// that cannot be formatted retain the plain XML representation.
pub fn factory_document(xml: &str) -> Result<Value> {
    project(xml, true, true)
}

fn project(xml: &str, extended: bool, factory: bool) -> Result<Value> {
    let doc = parse_xml(xml)?;
    project_root(doc.root_element(), extended, factory)
}

pub(crate) fn project_root(root: Node, extended: bool, factory: bool) -> Result<Value> {
    project_into(root, extended, factory, Json)
}

/// A short-lived parse borrowing its XML from the host. Parsing can run
/// without the host interpreter, even when constructing items requires it.
pub struct FactorySource<'a>(roxmltree::Document<'a>);

impl<'a> FactorySource<'a> {
    pub fn parse(xml: &'a str) -> Result<Self> {
        parse_xml(xml).map(Self)
    }

    pub fn project<P: Projection>(&self, out: P) -> Result<P::Value> {
        project_into(self.0.root_element(), true, true, out)
    }
}

pub(crate) fn project_into<P: Projection>(
    root: Node,
    extended: bool,
    factory: bool,
    out: P,
) -> Result<P::Value> {
    let doc = root.document();
    let xml = doc.input_text();
    let (version, core) = match root.attribute("version") {
        Some("1") => (1, "http://www.sbml.org/sbml/level3/version1/core"),
        Some("2") => (2, "http://www.sbml.org/sbml/level3/version2/core"),
        _ => return Err(unsupported("SBML version")),
    };
    if !root.has_tag_name((core, "sbml"))
        || root.attribute("level") != Some("3")
        || !extended
            && (root.attributes().len() != 2 || root.attributes().any(|a| a.namespace().is_some()))
    {
        return Err(unsupported("SBML root"));
    }
    if !extended {
        for n in doc.descendants() {
            if n.is_pi()
                || n.is_comment()
                || n.is_text()
                    && !n.text().unwrap_or_default().trim().is_empty()
                    && n.parent_element().and_then(|p| p.tag_name().namespace()) != Some(MATHML_NS)
                || n.is_element()
                    && n.namespaces()
                        .any(|ns| ns.uri() != core && ns.uri() != MATHML_NS)
            {
                return Err(unsupported("non-core content"));
            }
        }
    }
    let packages = extended.then(|| extensions::packages(root)).transpose()?;
    let mut children = root.children().filter(Node::is_element).filter(|n| {
        !extended
            || (n.tag_name().namespace() == Some(core)
                && !matches!(n.tag_name().name(), "notes" | "annotation"))
            || n.tag_name().namespace() == Some(MATHML_NS)
    });
    let model = children
        .next()
        .filter(|n| n.has_tag_name((core, "model")))
        .ok_or_else(|| unsupported("model"))?;
    if children.next().is_some() {
        return Err(unsupported("multiple models or unexpected elements"));
    }
    let mut decoder = Decoder {
        out,
        xml,
        version,
        packages,
        factory,
        core,
        ids: HashSet::new(),
        meta_ids: HashSet::new(),
        unit_ids: HashSet::new(),
    };
    let mut definition = decoder.object(model)?;
    if extended {
        let metadata = decoder.attributes(root)?;
        if !metadata.is_empty() {
            definition.push(("document", decoder.out.object(metadata)?));
        }
        if let Some(packages) = decoder.packages
            && !packages.is_empty()
        {
            if packages.contains_key("qual")
                && matches!(
                    root.attribute((
                        "http://www.sbml.org/sbml/level3/version1/qual/version1",
                        "required"
                    )),
                    Some("false" | "0")
                )
            {
                definition.push(("qual_optional", decoder.out.scalar(true)?));
            }
            definition.push(("packages", decoder.out.scalar(packages)?));
        }
    }
    decoder.out.object(definition)
}

/// Project an FBC v1 model into the v2 definitions used by the mutable factory.
/// Preserve the raw v1 tree in document(). Bounds are ordered as in the source,
/// including a single shared parameter for an equality. Version 1 makes no
/// strictness claim. Ambiguous symbols and unsupported metadata require the host.
pub fn fbc_v2(xml: &str) -> Result<Value> {
    let mut model = document(xml)?;
    if model["packages"]["fbc"] != 1 {
        return Ok(model);
    }
    if model["packages"].as_object().is_none_or(|p| p.len() != 1) {
        return Err(unsupported("mixed FBC v1 packages"));
    }
    let mut ids = HashSet::new();
    let mut stack = vec![&model];
    while let Some(item) = stack.pop() {
        match item {
            Value::Object(object) => {
                for name in ["id", "fbc:id"] {
                    if let Some(id) = object.get(name).and_then(Value::as_str) {
                        ids.insert(id.to_owned());
                    }
                }
                stack.extend(object.values());
            }
            Value::Array(values) => stack.extend(values),
            _ => (),
        }
    }
    let mut reactions = HashMap::new();
    for (index, r) in model["reactions"].as_array().unwrap().iter().enumerate() {
        let id = r["id"]
            .as_str()
            .ok_or_else(|| unsupported("reaction without id"))?;
        if reactions.insert(id.to_owned(), index).is_some() {
            return Err(unsupported("duplicate reaction"));
        }
    }
    let mut bounds = None;
    if let Some(groups) = model
        .get_mut("extensions")
        .and_then(|e| e.get_mut("children"))
        .and_then(Value::as_array_mut)
    {
        for i in (0..groups.len()).rev() {
            match groups[i]["tag"].as_str() {
                Some("fbc:listOfFluxBounds") if bounds.is_none() => bounds = Some(groups.remove(i)),
                Some("fbc:listOfObjectives") => (),
                _ => return Err(unsupported("FBC v1 extension")),
            }
        }
    }
    if let Some(group) = bounds {
        if group.as_object().unwrap().len() != 2 {
            return Err(unsupported("flux bound list metadata"));
        }
        for bound in group["children"]
            .as_array()
            .ok_or_else(|| unsupported("empty flux bounds"))?
        {
            if bound["tag"] != "fbc:fluxBound" || bound.as_object().unwrap().len() != 2 {
                return Err(unsupported("flux bound metadata"));
            }
            let attrs = bound["attributes"]
                .as_object()
                .ok_or_else(|| unsupported("flux bound attributes"))?;
            if attrs.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "id" | "fbc:id" | "fbc:reaction" | "fbc:operation" | "fbc:value"
                )
            }) || attrs
                .get("id")
                .is_some_and(|id| Some(id) != attrs.get("fbc:id"))
            {
                return Err(unsupported("flux bound attributes"));
            }
            let attr = |name: &str| {
                attrs
                    .get(name)
                    .and_then(Value::as_str)
                    .ok_or_else(|| unsupported("incomplete flux bound"))
            };
            let reaction = attr("fbc:reaction")?;
            let index = *reactions
                .get(reaction)
                .ok_or_else(|| unsupported("unresolved flux bound"))?;
            let op = attr("fbc:operation")?;
            let keys: &[&str] = match op {
                "greaterEqual" => &["fbc:lowerFluxBound"],
                "lessEqual" => &["fbc:upperFluxBound"],
                "equal" => &["fbc:lowerFluxBound", "fbc:upperFluxBound"],
                _ => return Err(unsupported("flux bound operation")),
            };
            let id = format!("fb_{reaction}_{op}");
            if !ids.insert(id.clone()) {
                return Err(unsupported("flux bound identifier collision"));
            }
            let raw = attr("fbc:value")?;
            let value = match raw {
                "INF" | "-INF" => Value::String(raw.into()),
                _ => raw
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(Value::from)
                    .ok_or_else(|| unsupported("flux bound value"))?,
            };
            for key in keys {
                let dest = &mut model["reactions"][index]["extensions"]["attributes"][*key];
                if !dest.is_null() {
                    return Err(unsupported("duplicate flux bound"));
                }
                *dest = Value::String(id.clone());
            }
            model["parameters"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!({"id":id,"value":value,"constant":true,"sbo_term":625}));
        }
    }
    model["packages"]["fbc"] = 2.into();
    model["extensions"]["attributes"]["fbc:strict"] = "false".into();
    Ok(model)
}
