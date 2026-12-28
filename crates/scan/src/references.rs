//! The references of the targets of a design, sbmlsim's `references(model, targets,
//! simulation)`: the value every target has after the pre-initialization of a simulation, which
//! a relative distribution is centred on and a local design varies around.
//!
//! The engine core computes them for every engine of the host, so the draws of a design are the
//! same whatever engine runs the scan: [`references_request`] writes the request `simulation/1`
//! whose output is the state after the pre-initialization at the time 0 (the changes of the model
//! and of the simulation set, the initial assignments which read them evaluated again, the events
//! of the time 0 fired), the host simulates it on the compiled model, and [`references_of`] reads
//! the references from its output, with the unit of every target in the model.
//!
//! # The request `references/1`
//!
//! [`ReferencesRequest`]: `contract` (`references/1`), `targets` (selections of the model, `k1`,
//! `S` or `[S]`), `simulation` (sbmlsim's `Simulation.to_dict()` whose pre-initialization counts,
//! `Simulation(end=1)` without one), `changes` (the changes of the model, sbmlsim's
//! `AbstractModel.changes`, the defaults of the pre-initialization of the simulation) and
//! `settings` (the settings of the integrator, the defaults of roadrunner without them; the
//! request integrates nothing) and `units` (the units the host defines, the field of a scan,
//! [`crate::ScanRequest::units`]).

use sbmlsim_abi::{
    IntegratorSettings, ModelDescription, Output, SIMULATION_CONTRACT, SimulationRequest,
    SimulationResult,
};
use serde::{Deserialize, Serialize};

use crate::error::ScanError;
use crate::model::ModelInfo;
use crate::plan::{Assignment, compile_simulation, preinit_targets};
use crate::request::{Ordered, SimulationDefinition, Time, Value};
use crate::requests::{output_columns, plain_values, preinit_values};

/// The name of the contract of the request of the references.
pub const REFERENCES_CONTRACT: &str = "references/1";

/// The request of the references of targets, see the module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferencesRequest {
    /// The contract, [`REFERENCES_CONTRACT`].
    pub contract: String,
    /// The targets, selections of the model.
    pub targets: Vec<String>,
    /// The simulation whose pre-initialization counts, `Simulation(end=1)` without one.
    #[serde(default)]
    pub simulation: Option<SimulationDefinition>,
    /// The changes of the model (target to value), the defaults of the pre-initialization of
    /// the simulation.
    #[serde(default, skip_serializing_if = "Ordered::is_empty")]
    pub changes: Ordered<Value>,
    /// The settings of the integrator, the defaults of roadrunner without them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<IntegratorSettings>,
    /// The units the host defines beyond the builtin table, in the order of their definitions,
    /// see [`crate::ScanRequest::units`].
    #[serde(default, skip_serializing_if = "Ordered::is_empty")]
    pub units: Ordered<String>,
    /// The seed of the simulation of the references, the draws of distrib of the model drawn
    /// from it; none when it is absent, which a model with draws refuses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
}

/// The reference of a target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    /// The target.
    pub target: String,
    /// Its value after the pre-initialization, in the unit of the target in the model.
    pub value: f64,
    /// The unit expression of the target in the model, `None` without one.
    pub unit: Option<String>,
}

/// `Simulation(end=1.0)` of sbmlsim, the simulation of the references without one.
fn default_simulation() -> SimulationDefinition {
    SimulationDefinition {
        kind: "Simulation".into(),
        time_unit: None,
        start: Time::Number(0.0),
        end: Time::Number(1.0),
        preinit_changes: Ordered::default(),
        changes: Vec::new(),
        presimulation: None,
        times: None,
        steps: None,
        time_shift: Time::Number(0.0),
    }
}

/// The targets of a request, each once in its first place.
fn targets_of(request: &ReferencesRequest) -> Vec<String> {
    let mut targets: Vec<String> = Vec::new();
    for target in &request.targets {
        if !targets.contains(target) {
            targets.push(target.clone());
        }
    }
    targets
}

