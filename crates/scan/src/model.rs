//! What the planner reads of a model: its description `model/2` alone, so a host plans a scan
//! from the compiled model without the SBML.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use sbmlsim_abi::{EntityKind, ModelDescription};
use sbmlsim_units::Registry;

use crate::error::ScanError;
use crate::request::Ordered;

/// The kind of a target of a change, sbmlsim's `TargetKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// A parameter.
    Parameter,
    /// A compartment.
    Compartment,
    /// The amount of a species, `S`.
    SpeciesAmount,
    /// The concentration of a species, `[S]`.
    SpeciesConcentration,
}

impl TargetKind {
    /// The kind in the words of sbmlsim.
    pub fn text(self) -> &'static str {
        match self {
            TargetKind::Parameter => "parameter",
            TargetKind::Compartment => "compartment",
            TargetKind::SpeciesAmount => "species amount",
            TargetKind::SpeciesConcentration => "species concentration",
        }
    }
}

/// An entity of the description.
#[derive(Debug, Clone)]
struct EntityInfo {
    kind: EntityKind,
    settable: bool,
    initial: f64,
    state: bool,
    assigned: bool,
}

/// A model as the planner reads it.
#[derive(Debug, Clone)]
pub struct ModelInfo {
    /// The id of the model, which messages name it by.
    pub label: String,
    metadata: Arc<Metadata>,
    registry: Arc<Registry>,
}

/// A selection may be a reaction or concentration without a matching entity.
#[derive(Debug, Default)]
struct Symbol {
    entity: Option<EntityInfo>,
    selectable: bool,
}

#[derive(Debug)]
struct Metadata {
    ids: HashMap<String, usize>,
    symbols: Vec<Symbol>,
    units: BTreeMap<String, String>,
    time_unit: Option<String>,
    time_dependent: bool,
    has_events: bool,
    has_discontinuities: bool,
    resume_targets: Option<Vec<String>>,
    resumes_exactly: bool,
}

impl ModelInfo {
    /// The model of a description.
    ///
    /// # Errors
    ///
    /// A description without the time unit of the model, which a compiler before the planner
    /// wrote without the units sbmlsim names, the initial assignments and the dependence on the
    /// time, so the planner would plan it wrong.
    pub fn new(description: &ModelDescription) -> Result<ModelInfo, ScanError> {
        if description.time_unit.is_none() {
            return Err(ScanError::request(format!(
                "The description of the model '{}' was written by {}, which writes no time unit, \
                 initial assignments or time dependence of the model, which a scan plans with: \
                 compile the model again with the current sbmlsim-core.",
                description.id, description.compiler
            )));
        }
        let capacity = description.selections.len();
        let mut ids = HashMap::with_capacity(capacity);
        let mut symbols = Vec::with_capacity(capacity);
        let mut intern = |name: &str, symbols: &mut Vec<Symbol>| {
            if let Some(&id) = ids.get(name) {
                return id;
            }
            let id = symbols.len();
            ids.insert(name.to_owned(), id);
            symbols.push(Symbol::default());
            id
        };
        // Include entities that are not selectable and selections without an entity.
        for selection in &description.selections {
            let id = intern(&selection.id, &mut symbols);
            symbols[id].selectable = true;
        }
        for (state, list) in [
            (true, &description.states),
            (false, &description.parameters),
        ] {
            for e in list {
                let id = intern(&e.id, &mut symbols);
                symbols[id].entity = Some(EntityInfo {
                    kind: e.kind.clone(),
                    settable: e.settable,
                    initial: e.initial,
                    state,
                    assigned: false,
                });
            }
        }
        for name in &description.initial_assignments {
            if let Some(&id) = ids.get(name)
                && let Some(entity) = &mut symbols[id].entity
            {
                entity.assigned = true;
            }
        }
        // The compiler gives scaled units their own registry names. Expanding
        // them as textual aliases puts their scale in the magnitude of every
        // symbol and drops it when a declared unit is formatted. Keep unsupported
        // expressions lazy so an unused unit cannot prevent opening a scan.
        let mut registry = Registry::new();
        let mut unresolved = BTreeMap::new();
        for (name, expression) in &description.unit_definitions {
            if registry.define(name, expression).is_err() {
                unresolved.insert(name.clone(), expression.clone());
            }
        }
        let resume_targets = resume_targets(description, |name| {
            ids.get(name).is_some_and(|&id| symbols[id].selectable)
        });
        Ok(ModelInfo {
            label: description.id.clone(),
            metadata: Arc::new(Metadata {
                resumes_exactly: resumes_exactly(description, resume_targets.as_deref()),
                resume_targets,
                ids,
                symbols,
                units: description.units.clone(),
                time_unit: description.time_unit.clone(),
                time_dependent: description.time_dependent,
                has_events: !description.events.is_empty(),
                has_discontinuities: description.n_discontinuity_roots > 0,
            }),
            registry: Arc::new(registry.with_model_units(&description.units, &unresolved)),
        })
    }

