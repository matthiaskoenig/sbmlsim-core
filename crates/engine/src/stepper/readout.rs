//! The readouts of a stepper: selections of a model resolved once ([`Readout`]) and read at a
//! time and a state ([`read`]).
//!
//! A readout reads the selections of a simulation (`S` the amount of a species, `[S]` its
//! concentration, a reaction its rate, a parameter, a compartment, `time`) as the row of a
//! simulation at that time and state, and two kinds of values a coupling of the model reads
//! between two advances, with the names libroadrunner gives them:
//!
//! - `X'`, the rate of change of the state `X` (the right hand side of the model at the time and
//!   the state): the amount per time of a species which stores its amount, the rate of a
//!   parameter or a compartment of a rate rule. A settable entity which is no state (a
//!   parameter, a boundary species without a rule) does not change between two events, so its
//!   rate is 0. A species which stores its concentration (whose amount changes with the size of
//!   its compartment as well) and the target of a rule are refused.
//! - `uec(R, S)`, the unscaled elasticity of the selection `R` (the rate of a reaction) in the
//!   concentration of the species `S`, `d R / d [S]`, with every other state and the size of the
//!   compartment of `S` at their values: a central difference of the selection `R` with the
//!   state of `S` moved by `+h` and `-h` in concentration (by `h` times the size of its
//!   compartment for a species which stores its amount), `h` = [`ELASTICITY_STEP`] times the
//!   larger of the magnitude of the concentration and of `atol / rtol`, the magnitude below
//!   which the integrator controls the error of the state absolutely (`atol` the absolute
//!   tolerance of the state in concentration, divided by the size of the compartment for a
//!   species which stores its amount, `rtol` the relative tolerance), so the step does not
//!   depend on the unit of the concentration near 0. A concentration of at least 0 below that
//!   step (0 included) takes the one-sided difference of second order,
//!   `(-3 R(c) + 4 R(c + h) - R(c + 2h)) / 2h`,
//!   so no concentration is negative. `S` must be a state.
//!
//! The rates and the elasticities need the right hand side of an ODE: a model of algebraic rules
//! refuses them (`unsupported`).

use std::collections::BTreeMap;

use sbmlsim_abi::{EntityKind, IntegratorSettings, ModelDescription, Tolerance};

use crate::model::ModelFns;
use crate::{EngineError, request};

/// The relative step of the central difference of an elasticity, the cube root of the machine
/// epsilon (6.06e-6), which balances the error of the truncation against the one of the
/// rounding of a difference of second order.
pub const ELASTICITY_STEP: f64 = 6.055_454_452_393_343e-6;

/// What a value of a readout is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Column {
    /// The time of the state.
    Time,
    /// The selection at this index of the selections of the description.
    Selection(usize),
    /// The rate of change of the state at this index.
    Rate(usize),
    /// The rate of change of an entity which is no state: 0.
    Constant,
    /// An elasticity, see the module documentation.
    Elasticity(Elasticity),
}

/// The elasticity of a selection in the concentration of a species which is a state.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Elasticity {
    /// The selection which is derived.
    of: usize,
    /// The state of the species.
    state: usize,
    /// The selection of its concentration `[S]`.
    concentration: usize,
    /// The selection of the size of its compartment, `None` for a species which stores its
    /// concentration.
    compartment: Option<usize>,
}

/// Selections of a model resolved once ([`crate::Stepper::readout`]), which
/// [`crate::Stepper::values`] reads at the state of a stepper; it holds for every stepper of
/// the model it was resolved on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Readout {
    /// The id of the model the selections were resolved on.
    model: String,
    columns: Vec<Column>,
    /// One byte per selection of the description: the ones the model evaluates.
    mask: Vec<u8>,
}

impl Readout {
    /// The number of values a read gives, one per selection.
    pub fn len(&self) -> usize {
        self.columns.len()
    }

    /// Whether the readout reads nothing.
    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }
}

/// The number of selections of a description: one past the largest index.
pub(crate) fn n_selections(desc: &ModelDescription) -> usize {
    desc.selections
        .iter()
        .map(|selection| selection.index as usize + 1)
        .max()
        .unwrap_or(0)
}

