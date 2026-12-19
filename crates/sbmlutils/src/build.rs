//! Typed SBML Level 3 Core authoring. See BUILD.md for the JSON contract.
use crate::{Error, Result, parse_xml, valid_sid};
use sbmlsim_sbml::{
    formula,
    math::{self, MATHML_NS, Node},
};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

fn yes() -> bool {
    true
}
fn one() -> f64 {
    1.0
}
fn latest() -> u8 {
    2
}

// Keep the JSON flat. Serde flatten is incompatible with deny_unknown_fields.
macro_rules! named {
    ($name:ident, $id:ty, $($fields:tt)*) => {
        #[derive(Debug, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            pub id: $id,
            pub name: Option<String>,
            pub meta_id: Option<String>,
            pub sbo_term: Option<u32>,
            $($fields)*
        }
        impl $name {
            fn start(&self, x: &mut Xml, tag: &str) -> Result<()> {
                x.open(tag);
                x.sid("id", Option::<String>::from(self.id.clone()).as_ref())?;
                if let Some(name) = &self.name { x.attr("name", name); }
                if let Some(meta) = &self.meta_id { x.attr("metaid", meta); }
                if let Some(sbo) = self.sbo_term {
                    if sbo > 9_999_999 {return Err(Error::Request(format!("invalid SBO term {sbo}")));}
                    x.attr("sboTerm", &format!("SBO:{sbo:07}"));
                }
                Ok(())
            }
        }
    };
}

named!(Model, String,
    #[serde(default="latest")] pub version: u8,
    pub document_notes: Option<String>,
    pub time_units: Option<String>,
    pub length_units: Option<String>,
    pub area_units: Option<String>,
    pub volume_units: Option<String>,
    pub extent_units: Option<String>,
    pub substance_units: Option<String>,
    pub conversion_factor: Option<String>,
    #[serde(default)] pub units: Vec<UnitDefinition>,
    #[serde(default)] pub compartments: Vec<Compartment>,
    #[serde(default)] pub species: Vec<Species>,
    #[serde(default)] pub parameters: Vec<Parameter>,
    #[serde(default)] pub functions: Vec<Function>,
    #[serde(default)] pub assignments: Vec<InitialAssignment>,
    #[serde(default)] pub rules: Vec<Rule>,
    #[serde(default)] pub constraints: Vec<Constraint>,
    #[serde(default)] pub reactions: Vec<Reaction>,
    #[serde(default)] pub events: Vec<Event>,
);
named!(UnitDefinition, String, pub factors: Vec<Factor>,);
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Factor {
    pub kind: String,
    #[serde(default = "one")]
    pub exponent: f64,
    #[serde(default)]
    pub scale: i32,
    #[serde(default = "one")]
    pub multiplier: f64,
}
named!(Compartment, String,
    pub size: Option<f64>,
    pub spatial_dimensions: Option<f64>,
    pub units: Option<String>,
    #[serde(default="yes")] pub constant: bool,
);
named!(Species, String,
    pub compartment: String,
    pub initial_amount: Option<f64>,
    pub initial_concentration: Option<f64>,
    pub substance_units: Option<String>,
    pub conversion_factor: Option<String>,
    #[serde(default)] pub constant: bool,
    #[serde(default)] pub boundary_condition: bool,
    #[serde(default)] pub has_only_substance_units: bool,
);
named!(Parameter, String,
    pub value: Option<f64>,
    pub units: Option<String>,
    #[serde(default="yes")] pub constant: bool,
);
named!(LocalParameter, String,
    pub value: Option<f64>,
    pub units: Option<String>,
);
named!(Function, String,
    #[serde(default)] pub arguments: Vec<String>,
    pub math: String,
);
// These types inherit id and name from SBase only in L3V2.
macro_rules! math_object {
    ($name:ident, $($fields:tt)*) => {
        named!($name, Option<String>, $($fields)*);
        impl $name {
            fn start_math(&self, x:&mut Xml, tag:&str)->Result<()> {
                if x.version == 1 && (self.id.is_some() || self.name.is_some()) {
                    return Err(Error::Unsupported(format!("Level 3 Version 1 does not permit id or name on {tag}")));
                }
                self.start(x,tag)
            }
        }
    };
}