    fn symbol(&self, name: &str) -> Option<&Symbol> {
        self.metadata
            .ids
            .get(name)
            .map(|&id| &self.metadata.symbols[id])
    }

    fn entity_info(&self, name: &str) -> Option<&EntityInfo> {
        self.symbol(name)?.entity.as_ref()
    }

    /// The registry of the units, with the units of the entities of the model.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Defines the units of the host in the registry, in their order
    /// ([`crate::ScanRequest::units`]).
    ///
    /// # Errors
    ///
    /// A [`ScanError`] of the units for a definition the registry refuses: a name which is no
    /// identifier, an expression it does not read or a name defined with another value.
    pub fn define_units(&mut self, units: &Ordered<String>) -> Result<(), ScanError> {
        for (name, expression) in &units.0 {
            Arc::make_mut(&mut self.registry)
                .define(name, expression)
                .map_err(|err| {
                    ScanError::units(format!(
                        "The unit '{name}' = '{expression}' of the host: {err}"
                    ))
                })?;
        }
        Ok(())
    }

    /// The entity of a target, the species of a concentration `[S]`.
    pub fn entity(target: &str) -> &str {
        match target.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
            Some(species) => species,
            None => target,
        }
    }

    /// The kind of a target, sbmlsim's `ModelSymbols.kind`.
    ///
    /// # Errors
    ///
    /// A target which is no entity of the model, a concentration of no species, or an entity a
    /// rule determines, which a change cannot set.
    pub fn kind(&self, target: &str) -> Result<TargetKind, ScanError> {
        let entity = ModelInfo::entity(target);
        let Some(info) = self.entity_info(entity) else {
            return Err(ScanError::request(format!(
                "'{target}' is not a parameter, a compartment or a species of the model."
            )));
        };
        if !info.settable {
            return Err(ScanError::request(format!(
                "'{target}' is the variable of an assignment rule, its value is the rule and \
                 a change cannot set it."
            )));
        }
        let species = matches!(info.kind, EntityKind::Species { .. });
        if entity != target {
            if !species {
                return Err(ScanError::request(format!(
                    "'{target}' is a concentration, but '{entity}' is no species of the model."
                )));
            }
            return Ok(TargetKind::SpeciesConcentration);
        }
        match info.kind {
            EntityKind::Species { .. } => Ok(TargetKind::SpeciesAmount),
            EntityKind::Compartment => Ok(TargetKind::Compartment),
            EntityKind::Parameter => Ok(TargetKind::Parameter),
            EntityKind::SpeciesReference => Err(ScanError::request(format!(
                "'{target}' is not a parameter, a compartment or a species of the model."
            ))),
        }
    }

    /// Whether a symbol is a parameter of the model (a constant one, the variable of a rule or
    /// of a rate rule alike), sbmlsim's `symbol in ModelSymbols.parameters`.
    pub fn is_parameter(&self, symbol: &str) -> bool {
        self.entity_info(symbol)
            .is_some_and(|e| e.kind == EntityKind::Parameter)
    }

    /// Whether the entity of a symbol is a parameter, a compartment or a species.
    pub fn is_entity(&self, symbol: &str) -> bool {
        self.entity_info(ModelInfo::entity(symbol))
            .is_some_and(|e| e.kind != EntityKind::SpeciesReference)
    }

    /// Whether a symbol is a constant parameter: a parameter of no initial assignment and of no
    /// rule, whose value as loaded nothing a pre-initialization sets can move.
    pub fn constant_parameter(&self, symbol: &str) -> bool {
        self.entity_info(symbol).is_some_and(|e| {
            e.kind == EntityKind::Parameter && e.settable && !e.state && !e.assigned
        })
    }

    /// Whether a symbol is a parameter which a pre-initialization sets to a value: a parameter
    /// of no initial assignment which is no variable of an assignment rule (a constant one or
    /// the variable of a rate rule), sbmlsim's `loaded_value` of a target a plan sets.
    pub fn settable_parameter(&self, symbol: &str) -> bool {
        self.entity_info(symbol)
            .is_some_and(|e| e.kind == EntityKind::Parameter && e.settable && !e.assigned)
    }

    /// The value of a parameter, a compartment or the amount of a species of the model as
    /// loaded, the `initial` of its entity; `None` for anything else (a concentration, a
    /// reaction, a species whose entity stores its concentration).
    pub fn loaded_value(&self, symbol: &str) -> Option<f64> {
        let e = self.entity_info(symbol)?;
        match e.kind {
            EntityKind::Species {
                stores_concentration: true,
                ..
            }
            | EntityKind::SpeciesReference => None,
            _ => Some(e.initial),
        }
    }

    /// Whether the engine has an output of a selection, `time` among them.
    pub fn has_selection(&self, selection: &str) -> bool {
        selection == "time" || self.symbol(selection).is_some_and(|s| s.selectable)
    }

    /// The unit expression of a target in the model, `None` without one.
    pub fn unit(&self, target: &str) -> Option<&str> {
        self.metadata.units.get(target).map(String::as_str)
    }

    /// The unit of the time of the model as sbmlsim names it, `""` without one.
    pub fn time_unit_text(&self) -> &str {
        self.metadata.time_unit.as_deref().unwrap_or("")
    }

    /// The unit of the time of the model, `dimensionless` without one.
    pub fn time_unit(&self) -> &str {
        match self.metadata.time_unit.as_deref() {
            Some(unit) if !unit.is_empty() => unit,
            _ => "dimensionless",
        }
    }

    /// Whether the model depends on the absolute time of its clock.
    pub fn time_dependent(&self) -> bool {
        self.metadata.time_dependent
    }

    /// Whether the model has events.
    pub fn has_events(&self) -> bool {
        self.metadata.has_events
    }

    /// Whether the model has discontinuities of its math (roots of a `piecewise`), whose guard
    /// against roots which chatter a chain carries across its requests
    /// ([`sbmlsim_abi::SimulationRequest::root_guard`]).
    pub fn has_discontinuities(&self) -> bool {
        self.metadata.has_discontinuities
    }

    /// Whether an id is a state of the model, one the integrator integrates.
    pub fn is_state(&self, id: &str) -> bool {
        self.entity_info(id).is_some_and(|e| e.state)
    }

    /// The targets the state of the model is handed to the engine with, sorted, `None` for a
    /// model whose state they do not cover, see the function `resume_targets` of the module.
    pub fn resume_targets(&self) -> Option<&[String]> {
        self.metadata.resume_targets.as_deref()
    }

    /// Whether a request which resumes from the state at a change continues the simulation
    /// exactly as the request from the start does past that change, see the function
    /// `resumes_exactly` of the module: a fold then simulates the end of the plan from the
    /// state after its last formula as well ([`crate::fold`]).
    pub fn resumes_exactly(&self) -> bool {
        self.metadata.resumes_exactly
    }
}

