//! The model of a fit: the SBML of a model with the observables a request reads written in,
//! sbmlsim's `fit.observable_sbml` (`Entities`, `add_observable`, `add_formula`, `_names_of`,
//! `with_observables`) and `fit_core._observable_entities`.
//!
//! An observable becomes a global parameter of the model with an assignment rule of its
//! formula, so the compiler reads it as the math of the model, the engine selects it as a
//! column and its forward sensitivities are the ones of a column. Nothing of a formula is
//! substituted as text but the brackets of a concentration: a species in the math of SBML is
//! its concentration unless it has only substance units, where the selection `S` is its
//! amount and `[S]` its concentration, so an amount or a concentration which needs the size of
//! its compartment, and a placeholder, which is a value per measurement, become helper
//! parameters (`sbmlsim_observable_helper__amount_<S>`, `..._conc_<S>`,
//! `..._<name>_<placeholder>`) whose value or assignment rule the formula reads.

use sbmlsim_sbml::Document;
use sbmlsim_sbml::math::{Node, Op};
use sbmlsim_sbml::{Parameter, Rule};

use crate::FitProblemError;
use crate::document::{ObservableModel, PlaceholderValue};
use crate::names::{HELPER_PREFIX, OBSERVABLE_PREFIX};

/// The unit of a parameter the model of a fit adds in a document of level 3.
const HELPER_UNIT: &str = "dimensionless";

/// An entry of an ordered mapping: a later value of a key replaces the earlier one in its
/// place, as a dictionary of python keeps it.
fn insert<V>(entries: &mut Vec<(String, V)>, key: String, value: V) {
    match entries.iter_mut().find(|(k, _)| *k == key) {
        Some(entry) => entry.1 = value,
        None => entries.push((key, value)),
    }
}

/// The parameters an observable of a fit adds to a model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entities {
    /// The value of every constant helper parameter, a placeholder which is a number.
    pub constants: Vec<(String, f64)>,
    /// The math of every helper parameter of an assignment rule.
    pub rules: Vec<(String, Node)>,
    /// The math of every observable, in the order they were added.
    pub observables: Vec<(String, Node)>,
}

impl Entities {
    /// Whether anything is added to the model.
    pub fn is_empty(&self) -> bool {
        self.constants.is_empty() && self.rules.is_empty() && self.observables.is_empty()
    }
}

/// What the formulas of a model read of its species.
pub(crate) struct Symbols<'a> {
    document: &'a Document,
}