math_object!(Metadata,);
math_object!(InitialAssignment, pub symbol:String, pub math:String,);
math_object!(VariableMath, pub variable:String, pub math:String,);
pub type EventAssignment = VariableMath;
math_object!(AlgebraicRule, pub math:String,);
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Rule {
    Assignment(VariableMath),
    Rate(VariableMath),
    Algebraic(AlgebraicRule),
}
math_object!(Constraint, pub math:String,pub message:Option<String>,);
named!(Reaction, String,
    pub compartment: Option<String>,
    #[serde(default)] pub reversible: bool,
    #[serde(default)] pub reactants: Vec<Reference>,
    #[serde(default)] pub products: Vec<Reference>,
    #[serde(default)] pub modifiers: Vec<Modifier>,
    pub math: Option<String>,
    pub kinetic_law_metadata: Option<Metadata>,
    #[serde(default)] pub local_parameters: Vec<LocalParameter>,
);
named!(Reference, Option<String>,
    pub species: String,
    #[serde(default="one")] pub stoichiometry: f64,
    #[serde(default="yes")] pub constant: bool,
);
named!(Modifier, Option<String>, pub species: String,);
named!(Event, Option<String>,
    pub trigger_metadata: Option<Metadata>,
    pub delay_metadata: Option<Metadata>,
    pub priority_metadata: Option<Metadata>,
    pub trigger: String,
    #[serde(default="yes")] pub initial_value: bool,
    #[serde(default="yes")] pub persistent: bool,
    #[serde(default="yes")] pub use_values_from_trigger_time: bool,
    pub delay: Option<String>,
    pub priority: Option<String>,
    #[serde(default)] pub assignments: Vec<EventAssignment>,
);
fn fragment<'a>(input: &'a str, ns: &str, tag: &str) -> Result<roxmltree::Document<'a>> {
    let doc = parse_xml(input)?;
    let root = doc.root_element();
    if !root.has_tag_name((ns, tag))
        || root.range() != (0..input.len())
        || root
            .descendants()
            .any(|n| n.is_pi() || (n.is_element() && n.tag_name().namespace() != Some(ns)))
    {
        return Err(Error::Request(format!(
            "expected a standalone <{tag}> in {ns}"
        )));
    }
    Ok(doc)
}

struct Xml {
    out: String,
    version: u8,
}
impl Xml {
    fn open_math(&mut self, tag: &str, metadata: &Option<Metadata>) -> Result<()> {
        if let Some(meta) = metadata {
            meta.start_math(self, tag)
        } else {
            self.open(tag);
            Ok(())
        }
    }

    fn open(&mut self, tag: &str) {
        write!(self.out, "<{tag}").unwrap();
    }
    fn close(&mut self, tag: &str) {
        writeln!(self.out, "</{tag}>").unwrap();
    }
    fn end(&mut self) {
        self.out.push_str("/>\n");
    }
    fn content(&mut self) {
        self.out.push('>');
    }
    fn escape(&mut self, value: &str) {
        for c in value.chars() {
            match c {
                '&' => self.out.push_str("&amp;"),
                '<' => self.out.push_str("&lt;"),
                '>' => self.out.push_str("&gt;"),
                '"' => self.out.push_str("&quot;"),
                '\n' => self.out.push_str("&#10;"),
                '\r' => self.out.push_str("&#13;"),
                '\t' => self.out.push_str("&#9;"),
                _ => self.out.push(c),
            }
        }
    }
    fn attr(&mut self, key: &str, value: &str) {
        write!(self.out, " {key}=\"").unwrap();
        self.escape(value);
        self.out.push('"');
    }
    fn sid(&mut self, key: &str, value: Option<&String>) -> Result<()> {
        if let Some(id) = value {
            if !valid_sid(id) {
                return Err(Error::Request(format!("invalid {key} {id:?}")));
            }
            self.attr(key, id);
        }
        Ok(())
    }
    fn number(&mut self, key: &str, value: Option<f64>) -> Result<()> {
        if let Some(v) = value {
            if !v.is_finite() {
                return Err(Error::Request(format!("nonfinite {key}")));
            }
            write!(self.out, " {key}=\"{v}\"").unwrap();
        }
        Ok(())
    }
    fn flag(&mut self, key: &str, v: bool) {
        write!(self.out, " {key}=\"{v}\"").unwrap();
    }
    fn list<T>(
        &mut self,
        tag: &str,
        items: &[T],
        emit: impl Fn(&mut Self, &T) -> Result<()>,
    ) -> Result<()> {
        if !items.is_empty() {
            writeln!(self.out, "<{tag}>").unwrap();
            for item in items {
                emit(self, item)?;
            }
            self.close(tag);
        }
        Ok(())
    }
    fn math(&mut self, expression: &str, params: Option<&[String]>) -> Result<()> {
        let input = expression.trim();
        if input.starts_with('<') {
            let doc = fragment(input, MATHML_NS, "math")?;
            let root = doc.root_element();
            let mut children = root.children().filter(|n| n.is_element());
            let first = children.next();
            if first.is_none()
                || children.next().is_some()
                || root
                    .children()
                    .any(|n| n.is_text() && !n.text().unwrap_or_default().trim().is_empty())
            {
                return Err(Error::Request(
                    "expected one MathML expression in <math>".into(),
                ));
            }
            if let Some(args) = params
                && (!args.is_empty() || !first.unwrap().has_tag_name("lambda"))
            {
                return Err(Error::Request(
                    "supply a MathML lambda without separate arguments".into(),
                ));
            }
            self.out.push_str(input);
        } else {
            // Bound recursion both in the infix parser and when walking left-deep trees.
            if input.len() > 16384 || input.matches(['(', '+', '-', '*', '/', '^']).count() > 64 {
                return Err(Error::Limit(
                    "infix expression too complex, use MathML".into(),
                ));
            }
            let mut node = formula::parse(input).map_err(Error::Request)?;
            if let Some(args) = params {
                if args.iter().any(|a| !valid_sid(a)) {
                    return Err(Error::Request("invalid argument identifier".into()));
                }
                node = Node::Lambda {
                    params: args.to_vec(),
                    body: Box::new(node),
                };
            }
            self.out.push_str(&math::to_mathml(&node));
        }
        Ok(())
    }
    fn finish_math(&mut self, tag: &str, expression: &str) -> Result<()> {
        self.content();
        self.math(expression, None)?;
        self.close(tag);
        Ok(())
    }
}

