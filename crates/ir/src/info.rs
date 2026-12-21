//! What sbmlsim reads of a model besides its compiled module, the contract `modelinfo/1`: the
//! units of its entities (`UnitsInformation` of `sbmlsim.units`), the entities and the maths its
//! symbols, selections and ids are made of (`ModelSymbols`, `default_selections` and `sbml_ids`
//! of `sbmlsim.model`), read from the document [`sbmlsim_sbml::read`] gives, so sbmlsim loads a
//! model for a simulation without reading its SBML again.
//!
//! The units are the ones of [`crate::units`] in the order sbmlsim sets them, with the unit ids
//! left to the names of the registry of the caller (`model_uid_dict`); the maths of the events
//! are MathML of selections (`selection_math`: the function definitions expanded, a species of a
//! concentration as its concentration `[S]`, the numbers without their units), which sbmlsim's
//! `compile_math` reads. Every list keeps the order of the document.

use std::collections::HashMap;

use sbmlsim_sbml::math::{Node, Op, parse_mathml, to_mathml};
use sbmlsim_sbml::{Document, FunctionDefinition, Rule};
use serde::Serialize;

use crate::units::{UnitEntry, model_units};

/// The contract of [`model_info`].
pub const MODEL_INFO_CONTRACT: &str = "modelinfo/1";

/// A compartment.
#[derive(Debug, Clone, Serialize)]
pub struct CompartmentInfo {
    /// The id.
    pub id: String,
    /// The size, absent when the document sets none.
    pub size: Option<f64>,
}

/// A species.
#[derive(Debug, Clone, Serialize)]
pub struct SpeciesInfo {
    /// The id.
    pub id: String,
    /// The compartment.
    pub compartment: String,
    /// The initial amount, absent when the document sets none.
    pub initial_amount: Option<f64>,
    /// The initial concentration, absent when the document sets none.
    pub initial_concentration: Option<f64>,
    /// `hasOnlySubstanceUnits`.
    pub has_only_substance_units: bool,
    /// `boundaryCondition`.
    pub boundary_condition: bool,
}

/// A global parameter.
#[derive(Debug, Clone, Serialize)]
pub struct ParameterInfo {
    /// The id.
    pub id: String,
    /// `constant`.
    pub constant: bool,
}

/// A rule: its kind (`assignment`, `rate` or `algebraic`), its variable and the identifiers its
/// math reads (`_names`: without the names of functions).
#[derive(Debug, Clone, Serialize)]
pub struct RuleInfo {
    /// `assignment`, `rate` or `algebraic`.
    pub kind: &'static str,
    /// The variable, absent for an algebraic rule.
    pub variable: Option<String>,
    /// The identifiers the math reads, each once, in the order of the math.
    pub reads: Vec<String>,
}

/// An initial assignment: its symbol and the identifiers its math reads.
#[derive(Debug, Clone, Serialize)]
pub struct InitialAssignmentInfo {
    /// The symbol.
    pub symbol: String,
    /// The identifiers the math reads, each once, in the order of the math.
    pub reads: Vec<String>,
}

/// A species reference of a reaction with an id.
#[derive(Debug, Clone, Serialize)]
pub struct ReferenceInfo {
    /// The id.
    pub id: String,
    /// The species.
    pub species: String,
}

/// A reaction: its id and its reactants and products with an id, in their order.
#[derive(Debug, Clone, Serialize)]
pub struct ReactionInfo {
    /// The id.
    pub id: String,
    /// The reactants and then the products with an id.
    pub references: Vec<ReferenceInfo>,
}

/// An event with its maths as MathML of selections.
#[derive(Debug, Clone, Serialize)]
pub struct EventInfo {
    /// The id, absent without one.
    pub id: Option<String>,
    /// Whether it has a delay.
    pub delayed: bool,
    /// `useValuesFromTriggerTime`.
    pub use_values_from_trigger_time: bool,
    /// `persistent` of the trigger, true without a trigger.
    pub persistent: bool,
    /// `initialValue` of the trigger, true without a trigger.
    pub initial_value: bool,
    /// The trigger, absent without a trigger or without its math.
    pub trigger: Option<String>,
    /// The priority, absent without one.
    pub priority: Option<String>,
    /// The selection of the variable and the math of every assignment with a math.
    pub assignments: Vec<(String, String)>,
}