/// Whether a request which resumes from the state after a change (a change at its start of
/// every target of [`resume_targets`]) continues exactly as a request from the start of the
/// simulation does after that change, which CVODE starts again from the state after it.
///
/// The engine holds nothing across a change but the state and the parameters for a model of
/// no event, no delay, no algebraic rule and no driven species: the triggers of the events and
/// their pending executions, the history of a delay, the consistent initialization of an
/// algebraic unknown and the reference time of the paths of a driven species are no values a
/// change sets, so a model with any of them never resumes. Neither does a model with an initial
/// assignment of a value the targets do not set (a species reference), which the initialization
/// of the resumed request evaluates again at its start. The state is handed over as the values
/// the engine stores, see `stored_target`.
///
/// The guard of the engine against roots of discontinuities which chatter (the time of the last
/// root it applied, the stops close to each other) persists across a change as well; the
/// requests of a chain carry it (the field `root_guard` of `simulation/1`), so a model with
/// discontinuities of its math resumes exactly.
fn resumes_exactly(description: &ModelDescription, targets: Option<&[String]>) -> bool {
    let Some(targets) = targets else {
        return false;
    };
    description.events.is_empty()
        && description.n_delays == 0
        && description.n_algebraic == 0
        && description.driven.is_empty()
        && description
            .initial_assignments
            .iter()
            .all(|id| targets.binary_search(id).is_ok())
}