/// The request `simulation/1` of the references of a request on a compiled model: the
/// pre-initialization of the simulation (with the changes of the model as defaults and the one
/// of its steady state after it, a formula folded as the scan folds it), no change, no steady
/// state, and the output of the targets at the time 0, the state after the pre-initialization.
///
/// # Errors
///
/// Another contract, a description the planner cannot read, a unit of the host the registry
/// refuses, a simulation which does not compile against the model (a target a change cannot set, a time or a unit which does not convert), a
/// formula before the initialization which cannot be folded, and a target which is no selection
/// of the model (sbmlsim's `'<target>' is no target of the model.`).
pub fn references_request(
    request: &ReferencesRequest,
    description: &ModelDescription,
) -> Result<SimulationRequest, ScanError> {
    ReferencePlan::new(request, description)?.simulation(request.simulation.as_ref())
}

/// Common model, unit definitions and output order for independently initialized states.
pub struct ReferencePlan<'a> {
    request: &'a ReferencesRequest,
    model: ModelInfo,
    columns: Vec<String>,
}

impl<'a> ReferencePlan<'a> {
    /// Validate a shared reference request once for all simulations.
    ///
    /// # Errors
    /// An invalid contract, unit table, model or output selection.
    pub fn new(
        request: &'a ReferencesRequest,
        description: &ModelDescription,
    ) -> Result<Self, ScanError> {
        if request.contract != REFERENCES_CONTRACT {
            return Err(ScanError::request(format!(
                "The contract of the request is '{}', not '{REFERENCES_CONTRACT}'.",
                request.contract
            )));
        }
        let mut model = ModelInfo::new(description)?;
        model.define_units(&request.units)?;
        let targets = targets_of(request);
        if let Some(target) = targets
            .iter()
            .find(|t| !model.has_selection(t) || *t == "time")
        {
            return Err(ScanError::request(format!(
                "'{target}' is no target of the model."
            )));
        }
        Ok(Self {
            request,
            model,
            columns: output_columns(&targets),
        })
    }

    /// The output columns in engine order, including time.
    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    /// Prepare one independent time-zero simulation with the common model changes.
    ///
    /// # Errors
    /// The simulation cannot be compiled or an initial assignment is invalid.
    pub fn simulation(
        &self,
        simulation: Option<&SimulationDefinition>,
    ) -> Result<SimulationRequest, ScanError> {
        let request = self.request;
        let model = &self.model;
        let default;
        let simulation = match simulation {
            Some(simulation) => simulation,
            None => {
                default = default_simulation();
                &default
            }
        }
        .with_preinit_defaults(&request.changes);
        let plan = compile_simulation(&simulation, model)?;
        // the pre-initialization of the plan and of its steady state, in this order, as sbmlsim's
        // `preinit_targets` initializes the model with them
        let assignments: Vec<Assignment> = preinit_targets(&plan).into_iter().cloned().collect();
        let plain = plain_values(&preinit_targets(&plan));
        Ok(SimulationRequest {
            contract: SIMULATION_CONTRACT.to_string(),
            start: 0.0,
            end: 1.0,
            output: Output::Times(vec![0.0]),
            preinit: preinit_values(&assignments, &plain, model)?,
            changes: Vec::new(),
            steady_state: None,
            steady_state_after: None,
            before_events: false,
            selections: self.columns.clone(),
            settings: request.settings.clone().unwrap_or_default(),
            seed: request.seed,
            sensitivities: Vec::new(),
            linear_sensitivities: Vec::new(),
            local_errors: false,
            root_guard: None,
        })
    }
}

/// The references of the targets of a request from the output of its request
/// [`references_request`] on the model: the value of every target in its first row, in the
/// order of the targets, with its unit in the model.
///
/// # Errors
///
/// A description the planner cannot read and an output without a row or without the column of
/// a target.
pub fn references_of(
    request: &ReferencesRequest,
    description: &ModelDescription,
    result: &SimulationResult,
) -> Result<Vec<Reference>, ScanError> {
    let model = ModelInfo::new(description)?;
    let width = result.columns.len();
    if result.n_rows == 0 || result.values.len() < width {
        return Err(ScanError::request(
            "The output of the request of the references has no row.",
        ));
    }
    targets_of(request)
        .into_iter()
        .map(|target| {
            let column = result
                .columns
                .iter()
                .position(|c| *c == target)
                .ok_or_else(|| {
                    ScanError::request(format!(
                        "The output of the request of the references has no column '{target}'."
                    ))
                })?;
            let unit = model
                .unit(&target)
                .filter(|unit| !unit.is_empty())
                .map(str::to_owned);
            Ok(Reference {
                value: result.values[column],
                unit,
                target,
            })
        })
        .collect()
}