/// What sbmlsim reads of a model, see the module.
#[derive(Debug, Clone, Serialize)]
pub struct ModelInfo {
    /// [`MODEL_INFO_CONTRACT`].
    pub contract: &'static str,
    /// The level of the document.
    pub level: u32,
    /// Its version.
    pub version: u32,
    /// The id of the model.
    pub id: Option<String>,
    /// The name of the model.
    pub name: Option<String>,
    /// The units in the order sbmlsim sets them, see [`UnitEntry`].
    pub units: Vec<UnitEntry>,
    /// The unit id a compartment or a parameter declares.
    pub declared: Vec<(String, String)>,
    /// The unit definitions of the model and their expressions, in their order.
    pub unit_definitions: Vec<(String, String)>,
    /// The ids without units or whose derived unit is no unit definition.
    pub missing: Vec<String>,
    /// The compartments.
    pub compartments: Vec<CompartmentInfo>,
    /// The species.
    pub species: Vec<SpeciesInfo>,
    /// The global parameters.
    pub parameters: Vec<ParameterInfo>,
    /// The rules.
    pub rules: Vec<RuleInfo>,
    /// The initial assignments.
    pub initial_assignments: Vec<InitialAssignmentInfo>,
    /// The reactions.
    pub reactions: Vec<ReactionInfo>,
    /// The events.
    pub events: Vec<EventInfo>,
    /// Whether a math reads the time or a delay, or an event has a delay.
    pub time_dependent: bool,
}