/// Resolves the selections of a readout, see the module documentation.
pub(crate) fn resolve(
    desc: &ModelDescription,
    selections: &[impl AsRef<str>],
) -> Result<Readout, EngineError> {
    let index: BTreeMap<&str, usize> = desc
        .selections
        .iter()
        .rev()
        .map(|selection| (selection.id.as_str(), selection.index as usize))
        .collect();
    let mut mask = vec![0; n_selections(desc)];
    let select = |id: &str, mask: &mut Vec<u8>| -> Option<usize> {
        index.get(id).map(|&at| {
            mask[at] = 1;
            at
        })
    };
    let mut columns = Vec::with_capacity(selections.len());
    for id in selections {
        let id = id.as_ref();
        let column = if let Some(at) = select(id, &mut mask) {
            Column::Selection(at)
        } else if id == "time" {
            Column::Time
        } else if let Some(entity) = id.strip_suffix('\'') {
            ode(desc, id)?;
            rate(desc, entity, id)?
        } else if let Some((of, species)) = elasticity_ids(id) {
            ode(desc, id)?;
            let of = select(of, &mut mask)
                .ok_or_else(|| request(format!("{id}: model {} has no selection {of}", desc.id)))?;
            let (state, compartment) = species_state(desc, species, id)?;
            let concentration = select(&format!("[{species}]"), &mut mask).ok_or_else(|| {
                request(format!(
                    "{id}: model {} has no concentration of {species}",
                    desc.id
                ))
            })?;
            let compartment = match compartment {
                Some(compartment) => Some(select(compartment, &mut mask).ok_or_else(|| {
                    request(format!(
                        "{id}: model {} has no selection of the compartment {compartment}",
                        desc.id
                    ))
                })?),
                None => None,
            };
            Column::Elasticity(Elasticity {
                of,
                state,
                concentration,
                compartment,
            })
        } else {
            return Err(request(format!("model {} has no selection {id}", desc.id)));
        };
        columns.push(column);
    }
    Ok(Readout {
        model: desc.id.clone(),
        columns,
        mask,
    })
}

/// Refuses the rates and the elasticities of a model of algebraic rules.
fn ode(desc: &ModelDescription, id: &str) -> Result<(), EngineError> {
    if desc.n_algebraic > 0 {
        return Err(EngineError::Unsupported(format!(
            "{id} of model {}: the rates of change and the elasticities of a model of \
             algebraic rules",
            desc.id
        )));
    }
    Ok(())
}

/// The ids of `uec(R, S)`.
fn elasticity_ids(id: &str) -> Option<(&str, &str)> {
    let inner = id.strip_prefix("uec(")?.strip_suffix(')')?;
    let (of, species) = inner.split_once(',')?;
    let (of, species) = (of.trim(), species.trim());
    (!of.is_empty() && !species.is_empty()).then_some((of, species))
}

/// The column of the rate of change `id` of the entity `entity`.
fn rate(desc: &ModelDescription, entity: &str, id: &str) -> Result<Column, EngineError> {
    if let Some(state) = desc.states.iter().position(|s| s.id == entity) {
        if let EntityKind::Species {
            stores_concentration: true,
            ..
        } = desc.states[state].kind
        {
            return Err(request(format!(
                "{id} of model {}: {entity} stores its concentration, whose amount changes \
                 with its compartment as well",
                desc.id
            )));
        }
        return Ok(Column::Rate(state));
    }
    match desc.parameters.iter().find(|p| p.id == entity) {
        Some(parameter) if parameter.settable => Ok(Column::Constant),
        Some(_) => Err(request(format!(
            "{id} of model {}: a rule determines {entity}",
            desc.id
        ))),
        None => Err(request(format!(
            "model {} has no entity {entity} of the rate {id}",
            desc.id
        ))),
    }
}

