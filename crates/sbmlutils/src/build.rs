//! Typed SBML Level 3 Core authoring. See BUILD.md for the JSON contract.
use crate::{
    Error, Result, equation, extensions, formula::Scope, parse_xml, unit_expression, valid_sid,
};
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
fn default_stoichiometry() -> Option<f64> {
    Some(1.0)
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
            #[serde(skip_serializing_if="Option::is_none")]
            pub extensions: Option<Box<extensions::Extensions>>,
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
                if let Some(ext)=&self.extensions {
                    if ext.lists.keys().any(|key|!crate::decode::lists(tag).iter().any(|(name,_,_)|name==key)){
                        return Err(Error::Request(format!("invalid list metadata on {tag}")));
                    }
                    // Extensions can inject namespaced attributes and subtrees.
                    x.index = None;
                    let (before,after)=ext.render(&x.packages,x.version,self.meta_id.as_deref(),&mut x.out)?;
                    x.pending=Some((tag.to_owned(),before,after));
                }
                Ok(())
            }
        }
    };
}

named!(Model, Option<String>,
    #[serde(default="latest")] pub version: u8,
    #[serde(default)] pub packages: extensions::Packages,
    #[serde(default)] pub qual_optional: bool,
    pub document: Option<Metadata>,
    #[serde(default)] pub level3_formulas: bool,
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
named!(UnitDefinition, String,
    #[serde(default)] pub factors: Vec<Factor>,
    pub expression: Option<String>,
);
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Factor {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Metadata>,
    pub kind: String,
    #[serde(default = "one")]
    pub exponent: f64,
    #[serde(default)]
    pub scale: i32,
    #[serde(default = "one")]
    pub multiplier: f64,
}
/// JSON cannot represent infinities or NaN as numbers. Preserve the SBML
/// spellings explicitly, including the unbounded parameters used by FBC.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Scalar {
    Number(f64),
    Special(Special),
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum Special {
    #[serde(rename = "INF")]
    PositiveInfinity,
    #[serde(rename = "-INF")]
    NegativeInfinity,
    #[serde(rename = "NaN")]
    Nan,
}
named!(Compartment, String,
    pub size: Option<Scalar>,
    pub spatial_dimensions: Option<f64>,
    pub units: Option<String>,
    #[serde(default="yes")] pub constant: bool,
);
named!(Species, String,
    pub compartment: String,
    pub initial_amount: Option<Scalar>,
    pub initial_concentration: Option<Scalar>,
    pub substance_units: Option<String>,
    pub conversion_factor: Option<String>,
    #[serde(default)] pub constant: bool,
    #[serde(default)] pub boundary_condition: bool,
    #[serde(default)] pub has_only_substance_units: bool,
);
named!(Parameter, String,
    pub value: Option<Scalar>,
    pub units: Option<String>,
    #[serde(default="yes")] pub constant: bool,
);
named!(LocalParameter, String,
    pub value: Option<Scalar>,
    pub units: Option<String>,
);
named!(Function, String,
    #[serde(default)] pub arguments: Vec<String>,
    pub math: Option<String>,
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
math_object!(InitialAssignment, pub symbol:String, pub math:Option<String>,);
math_object!(VariableMath, pub variable:String, pub math:Option<String>,);
pub type EventAssignment = VariableMath;
math_object!(AlgebraicRule, pub math:Option<String>,);
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Rule {
    Assignment(VariableMath),
    Rate(VariableMath),
    Algebraic(AlgebraicRule),
}
math_object!(Constraint, pub math:Option<String>,pub message:Option<String>,);
named!(Reaction, String,
    #[serde(default)] pub fast: bool,
    #[serde(default)] pub empty_kinetic_law: bool,
    pub compartment: Option<String>,
    pub reversible: Option<bool>,
    pub equation: Option<String>,
    #[serde(default)] pub reactants: Vec<Reference>,
    #[serde(default)] pub products: Vec<Reference>,
    #[serde(default)] pub modifiers: Vec<Modifier>,
    pub math: Option<String>,
    pub kinetic_law_metadata: Option<Metadata>,
    #[serde(default)] pub local_parameters: Vec<LocalParameter>,
);
named!(Reference, Option<String>,
    pub species: String,
    #[serde(default="default_stoichiometry")] pub stoichiometry: Option<f64>,
    #[serde(default="yes")] pub constant: bool,
);
named!(Modifier, Option<String>, pub species: String,);
/// A present element with no MathML is distinct from an absent element in V2.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EventPart {
    Trigger,
    Delay,
    Priority,
}
named!(Event, Option<String>,
    #[serde(default)] pub empty_math: Vec<EventPart>,
    pub trigger_metadata: Option<Metadata>,
    pub delay_metadata: Option<Metadata>,
    pub priority_metadata: Option<Metadata>,
    pub trigger: Option<String>,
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

// Source ranges refer to the final output buffer. Verify each supplied
// fragment against the parsed output so a second root, injected sibling,
// inherited namespace or stray text cannot change its meaning.
struct MathRange {
    span: std::ops::Range<usize>,
    function: bool,
}

fn check_fragments(doc: &crate::Document, ranges: &[MathRange]) -> Result<()> {
    if ranges.is_empty() {
        return Ok(());
    }
    let mut elements = doc.root().descendants().filter(roxmltree::Node::is_element);
    for range in ranges {
        let root = elements
            .find(|n| n.range().start >= range.span.start)
            .filter(|n| n.range() == range.span && n.has_tag_name((MATHML_NS, "math")))
            .ok_or_else(|| Error::Request("expected a standalone <math> in MathML".into()))?;
        if root
            .descendants()
            .any(|n| n.is_pi() || (n.is_element() && n.tag_name().namespace() != Some(MATHML_NS)))
            || matches!(
                extensions::fragment(doc.xml(), root)?,
                std::borrow::Cow::Owned(_)
            )
        {
            return Err(Error::Request(
                "expected a standalone <math> in MathML".into(),
            ));
        }
        let mut children = root.children().filter(roxmltree::Node::is_element);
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
        if range.function && !first.is_some_and(|n| n.has_tag_name("lambda")) {
            return Err(Error::Request(
                "supply a MathML lambda without separate arguments".into(),
            ));
        }
    }
    Ok(())
}

const DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";

struct Xml<'a> {
    index: Option<roxmltree::Generated>,
    fragments: Vec<MathRange>,
    out: String,
    version: u8,
    packages: extensions::Packages,
    pending: Option<(String, String, String)>,
    suffixes: Vec<(String, String)>,
    scope: Option<&'a dyn Fn() -> &'a Scope>,
}
impl Xml<'_> {
    fn open_math(&mut self, tag: &str, metadata: &Option<Metadata>) -> Result<()> {
        if let Some(meta) = metadata {
            meta.start_math(self, tag)
        } else {
            self.open(tag);
            Ok(())
        }
    }

    fn open(&mut self, tag: &str) {
        self.out.push('<');
        self.out.push_str(tag);
        if let Some(index) = &mut self.index {
            index.start(self.out.len());
        }
    }

    fn newline(&mut self) {
        self.out.push('\n');
        if let Some(index) = &mut self.index {
            index.newline(self.out.len());
        }
    }
    fn close(&mut self, tag: &str) {
        if self.suffixes.last().is_some_and(|(t, _)| t == tag) {
            self.out.push_str(&self.suffixes.pop().unwrap().1);
        }
        self.out.push_str("</");
        self.out.push_str(tag);
        self.out.push('>');
        if let Some(index) = &mut self.index {
            index.close(self.out.len());
        }
        self.newline();
    }
    fn end(&mut self) {
        if let Some((tag, before, after)) = self.pending.take() {
            self.out.push('>');
            self.out.push_str(&before);
            self.out.push_str(&after);
            self.close(&tag);
        } else {
            self.out.push_str("/>");
            if let Some(index) = &mut self.index {
                index.empty(self.out.len());
            }
            self.newline();
        }
    }
    fn content(&mut self) {
        self.out.push('>');
        if let Some(index) = &mut self.index {
            index.open(self.out.len());
        }
        if let Some((tag, before, after)) = self.pending.take() {
            self.out.push_str(&before);
            if !after.is_empty() {
                self.suffixes.push((tag, after));
            }
        }
    }
    fn escape(&mut self, value: &str) {
        if !value
            .bytes()
            .any(|b| matches!(b, b'&' | b'<' | b'>' | b'"' | b'\t' | b'\n' | b'\r'))
        {
            self.out.push_str(value);
            return;
        }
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
        self.out.push(' ');
        self.out.push_str(key);
        self.out.push_str("=\"");
        self.escape(value);
        self.out.push('"');
        self.record_attribute(key);
    }
    fn record_attribute(&mut self, key: &str) {
        if let Some(index) = &mut self.index {
            index.attribute(self.out.len(), key.len());
        }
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
    fn scalar(&mut self, key: &str, value: Option<Scalar>) -> Result<()> {
        match value {
            Some(Scalar::Number(v)) => self.number(key, Some(v))?,
            Some(Scalar::Special(v)) => self.attr(
                key,
                match v {
                    Special::PositiveInfinity => "INF",
                    Special::NegativeInfinity => "-INF",
                    Special::Nan => "NaN",
                },
            ),
            None => (),
        }
        Ok(())
    }
    fn number(&mut self, key: &str, value: Option<f64>) -> Result<()> {
        if let Some(v) = value {
            if !v.is_finite() {
                return Err(Error::Request(format!("nonfinite {key}")));
            }
            write!(self.out, " {key}=\"{v}\"").unwrap();
            self.record_attribute(key);
        }
        Ok(())
    }
    fn flag(&mut self, key: &str, v: bool) {
        self.attr(key, if v { "true" } else { "false" });
    }
    fn list<T>(
        &mut self,
        tag: &str,
        extensions: Option<&extensions::Extensions>,
        items: &[T],
        mut emit: impl FnMut(&mut Self, &T) -> Result<()>,
    ) -> Result<()> {
        let meta = extensions.and_then(|e| e.lists.get(tag));
        if !items.is_empty() || (self.version == 2 && meta.is_some()) {
            if let Some(meta) = meta {
                meta.start_math(self, tag)?;
                self.content();
            } else {
                self.open(tag);
                self.content();
                self.newline();
            }
            for item in items {
                emit(self, item)?;
            }
            self.close(tag);
        } else if meta.is_some() {
            return Err(Error::Request(format!("metadata for empty {tag}")));
        }
        Ok(())
    }
    fn math(&mut self, expression: &str, params: Option<&[String]>) -> Result<()> {
        self.scoped_math(expression, params, &[])
    }
    fn scoped_math(
        &mut self,
        expression: &str,
        params: Option<&[String]>,
        locals: &[String],
    ) -> Result<()> {
        let input = expression.trim();
        if input.starts_with('<') {
            if params.is_some_and(|args| !args.is_empty()) {
                return Err(Error::Request(
                    "supply a MathML lambda without separate arguments".into(),
                ));
            }
            let start = self.out.len();
            self.out.push_str(input);
            self.fragments.push(MathRange {
                span: start..self.out.len(),
                function: params.is_some(),
            });
        } else if let Some(scope) = &self.scope {
            self.out
                .push_str(&scope().mathml(input, locals, params, self.version)?);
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
        if let Some(index) = &mut self.index {
            index.content(&self.out);
        }
        Ok(())
    }
    fn optional_math(&mut self, tag: &str, math: &Option<String>) -> Result<()> {
        if let Some(math) = math {
            self.finish_math(tag, math)
        } else if self.version == 2 {
            self.end();
            Ok(())
        } else {
            Err(Error::Request(format!(
                "missing {tag} math in Level 3 Version 1"
            )))
        }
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
    x.number("stoichiometry", r.stoichiometry)?;
    x.flag("constant", r.constant);
    x.end();
    Ok(())
}

fn reaction(x: &mut Xml, r: &Reaction, eq: Option<&equation::Equation>) -> Result<()> {
    r.start(x, "reaction")?;
    x.sid("compartment", r.compartment.as_ref())?;
    if let Some(eq) = eq
        && (!r.reactants.is_empty()
            || !r.products.is_empty()
            || !r.modifiers.is_empty()
            || r.reversible.is_some_and(|v| v != eq.reversible))
    {
        return Err(Error::Request(
            "equation conflicts with explicit reaction fields".into(),
        ));
    }
    let (reversible, reactants, products, modifiers) = match eq {
        Some(e) => (e.reversible, &e.reactants, &e.products, &e.modifiers),
        None => (
            r.reversible.unwrap_or(false),
            &r.reactants,
            &r.products,
            &r.modifiers,
        ),
    };
    x.flag("reversible", reversible);
    if x.version == 1 {
        x.flag("fast", r.fast);
    } else if r.fast {
        return Err(Error::Request(
            "fast is only available in Level 3 Version 1".into(),
        ));
    }
    x.content();
    x.list(
        "listOfReactants",
        r.extensions.as_deref(),
        reactants,
        reference,
    )?;
    x.list(
        "listOfProducts",
        r.extensions.as_deref(),
        products,
        reference,
    )?;
    x.list(
        "listOfModifiers",
        r.extensions.as_deref(),
        modifiers,
        |x, m| {
            m.start(x, "modifierSpeciesReference")?;
            x.sid("species", Some(&m.species))?;
            x.end();
            Ok(())
        },
    )?;
    if r.empty_kinetic_law && (r.math.is_some() || x.version != 2) {
        return Err(Error::Request(
            "empty_kinetic_law requires Level 3 Version 2 and absent math".into(),
        ));
    }
    if r.math.is_some() || r.empty_kinetic_law {
        x.open_math("kineticLaw", &r.kinetic_law_metadata)?;
        x.content();
        let locals = if x.scope.is_some() {
            r.local_parameters.iter().map(|p| p.id.clone()).collect()
        } else {
            Vec::new()
        };
        if let Some(math) = &r.math {
            x.scoped_math(math, None, &locals)?;
        }
        x.list(
            "listOfLocalParameters",
            r.kinetic_law_metadata
                .as_ref()
                .and_then(|m| m.extensions.as_deref()),
            &r.local_parameters,
            |x, p| {
                p.start(x, "localParameter")?;
                x.scalar("value", p.value)?;
                x.sid("units", p.units.as_ref())?;
                x.end();
                Ok(())
            },
        )?;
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
    for (tag, part, expr, metadata) in [
        (
            "trigger",
            EventPart::Trigger,
            &e.trigger,
            &e.trigger_metadata,
        ),
        (
            "priority",
            EventPart::Priority,
            &e.priority,
            &e.priority_metadata,
        ),
        ("delay", EventPart::Delay, &e.delay, &e.delay_metadata),
    ] {
        let empty = e.empty_math.contains(&part);
        if empty && expr.is_some() {
            return Err(Error::Request(format!("conflicting math for {tag}")));
        }
        if empty || expr.is_some() {
            x.open_math(tag, metadata)?;
            if part == EventPart::Trigger {
                x.flag("initialValue", e.initial_value);
                x.flag("persistent", e.persistent);
            }
            x.optional_math(tag, expr)?;
        } else if metadata.is_some() || (part == EventPart::Trigger && x.version == 1) {
            return Err(Error::Request(format!("missing {tag}")));
        }
    }
    x.list(
        "listOfEventAssignments",
        e.extensions.as_deref(),
        &e.assignments,
        |x, a| {
            a.start_math(x, "eventAssignment")?;
            x.sid("variable", Some(&a.variable))?;
            x.optional_math("eventAssignment", &a.math)
        },
    )?;
    x.close("event");
    Ok(())
}

/// Serialize one Level 3 Core model. The host checks SBML semantics.
///
/// # Errors
/// Returns an error for unsupported versions, malformed expressions or invalid attributes.
pub fn write(model: &Model) -> Result<String> {
    Ok(prepare(model)?.into_xml())
}

pub(crate) fn prepare(model: &Model) -> Result<crate::Document> {
    let v = model.version;
    if !matches!(v, 1 | 2) {
        return Err(Error::Unsupported(format!("Level 3 Version {v}")));
    }
    // Only string reactions allocate new participant lists. Reuse those
    // references for formula resolution and serialization.
    let parsed = model
        .reactions
        .iter()
        .filter_map(|r| r.equation.as_deref())
        .map(equation::parse)
        .collect::<Result<Vec<_>>>()?;
    // Parsed formulas already carry MathML. Build the infix name scope only
    // if a caller actually supplies a formula in text notation.
    let scope = std::cell::OnceCell::new();
    let infix_scope = || {
        scope.get_or_init(|| {
            let mut symbols = Vec::new();
            symbols.extend(model.compartments.iter().map(|s| s.id.clone()));
            symbols.extend(model.parameters.iter().map(|s| s.id.clone()));
            symbols.extend(model.species.iter().map(|s| s.id.clone()));
            for r in &model.reactions {
                symbols.push(r.id.clone());
                symbols.extend(
                    r.reactants
                        .iter()
                        .chain(&r.products)
                        .filter_map(|s| s.id.clone()),
                );
            }
            for eq in &parsed {
                symbols.extend(
                    eq.reactants
                        .iter()
                        .chain(&eq.products)
                        .filter_map(|s| s.id.clone()),
                );
            }
            Scope::from_names(symbols, model.functions.iter().map(|f| f.id.clone()))
        })
    };
    let mut x = Xml {
        fragments: Vec::new(),
        version: v,
        scope: if model.level3_formulas {
            Some(&infix_scope)
        } else {
            None
        },
        index: model
            .packages
            .is_empty()
            .then(roxmltree::Generated::default),
        packages: model.packages.clone(),
        pending: None,
        suffixes: Vec::new(),
        out: DECLARATION.into(),
    };
    x.open_math("sbml", &model.document)?;
    x.attr(
        "xmlns",
        &format!("http://www.sbml.org/sbml/level3/version{v}/core"),
    );
    x.attr("level", "3");
    x.attr("version", if v == 1 { "1" } else { "2" });
    extensions::declarations(&model.packages, model.qual_optional, &mut x.out)?;
    x.content();
    x.newline();
    if model.document_notes.is_some()
        && model
            .document
            .as_ref()
            .and_then(|d| d.extensions.as_ref())
            .is_some_and(|e| e.notes.is_some() || e.annotation.is_some() || !e.cv_terms.is_empty())
    {
        return Err(Error::Request(
            "use document.extensions for document metadata".into(),
        ));
    }
    if let Some(notes) = &model.document_notes {
        let body = notes.trim();
        fragment(body, "http://www.w3.org/1999/xhtml", "body")?;
        writeln!(x.out, "<notes>{body}</notes>").unwrap();
        if let Some(index) = &mut x.index {
            index.content(&x.out);
        }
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
    x.list(
        "listOfFunctionDefinitions",
        model.extensions.as_deref(),
        &model.functions,
        |x, f| {
            f.start(x, "functionDefinition")?;
            x.content();
            if let Some(math) = &f.math {
                x.math(math, Some(&f.arguments))?;
            } else if x.version == 1 || !f.arguments.is_empty() {
                return Err(Error::Request("missing function math".into()));
            }
            x.close("functionDefinition");
            Ok(())
        },
    )?;
    x.list(
        "listOfUnitDefinitions",
        model.extensions.as_deref(),
        &model.units,
        |x, u| {
            u.start(x, "unitDefinition")?;
            let parsed;
            let factors = if let Some(expression) = &u.expression {
                if !u.factors.is_empty() {
                    return Err(Error::Request("choose expression or factors".into()));
                }
                parsed = unit_expression::parse(expression)?;
                &parsed
            } else {
                &u.factors
            };
            if factors.is_empty()
                && !(x.version == 2
                    && u.extensions
                        .as_ref()
                        .is_some_and(|e| e.lists.contains_key("listOfUnits")))
            {
                return Err(Error::Request(format!("{} needs unit factors", u.id)));
            }
            x.content();
            x.list("listOfUnits", u.extensions.as_deref(), factors, |x, f| {
                x.open_math("unit", &f.metadata)?;
                x.sid("kind", Some(&f.kind))?;
                x.number("exponent", Some(f.exponent))?;
                x.attr("scale", &f.scale.to_string());
                x.number("multiplier", Some(f.multiplier))?;
                x.end();
                Ok(())
            })?;
            x.close("unitDefinition");
            Ok(())
        },
    )?;
    x.list(
        "listOfCompartments",
        model.extensions.as_deref(),
        &model.compartments,
        |x, c| {
            c.start(x, "compartment")?;
            x.scalar("size", c.size)?;
            x.number("spatialDimensions", c.spatial_dimensions)?;
            x.sid("units", c.units.as_ref())?;
            x.flag("constant", c.constant);
            x.end();
            Ok(())
        },
    )?;
    x.list(
        "listOfSpecies",
        model.extensions.as_deref(),
        &model.species,
        |x, s| {
            if s.initial_amount.is_some() && s.initial_concentration.is_some() {
                return Err(Error::Request(format!(
                    "{}: choose initial amount or concentration",
                    s.id
                )));
            }
            s.start(x, "species")?;
            x.sid("compartment", Some(&s.compartment))?;
            x.scalar("initialAmount", s.initial_amount)?;
            x.scalar("initialConcentration", s.initial_concentration)?;
            x.sid("substanceUnits", s.substance_units.as_ref())?;
            x.sid("conversionFactor", s.conversion_factor.as_ref())?;
            x.flag("constant", s.constant);
            x.flag("boundaryCondition", s.boundary_condition);
            x.flag("hasOnlySubstanceUnits", s.has_only_substance_units);
            x.end();
            Ok(())
        },
    )?;
    x.list(
        "listOfParameters",
        model.extensions.as_deref(),
        &model.parameters,
        |x, p| {
            p.start(x, "parameter")?;
            x.scalar("value", p.value)?;
            x.sid("units", p.units.as_ref())?;
            x.flag("constant", p.constant);
            x.end();
            Ok(())
        },
    )?;
    x.list(
        "listOfInitialAssignments",
        model.extensions.as_deref(),
        &model.assignments,
        |x, a| {
            a.start_math(x, "initialAssignment")?;
            x.sid("symbol", Some(&a.symbol))?;
            x.optional_math("initialAssignment", &a.math)
        },
    )?;
    x.list(
        "listOfRules",
        model.extensions.as_deref(),
        &model.rules,
        |x, r| match r {
            Rule::Assignment(a) | Rule::Rate(a) => {
                let tag = if matches!(r, Rule::Rate(_)) {
                    "rateRule"
                } else {
                    "assignmentRule"
                };
                a.start_math(x, tag)?;
                x.sid("variable", Some(&a.variable))?;
                x.optional_math(tag, &a.math)
            }
            Rule::Algebraic(a) => {
                a.start_math(x, "algebraicRule")?;
                x.optional_math("algebraicRule", &a.math)
            }
        },
    )?;
    x.list(
        "listOfConstraints",
        model.extensions.as_deref(),
        &model.constraints,
        |x, c| {
            c.start_math(x, "constraint")?;
            x.content();
            if let Some(math) = &c.math {
                x.math(math, None)?;
            } else if x.version == 1 {
                return Err(Error::Request("missing constraint math".into()));
            }
            if let Some(message) = &c.message {
                x.out
                    .push_str("<message><p xmlns=\"http://www.w3.org/1999/xhtml\">");
                x.escape(message);
                x.out.push_str("</p></message>");
                if let Some(index) = &mut x.index {
                    index.content(&x.out);
                }
            }
            x.close("constraint");
            Ok(())
        },
    )?;
    let mut equations = parsed.iter();
    x.list(
        "listOfReactions",
        model.extensions.as_deref(),
        &model.reactions,
        |x, r| reaction(x, r, r.equation.as_ref().and_then(|_| equations.next())),
    )?;
    x.list(
        "listOfEvents",
        model.extensions.as_deref(),
        &model.events,
        event,
    )?;
    x.close("model");
    x.close("sbml");
    let doc = match x.index {
        Some(index) => crate::Document::generated(x.out, DECLARATION.len(), index)?,
        None => crate::Document::parse(x.out)?,
    };
    check_fragments(&doc, &x.fragments)?;
    Ok(doc)
}