/// The identifiers a math reads, each once, in the order of the math.
fn reads(math: Option<&Node>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    if let Some(math) = math {
        for name in math.symbols() {
            if !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
    }
    names
}

/// Whether a math reads the time or a delay (the csymbols).
fn reads_time(node: &Node) -> bool {
    match node {
        Node::CsymbolTime | Node::CsymbolDelay => true,
        Node::Apply { op, args } => *op == Op::Delay || args.iter().any(reads_time),
        Node::Piecewise { pieces, otherwise } => {
            pieces.iter().any(|(v, c)| reads_time(v) || reads_time(c))
                || otherwise.as_deref().is_some_and(reads_time)
        }
        Node::Lambda { body, .. } => reads_time(body),
        _ => false,
    }
}

/// A math with every symbol replaced by the node a substitution gives for it.
fn substituted(node: &Node, values: &HashMap<&str, &Node>) -> Node {
    match node {
        Node::Symbol(name) => values
            .get(name.as_str())
            .map_or_else(|| node.clone(), |value| (*value).clone()),
        Node::Apply { op, args } => Node::Apply {
            op: op.clone(),
            args: args.iter().map(|a| substituted(a, values)).collect(),
        },
        Node::Piecewise { pieces, otherwise } => Node::Piecewise {
            pieces: pieces
                .iter()
                .map(|(v, c)| (substituted(v, values), substituted(c, values)))
                .collect(),
            otherwise: otherwise
                .as_deref()
                .map(|o| Box::new(substituted(o, values))),
        },
        other => other.clone(),
    }
}

/// A math with every call of a function definition replaced by its body with the arguments
/// substituted (`SBMLTransforms.replaceFD`, also for the calls in the bodies); a call of no
/// function definition stays a call.
fn expanded(
    node: &Node,
    functions: &[FunctionDefinition],
    active: &mut Vec<String>,
) -> Result<Node, String> {
    Ok(match node {
        Node::Apply { op, args } => {
            let args = args
                .iter()
                .map(|arg| expanded(arg, functions, active))
                .collect::<Result<Vec<_>, _>>()?;
            if let Op::Function(name) = op
                && let Some(Node::Lambda { params, body }) = functions
                    .iter()
                    .find(|f| &f.id == name)
                    .and_then(|f| f.math.as_ref())
            {
                if active.contains(name) {
                    return Err(format!("Recursive function '{name}'."));
                }
                if active.len() >= 64 {
                    return Err(format!("Too many nested calls at function '{name}'."));
                }
                if params.len() != args.len() {
                    return Err(format!(
                        "Function '{name}' expects {} arguments, got {}.",
                        params.len(),
                        args.len()
                    ));
                }
                let values = params.iter().map(String::as_str).zip(&args).collect();
                active.push(name.clone());
                let result = expanded(&substituted(body, &values), functions, active);
                active.pop();
                return result;
            }
            Node::Apply {
                op: op.clone(),
                args,
            }
        }
        Node::Piecewise { pieces, otherwise } => Node::Piecewise {
            pieces: pieces
                .iter()
                .map(|(value, condition)| {
                    Ok((
                        expanded(value, functions, active)?,
                        expanded(condition, functions, active)?,
                    ))
                })
                .collect::<Result<_, String>>()?,
            otherwise: otherwise
                .as_deref()
                .map(|other| expanded(other, functions, active).map(Box::new))
                .transpose()?,
        },
        other => other.clone(),
    })
}

/// A math with a species of a concentration as its concentration `[S]`.
fn of_selections(node: &Node, concentrations: &[&str]) -> Node {
    match node {
        Node::Symbol(name) if concentrations.contains(&name.as_str()) => {
            Node::Symbol(format!("[{name}]"))
        }
        Node::Number { value, .. } => Node::number(*value),
        Node::Apply { op, args } => Node::Apply {
            op: op.clone(),
            args: args
                .iter()
                .map(|a| of_selections(a, concentrations))
                .collect(),
        },
        Node::Piecewise { pieces, otherwise } => Node::Piecewise {
            pieces: pieces
                .iter()
                .map(|(v, c)| {
                    (
                        of_selections(v, concentrations),
                        of_selections(c, concentrations),
                    )
                })
                .collect(),
            otherwise: otherwise
                .as_deref()
                .map(|o| Box::new(of_selections(o, concentrations))),
        },
        other => other.clone(),
    }
}

/// `selection_math`: the MathML of selections of a math, see the module.
fn selection_math(
    math: Option<&Node>,
    concentrations: &[&str],
    functions: &[FunctionDefinition],
) -> Option<String> {
    math.map(|m| {
        // Model inspection also reports invalid models. Retain the call in that case.
        let expanded = expanded(m, functions, &mut Vec::new());
        to_mathml(&of_selections(
            expanded.as_ref().unwrap_or(m),
            concentrations,
        ))
    })
}

/// Convert a standalone expression to selection MathML using the event reader's semantics.
///
/// # Errors
/// Malformed MathML, a definition without a lambda or an invalid function call.
pub fn selection_math_xml(
    math: &str,
    concentrations: &[String],
    functions: &HashMap<String, String>,
) -> Result<String, String> {
    let expression = parse_mathml(math).map_err(|error| error.to_string())?;
    let mut definitions = Vec::with_capacity(functions.len());
    for (id, xml) in functions {
        let lambda = parse_mathml(xml).map_err(|error| format!("Function '{id}': {error}"))?;
        if !matches!(lambda, Node::Lambda { .. }) {
            return Err(format!("Function '{id}' has no MathML lambda body."));
        }
        definitions.push(FunctionDefinition {
            id: id.clone(),
            math: Some(lambda),
        });
    }
    let expanded = expanded(&expression, &definitions, &mut Vec::new())?;
    let concentrations: Vec<_> = concentrations.iter().map(String::as_str).collect();
    Ok(to_mathml(&of_selections(&expanded, &concentrations)))
}

/// What sbmlsim reads of the model of a document, see the module.
#[must_use]
pub fn model_info(doc: &Document) -> ModelInfo {
    let m = &doc.model;
    let units = model_units(m);
    let concentrations: Vec<&str> = m
        .species
        .iter()
        .filter(|s| !s.has_only_substance_units)
        .map(|s| s.id.as_str())
        .collect();
    let functions = &m.function_definitions;
    let mut maths: Vec<&Node> = Vec::new();
    let rules = m
        .rules
        .iter()
        .map(|r| {
            maths.extend(r.math());
            let (kind, variable) = match r {
                Rule::Assignment { variable, .. } => ("assignment", Some(variable.clone())),
                Rule::Rate { variable, .. } => ("rate", Some(variable.clone())),
                Rule::Algebraic { .. } => ("algebraic", None),
            };
            RuleInfo {
                kind,
                variable,
                reads: reads(r.math()),
            }
        })
        .collect();
    let initial_assignments = m
        .initial_assignments
        .iter()
        .map(|a| {
            maths.extend(a.math.as_ref());
            InitialAssignmentInfo {
                symbol: a.symbol.clone(),
                reads: reads(a.math.as_ref()),
            }
        })
        .collect();
    let reactions = m
        .reactions
        .iter()
        .map(|r| {
            if let Some(math) = r.kinetic_law.as_ref().and_then(|k| k.math.as_ref()) {
                maths.push(math);
            }
            ReactionInfo {
                id: r.id.clone(),
                references: r
                    .reactants
                    .iter()
                    .chain(&r.products)
                    .filter_map(|sr| {
                        sr.id.as_ref().map(|id| ReferenceInfo {
                            id: id.clone(),
                            species: sr.species.clone(),
                        })
                    })
                    .collect(),
            }
        })
        .collect();
    maths.extend(functions.iter().filter_map(|f| f.math.as_ref()));
    let events = m
        .events
        .iter()
        .map(|e| {
            let trigger_math = e.trigger.as_ref().and_then(|t| t.math.as_ref());
            maths.extend(trigger_math);
            maths.extend(e.delay.as_ref());
            maths.extend(e.priority.as_ref());
            maths.extend(e.assignments.iter().filter_map(|a| a.math.as_ref()));
            EventInfo {
                id: e.id.clone(),
                delayed: e.delay.is_some() || e.delay_id.is_some(),
                use_values_from_trigger_time: e.use_values_from_trigger_time,
                persistent: e.trigger.as_ref().is_none_or(|t| t.persistent),
                initial_value: e.trigger.as_ref().is_none_or(|t| t.initial_value),
                trigger: selection_math(trigger_math, &concentrations, functions),
                priority: selection_math(e.priority.as_ref(), &concentrations, functions),
                assignments: e
                    .assignments
                    .iter()
                    .filter_map(|a| {
                        let target = if concentrations.contains(&a.variable.as_str()) {
                            format!("[{}]", a.variable)
                        } else {
                            a.variable.clone()
                        };
                        selection_math(a.math.as_ref(), &concentrations, functions)
                            .map(|math| (target, math))
                    })
                    .collect(),
            }
        })
        .collect::<Vec<_>>();
    let time_dependent = maths.iter().any(|math| reads_time(math))
        || m.events
            .iter()
            .any(|e| e.delay.is_some() || e.delay_id.is_some());
    ModelInfo {
        contract: MODEL_INFO_CONTRACT,
        level: doc.level,
        version: doc.version,
        id: m.id.clone(),
        name: m.name.clone(),
        units: units.entries,
        declared: units.declared,
        unit_definitions: units.definitions,
        missing: units.missing,
        compartments: m
            .compartments
            .iter()
            .map(|c| CompartmentInfo {
                id: c.id.clone(),
                size: c.size,
            })
            .collect(),
        species: m
            .species
            .iter()
            .map(|s| SpeciesInfo {
                id: s.id.clone(),
                compartment: s.compartment.clone(),
                initial_amount: s.initial_amount,
                initial_concentration: s.initial_concentration,
                has_only_substance_units: s.has_only_substance_units,
                boundary_condition: s.boundary_condition,
            })
            .collect(),
        parameters: m
            .parameters
            .iter()
            .map(|p| ParameterInfo {
                id: p.id.clone(),
                constant: p.constant,
            })
            .collect(),
        rules,
        initial_assignments,
        reactions,
        events,
        time_dependent,
    }
}
