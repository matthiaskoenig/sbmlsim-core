//! [`Stepper`]: an instance of the engine which is advanced from a given state, one interval at
//! a time.
//!
//! A simulation integrates a model from its initial state over the whole time of a request. A
//! caller which couples the model to something else (operator splitting: the transport of a
//! species between many instances of a cell model) advances it over one interval at a time
//! instead, and changes its state between two intervals. The stepper is that instance: the
//! model is initialized once, as a simulation initializes it, its integrator memory is created
//! once and started again for every interval, from the state the caller gives.
//!
//! An advance integrates as a simulation does ([`segments::integrate_events`] for a model with
//! events or discontinuities, [`segments::integrate`] without), with the events and the
//! discontinuities of the interval as a simulation handles them, and the state of the events
//! carries from one interval to the next ([`Events::resume`]): the triggers keep their values,
//! a pending execution (of an event with a delay) stays pending across the end of an interval,
//! and an event whose trigger the changed state makes true at the start of an interval executes
//! there. The parameters an event assigns stay assigned. The state after an advance is the state
//! after the events at its end, as the last row of a simulation is.
//!
//! Between two advances the caller may set parameters as well ([`Stepper::set_parameters`]):
//! the paths of the driven species of a model compiled with them (`ModelDescription::driven`),
//! which follow the caller's values interval by interval, or any other settable parameter. The
//! next advance integrates with them, its integrator started again as after a change of the
//! state.
//!
//! The values of the model are read between two advances by selection ([`Stepper::readout`],
//! [`Stepper::values`]): the selections of a simulation (`S` the amount of a species, `[S]` its
//! concentration, a reaction its rate, a parameter, a compartment, `time`), at the time and the
//! state of the stepper, as the row of a simulation at that time reads them. A stepper is
//! copied by its state ([`Stepper::copy`]): the copy is a new instance of the same model with
//! the state, the parameters and the state of the events of its source, which advances from
//! there with the bits of the source.

use std::sync::Arc;

use sbmlsim_abi::{DEFAULT_SEED, IntegratorSettings, ModelDescription};

use crate::changes::{self, Changes};
use crate::events::{self, Events};
use crate::model::ModelFns;
use crate::segments::{self, Recorder, SegmentOutput};
use crate::solver::{Config, ConstraintWorkspace, Constraints, Difference, Integrator, Problem};
mod readout;

pub use readout::{ELASTICITY_STEP, Readout};

use crate::{
    EngineError, EventLimits, INIT_TIME, Scratch, check_description, check_settings, check_sizes,
    configure, initial, initial_values, jacobian_of, n_integrated, request, resolve_preinit,
};

/// What a stepper was created with, which its copies are created with.
struct Given {
    settings: IntegratorSettings,
    changes: Vec<(String, f64)>,
    seed: Option<u64>,
}

/// Initializes successive instances of one model with different pre-initialization values.
///
/// Each call starts from the model defaults. The initializer retains the lookup tables and
/// scratch arrays between calls and allocates no time integrator.
pub struct Initializer {
    model: Box<dyn ModelFns + Send>,
    desc: Arc<ModelDescription>,
    settings: IntegratorSettings,
    metadata: changes::Metadata,
    scratch: Scratch,
}

impl Initializer {
    /// Validates the model and settings as for [`Stepper::new`]. The tolerances are used
    /// when a model's algebraic rules require consistent initial states.
    pub fn new(
        model: Box<dyn ModelFns + Send>,
        desc: impl Into<Arc<ModelDescription>>,
        settings: IntegratorSettings,
    ) -> Result<Self, EngineError> {
        Self::prepare(model, desc.into(), settings).map(|(initializer, _)| initializer)
    }