fn reference(x: &mut Xml, r: &Reference) -> Result<()> {
    r.start(x, "speciesReference")?;
    x.sid("species", Some(&r.species))?;
    x.number("stoichiometry", Some(r.stoichiometry))?;
    x.flag("constant", r.constant);
    x.end();
    Ok(())
}

fn reaction(x: &mut Xml, r: &Reaction) -> Result<()> {
    r.start(x, "reaction")?;
    x.sid("compartment", r.compartment.as_ref())?;
    x.flag("reversible", r.reversible);
    if x.version == 1 {
        x.flag("fast", false);
    }
    x.content();
    x.list("listOfReactants", &r.reactants, reference)?;
    x.list("listOfProducts", &r.products, reference)?;
    x.list("listOfModifiers", &r.modifiers, |x, m| {
        m.start(x, "modifierSpeciesReference")?;
        x.sid("species", Some(&m.species))?;
        x.end();
        Ok(())
    })?;
    if let Some(math) = &r.math {
        x.open_math("kineticLaw", &r.kinetic_law_metadata)?;
        x.content();
        x.math(math, None)?;
        x.list("listOfLocalParameters", &r.local_parameters, |x, p| {
            p.start(x, "localParameter")?;
            x.number("value", p.value)?;
            x.sid("units", p.units.as_ref())?;
            x.end();
            Ok(())
        })?;
        x.close("kineticLaw");
    } else if !r.local_parameters.is_empty() || r.kinetic_law_metadata.is_some() {
        return Err(Error::Request(format!(
            "{}: local parameters and kinetic law metadata require kinetic math",
            r.id
        )));
    }
    x.close("reaction");
    Ok(())
}

fn event(x: &mut Xml, e: &Event) -> Result<()> {
    e.start(x, "event")?;
    x.flag("useValuesFromTriggerTime", e.use_values_from_trigger_time);
    x.content();
    x.open_math("trigger", &e.trigger_metadata)?;
    x.flag("initialValue", e.initial_value);
    x.flag("persistent", e.persistent);
    x.finish_math("trigger", &e.trigger)?;
    for (tag, expr, metadata) in [
        ("priority", &e.priority, &e.priority_metadata),
        ("delay", &e.delay, &e.delay_metadata),
    ] {
        if let Some(expression) = expr {
            x.open_math(tag, metadata)?;
            x.finish_math(tag, expression)?;
        } else if metadata.is_some() {
            return Err(Error::Request(format!("{tag}_metadata requires {tag}")));
        }
    }
    x.list("listOfEventAssignments", &e.assignments, |x, a| {
        a.start_math(x, "eventAssignment")?;
        x.sid("variable", Some(&a.variable))?;
        x.finish_math("eventAssignment", &a.math)
    })?;
    x.close("event");
    Ok(())
}