/// The targets a segment of a fold resumes from, sbmlsim's `CoreSBMLModel.resume_targets`:
/// every parameter, compartment and species (its amount) which is not the variable of an
/// assignment rule and which the engine selects, sorted, so a change of them at the start of a
/// segment sets the whole state of the model. `None` if a state of the model is none of them,
/// e.g. a species reference which is not constant: such a state would keep its value as
/// loaded, so the segments of that model start at the start of the simulation.
///
/// The variable of an assignment rule is an entity which is not settable and is no algebraic
/// unknown (the last `n_algebraic` states), which are not settable either.
fn resume_targets(
    description: &ModelDescription,
    selectable: impl Fn(&str) -> bool,
) -> Option<Vec<String>> {
    let n_states = description.states.len();
    let first_algebraic = n_states.saturating_sub(description.n_algebraic as usize);
    let algebraic: HashSet<&str> = description.states[first_algebraic..]
        .iter()
        .map(|e| e.id.as_str())
        .collect();
    let mut targets: Vec<String> = description
        .states
        .iter()
        .chain(&description.parameters)
        .filter(|e| e.kind != EntityKind::SpeciesReference)
        .filter(|e| e.settable || algebraic.contains(e.id.as_str()))
        .map(stored_target)
        .filter(|t| selectable(t))
        .collect();
    // the order of python's `sorted`, the code points, which is the order of the bytes of UTF-8
    targets.sort_unstable();
    targets.dedup();
    let covered = description
        .states
        .iter()
        .all(|e| targets.binary_search(&stored_target(e)).is_ok());
    covered.then_some(targets)
}

/// The target of the value an entity stores: the concentration `[S]` of a species which
/// stores its concentration (a species of a concentration which is the target of a rate rule),
/// else its id (the amount of every other species). The engine reads and sets the stored value
/// of such a target as it is, where the amount of a species which stores its concentration is
/// `stored * size` and a change of it stores `amount / size`, which is not the stored value
/// again in general (a size which is no power of two), so a resume through the amount would
/// move the state by a unit in the last place.
fn stored_target(entity: &sbmlsim_abi::Entity) -> String {
    match &entity.kind {
        EntityKind::Species {
            stores_concentration: true,
            ..
        } => format!("[{}]", entity.id),
        _ => entity.id.clone(),
    }
}