    fn prepare(
        model: Box<dyn ModelFns + Send>,
        desc: Arc<ModelDescription>,
        mut settings: IntegratorSettings,
    ) -> Result<(Self, Option<Config>), EngineError> {
        check_description(&desc)?;
        check_sizes(&*model, &desc)?;
        if desc.n_delays > 0 {
            return Err(request(format!(
                "model {} has delays, whose history a stepper does not keep",
                desc.id
            )));
        }
        check_settings(&settings, desc.states.len(), desc.n_algebraic > 0)?;
        if !settings.method.is_deterministic() {
            return Err(EngineError::Unsupported(
                "a stepper advances a model deterministically: the method gillespie is one of \
                 a simulation"
                    .into(),
            ));
        }
        let config = configure(&desc, &mut settings, 0)?;
        let metadata = changes::Metadata::new(&desc);
        Ok((
            Self {
                model,
                desc,
                settings,
                metadata,
                scratch: Scratch::default(),
            },
            config,
        ))
    }

    /// Returns the initial states and parameters in the order and units of [`Stepper::state`]
    /// and [`Stepper::parameters`]. The slices borrow this initializer until its next use.
    /// The changes and the seed have the same meaning as in [`Stepper::new`], including amount
    /// and concentration overrides on species: every call is an instance of its own, which
    /// draws the draws of distrib of the model from the seed it is given.
    pub fn initialize(
        &mut self,
        changes: &[(String, f64)],
        seed: Option<u64>,
    ) -> Result<(&[f64], &[f64]), EngineError> {
        let mut changes = changes.to_vec();
        changes.extend(crate::draws_of(&self.desc, seed, &changes)?);
        let preinit = resolve_preinit(&self.metadata, &changes)?;
        let model = &*self.model;
        let mut initialize = || {
            initial_values(model, &self.desc, &preinit, &mut self.scratch)?;
            if self.desc.n_algebraic > 0 {
                initial::consistent(
                    model,
                    &self.desc,
                    &preinit,
                    &mut self.scratch,
                    &self.settings,
                )?;
            }
            Ok(())
        };
        #[cfg(not(target_arch = "wasm32"))]
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut initialize))
            .unwrap_or_else(|error| Err(EngineError::Internal(crate::panic_message(&*error))));
        #[cfg(target_arch = "wasm32")]
        let outcome = initialize();
        model.check_error().and(outcome)?;
        Ok((
            &self.scratch.y,
            &self.scratch.p[..self.desc.parameters.len()],
        ))
    }
}

/// The counters of the integrator of one [`Stepper::advance`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StepStats {
    /// The steps the integrator took.
    pub steps: u64,
    /// The attempts of a step the integrator rejected: the failures of its local error test
    /// and of the convergence of its nonlinear solver, after each of which it tries the step
    /// again with a smaller size.
    pub rejected: u64,
}

/// The integrator of a stepper, of the family of its model.
enum Solver {
    /// A model without states, events and discontinuities: there is nothing to integrate.
    None,
    Ode(Integrator<false>),
    /// IDA for a model of algebraic states, with the memories of the projection of a state on
    /// the algebraic equations and of the interpolation across a discontinuity
    /// ([`Constraints`]), which the stepper keeps from one advance to the next as a simulation
    /// keeps them from one run to the next.
    Dae(Integrator<true>, Box<Projections>),
}

#[derive(Default)]
struct Projections {
    projection: Option<ConstraintWorkspace>,
    interpolation: Option<ConstraintWorkspace>,
}