/// The state of the species `species` and its compartment, `None` for a species which stores
/// its concentration.
fn species_state<'a>(
    desc: &'a ModelDescription,
    species: &str,
    id: &str,
) -> Result<(usize, Option<&'a str>), EngineError> {
    let Some(state) = desc.states.iter().position(|s| s.id == species) else {
        return Err(request(format!(
            "{id} of model {}: {species} is no state",
            desc.id
        )));
    };
    match &desc.states[state].kind {
        EntityKind::Species {
            stores_concentration: true,
            ..
        } => Ok((state, None)),
        EntityKind::Species { compartment, .. } => Ok((state, Some(compartment.as_str()))),
        _ => Err(request(format!(
            "{id} of model {}: {species} is no species",
            desc.id
        ))),
    }
}

/// Reads a readout at the time `t`, the state `y` and the parameters `p`, see the module
/// documentation; the tolerances of `settings` floor the step of an elasticity. `selections` is the scratch of the selections of the model.
pub(crate) fn read(
    model: &dyn ModelFns,
    desc: &ModelDescription,
    readout: &Readout,
    (t, y, p): (f64, &[f64], &[f64]),
    settings: &IntegratorSettings,
    selections: &mut Vec<f64>,
) -> Result<Vec<f64>, EngineError> {
    let n_selections = n_selections(desc);
    if readout.model != desc.id || readout.mask.len() != n_selections {
        return Err(request(format!(
            "a readout of model {} for a stepper of model {}",
            readout.model, desc.id
        )));
    }
    if readout.columns.iter().all(|column| *column == Column::Time) {
        return Ok(vec![t; readout.columns.len()]);
    }
    selections.clear();
    selections.resize(n_selections, 0.0);
    model.selections(t, y, p, &readout.mask, selections);
    let rates = if readout.columns.iter().any(|c| matches!(c, Column::Rate(_))) {
        let mut ydot = vec![0.0; y.len()];
        model.rhs(t, y, p, &mut ydot);
        ydot
    } else {
        Vec::new()
    };
    let mut moved = Vec::new();
    let at = |y_moved: &[f64], of: usize, moved: &mut Vec<f64>| {
        moved.clear();
        moved.resize(n_selections, 0.0);
        model.selections(t, y_moved, p, &readout.mask, moved);
        moved[of]
    };
    let mut out = Vec::with_capacity(readout.columns.len());
    for column in &readout.columns {
        out.push(match column {
            Column::Time => t,
            Column::Selection(at) => selections[*at],
            Column::Rate(state) => rates[*state],
            Column::Constant => 0.0,
            Column::Elasticity(e) => {
                let c = selections[e.concentration];
                // the state moves by h in concentration
                let size = e
                    .compartment
                    .map_or(1.0, |compartment| selections[compartment]);
                let atol = match &settings.absolute_tolerance {
                    Tolerance::Scalar(atol) => *atol,
                    Tolerance::PerState(atol) => atol.get(e.state).copied().unwrap_or(0.0),
                };
                let atol = if size != 0.0 { atol / size.abs() } else { atol };
                let small = if settings.relative_tolerance > 0.0 {
                    atol / settings.relative_tolerance
                } else {
                    atol
                };
                let h = ELASTICITY_STEP * c.abs().max(small);
                // a concentration of 0 with an absolute tolerance of 0: the relative step in
                // the unit of the concentration
                let h = if h > 0.0 { h } else { ELASTICITY_STEP };
                let mut shifted = y.to_vec();
                let mut value_at = |steps: f64, moved: &mut Vec<f64>| {
                    shifted[e.state] = y[e.state] + steps * h * size;
                    at(&shifted, e.of, moved)
                };
                if c < 0.0 || c - h >= 0.0 {
                    let (up, down) = (value_at(1.0, &mut moved), value_at(-1.0, &mut moved));
                    (up - down) / (2.0 * h)
                } else {
                    let base = selections[e.of];
                    let (one, two) = (value_at(1.0, &mut moved), value_at(2.0, &mut moved));
                    (-3.0 * base + 4.0 * one - two) / (2.0 * h)
                }
            }
        });
    }
    Ok(out)
}