impl<'a> Symbols<'a> {
    /// The symbols of a document.
    pub fn new(document: &'a Document) -> Symbols<'a> {
        Symbols { document }
    }

    fn species(&self, id: &str) -> Option<&sbmlsim_sbml::Species> {
        self.document.model.species.iter().find(|s| s.id == id)
    }
}

/// The math of PEtab of a formula over identifiers, parsed.
fn parse(formula: &str, at: &str) -> Result<Node, FitProblemError> {
    sbmlsim_petab::math::parse(formula).map_err(|err| {
        FitProblemError::document(format!(
            "has the formula '{formula}' of '{at}', which is no math of PEtab: {}",
            err.message
        ))
    })
}

/// A formula whose symbols are renamed by `names`.
fn renamed(node: &Node, names: &[(String, String)]) -> Node {
    sbmlsim_petab::math::substitute(node, &|symbol| {
        names
            .iter()
            .find(|(s, _)| s == symbol)
            .map(|(_, id)| Node::Symbol(id.clone()))
    })
}

/// The formula with every `[S]` written as the identifier of its helper, and the species of
/// every such identifier, sbmlsim's `_legal`.
fn legal(formula: &str) -> (String, Vec<(String, String)>) {
    let chars: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len());
    let mut species: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            // `\[\s*([A-Za-z_]\w*)\s*\]`
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            let start = j;
            if j < chars.len() && (chars[j].is_ascii_alphabetic() || chars[j] == '_') {
                j += 1;
                while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                    j += 1;
                }
                let name: String = chars[start..j].iter().collect();
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                if j < chars.len() && chars[j] == ']' {
                    let sid = format!("{HELPER_PREFIX}conc_{name}");
                    insert(&mut species, sid.clone(), name);
                    out.push_str(&sid);
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    (out, species)
}

/// A formula over identifiers of SBML and the names its symbols map to, sbmlsim's
/// `_names_of`: a concentration of a species of only substance units and an amount of any
/// other species become helpers of `entities`, `given` names a symbol the caller knows.
fn names_of(
    formula: &str,
    symbols: &Symbols<'_>,
    entities: &mut Entities,
    at: &str,
    given: &[(String, String)],
) -> Result<(Node, Vec<(String, String)>), FitProblemError> {
    let (rewritten, concentrations) = legal(formula);
    let node = parse(&rewritten, at)?;
    let mut names: Vec<(String, String)> = given.to_vec();
    // in the order of the sorted symbols of a compiled formula
    let mut sorted = sbmlsim_petab::math::symbols(&node);
    sorted.sort();
    for symbol in sorted {
        if names.iter().any(|(s, _)| *s == symbol) {
            continue;
        }
        if let Some((_, species)) = concentrations.iter().find(|(s, _)| *s == symbol) {
            let Some(found) = symbols.species(species) else {
                return Err(FitProblemError::document(format!(
                    "has the observable '{at}', which reads the concentration '[{species}]' of \
                     no species of the model"
                )));
            };
            if !found.has_only_substance_units {
                insert(&mut names, symbol.clone(), species.clone());
                continue;
            }
            let math = parse(&format!("{species} / {}", found.compartment), at)?;
            insert(&mut entities.rules, symbol.clone(), math);
            continue;
        }
        if let Some(found) = symbols.species(&symbol)
            && !found.has_only_substance_units
        {
            let helper = format!("{HELPER_PREFIX}amount_{symbol}");
            let math = parse(&format!("{symbol} * {}", found.compartment), at)?;
            insert(&mut entities.rules, helper.clone(), math);
            insert(&mut names, symbol.clone(), helper);
        }
    }
    Ok((node, names))
}

/// Adds an observable of a formula of the selections, sbmlsim's `add_formula`.
pub(crate) fn add_formula(
    name: &str,
    formula: &str,
    symbols: &Symbols<'_>,
    entities: &mut Entities,
    given: &[(String, String)],
) -> Result<(), FitProblemError> {
    let (node, names) = names_of(formula, symbols, entities, name, given)?;
    insert(
        &mut entities.observables,
        name.to_string(),
        renamed(&node, &names),
    );
    Ok(())
}

/// Adds the observable of a formula, its numbers multiplied by a factor (the factor of a
/// declared unit of a `Formula`), as `(formula) * factor`.
pub(crate) fn add_scaled_formula(
    name: &str,
    formula: &str,
    factor: f64,
    symbols: &Symbols<'_>,
    entities: &mut Entities,
    given: &[(String, String)],
) -> Result<(), FitProblemError> {
    let (node, names) = names_of(formula, symbols, entities, name, given)?;
    let node = renamed(&node, &names);
    let node = if factor == 1.0 {
        node
    } else {
        Node::Apply {
            op: Op::Times,
            args: vec![node, Node::number(factor)],
        }
    };
    insert(&mut entities.observables, name.to_string(), node);
    Ok(())
}

/// Adds an observable model with the values of its placeholders, sbmlsim's `add_observable`.
pub(crate) fn add_observable(
    name: &str,
    observable: &ObservableModel,
    values: &[PlaceholderValue],
    symbols: &Symbols<'_>,
    entities: &mut Entities,
    given: &[(String, String)],
) -> Result<(), FitProblemError> {
    let (node, mut resolved) = names_of(&observable.formula, symbols, entities, name, given)?;
    for (placeholder, value) in observable.placeholders.iter().zip(values) {
        let helper = format!(
            "{HELPER_PREFIX}{}_{placeholder}",
            name.strip_prefix(OBSERVABLE_PREFIX).unwrap_or(name)
        );
        match value {
            PlaceholderValue::Formula(text) => {
                let (inner, names) = names_of(text, symbols, entities, name, &[])?;
                insert(&mut entities.rules, helper.clone(), renamed(&inner, &names));
            }
            PlaceholderValue::Number(x) => insert(&mut entities.constants, helper.clone(), *x),
        }
        insert(&mut resolved, placeholder.clone(), helper);
    }
    insert(
        &mut entities.observables,
        name.to_string(),
        renamed(&node, &resolved),
    );
    Ok(())
}

/// Whether an id is an element of a model.
pub(crate) fn is_element(document: &Document, id: &str) -> bool {
    let model = &document.model;
    model.parameters.iter().any(|p| p.id == id)
        || model.species.iter().any(|s| s.id == id)
        || model.compartments.iter().any(|c| c.id == id)
        || model.reactions.iter().any(|r| r.id == id)
        || model.function_definitions.iter().any(|f| f.id == id)
        || model.unit_definitions.iter().any(|u| u.id == id)
}

/// The document of a model with the entities written in, sbmlsim's `with_observables`: every
/// constant a constant parameter of its value, every rule and observable a parameter of the
/// value 0 with an assignment rule of its math, in that order.
///
/// # Errors
///
/// An id which is an element of the model.
pub(crate) fn with_entities(
    document: &Document,
    entities: &Entities,
) -> Result<Document, FitProblemError> {
    let mut written = document.clone();
    let units = (document.level > 2).then(|| HELPER_UNIT.to_string());
    let mut add = |id: &str, constant: bool, value: f64| {
        if is_element(&written, id) {
            return Err(FitProblemError::model(format!(
                "The observable '{id}' of the fit is an entity of the model, so it cannot be \
                 added to it as a parameter."
            )));
        }
        written.model.parameters.push(Parameter {
            id: id.to_string(),
            value: Some(value),
            units: units.clone(),
            constant,
        });
        Ok(())
    };
    for (id, value) in &entities.constants {
        add(id, true, *value)?;
    }
    let mut rules: Vec<(String, Node)> = entities.rules.clone();
    for (id, node) in &entities.observables {
        insert(&mut rules, id.clone(), node.clone());
    }
    for (id, _) in &rules {
        add(id, false, 0.0)?;
    }
    for (id, node) in rules {
        written.model.rules.push(Rule::Assignment {
            id: None,
            variable: id,
            math: Some(node),
        });
    }
    Ok(written)
}