/// An instance of a model which is advanced from a given state over one interval at a time,
/// see the module documentation.
///
/// Its step control is its own and depends on no other instance: every advance starts the
/// integrator with the first step of a simulation, the estimate of CVODE (or IDA), or the
/// initial step of the settings. (Starting with the step the advance before ended with was
/// measured worse: a step of a higher order fails the error test of the first order, at which
/// the integrator starts again, so it doubled the rejected steps and saved no time.)
///
/// A stepper is `Send`: it owns its integrator memory and its state, and its model is `Send`,
/// so the steppers of one model are advanced on several threads, each by one thread at a time,
/// and give the results of one thread to the bit. It is not `Sync`.
pub struct Stepper {
    model: Box<dyn ModelFns + Send>,
    desc: Arc<ModelDescription>,
    /// The settings, the changes and the seed the stepper was created with, which a copy is
    /// created with.
    given: Arc<Given>,
    /// The seed of the order of the ties of the events: the one of the stepper, else
    /// [`DEFAULT_SEED`], as for a request.
    seed: u64,
    /// The settings of the integration, as a simulation applies them ([`configure`]).
    settings: IntegratorSettings,
    solver: Solver,
    /// The parameters and the constants behind them, which the events change.
    p: Vec<f64>,
    /// The state after [`Stepper::new`], then after the last advance.
    y: Vec<f64>,
    /// The time of `y`: the start of the initialization, then the end of the last advance.
    t: f64,
    /// The state of the integrator during an advance ([`n_integrated`] values).
    work: Vec<f64>,
    jac_values: Vec<f64>,
    difference: Option<Difference>,
    /// The state of the events which one advance leaves to the next one.
    events: events::Scratch,
    segments: segments::Scratch,
    /// The selections of the recorder, which records none (empty).
    selections: Vec<f64>,
    /// No changes: the caller changes the state between two advances.
    changes: Changes,
    limits: EventLimits,
    failed: bool,
}

impl Stepper {
    /// Loads a model with its description, initializes it and creates its integrator memory.
    ///
    /// The initial state is the one of a simulation: the defaults of the model, the `changes`
    /// (as the pre-initialization values of a request: `S` the amount of a species, `[S]` its
    /// concentration, any other id the value of its entity, fixed while the initial
    /// assignments are evaluated) and the initial assignments, then the consistent algebraic
    /// states of a model of algebraic rules. `seed` is the seed of a request: the draws of
    /// distrib of the model come from it (a model with draws and no seed is refused), and so
    /// does the order of the ties of its events ([`DEFAULT_SEED`] without one). A stepper is a
    /// simulation of its own, so a host which runs many of one model (the cells of a tissue)
    /// gives each one its own seed. The linear solver is the one of the settings
    /// (`LinearSolver::Auto`: dense up to [`crate::SPARSE_THRESHOLD`] states, sparse above).
    ///
    /// The description can be shared by the steppers of one model (an `Arc`). The model is
    /// `Send`, as the stepper is (`sbmlsim_c::CModel`, the functions of a loaded library, is).
    /// A model with delays is refused: its history would not follow a state the caller changes.
    pub fn new(
        model: Box<dyn ModelFns + Send>,
        desc: impl Into<Arc<ModelDescription>>,
        settings: IntegratorSettings,
        changes: &[(String, f64)],
        seed: Option<u64>,
    ) -> Result<Stepper, EngineError> {
        let desc: Arc<ModelDescription> = desc.into();
        let given = Arc::new(Given {
            settings: settings.clone(),
            changes: changes.to_vec(),
            seed,
        });
        Stepper::create(model, desc, given)
    }

    /// [`Stepper::new`] with the settings, the changes and the seed a copy keeps (`given`).
    fn create(
        model: Box<dyn ModelFns + Send>,
        desc: Arc<ModelDescription>,
        given: Arc<Given>,
    ) -> Result<Stepper, EngineError> {
        let (mut initializer, config) = Initializer::prepare(model, desc, given.settings.clone())?;
        initializer.initialize(&given.changes, given.seed)?;
        let Initializer {
            model,
            desc,
            settings,
            metadata,
            scratch,
        } = initializer;
        let no_changes = Changes::with_metadata(&metadata, &[], INIT_TIME, INIT_TIME)?;
        let solver = match config {
            None => Solver::None,
            Some(config) if desc.n_algebraic > 0 => {
                Solver::Dae(Integrator::new(config)?, Box::default())
            }
            Some(config) => Solver::Ode(Integrator::new(config)?),
        };
        let mut work = Vec::with_capacity(n_integrated(&desc));
        work.extend_from_slice(&scratch.y);
        Ok(Stepper {
            model,
            seed: given.seed.unwrap_or(DEFAULT_SEED),
            given,
            settings,
            solver,
            p: scratch.p,
            y: scratch.y,
            t: INIT_TIME,
            work,
            jac_values: Vec::new(),
            difference: None,
            events: events::Scratch::default(),
            segments: segments::Scratch::default(),
            selections: Vec::new(),
            changes: no_changes,
            limits: EventLimits::default(),
            failed: false,
            desc,
        })
    }