/// Serialize one Level 3 Core model. The host checks SBML semantics.
///
/// # Errors
/// Returns an error for unsupported versions, malformed expressions or invalid attributes.
pub fn write(model: &Model) -> Result<String> {
    let v = model.version;
    if !matches!(v, 1 | 2) {
        return Err(Error::Unsupported(format!("Level 3 Version {v}")));
    }
    let mut x = Xml {
        version: v,
        out: format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<sbml xmlns=\"http://www.sbml.org/sbml/level3/version{v}/core\" level=\"3\" version=\"{v}\">\n"
        ),
    };
    if let Some(notes) = &model.document_notes {
        let body = notes.trim();
        fragment(body, "http://www.w3.org/1999/xhtml", "body")?;
        writeln!(x.out, "<notes>{body}</notes>").unwrap();
    }
    model.start(&mut x, "model")?;
    x.sid("timeUnits", model.time_units.as_ref())?;
    x.sid("lengthUnits", model.length_units.as_ref())?;
    x.sid("areaUnits", model.area_units.as_ref())?;
    x.sid("volumeUnits", model.volume_units.as_ref())?;
    x.sid("extentUnits", model.extent_units.as_ref())?;
    x.sid("substanceUnits", model.substance_units.as_ref())?;
    x.sid("conversionFactor", model.conversion_factor.as_ref())?;
    x.content();
    x.list("listOfFunctionDefinitions", &model.functions, |x, f| {
        f.start(x, "functionDefinition")?;
        x.content();
        x.math(&f.math, Some(&f.arguments))?;
        x.close("functionDefinition");
        Ok(())
    })?;
    x.list("listOfUnitDefinitions", &model.units, |x, u| {
        u.start(x, "unitDefinition")?;
        if u.factors.is_empty() {
            return Err(Error::Request(format!("{} needs unit factors", u.id)));
        }
        x.content();
        x.list("listOfUnits", &u.factors, |x, f| {
            x.open("unit");
            x.sid("kind", Some(&f.kind))?;
            x.number("exponent", Some(f.exponent))?;
            x.attr("scale", &f.scale.to_string());
            x.number("multiplier", Some(f.multiplier))?;
            x.end();
            Ok(())
        })?;
        x.close("unitDefinition");
        Ok(())
    })?;
    x.list("listOfCompartments", &model.compartments, |x, c| {
        c.start(x, "compartment")?;
        x.number("size", c.size)?;
        x.number("spatialDimensions", c.spatial_dimensions)?;
        x.sid("units", c.units.as_ref())?;
        x.flag("constant", c.constant);
        x.end();
        Ok(())
    })?;
    x.list("listOfSpecies", &model.species, |x, s| {
        if s.initial_amount.is_some() && s.initial_concentration.is_some() {
            return Err(Error::Request(format!(
                "{}: choose initial amount or concentration",
                s.id
            )));
        }
        s.start(x, "species")?;
        x.sid("compartment", Some(&s.compartment))?;
        x.number("initialAmount", s.initial_amount)?;
        x.number("initialConcentration", s.initial_concentration)?;
        x.sid("substanceUnits", s.substance_units.as_ref())?;
        x.sid("conversionFactor", s.conversion_factor.as_ref())?;
        x.flag("constant", s.constant);
        x.flag("boundaryCondition", s.boundary_condition);
        x.flag("hasOnlySubstanceUnits", s.has_only_substance_units);
        x.end();
        Ok(())
    })?;
    x.list("listOfParameters", &model.parameters, |x, p| {
        p.start(x, "parameter")?;
        x.number("value", p.value)?;
        x.sid("units", p.units.as_ref())?;
        x.flag("constant", p.constant);
        x.end();
        Ok(())
    })?;
    x.list("listOfInitialAssignments", &model.assignments, |x, a| {
        a.start_math(x, "initialAssignment")?;
        x.sid("symbol", Some(&a.symbol))?;
        x.finish_math("initialAssignment", &a.math)
    })?;
    x.list("listOfRules", &model.rules, |x, r| match r {
        Rule::Assignment(a) | Rule::Rate(a) => {
            let tag = if matches!(r, Rule::Rate(_)) {
                "rateRule"
            } else {
                "assignmentRule"
            };
            a.start_math(x, tag)?;
            x.sid("variable", Some(&a.variable))?;
            x.finish_math(tag, &a.math)
        }
        Rule::Algebraic(a) => {
            a.start_math(x, "algebraicRule")?;
            x.finish_math("algebraicRule", &a.math)
        }
    })?;
    x.list("listOfConstraints", &model.constraints, |x, c| {
        c.start_math(x, "constraint")?;
        x.content();
        x.math(&c.math, None)?;
        if let Some(message) = &c.message {
            x.out
                .push_str("<message><p xmlns=\"http://www.w3.org/1999/xhtml\">");
            x.escape(message);
            x.out.push_str("</p></message>");
        }
        x.close("constraint");
        Ok(())
    })?;
    x.list("listOfReactions", &model.reactions, reaction)?;
    x.list("listOfEvents", &model.events, event)?;
    x.close("model");
    x.close("sbml");
    parse_xml(&x.out)?;
    Ok(x.out)
}
