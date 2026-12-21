//! Assignment rules for measured inputs, applied directly or through SBML comp.
//! Preserve the original XML of unrelated elements, including package data.
use crate::{
    Document, Error, MAX_INPUT, Result,
    extensions::{escape, standalone},
    formula, valid_sid,
};
use roxmltree::Node;
use sbmlsim_sbml::math::MATHML_NS;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write;
use std::ops::Range;

const COMP: &str = "http://www.sbml.org/sbml/level3/version1/comp/version1";
type Element<'a> = Node<'a, 'a>;

fn child<'a>(parent: Element<'a>, ns: &str, name: &str) -> Option<Element<'a>> {
    parent.children().find(|n| n.has_tag_name((ns, name)))
}

fn core<'a>(node: Element<'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.namespace().is_none() && a.name() == name)
        .map(|a| a.value())
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Request(message.into())
}

fn free_id(base: &str, taken: &HashSet<&str>) -> String {
    if !taken.contains(base) {
        return base.to_owned();
    }
    for i in 1.. {
        let candidate = format!("{base}_{i}");
        if !taken.contains(candidate.as_str()) {
            return candidate;
        }
    }
    unreachable!()
}

struct Plan<'a> {
    model: Element<'a>,
    ns: &'a str,
    elements: HashMap<&'a str, Element<'a>>,
    targets: Vec<Element<'a>>,
    initial: Vec<Element<'a>>,
    rules: String,
}