    /// The description of the model.
    pub fn description(&self) -> &ModelDescription {
        &self.desc
    }

    /// The state: the initial state after [`Stepper::new`], then the state after the last
    /// advance, in the order of the states of the description.
    pub fn state(&self) -> &[f64] {
        &self.y
    }

    /// The time of the state: the start of the initialization after [`Stepper::new`]
    /// ([`INIT_TIME`]), then the end of the last advance or the time of [`Stepper::set_state`].
    pub fn time(&self) -> f64 {
        self.t
    }

    /// Sets the state and its time, which [`Stepper::state`] and [`Stepper::values`] read and
    /// which an advance from them integrates from: `set_state(y, t)` and an advance from
    /// [`Stepper::state`] at [`Stepper::time`] is the advance from `y` at `t`, to the bit.
    /// Nothing is integrated and no event executes; an event whose trigger the state makes
    /// true executes at the start of the next advance, as after a change of the state.
    ///
    /// A state of the wrong length or with a value which is not finite and a time which is not
    /// finite are refused ([`EngineError::Request`]) and change nothing.
    pub fn set_state(&mut self, y: &[f64], t: f64) -> Result<(), EngineError> {
        if self.failed {
            return Err(EngineError::Internal(
                "the stepper failed before and takes no state".into(),
            ));
        }
        self.check_state(y)?;
        if !t.is_finite() {
            return Err(request(format!(
                "the state of model {} at the time {t}, which is not finite",
                self.desc.id
            )));
        }
        self.y.copy_from_slice(y);
        self.t = t;
        Ok(())
    }

    /// Resolves selections of the model for [`Stepper::values`]: the ids of the selections of
    /// the description (`S` the amount of a species, `[S]` its concentration, a reaction its
    /// rate, a parameter, a compartment), `time`, the time of the stepper (unless the model has
    /// an entity of that id, whose value it then is, as in a simulation), the rate of change of
    /// a state `X'` and the elasticity `uec(R, S)`, see [`readout`] of this module. An id which
    /// is none of them is refused ([`EngineError::Request`]), a rate or an elasticity of a
    /// model of algebraic rules as well ([`EngineError::Unsupported`]).
    pub fn readout(&self, selections: &[impl AsRef<str>]) -> Result<Readout, EngineError> {
        readout::resolve(&self.desc, selections)
    }

    /// The values of the selections of `readout` at the time and the state of the stepper, in
    /// the order of the readout: those of the row of a simulation at that time and state. A
    /// read changes nothing of the stepper. A readout of another model is refused
    /// ([`EngineError::Request`]); a failure of the model leaves the stepper failed, as a
    /// failed advance does.
    pub fn values(&mut self, readout: &Readout) -> Result<Vec<f64>, EngineError> {
        if self.failed {
            return Err(EngineError::Internal(
                "the stepper failed before and is not read again".into(),
            ));
        }
        let mut read = || {
            readout::read(
                &*self.model,
                &self.desc,
                readout,
                (self.t, &self.y, &self.p),
                &self.settings,
                &mut self.selections,
            )
        };
        #[cfg(not(target_arch = "wasm32"))]
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut read))
            .unwrap_or_else(|error| Err(EngineError::Internal(crate::panic_message(&*error))));
        #[cfg(target_arch = "wasm32")]
        let outcome = read();
        match (self.model.check_error(), outcome) {
            (Ok(()), Ok(values)) => Ok(values),
            (Ok(()), Err(error @ EngineError::Request(_))) => Err(error),
            (Err(error), _) | (Ok(()), Err(error)) => {
                self.failed = true;
                Err(error)
            }
        }
    }

    /// Sets values by selection, one after the other in their order, as libroadrunner's
    /// `setValue` sets them: `S` the amount of a species, `[S]` its concentration, converted
    /// into what the species stores with the size its compartment has at that point (the sizes
    /// of the rules evaluated with the values set before it), any other id the value of its
    /// entity (a parameter, a compartment or a state of a rate rule). A compartment which is
    /// set keeps the amounts of the species which store their amount (a species which stores
    /// its concentration keeps it). The values which depend on them (the constants and
    /// the targets of the assignment rules) are computed again after the last one, as by
    /// [`Stepper::set_parameters`]; the initial assignments do not run again. Nothing is
    /// integrated, and the next advance starts its integrator again from the state.
    ///
    /// An unknown id, an entity a rule determines, an id given twice and a value which is not
    /// finite are refused ([`EngineError::Request`]) and change nothing. A failure of the model
    /// after that leaves the stepper failed, as a failed advance does.
    pub fn set_values(&mut self, values: &[(String, f64)]) -> Result<(), EngineError> {
        if self.failed {
            return Err(EngineError::Internal(
                "the stepper failed before and takes no values".into(),
            ));
        }
        let metadata = changes::Metadata::new(&self.desc);
        let targets = changes::resolve_values(&metadata, values, "of the stepper")?;
        let n_parameters = self.desc.parameters.len();
        let (mut y, mut p) = (self.y.clone(), self.p.clone());
        let t = self.t;
        let model = &*self.model;
        let mut set = || {
            for &(target, value) in &targets {
                let stored = match target.compartment() {
                    Some(compartment) => {
                        // the size of the compartment at this point, its rule evaluated with
                        // the values set before
                        let (mut y_now, mut p_now) = (y.clone(), p.clone());
                        model.assign(t, &mut y_now, &mut p_now);
                        let size = if compartment < n_parameters {
                            p_now[compartment]
                        } else {
                            y_now[compartment - n_parameters]
                        };
                        target.stored(value, size)
                    }
                    None => value,
                };
                let at = target.index();
                if at < n_parameters {
                    p[at] = stored;
                } else {
                    y[at - n_parameters] = stored;
                }
            }
            model.assign(t, &mut y, &mut p);
            Ok(())
        };
        #[cfg(not(target_arch = "wasm32"))]
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut set))
            .unwrap_or_else(|error| Err(EngineError::Internal(crate::panic_message(&*error))));
        #[cfg(target_arch = "wasm32")]
        let outcome = set();
        let outcome = model.check_error().and(outcome);
        if outcome.is_err() {
            self.failed = true;
            return outcome;
        }
        if let Some(k) = y.iter().position(|value| !value.is_finite()) {
            return Err(request(format!(
                "the values set give the state {} of model {} the value {}",
                self.desc.states[k].id, self.desc.id, y[k]
            )));
        }
        self.y = y;
        self.p = p;
        Ok(())
    }

    /// A copy of the stepper on `model`, a new instance of its model: the stepper of the
    /// settings and the changes this one was created with, with the state, the time, the
    /// parameters (those [`Stepper::set_parameters`] set and the events assigned included) and
    /// the state of the events of this one (the values of the triggers, the pending executions
    /// and the generator of the order of ties), so the copy advances with the bits of this one.
    /// The two share nothing after it but the description.
    ///
    /// A model whose sizes are not the ones of the description is refused
    /// ([`EngineError::Request`]), and so is a stepper which failed ([`EngineError::Internal`]).
    pub fn copy(&self, model: Box<dyn ModelFns + Send>) -> Result<Stepper, EngineError> {
        if self.failed {
            return Err(EngineError::Internal(
                "the stepper failed before and is not copied".into(),
            ));
        }
        let mut copy = Stepper::create(model, Arc::clone(&self.desc), Arc::clone(&self.given))?;
        copy.p.clone_from(&self.p);
        copy.y.clone_from(&self.y);
        copy.t = self.t;
        copy.events = self.events.clone();
        Ok(copy)
    }

    /// The checks of a state given to the stepper: its length and finite values.
    fn check_state(&self, y: &[f64]) -> Result<(), EngineError> {
        let n = self.desc.states.len();
        if y.len() != n {
            return Err(request(format!(
                "a state of {} values for model {} of {n} states",
                y.len(),
                self.desc.id
            )));
        }
        if let Some(k) = y.iter().position(|value| !value.is_finite()) {
            return Err(request(format!(
                "the state {} of model {} is {}",
                self.desc.states[k].id, self.desc.id, y[k]
            )));
        }
        Ok(())
    }

    /// The parameters, in the order of the parameters of the description, without the
    /// constants behind them: those of the initialization after [`Stepper::new`] (the defaults,
    /// the changes and the initial assignments), then as the events of the advances leave them.
    pub fn parameters(&self) -> &[f64] {
        &self.p[..self.desc.parameters.len()]
    }

    /// Sets the parameters `values`, `(index, value)` with the index in the order of the
    /// parameters of the description, for the advances after it: the paths of driven species
    /// (`X__value`, `X__slope` and `driven__t_ref`, see `ModelDescription::driven`) or any
    /// other parameter a change may set.
    ///
    /// The model computes the values which depend on the parameters again (the constants of
    /// its optimizer and the targets of its assignment rules, at the time and the state of
    /// [`Stepper::state`], as after a change of a simulation); the initial assignments do not
    /// run again, so a parameter they gave keeps the value set here. The next advance starts
    /// its integrator again, as every advance does.
    ///
    /// An index past the parameters, a parameter which is not settable (the target of an
    /// assignment rule or the unknown of an algebraic rule) and a value which is not finite are
    /// refused ([`EngineError::Request`]) and change nothing. A failure of the model after
    /// that leaves the stepper failed, as a failed advance does.
    pub fn set_parameters(&mut self, values: &[(u32, f64)]) -> Result<(), EngineError> {
        if self.failed {
            return Err(EngineError::Internal(
                "the stepper failed before and takes no parameters".into(),
            ));
        }
        let parameters = &self.desc.parameters;
        for &(index, value) in values {
            let Some(parameter) = parameters.get(index as usize) else {
                return Err(request(format!(
                    "the parameter {index} of model {} of {} parameters",
                    self.desc.id,
                    parameters.len()
                )));
            };
            if !parameter.settable {
                return Err(request(format!(
                    "the parameter {} of model {} is not settable: a rule determines it",
                    parameter.id, self.desc.id
                )));
            }
            if !value.is_finite() {
                return Err(request(format!(
                    "the parameter {} of model {} is set to {value}",
                    parameter.id, self.desc.id
                )));
            }
        }
        for &(index, value) in values {
            self.p[index as usize] = value;
        }
        let mut assign = || {
            self.model.assign(self.t, &mut self.y, &mut self.p);
            Ok(())
        };
        #[cfg(not(target_arch = "wasm32"))]
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut assign))
            .unwrap_or_else(|error| Err(EngineError::Internal(crate::panic_message(&*error))));
        #[cfg(target_arch = "wasm32")]
        let outcome = assign();
        let outcome = self.model.check_error().and(outcome);
        if outcome.is_err() {
            self.failed = true;
        }
        outcome
    }

    /// Integrates the model from the state `y` at `t0` to `t1`, with the events and the
    /// discontinuities of the interval as a simulation handles them (see the module
    /// documentation); the state at `t1` is [`Stepper::state`] afterwards.
    ///
    /// The integrator starts again from `y` at `t0` (a projection on the algebraic equations
    /// first, for a model of algebraic rules), with the first step of a simulation. `t0` need
    /// not be where the advance before ended.
    ///
    /// A state of the wrong length or with a value which is not finite, and an interval which
    /// is not finite or ends before it starts, are refused ([`EngineError::Request`]) and change
    /// nothing. An advance which fails after that leaves the stepper failed: the events and
    /// the parameters may have changed on the way, so it refuses every advance after it
    /// ([`EngineError::Internal`]).
    pub fn advance(&mut self, y: &[f64], t0: f64, t1: f64) -> Result<StepStats, EngineError> {
        if self.failed {
            return Err(EngineError::Internal(
                "the stepper failed before and is not advanced again".into(),
            ));
        }
        self.check_state(y)?;
        if !t0.is_finite() || !t1.is_finite() || t1 < t0 || !(t1 - t0).is_finite() {
            return Err(request(format!(
                "an advance from {t0} to {t1}: the interval is not finite or is negative"
            )));
        }
        let mut advance = || self.integrate(y, t0, t1);
        #[cfg(not(target_arch = "wasm32"))]
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut advance))
            .unwrap_or_else(|error| Err(EngineError::Internal(crate::panic_message(&*error))));
        #[cfg(target_arch = "wasm32")]
        let outcome = advance();
        let outcome = self.model.check_error().and(outcome);
        if outcome.is_err() {
            self.failed = true;
        }
        outcome
    }

    /// An estimate of the memory of this instance in bytes: the stepper and its vectors, the
    /// integrator memory with the objects of SUNDIALS (complete after the first advance, see
    /// [`Integrator::memory_bytes`]), and the model object. The description, which the
    /// steppers of one model can share, the settings and the changes it was created with, which
    /// a stepper shares with its copies, and the code of the model are not counted. For the cell
    /// model of the tests (7 states) it is within 1% of the resident memory of 10000 steppers.
    pub fn memory_bytes(&self) -> usize {
        let f = std::mem::size_of::<f64>();
        let mut bytes = std::mem::size_of::<Self>()
            + std::mem::size_of_val(&*self.model)
            + (self.p.capacity()
                + self.y.capacity()
                + self.work.capacity()
                + self.jac_values.capacity()
                + self.selections.capacity())
                * f
            + self.events.memory_bytes()
            + self.segments.memory_bytes()
            + self.difference.as_ref().map_or(0, Difference::memory_bytes);
        bytes += match &self.solver {
            Solver::None => 0,
            Solver::Ode(cvode) => cvode.memory_bytes(),
            Solver::Dae(ida, projections) => {
                ida.memory_bytes()
                    + std::mem::size_of::<Projections>()
                    + [&projections.projection, &projections.interpolation]
                        .into_iter()
                        .flatten()
                        .map(ConstraintWorkspace::memory_bytes)
                        .sum::<usize>()
            }
        };
        bytes
    }

    /// The advance of [`Stepper::advance`] after its checks.
    fn integrate(&mut self, y: &[f64], t0: f64, t1: f64) -> Result<StepStats, EngineError> {
        let n = self.desc.states.len();
        self.work.clear();
        self.work.extend_from_slice(y);
        self.work.resize(n_integrated(&self.desc), 0.0);
        let parts = Parts {
            model: &*self.model,
            desc: &self.desc,
            settings: &self.settings,
            p: &mut self.p,
            work: &mut self.work,
            jac_values: &mut self.jac_values,
            difference: &mut self.difference,
            events: &mut self.events,
            segments: &mut self.segments,
            selections: &mut self.selections,
            changes: &self.changes,
            limits: self.limits,
            seed: self.seed,
        };
        let stats = match &mut self.solver {
            Solver::None => parts.advance::<false>(None, None, t0, t1)?,
            Solver::Ode(cvode) => parts.advance(Some(cvode), None, t0, t1)?,
            Solver::Dae(ida, projections) => parts.advance(Some(ida), Some(projections), t0, t1)?,
        };
        self.y.copy_from_slice(&self.work[..n]);
        self.t = t1;
        Ok(stats)
    }
}