impl<'a> Plan<'a> {
    fn new(model: Element<'a>, ns: &'a str, rules: &[(String, String)], xid: &str) -> Result<Self> {
        let mut elements = HashMap::new();
        let mut determined = HashMap::new();
        for list in model
            .children()
            .filter(|n| n.tag_name().namespace() == Some(ns))
        {
            for node in list
                .children()
                .filter(|n| n.tag_name().namespace() == Some(ns))
            {
                if let Some(id) = core(node, "id")
                    && elements.insert(id, node).is_some()
                {
                    return Err(Error::Invalid(format!("Duplicate model element '{id}'.")));
                }
                match node.tag_name().name() {
                    "algebraicRule" => {
                        for ci in node
                            .descendants()
                            .filter(|n| n.has_tag_name((MATHML_NS, "ci")))
                        {
                            if let Some(text) = ci.text() {
                                determined.insert(text.trim(), "an algebraic rule".to_string());
                            }
                        }
                    }
                    "assignmentRule" | "rateRule" => {
                        if let Some(id) = core(node, "variable") {
                            determined.insert(
                                id,
                                if node.tag_name().name() == "assignmentRule" {
                                    "an assignment rule"
                                } else {
                                    "a rate rule"
                                }
                                .to_owned(),
                            );
                        }
                    }
                    "event" => {
                        for ea in node
                            .descendants()
                            .filter(|n| n.has_tag_name((ns, "eventAssignment")))
                        {
                            if let Some(id) = core(ea, "variable") {
                                determined.insert(
                                    id,
                                    format!(
                                        "an event assignment of the event '{}'",
                                        core(node, "id").unwrap_or("")
                                    ),
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let name = core(model, "id").unwrap_or("");
        if xid != "time" && !elements.contains_key(xid) {
            return Err(invalid(format!(
                "x of the interpolation, '{xid}', is not an element of the model '{name}'; name the first column 'time' or after the quantity of the model it is."
            )));
        }
        let mut targets = Vec::new();
        let mut selected = HashSet::new();
        let mut output = String::new();
        let scope = formula::Scope::from_names((xid != "time").then(|| xid.to_owned()), []);
        for (sid, formula) in rules {
            if !valid_sid(sid) || !selected.insert(sid.as_str()) {
                return Err(invalid(format!("Invalid or duplicate target '{sid}'.")));
            }
            if sid == xid {
                return Err(invalid(format!(
                    "'{sid}' is x of the interpolation, it cannot be driven."
                )));
            }
            let node = *elements.get(sid.as_str()).ok_or_else(|| {
                invalid(format!("'{sid}' is not an element of the model '{name}'."))
            })?;
            let kind = node.tag_name().name();
            if !matches!(kind, "compartment" | "parameter" | "species") {
                return Err(invalid(format!(
                    "'{sid}' is a {kind}; only a parameter, a species or a compartment can be driven."
                )));
            }
            if let Some(reason) = determined.get(sid.as_str()) {
                return Err(invalid(format!(
                    "'{sid}' is determined by {reason} of the model already; driving it would replace that, remove it first."
                )));
            }
            let math = scope.mathml(formula, &[], None, 2)?;
            write!(
                output,
                r#"<assignmentRule xmlns="{ns}" variable="{sid}">{math}</assignmentRule>"#
            )
            .unwrap();
            if output.len() > MAX_INPUT {
                return Err(Error::Limit("interpolation exceeds XML size limit".into()));
            }
            targets.push(node);
        }
        let initial = child(model, ns, "listOfInitialAssignments")
            .into_iter()
            .flat_map(|list| list.children())
            .filter(|n| {
                n.has_tag_name((ns, "initialAssignment"))
                    && core(*n, "symbol").is_some_and(|s| selected.contains(s))
            })
            .collect();
        Ok(Self {
            model,
            ns,
            elements,
            targets,
            initial,
            rules: output,
        })
    }

    fn direct(&self, xml: &str) -> Result<String> {
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        for node in &self.targets {
            for (key, value) in [("constant", "false"), ("boundaryCondition", "true")] {
                if key == "boundaryCondition" && node.tag_name().name() != "species" {
                    continue;
                }
                if let Some(a) = node
                    .attributes()
                    .find(|a| a.namespace().is_none() && a.name() == key)
                {
                    edits.push((a.range_value(), value.to_owned()));
                } else {
                    let pos = node.range().start + 1 + qname(&xml[node.range()]).len();
                    edits.push((pos..pos, format!(r#" {key}="{value}""#)));
                }
            }
        }
        if let Some(list) = child(self.model, self.ns, "listOfInitialAssignments") {
            if !self.initial.is_empty()
                && list
                    .children()
                    .filter(|n| n.has_tag_name((self.ns, "initialAssignment")))
                    .count()
                    == self.initial.len()
            {
                edits.push((list.range(), String::new()));
            } else {
                edits.extend(self.initial.iter().map(|n| (n.range(), String::new())));
            }
        }
        if let Some(list) = child(self.model, self.ns, "listOfRules") {
            let (span, text) = append(xml, list, &self.rules);
            edits.push((span, text));
        } else if !self.rules.is_empty() {
            let list = format!(
                r#"<listOfRules xmlns="{}">{}</listOfRules>"#,
                self.ns, self.rules
            );
            // Level 2 orders rules before constraints, reactions and events.
            if let Some(next) = self.model.children().find(|n| {
                n.is_element()
                    && (n.tag_name().namespace() != Some(self.ns)
                        || matches!(
                            n.tag_name().name(),
                            "listOfConstraints" | "listOfReactions" | "listOfEvents"
                        ))
            }) {
                let pos = next.range().start;
                edits.push((pos..pos, list));
            } else {
                edits.push(append(xml, self.model, &list));
            }
        }
        edits.sort_by_key(|(span, _)| span.start);
        let mut cursor = 0;
        let mut out = String::with_capacity(xml.len());
        for (span, text) in edits {
            if span.start < cursor {
                return Err(Error::Invalid("overlapping SBML edits".into()));
            }
            out.push_str(&xml[cursor..span.start]);
            out.push_str(&text);
            cursor = span.end;
        }
        out.push_str(&xml[cursor..]);
        Ok(out)
    }
}

fn qname(raw: &str) -> &str {
    raw[1..]
        .split([' ', '\t', '\n', '\r', '/', '>'])
        .next()
        .unwrap()
}

fn append(xml: &str, node: Node, content: &str) -> (Range<usize>, String) {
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

/// A comp placeholder uses the units of the source quantity. Reader
/// compartments also inherit their constant flag from the original.
#[derive(Default)]
struct Top {
    compartments: String,
    species: String,
    parameters: String,
    units: HashSet<String>,
}

impl Top {
    fn placeholder(&mut self, node: Element, driven: bool, reference: &str) -> Result<()> {
        let sid = escape(core(node, "id").unwrap());
        let kind = node.tag_name().name();
        let (out, attrs): (&mut String, &[&str]) = match kind {
            "species" => (
                &mut self.species,
                &["compartment", "hasOnlySubstanceUnits", "substanceUnits"],
            ),
            "compartment" => (
                &mut self.compartments,
                &["spatialDimensions", "size", "units"],
            ),
            "parameter" => (&mut self.parameters, &["units"]),
            _ => return Err(invalid(format!("Unsupported placeholder '{sid}'."))),
        };
        let constant = if driven {
            "false"
        } else {
            core(node, "constant").unwrap_or("true")
        };
        write!(out, r#"<{kind} id="{sid}" constant="{}""#, escape(constant)).unwrap();
        if kind == "species" {
            out.push_str(r#" boundaryCondition="true""#);
        }
        for key in attrs {
            if let Some(value) = core(node, key) {
                write!(out, r#" {key}="{}""#, escape(value)).unwrap();
                if matches!(*key, "units" | "substanceUnits") {
                    self.units.insert(value.to_owned());
                }
            }
        }
        if driven {
            write!(
                out,
                "><comp:listOfReplacedElements><comp:replacedElement {reference}/></comp:listOfReplacedElements>"
            )
            .unwrap();
        } else {
            write!(out, "><comp:replacedBy {reference}/>").unwrap();
        }
        write!(out, "</{kind}>").unwrap();
        Ok(())
    }
}

fn list(out: &mut String, name: &str, content: &str) {
    if !content.is_empty() {
        write!(out, "<{name}>{content}</{name}>").unwrap();
    }
}

fn embedded(xml: &str, model: Element, mid: &str) -> Result<String> {
    // Restore bindings inherited from the source document, then rename just
    // the outer element. Keep annotations, ports and all package contents.
    let mut definition = standalone(xml, model)?;
    let len = qname(&definition).len();
    if !definition.ends_with("/>") {
        let start = definition.rfind("</").unwrap() + 2;
        definition.replace_range(start..start + len, "comp:modelDefinition");
    }
    definition.replace_range(1..1 + len, "comp:modelDefinition");
    if core(model, "id").is_none() {
        definition.insert_str("<comp:modelDefinition".len(), &format!(r#" id="{mid}""#));
    }
    Ok(definition)
}

fn validate_composition(root: Element, reference: Option<&str>) -> Result<()> {
    if core(root, "level") != Some("3") {
        return Err(invalid(
            "The comp package requires SBML Level 3. Use `drive` for Level 2.",
        ));
    }
    if reference.is_none()
        && root.descendants().any(|n| {
            n.tag_name().namespace() == Some(COMP)
                && matches!(
                    n.tag_name().name(),
                    "submodel" | "modelDefinition" | "externalModelDefinition"
                )
        })
    {
        return Err(invalid(
            "A hierarchical model cannot be embedded; reference it from its file, embed=False.",
        ));
    }
    Ok(())
}

fn compose(
    xml: &str,
    root: Element,
    plan: &Plan,
    xid: &str,
    reference: Option<&str>,
) -> Result<String> {
    let model = plan.model;
    let ns = plan.ns;
    let taken: HashSet<_> = model.descendants().filter_map(|n| core(n, "id")).collect();
    let mid = core(model, "id")
        .map(str::to_owned)
        .unwrap_or_else(|| free_id("model", &taken));
    if !valid_sid(&mid) {
        return Err(Error::Invalid("invalid model id".into()));
    }
    let top_id = free_id(&format!("{mid}_driven"), &taken);
    let version = core(root, "version").unwrap();
    let mut out = format!(
        r#"<sbml xmlns="{ns}" xmlns:comp="{COMP}" level="3" version="{version}" comp:required="true""#
    );
    if reference.is_none() {
        for attr in root
            .attributes()
            .filter(|a| a.name() == "required" && a.namespace().is_some_and(|s| s != COMP))
        {
            let uri = attr.namespace().unwrap();
            let prefix = root
                .lookup_prefix(uri)
                .ok_or_else(|| invalid("missing package namespace"))?;
            write!(
                out,
                r#" xmlns:{prefix}="{}" {prefix}:required="{}""#,
                escape(uri),
                escape(attr.value())
            )
            .unwrap();
        }
    }
    write!(out, r#"><model id="{top_id}""#).unwrap();
    if reference.is_none() {
        for attr in model.attributes().filter(|a| a.name() == "strict") {
            if let Some(uri) = attr.namespace().filter(|s| s.contains("/fbc/")) {
                let prefix = root
                    .lookup_prefix(uri)
                    .ok_or_else(|| invalid("missing fbc namespace"))?;
                write!(out, r#" {prefix}:strict="{}""#, escape(attr.value())).unwrap();
            }
        }
    }
    let mut top = Top::default();
    for key in [
        "timeUnits",
        "substanceUnits",
        "extentUnits",
        "volumeUnits",
        "areaUnits",
        "lengthUnits",
    ] {
        if let Some(value) = core(model, key) {
            write!(out, r#" {key}="{}""#, escape(value)).unwrap();
            top.units.insert(value.to_owned());
        }
    }
    out.push('>');
    let ports: HashMap<_, _> = child(model, COMP, "listOfPorts")
        .into_iter()
        .flat_map(|l| l.children())
        .filter(|n| n.has_tag_name((COMP, "port")))
        .filter_map(|p| Some((p.attribute((COMP, "idRef"))?, p.attribute((COMP, "id"))?)))
        .collect();
    let point = |id: &str| {
        let dest = match ports.get(id) {
            Some(port) => format!(r#"comp:portRef="{}""#, escape(port)),
            None => format!(r#"comp:idRef="{}""#, escape(id)),
        };
        format!(r#"comp:submodelRef="{mid}" {dest}"#)
    };
    let mut readers = BTreeSet::new();
    let mut driven = HashSet::new();
    for node in &plan.targets {
        let id = core(*node, "id").unwrap();
        driven.insert(id);
        top.placeholder(*node, true, &point(id))?;
        if let Some(compartment) = core(*node, "compartment") {
            readers.insert(compartment);
        }
    }
    if xid != "time" {
        readers.insert(xid);
    }
    for id in readers.into_iter().filter(|id| !driven.contains(id)) {
        let node = *plan
            .elements
            .get(id)
            .ok_or_else(|| invalid(format!("Unknown compartment '{id}'.")))?;
        if node.has_tag_name((ns, "compartment")) {
            top.placeholder(node, false, &point(id))?;
        } else {
            write!(
                top.parameters,
                r#"<parameter id="{}" constant="false"><comp:replacedBy {}/></parameter>"#,
                escape(id),
                point(id)
            )
            .unwrap();
        }
    }
    let mut units = String::new();
    if let Some(definitions) = child(model, ns, "listOfUnitDefinitions") {
        for unit in definitions
            .children()
            .filter(|u| u.has_tag_name((ns, "unitDefinition")))
        {
            if core(unit, "id").is_some_and(|id| top.units.contains(id)) {
                units.push_str(&standalone(xml, unit)?);
            }
        }
    }
    list(&mut out, "listOfUnitDefinitions", &units);
    list(&mut out, "listOfCompartments", &top.compartments);
    list(&mut out, "listOfSpecies", &top.species);
    list(&mut out, "listOfParameters", &top.parameters);
    list(&mut out, "listOfRules", &plan.rules);
    write!(
        out,
        r#"<comp:listOfSubmodels><comp:submodel comp:id="{mid}" comp:modelRef="{mid}">"#
    )
    .unwrap();
    let mut deletions = String::new();
    for ia in &plan.initial {
        let symbol = core(*ia, "symbol").unwrap();
        let meta = core(*ia, "metaid")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                invalid(format!(
                    "'{symbol}' has an initial assignment without a metaid; give it a metaid or use `drive`."
                ))
            })?;
        write!(
            deletions,
            r#"<comp:deletion comp:metaIdRef="{}"/>"#,
            escape(meta)
        )
        .unwrap();
    }
    list(&mut out, "comp:listOfDeletions", &deletions);
    out.push_str("</comp:submodel></comp:listOfSubmodels></model>");
    if let Some(path) = reference {
        let extra = if core(model, "id").is_some() {
            format!(r#" comp:modelRef="{mid}""#)
        } else {
            String::new()
        };
        write!(
            out,
            r#"<comp:listOfExternalModelDefinitions><comp:externalModelDefinition comp:id="{mid}" comp:source="{}"{extra}/></comp:listOfExternalModelDefinitions>"#,
            escape(path)
        )
        .unwrap();
    } else {
        list(
            &mut out,
            "comp:listOfModelDefinitions",
            &embedded(xml, model, &mid)?,
        );
    }
    out.push_str("</sbml>");
    Ok(out)
}

/// Drive named targets with infix formulas. A composed model references the
/// supplied location or embeds the source model when no location is given.
/// Returns the resulting XML and the superseded initial assignment targets.
pub fn drive(
    xml: &str,
    rules: &[(String, String)],
    xid: &str,
    composed: bool,
    reference: Option<&str>,
) -> Result<(String, Vec<String>)> {
    let document = Document::parse(xml.to_owned())?;
    let root = document.root();
    let ns = root.tag_name().namespace().unwrap();
    let model =
        child(root, ns, "model").ok_or_else(|| invalid("The document has no model to drive."))?;
    if composed {
        validate_composition(root, reference)?;
    }
    let plan = Plan::new(model, ns, rules, xid)?;
    let result = if composed {
        compose(xml, root, &plan, xid, reference)?
    } else {
        plan.direct(xml)?
    };
    let removed = plan
        .initial
        .iter()
        .map(|n| core(*n, "symbol").unwrap().to_string())
        .collect();
    Ok((Document::parse(result)?.into_xml(), removed))
}