/// What an advance borrows of its stepper besides the integrator.
struct Parts<'a> {
    model: &'a dyn ModelFns,
    desc: &'a ModelDescription,
    settings: &'a IntegratorSettings,
    p: &'a mut Vec<f64>,
    work: &'a mut Vec<f64>,
    jac_values: &'a mut Vec<f64>,
    difference: &'a mut Option<Difference>,
    events: &'a mut events::Scratch,
    segments: &'a mut segments::Scratch,
    selections: &'a mut Vec<f64>,
    changes: &'a Changes,
    limits: EventLimits,
    seed: u64,
}

impl Parts<'_> {
    /// Integrates `work` from `t0` to `t1` as `run_model` integrates a run without a steady
    /// state and without output: the problem of the run, the projection of the start of a
    /// model of algebraic rules, and the integration with or without events.
    fn advance<const DAE: bool>(
        self,
        mut cvode: Option<&mut Integrator<DAE>>,
        projections: Option<&mut Box<Projections>>,
        t0: f64,
        t1: f64,
    ) -> Result<StepStats, EngineError> {
        let Parts {
            model,
            desc,
            settings,
            p,
            work,
            jac_values,
            difference,
            events,
            segments,
            selections,
            changes,
            limits,
            seed,
        } = self;
        let with_events = !desc.events.is_empty() || desc.n_roots > 0;
        let (pattern, difference, analytic) = match cvode.as_deref() {
            Some(cvode) => jacobian_of(desc, &cvode.config(), settings, false, difference),
            None => (None, None, false),
        };
        if let Some(cvode) = cvode.as_deref_mut() {
            // the counters of the memory start with this advance
            cvode.begin();
        }
        jac_values.resize(pattern.map_or(0, |pattern| pattern.row_idx.len()), 0.0);
        let mut projections = projections.map(|projections| &mut **projections);
        let interpolation = match projections.as_deref_mut() {
            Some(projections) if DAE && desc.n_discontinuity_roots > 0 => Some(Box::new(
                Constraints::cached(model, desc, settings, projections.interpolation.take())?,
            )),
            _ => None,
        };
        let mut problem = Problem {
            interpolation,
            pattern,
            analytic,
            difference,
            ..Problem::new(
                model,
                desc,
                work.len(),
                std::mem::take(p),
                std::mem::take(jac_values),
            )
        };
        let mut constraints = match projections.as_deref_mut() {
            Some(projections) if DAE => Some(Box::new(Constraints::cached(
                model,
                desc,
                settings,
                projections.projection.take(),
            )?)),
            _ => None,
        };
        // the state is the only output: a recorder of no columns (which reads no selection of
        // the model), of one row at the end
        let mut recorder = Recorder::with_scratch(model, &[], &[], selections, usize::MAX, 0)?;
        let end = [t1];
        let output = SegmentOutput::Times(&end);
        let (outcome, counts) = match cvode {
            Some(cvode) if with_events => {
                let mut events = Events::<DAE>::resume(model, desc, seed, t0, t1, limits, events);
                events.constraints = constraints.take();
                let mut integrate = || {
                    if DAE && let Some(projection) = &mut events.constraints {
                        projection.project(t0, work, &problem.p)?;
                    }
                    // a guard of the advance alone, as before the guard of a request could
                    // be carried across requests
                    let mut guard = crate::roots::RootGuard::new(
                        t0,
                        settings,
                        true,
                        cvode.steps(),
                        crate::events::END_RTOL * crate::events::time_scale(t0, t1),
                    );
                    segments::integrate_events(
                        cvode,
                        &mut problem,
                        settings,
                        t0,
                        work,
                        t1,
                        output,
                        &mut recorder,
                        &mut events,
                        changes,
                        segments,
                        false,
                        &mut guard,
                    )
                };
                let outcome = integrate();
                constraints = events.constraints.take();
                (outcome, Some(cvode.counts()))
            }
            mut cvode => {
                let mut integrate = || {
                    if DAE && let Some(projection) = &mut constraints {
                        projection.project(t0, work, &problem.p)?;
                    }
                    segments::integrate(
                        cvode.as_deref_mut(),
                        &mut problem,
                        settings,
                        t0,
                        work,
                        t1,
                        output,
                        &mut recorder,
                        changes,
                        constraints.as_deref_mut(),
                    )
                };
                let outcome = integrate();
                (outcome, cvode.as_deref().map(Integrator::counts))
            }
        };
        drop(recorder);
        if let Some(projections) = projections {
            projections.projection = constraints.map(|projection| (*projection).into_workspace());
            projections.interpolation = problem
                .interpolation
                .take()
                .map(|projection| (*projection).into_workspace());
        }
        *p = problem.p;
        *jac_values = problem.jac_values;
        outcome?;
        let Some(counts) = counts else {
            return Ok(StepStats::default());
        };
        Ok(StepStats {
            steps: counts.steps,
            rejected: counts.error_test_failures + counts.nonlinear_convergence_failures,
        })
    }
}
