//! The contracts of sbmlsim-core: `model/2`, `simulation/1` and `kernel/2`.
//!
//! A compiled model is a WebAssembly module which imports its linear memory and exports the
//! functions below. Every pointer is an `i32` offset into the imported memory and every value
//! is an `f64`, unless stated otherwise. `p` is the vector of the parameters (including the
//! compartments and species references), followed by the [`ModelDescription::n_constants`]
//! constants of the model, `y` the vector of the states, `t` the time. The final
//! [`ModelDescription::n_algebraic`] entries of `y` are algebraic unknowns. The field is
//! omitted for ODEs and defaults to zero when reading an existing `model/2` description.
//!
//! The constants are the values of the subexpressions of the math which depend on nothing but
//! the parameters which no assignment rule assigns (directly or through the assignment rules
//! of such parameters alone): `pow(BW, 0.75)` of a parameter `BW`, say. `model_init` and
//! `model_assign` compute them into `p` behind the parameters; the other functions read them
//! there instead of computing them in every call, with the bits of the computation. The engine
//! calls `model_assign` after every change of a parameter (by a change of the request or an
//! event), so the constants are those of the current parameters whenever a function reads
//! them.
//!
//! - `model_defaults(p, y)` writes the SBML values of the parameters and states.
//! - `model_init(t, p, y, fixed)` evaluates the initial assignments and the initial values of
//!   assignment rules in dependency order, then the constants; `fixed` is a byte per entity
//!   (parameters, then states), a fixed entity keeps its value.
//! - `model_rhs(t, y, p, out)` writes the differential rates `f` followed by the algebraic
//!   residuals `g`, one entry per state. Differential equations impose `y' = f` and
//!   algebraic rules impose `g = 0`.
//! - `model_jac(t, y, p, values)` writes the analytic Jacobian `d(f,g)/dy` in CSC order of
//!   the pattern. It traps for a model of a colored difference quotient. The solver supplies
//!   the derivative of the `-y′` term on differential rows of a DAE.
//! - `model_jac_p(j, t, y, p, values)` writes the column of the parameter `j` of the Jacobian
//!   `d(f,g)/dp`, the entries of that column of [`ModelDescription::jacobian_p`] in its order.
//!   A model carries it only where the description has that pattern, and only its columns which
//!   hold an entry are called (the others are nothing).
//! - `model_roots(t, y, p, g)` writes the [`ModelDescription::n_roots`] root functions of the
//!   triggers: one per comparison of each trigger (`a - b` of `a > b` and `a >= b`, `b - a` of
//!   `a < b` and `a <= b`, `a - b` of `a == b` and `a != b`, every adjacent pair of a chain) and
//!   one per number a trigger reads as a boolean, in the order of the events and, within a
//!   trigger, in the written order. The engine locates their zeros (in both directions) and then
//!   evaluates the triggers themselves with `model_trigger`. After them come the
//!   [`ModelDescription::n_discontinuity_roots`] root functions of the discontinuities of the
//!   math: one per branch (but the `otherwise`) of every `piecewise` of the assignment rules,
//!   the rates, algebraic residuals and the triggers, which changes its sign where the branch the `piecewise` selects
//!   changes (`a - b` of a condition `a > b`, `min` and `max` of the conditions of `and` and
//!   `or`, see `sbmlsim_ir::Model::discontinuity_roots`), without those which depend neither on
//!   the time nor on a state. At their zeros the engine starts the integrator again from the
//!   state there, as libroadrunner does at its piecewise triggers.
//! - `model_trigger(i, t, y, p) -> i32` is the trigger of event `i` (1 true, 0 false).
//! - `model_priority(i, t, y, p) -> f64` is the priority of event `i`, 0 for an event without
//!   one.
//! - `model_delay(i, t, y, p) -> f64` is the delay of event `i`, 0 for an event without one.
//! - `model_propensity(j, t, y, p) -> f64` is the kinetic law of the reaction `j` of
//!   [`Stochastic::reactions`], which a stochastic simulation evaluates after a firing for the
//!   reactions whose law reads a state the firing changed. A model carries it only with
//!   [`Stochastic::propensity`] (since 0.107.0); the engine evaluates the kinetic laws as
//!   selections without it.
//! - `model_event_values(i, t, y, p, out)` writes the values of the assignments of event `i`,
//!   [`EventInfo::n_assignments`] values in document order, each in the quantity its math gives
//!   (the concentration of a species of a concentration).
//! - `model_event_apply(i, t, values, y, p)` applies values of `model_event_values` of event `i`
//!   at the time `t`, as libroadrunner 2.11 does (and the expected results of the SBML Test
//!   Suite, case 01506): the targets in document order, the compartments last; a species of a
//!   concentration gets the amount `value * compartment` of its compartment at its turn (a
//!   compartment the event assigns is still the one before the event, one of an assignment rule
//!   follows the assignments before it), and every other species keeps its amount, also one
//!   which stores its concentration (the target of a rate rule) when its compartment changes
//!   (directly or through an assignment rule).
//! - `model_selections(t, y, p, mask, out)` writes the values of
//!   [`ModelDescription::selections`] whose byte of `mask` (one per selection, in its order) is
//!   not 0, each at its position in `out`; it may write others too (the compiler computes only
//!   the cheap ones, a load or two, without looking at the mask).
//! - A module carrying the version-one [`SELECTIONS_BATCH_SECTION`] may export
//!   [`SELECTIONS_BATCH`] for pure readout of consecutive snapshots. Each row has the
//!   same parameter vector and mask and produces the same selected bits as the scalar call.
//! - A module may export the compiled kernels of the sparse LU of the solver, all three or none:
//!   [`LU_REFACTOR`] and [`LU_SOLVE`] for the factorization of [`LU_FINGERPRINT`] (the
//!   refactorization and the solve of `sbmlsim-sparse-lu` as straight-line code, with the bits
//!   of its generic code). `engine.wasm` imports them; a host links stubs for a module without
//!   them, whose fingerprint 0 no factorization has.
//! - `model_assign(t, y, p)` writes the current values of the targets of assignment rules into
//!   `p` and `y`, then the constants into `p` (after a change or an event).
//! - `model_sizes(out)` writes the sizes of the model as seven `i32` (little endian) at `out`:
//!   the numbers of states, parameters, selections, entries of the Jacobian, root functions,
//!   constants and events. `model_event_sizes(out)` writes the number of assignments of every event, one `i32`
//!   per event. Together they are [`ModelSizes`], the length of every vector the engine lends to
//!   the model (`p`, `y`, `fixed`, `ydot`, the values of the Jacobian, `g`, the values of each
//!   event, the selections). The engine compares them with the description when it loads the
//!   model, so a `model.json` which does not belong to its `model.wasm` is an error and not a
//!   model which reads or writes past its vectors.
//!
//! Every function but `model_init`, `model_event_apply` and `model_assign` reads `p` and `y`
//! only, and every function computes the values of the assignment rules it reads itself, so it
//! does not depend on the values of the targets of the rules in `p` and `y`.
//!
//! `model/2` is `model/1` with the constants ([`ModelDescription::n_constants`], their word in
//! `model_sizes`, their computation by `model_init` and `model_assign`) and the `mask` of
//! `model_selections`, which make the right hand side and the output faster.
//!
//! `model/1` is the contract of sbmlsim-core 0.1.0; a model compiled for it is compiled again.
//!
//! Revisions of `model/1` before its release in 0.1.0: the field [`ModelDescription::n_roots`],
//! the exports `model_sizes` and `model_event_sizes` and the time of `model_event_apply` were
//! added with the events, the field
//! `stores_concentration` of [`EntityKind::Species`] with the changes, the field
//! [`ModelDescription::n_discontinuity_roots`] and the root functions of the discontinuities
//! after those of the triggers with the root finding of the conditions of `piecewise`, the
//! field [`ModelDescription::compiler`] (the compiler and its version) before the contracts
//! were frozen (no version change, nothing was released).
//!
//! Revisions of `simulation/1` before its first release: the `seed` of a request is 1 when it
//! is absent ([`DEFAULT_SEED`]), set before the contracts were frozen (no version change).
//! Additions of `simulation/1` since its release, which a request of a release before reads
//! as it did: the `increments` of a [`Change`] (0.6.0), absent and empty by default, which an
//! engine before 0.6.0 refuses as an unknown field, and the `sensitivities` of a
//! [`SimulationRequest`] (0.12.0) with the `sensitivities` of a [`SimulationResult`], both
//! absent by default, which an engine before 0.12.0 refuses the same way.
//!
//! The `seed` of `simulation/1` is optional, changed in place after 0.77.0: absent is none,
//! not the seed 1. A model without draws of distrib orders its events as the seed 1 without
//! one ([`DEFAULT_SEED`]), so its results keep their bits; a model with draws refuses a request
//! without a seed (see [`draws`]: the draws, the child seeds of a request which fans out into
//! many simulations, the refusals).
//!
//! Additions of `model/2` since its release, which a description of a release before reads as
//! it did: the [`ModelDescription::time_unit`], the [`ModelDescription::initial_assignments`],
//! [`ModelDescription::time_dependent`] and [`ModelDescription::unit_definitions`] (0.45.0),
//! absent by default, which the planner of a scan (`sbmlsim-scan`) reads to plan the requests
//! of a model from its description alone, and which a reader before 0.45.0 refuses as unknown
//! fields. Since 0.45.0 the [`ModelDescription::units`] are the units sbmlsim names, not the
//! factor expressions of the compiler.
//! The [`ModelDescription::time_roots`] (0.78.0), absent and empty by default, which a reader
//! before 0.78.0 refuses as an unknown field: a description without them has every root
//! function located by CVODE, as before.
//!
//! The [`ModelDescription::draws`] of `model/2`, changed in place after 0.77.0: the ids of the
//! draws of distrib of the model, absent when there is none, which tells a host that the model
//! needs a seed; a reader before refuses it as an unknown field.
//!
//! A batched kernel (`kernel/2`, [`KERNEL_CONTRACT`]) is a model of ordinary differential
//! equations together with the Rosenbrock integrator RODAS4 of the QFunction target of the C
//! target (`sbmlsim-c`) in one WebAssembly module, which advances any number of points (the
//! cells of a tissue) per call. Its description is a [`KernelDescription`] (`kernel.json`). It
//! imports the memory of its caller as `env.memory` and the functions of mathlib it calls as
//! `math.*`, as `model.wasm` does, and has no data segment and no global and never grows the
//! memory: every array is the caller's, an `i32` byte offset into the memory which is a multiple
//! of 8, with the values of the points one point after the other (`[point][size]`). The kernel
//! reads the offsets unsigned, so the arrays may lie anywhere in a memory of up to 4 GiB (an
//! offset at or above 2 GiB is a negative `i32`); the import of the memory has no maximum.
//!
//! - `sbmlsim_kernel_init(n, parameters, state) -> i32` initializes `n` points at the time 0.
//!   The parameters ([`KernelDescription::parameter_ids`]) are read and written: a parameter
//!   which is NaN is not given and takes its SBML value and, where the model has one, its initial
//!   assignment or the initial value of its assignment rule; every other parameter is fixed, as
//!   the pre-initialization values of a simulation are. The states
//!   ([`KernelDescription::state_ids`]) are written: their SBML values and initial assignments,
//!   none fixed. The parameters of an initialized engine give its states; NaN but for the
//!   parameters a caller changes gives also its parameters. It gives 0, and -1 (changing
//!   nothing) for a negative `n`, a pointer which is not a multiple of 8 or an array past the end
//!   of the memory.
//!
//!   A change of a state (such as `[S_ext]`) is not an argument of `init`: the caller writes the
//!   state after `init` (as an amount where the state is one, converted with its compartment),
//!   and the initial assignments which read that state are not evaluated again. A parameter which
//!   is the target of an assignment rule and is given finite keeps its value in `parameters`, but
//!   the right hand side computes the rule, so that value does not change the integration.
//! - `sbmlsim_kernel_advance(n, state, parameters, control, counts, context, scratch) -> i32`
//!   advances `n` points by step attempts of RODAS4 with the step control of the QFunction:
//!   `control` holds [`KernelDescription::control`] values per point (`t`, `h`, `done`,
//!   `failed`), `counts` [`KernelDescription::counts`] (the accepted steps and the rejected step
//!   attempts, cumulative), `context` the five `f64` of the context of the QFunction (`t1`,
//!   `rtol`, `atol`, `h_min`, `attempts`) and `scratch` [`KernelDescription::scratch_per_point`]
//!   `f64` per point, the work of the integrator, which the kernel overwrites. A point which is
//!   neither done nor failed gets step attempts until it is done or failed, at most `attempts`,
//!   and the others stay as they are, so the steps of a point depend on nothing but the point
//!   (not on the other points or how many a call gets). The states, the controls and the counts
//!   are updated in place. It gives the number of failed points, and -1 (changing nothing) for a
//!   negative `n`, a pointer which is not a multiple of 8, an array past the end of the memory,
//!   or a context whose `t1` is not finite, whose tolerances or `h_min` are not finite and
//!   positive, or whose `attempts` is not a whole number of at least 1. The targets of the
//!   assignment rules in `parameters` stay as they are: the right hand side computes the rules
//!   it reads itself.
//! - `sbmlsim_kernel_assign(n, state, parameters, control) -> i32` evaluates every assignment
//!   rule of each of `n` points, in their order of dependency, at the time of the point (its
//!   `t`, the first value of its control) and its states, and writes the value of each target
//!   into its slot in `parameters` (those of [`KernelDescription::assigned_ids`]), as `model_assign`
//!   of `model.wasm` writes them after a change: the values an output of a rule target has at
//!   that time. The other parameters, the states and the controls are only read. The targets of
//!   assignment rules are parameters of the model representation (a state is integrated, never
//!   assigned by a rule), so `assign` writes no state. It gives 0, and -1 (changing nothing) for
//!   a negative `n`, a pointer which is not a multiple of 8 or an array past the end of the
//!   memory.
//!
//! A kernel may drive species (`kernel/2`, the [`ModelDescription::driven`] of its
//! [`KernelDescription::model`], the compiler's `KernelOptions::driven`, see `sbmlsim_ir::driven`): a driven species `X` left the states and
//! follows the path `X__value + X__slope * (t - driven__t_ref)` of three parameters wherever the
//! math reads it, with the accumulator state `X__exchange`, the amount the model gave to `X`
//! (negative where it took it). The drive goes through the parameters, so the arrays and the
//! exports are those of an undriven kernel: the caller writes the path of each point into its
//! parameters (at the indices `value`, `slope` of [`DrivenSpecies`] and
//! [`ModelDescription::t_ref`]) before an `advance`, and every call computes what the kernel
//! derives from the parameters (the constants behind them) from the parameters of the call,
//! point by point, so a path or any other parameter may change between the calls. The change of
//! an accumulator over an interval is the amount exchanged over it: a caller which wants the
//! amount of an interval writes 0 into it before. `init` gives `X__value` the initial value of
//! the species in the quantity of its path and `X__slope` and `driven__t_ref` 0 (each where it
//! is NaN), and the accumulator 0; `assign` evaluates the rules which read `X` at the path at
//! the time of the point. The revision of the contract: `kernel/1` (0.41.0 to 0.43.0) had no
//! driven species.
//!
//! The math of a kernel is the one of `model.wasm` (the programs of the optimizer, with mathlib)
//! and its integrator the one of `sbmlsim_rosenbrock.h`, so a point agrees with the QFunction
//! within the tolerances of the integration, not bitwise (the math functions of the C library
//! against those of mathlib). The kernel advances one point after the other (no SIMD).
//!
//! `engine.wasm` carries the custom section [`ENGINE_SECTION`] with the JSON
//! `{"memory_minimum_pages":n,"output_format":k}`: the minimum of the memory it imports and
//! [`ENGINE_OUTPUT_FORMAT`], the version of the layout of its output and its counters, which
//! the hosts check before they use it.

pub mod draws;
pub mod history;
mod host_derived;
mod host_observables;
mod request;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use host_derived::{HostDerive, HostDeriveError, HostDerivePoint, HostDerived};
pub use host_observables::{HostError, HostObservables, HostObserved, HostPoint};
pub use request::*;

/// The version of the description of a compiled model.
pub const MODEL_CONTRACT: &str = "model/2";
/// The version of the request and the result of a simulation.
pub const SIMULATION_CONTRACT: &str = "simulation/1";

/// The version of the description and the module of a batched kernel (see the crate
/// documentation).
pub const KERNEL_CONTRACT: &str = "kernel/2";
/// Export name of the initialization of the points of a batched kernel.
pub const KERNEL_INIT: &str = "sbmlsim_kernel_init";
/// Export name of the step attempts of the points of a batched kernel.
pub const KERNEL_ADVANCE: &str = "sbmlsim_kernel_advance";
/// Export name of the evaluation of the assignment rules of the points of a batched kernel.
pub const KERNEL_ASSIGN: &str = "sbmlsim_kernel_assign";

/// The custom section of `engine.wasm` with the minimum of the memory it imports and the
/// version of its output.
pub const ENGINE_SECTION: &str = "sbmlsim.engine";

/// Optional model.wasm section certifying that no root reads an algebraic unknown.
/// Version 1 contains a version byte (1) followed by the little-endian u32 count
/// of trailing algebraic states to which the proof applies.
pub const ROOTS_SECTION: &str = "sbmlsim.roots";

/// The version of the output of `engine.wasm`: the layout of `engine_output_ptr` (the length of
/// the JSON header, the header, the values and optional sensitivities) and of `engine_stats_ptr` (the words of
/// [`SimulationStats`]), as `crates/engine/src/exports.rs` documents them. A host refuses an
/// `engine.wasm` of another version.
pub const ENGINE_OUTPUT_FORMAT: u32 = 3;

/// Export name of `model_defaults`.
pub const DEFAULTS: &str = "model_defaults";
/// Export name of `model_init`.
pub const INIT: &str = "model_init";
/// Export name of `model_rhs`.
pub const RHS: &str = "model_rhs";
/// Export name of `model_jac`.
pub const JAC: &str = "model_jac";
/// Export name of `model_jac_p`, which a model carries only with
/// [`ModelDescription::jacobian_p`].
pub const JAC_P: &str = "model_jac_p";
/// Export name of `model_roots`.
pub const ROOTS: &str = "model_roots";
/// Export name of `model_trigger`.
pub const TRIGGER: &str = "model_trigger";
/// Export name of `model_priority`.
pub const PRIORITY: &str = "model_priority";
/// Export name of `model_delay`.
pub const DELAY: &str = "model_delay";
/// Export name of `model_propensity`, which a model carries only with
/// [`Stochastic::propensity`].
pub const PROPENSITY: &str = "model_propensity";
/// Export name of `model_event_values`.
pub const EVENT_VALUES: &str = "model_event_values";
/// Export name of `model_event_apply`.
pub const EVENT_APPLY: &str = "model_event_apply";
/// Export name of `model_selections`.
pub const SELECTIONS: &str = "model_selections";
/// Optional column evaluation over rows: (count, times, states, parameters, mask, out).
/// Times and row-major states are snapshots. Parameters and mask are shared; output
/// has one full selection vector per row, with the same masked semantics as `model_selections`.
pub const SELECTIONS_BATCH: &str = "model_selections_batch";
/// An opt-in to batched selection evaluation. One section with the byte 1 opts in;
/// other modules retain scalar callback ordering even if they export a namesake.
pub const SELECTIONS_BATCH_SECTION: &str = "sbmlsim.selections_batch";
/// Export name of `model_assign`.
pub const ASSIGN: &str = "model_assign";
/// Optional export: the fingerprint of the factorization of the compiled kernels of the
/// sparse LU of the module, `() -> i64`, see [`LU_REFACTOR`].
pub const LU_FINGERPRINT: &str = "model_lu_fingerprint";
/// Optional export: the compiled refactorization of the sparse LU of the solver for one pivot
/// sequence, `(v, rinv, lx, ux, diag, ox, tol, check) -> i32` (the pointers `i32`, `tol` an
/// `f64`), the function `RefactorFn` of `sbmlsim-sparse-lu` for the factorization of
/// [`LU_FINGERPRINT`]. A module exports the three functions of the kernel together or none; a
/// host links stubs for a module without them (`model_lu_fingerprint` 0, no kernel).
pub const LU_REFACTOR: &str = "model_lu_refactor";
/// Optional export: the compiled solve of the kernel of [`LU_REFACTOR`],
/// `(b, rinv, lx, ux, diag, ox)`, the function `SolveFn` of `sbmlsim-sparse-lu`.
pub const LU_SOLVE: &str = "model_lu_solve";
/// The number of states above which [`LinearSolver::Auto`]
/// takes the sparse direct solver (`sbmlsim-sparse-lu`), else the dense solver.
///
/// Measured with the analytic Jacobian natively and in Node (`sbmlsim-core bench` and
/// `js/bench.mjs`, the scaling models of `scripts/scaling_models.py` and the repressilator and
/// the demo model of `bench/sbmlsim.toml`, 9 rounds of 40 simulations): the sparse solver is as
/// fast as the dense solver at 5 to 6 states (0.96 to 1.04 of the dense time on both hosts)
/// and faster above, 0.91 to 0.96 of the dense time at 8 states, 0.82 to 0.92 at 11 to 12, 0.76
/// to 0.89 at 14 to 16; at 4 states the dense solver is 3 to 4 % faster. With KLU, the sparse
/// solver before, the crossover in wasmtime was at 11 to 12 states and the threshold 12.
///
/// The compilers write kernels of the sparse LU ([`LU_REFACTOR`]) for such models only.
pub const SPARSE_THRESHOLD: usize = 6;
/// Export name of `model_sizes`.
pub const SIZES: &str = "model_sizes";
/// Export name of `model_event_sizes`.
pub const EVENT_SIZES: &str = "model_event_sizes";

/// Maximum live prepared plans retained by one engine instance.
pub const MAX_PREPARED_REQUESTS: usize = 32;

/// The most steppers an instance of `engine.wasm` holds at once: about 19 kB each for a cell
/// model of 7 states, so the limit is far below the memory of an instance for a small model and
/// the memory of the instance, 4 GiB, the bound of a large one.
pub const MAX_STEPPERS: usize = 65536;

/// A contract version which is not the expected one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("contract mismatch: found {found}, expected {expected}")]
pub struct ContractError {
    /// The version found in the data.
    pub found: String,
    /// The version this build supports.
    pub expected: String,
}

/// Checks that a contract version is the expected one.
pub fn check_contract(found: &str, expected: &str) -> Result<(), ContractError> {
    if found == expected {
        Ok(())
    } else {
        Err(ContractError {
            found: found.to_string(),
            expected: expected.to_string(),
        })
    }
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// The description of a compiled model, next to its WebAssembly module.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelDescription {
    /// The contract, [`MODEL_CONTRACT`].
    pub contract: String,
    /// The compiler which compiled the model and its version, e.g. `sbmlsim-compiler 0.1.0`.
    pub compiler: String,
    /// The id of the model.
    pub id: String,
    /// The states, in the order of the state vector.
    pub states: Vec<Entity>,
    /// The number of trailing states determined by algebraic residuals.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub n_algebraic: u32,
    /// Number of historical query slots. The final constant slot holds the history header address.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub n_delays: u32,
    /// The largest age any history read of the model can reach, when every lag of a `delay` is a
    /// finite nonnegative constant. The engine keeps its dense history only this far back; without
    /// it (a lag which depends on the state or the time) the history keeps every accepted step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_delay: Option<f64>,
    /// The parameters, in the order of the parameter vector.
    pub parameters: Vec<Entity>,
    /// The values `model_selections` writes, in its order.
    pub selections: Vec<Selection>,
    /// The Jacobian of the model.
    pub jacobian: JacobianKind,
    /// The pattern of `model_jac_p`, the Jacobian of the right hand side in the parameters,
    /// which a model carries where every rate has a derivative in them and the function is
    /// within the limits; the engine takes a difference quotient of the right hand side
    /// without it. It is the `df/dp` of the forward sensitivities and of nothing else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jacobian_p: Option<ParameterPattern>,
    /// The events of the model.
    pub events: Vec<EventInfo>,
    /// The number of root functions `model_roots` writes.
    pub n_roots: u32,
    /// The number of root functions of the discontinuities of the math, the last ones of the
    /// `n_roots` (the ones before them are those of the triggers of the events).
    pub n_discontinuity_roots: u32,
    /// The root functions of the discontinuities of the math (their indices into the
    /// [`ModelDescription::n_roots`] of `model_roots`, ascending) which are affine functions of
    /// the time alone, `a·t + b` with `a` and `b` of the parameters which no rule assigns (a
    /// rule which reads the time or a state): one zero at most between two changes of the
    /// parameters, a jump of an input at a time. The engine locates their zeros itself from two
    /// values and integrates to them as stop times, where it starts the integration again as at
    /// a zero CVODE locates, and CVODE sees them as constants: a step of the integrator never
    /// crosses the jump, and the integration starts again at the exact time of it. The root
    /// functions of the triggers stay CVODE's, whose events execute after the step which
    /// reached them. Empty by default (and for a model with delays): every root function is one
    /// of CVODE.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub time_roots: Vec<u32>,
    /// The number of constants of the model, which `p` holds behind the parameters (see the
    /// crate documentation).
    pub n_constants: u32,
    /// The units sbmlsim gives the entities of the model (`UnitsInformation.from_sbml_doc` of
    /// sbmlsim, which the compiler ports): the key `time` (`second` for a model without a time
    /// unit), every compartment, species (`S` and `[S]`) and parameter (empty for an entity
    /// without units, the default units of the model name none), every reaction with a kinetic
    /// law (the unit libsbml derives for it, named by the first unit definition of the same
    /// unit) and every kinetic law with an id; a unit definition is written as pint reads it
    /// (`mmol/min`), else named by its id. Before 0.45.0 the factor expressions of the
    /// compiler (`0.001*mole*(60*second)**-1`) of the entities with units.
    pub units: BTreeMap<String, String>,
    /// The driven species, in the order they were given to the compiler; empty without.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub driven: Vec<DrivenSpecies>,
    /// The parameter of the reference time `driven__t_ref` of the paths of the driven species,
    /// with driven species.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t_ref: Option<u32>,
    /// The unit definitions [`ModelDescription::units`] name by their id (or `<id>_<n>`)
    /// because pint has no unit of them, a factor which is no prefix (`(133.322*newton)/m^2`),
    /// the name to its expression of pint, as sbmlsim defines them in its registry; empty by
    /// default. A registry reads the units of the model with them
    /// (`Registry::with_model_units` of `sbmlsim-units`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unit_definitions: BTreeMap<String, String>,
    /// The time unit of the model as sbmlsim names it, `units["time"]`; absent in a description
    /// before 0.45.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_unit: Option<String>,
    /// The ids of the parameters, compartments and species references whose value as loaded an
    /// initial assignment of the model computes, in the order of the states and then of the
    /// parameters; empty by default. Their value as loaded follows the values the assignment
    /// reads, so a pre-initialization of those values moves it, where the value of an entity
    /// without one (and without a rule) is the number its SBML states.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub initial_assignments: Vec<String>,
    /// Whether a math of the model reads the time or a delay, or an event of it has a delay;
    /// `false` by default. Such a model depends on the absolute time of its clock, so a steady
    /// state after the end of a simulation continues at the end of its timecourse (as
    /// libroadrunner does) and not at the time 0.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub time_dependent: bool,
    /// The compiler established that neither rates nor selections read time or history.
    /// Older and custom model descriptions carry no proof by default.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub autonomous: bool,
    /// The ids of the draws of distrib of the initial assignments of the model, in the order of
    /// their parameters (see [`draws`]); absent for a model without draws. The draw `<id>` is
    /// the parameter `distrib__u__<id>`, a uniform number of (0, 1) the engine sets from the
    /// seed of the request before the initialization, and the parameter `distrib__x__<id>`,
    /// its value, which an initial assignment computes from it. A request for a model with
    /// draws needs a seed ([`SimulationRequest::seed`]). The parameters of the draws are no
    /// selections, and no sensitivity or fitted parameter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub draws: Vec<String>,
    /// The reactions of the model as a stochastic simulation fires them ([`Stochastic`]);
    /// absent for a model without reactions and in a description before 0.107.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stochastic: Option<Stochastic>,
}

/// The reactions of a model for a stochastic simulation ([`Method::Gillespie`]): what the
/// firing of each reaction changes. The rates of the states of the model hold the reactions
/// summed, so a simulation which fires one reaction at a time reads them here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Stochastic {
    /// The reactions, in the order of the model.
    pub reactions: Vec<StochasticReaction>,
    /// The features of the model a stochastic simulation refuses, each as the text of its
    /// diagnostic; empty for a model it runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<String>,
    /// The events whose trigger reads the time (their indices, ascending); empty for a model
    /// without. Such a trigger compares the time with values which do not read it
    /// ([`Stochastic::time_roots`]); every other one is in `refused`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timed_events: Vec<u32>,
    /// The root functions of the triggers which compare the time with a value. Between two
    /// firings the state is constant, so the trigger of an event of `timed_events` changes
    /// only at these values, which are stops of the simulation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub time_roots: Vec<StochasticTimeRoot>,
    /// Whether the model has `model_propensity`, the kinetic law of one reaction. With it a
    /// simulation evaluates after a firing only the kinetic laws which read a state the
    /// firing changed ([`StochasticReaction::reads`]); without it, it evaluates them all as
    /// selections.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub propensity: bool,
}

/// A root function of a trigger which is `time - c` or `c - time`, with a value `c` which does
/// not read the time: the comparison of the trigger changes at the time `c`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StochasticTimeRoot {
    /// The index of the root function among the [`ModelDescription::n_roots`] of
    /// `model_roots`.
    pub root: u32,
    /// Whether the root function is `c - time`; it is `time - c` without.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub negated: bool,
    /// Whether `c` reads a state, so that a firing may move it.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub state: bool,
}

/// A reaction of a stochastic simulation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StochasticReaction {
    /// The id of the reaction, the id of the selection of its rate, which is its propensity.
    pub id: String,
    /// Whether the reaction is reversible: its kinetic law is a net rate, which may become
    /// negative.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub reversible: bool,
    /// The states the kinetic law reads, directly or through assignment rules, in the order
    /// of the state vector: a firing which changes none of them leaves the propensity as it
    /// is. Read only with [`Stochastic::propensity`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<String>,
    /// The states a firing changes, each once, in the order of the state vector.
    pub changes: Vec<StochasticChange>,
}

/// The change of a state by one firing of a reaction: the sum of its terms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StochasticChange {
    /// The id of the state.
    pub state: String,
    /// The terms, one per species reference of the reaction to the species.
    pub terms: Vec<StochasticTerm>,
}

/// A term of the change of a state: `factor * stoichiometry * conversion`, the parameters
/// read when the simulation starts and after every change of the request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StochasticTerm {
    /// The signed constant: the stoichiometry of a product, minus the one of a reactant; `1`
    /// or `-1` with a `stoichiometry` parameter.
    pub factor: f64,
    /// The id of the parameter of the stoichiometry, a species reference with an id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stoichiometry: Option<String>,
    /// The id of the parameter of the conversion factor of the species.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversion: Option<String>,
}

/// A driven species: a species which left the state vector and follows the prescribed path
/// `value + slope * (t - t_ref)` of three parameters, wherever the math reads it, with an
/// accumulator state which integrates the amount rate the reactions give it (stoichiometry
/// times rate times conversion factor). Over an interval the change of the accumulator is the
/// amount the model gave to the species (positive) or took from it (negative).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrivenSpecies {
    /// The SBML id of the species.
    pub id: String,
    /// The parameter `X__value` of the species `X`, the value of the path at `t_ref`.
    pub value: u32,
    /// The parameter `X__slope`, the slope of the path.
    pub slope: u32,
    /// The state `X__exchange`, the accumulator (an amount).
    pub exchange: u32,
    /// Whether the path is an amount (a species with `hasOnlySubstanceUnits`), else it is a
    /// concentration in the compartment of the species.
    pub amount: bool,
}

/// The description of a batched kernel (`kernel/2`, see the crate documentation), next to its
/// WebAssembly module (`kernel.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KernelDescription {
    /// The contract, [`KERNEL_CONTRACT`].
    pub version: String,
    /// The states of a point, in their order in the array `state`.
    pub state_ids: Vec<String>,
    /// The parameters of a point, in their order in the array `parameters` (without the
    /// constants behind them, which the kernel computes).
    pub parameter_ids: Vec<String>,
    /// The parameters which `sbmlsim_kernel_assign` writes, the targets of the assignment rules,
    /// in the order of dependency in which it evaluates them (each one of
    /// [`KernelDescription::parameter_ids`]).
    pub assigned_ids: Vec<String>,
    /// The values of the control of a point: `t`, `h`, `done`, `failed` (4).
    pub control: u32,
    /// The values of the counts of a point: the accepted steps and the rejected step attempts
    /// (2).
    pub counts: u32,
    /// The `f64` of the scratch of a point.
    pub scratch_per_point: u32,
    /// The description of the model, the one of the C target. Its driven species
    /// ([`ModelDescription::driven`]) and reference time ([`ModelDescription::t_ref`]) are those
    /// of the kernel: their indices are those of [`KernelDescription::parameter_ids`] (`value`,
    /// `slope`, `t_ref`) and [`KernelDescription::state_ids`] (`exchange`).
    pub model: ModelDescription,
}

/// The sizes of a model, which `model_sizes` and `model_event_sizes` write and the
/// description gives: the length of every vector the engine lends to the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSizes {
    /// The number of states.
    pub states: u32,
    /// The number of parameters.
    pub parameters: u32,
    /// The number of selections.
    pub selections: u32,
    /// The number of entries of the pattern of the Jacobian.
    pub jacobian_entries: u32,
    /// The number of root functions.
    pub roots: u32,
    /// The number of constants (behind the parameters in `p`).
    pub constants: u32,
    /// The number of events.
    pub events: u32,
    /// The number of assignments of every event, one per event (of a model whose number of
    /// events is not the one of its description, the engine does not read them: empty).
    pub assignments: Vec<u32>,
}

impl ModelSizes {
    /// The number of `i32` values `model_sizes` writes.
    pub const WORDS: usize = 7;

    /// The sizes a description gives.
    pub fn of(desc: &ModelDescription) -> ModelSizes {
        let pattern = desc.jacobian.pattern();
        ModelSizes {
            states: desc.states.len() as u32,
            parameters: desc.parameters.len() as u32,
            selections: desc.selections.len() as u32,
            jacobian_entries: pattern.row_idx.len() as u32,
            roots: desc.n_roots,
            constants: desc.n_constants,
            events: desc.events.len() as u32,
            assignments: desc.events.iter().map(|e| e.n_assignments).collect(),
        }
    }

    /// The words of `model_sizes`: the states, parameters, selections, entries of the Jacobian,
    /// root functions, constants and events.
    pub fn words(&self) -> [u32; Self::WORDS] {
        [
            self.states,
            self.parameters,
            self.selections,
            self.jacobian_entries,
            self.roots,
            self.constants,
            self.events,
        ]
    }

    /// The sizes of the words of `model_sizes` and the numbers of assignments of
    /// `model_event_sizes` (as many as the last word says, or none when they were not read).
    pub fn from_words(words: [u32; Self::WORDS], assignments: Vec<u32>) -> ModelSizes {
        let [
            states,
            parameters,
            selections,
            jacobian_entries,
            roots,
            constants,
            events,
        ] = words;
        ModelSizes {
            states,
            parameters,
            selections,
            jacobian_entries,
            roots,
            constants,
            events,
            assignments,
        }
    }
}

impl std::fmt::Display for ModelSizes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} states, {} parameters, {} selections, {} entries of the Jacobian, {} root \
             functions, {} constants, {} events of {:?} assignments",
            self.states,
            self.parameters,
            self.selections,
            self.jacobian_entries,
            self.roots,
            self.constants,
            self.events,
            self.assignments
        )
    }
}

/// A state or a parameter of a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    /// The SBML id.
    pub id: String,
    /// What the entity is.
    pub kind: EntityKind,
    /// The initial value before DAE consistency initialization. JSON represents NaN and the infinities by
    /// the strings `"NaN"`, `"inf"` and `"-inf"` (as the CSV of the command line writes them).
    #[serde(with = "nonfinite")]
    pub initial: f64,
    /// Whether a change may set it.
    pub settable: bool,
}

/// A number which may be NaN or infinite, as JSON: a finite number is a number, NaN and the
/// infinities are the strings `"NaN"`, `"inf"` and `"-inf"` (`serde_json` would write `null`,
/// which reads back as no number).
pub(crate) mod nonfinite {
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(x: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        match *x {
            x if x.is_finite() => serializer.serialize_f64(x),
            x if x.is_nan() => serializer.serialize_str("NaN"),
            x if x > 0.0 => serializer.serialize_str("inf"),
            _ => serializer.serialize_str("-inf"),
        }
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Number {
        Finite(f64),
        Text(String),
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        let text = match Number::deserialize(deserializer)? {
            Number::Finite(x) => return Ok(x),
            Number::Text(text) => text,
        };
        match text.as_str() {
            "NaN" => Ok(f64::NAN),
            "inf" => Ok(f64::INFINITY),
            "-inf" => Ok(f64::NEG_INFINITY),
            other => Err(D::Error::custom(format!(
                "{other:?} is no number (a number, \"NaN\", \"inf\" or \"-inf\")"
            ))),
        }
    }
}

/// The kind of an [`Entity`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    /// A species.
    Species {
        /// The compartment of the species.
        compartment: String,
        /// The `hasOnlySubstanceUnits` attribute.
        has_only_substance_units: bool,
        /// Whether the entity stores the concentration of the species (a species of a
        /// concentration which is the target of a rule), else its amount.
        stores_concentration: bool,
    },
    /// A compartment.
    Compartment,
    /// A parameter.
    Parameter,
    /// A species reference.
    SpeciesReference,
}

/// A value `model_selections` writes at `index`; `[S]` is the id of a concentration selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    /// The id of the selection.
    pub id: String,
    /// The position in the output of `model_selections`.
    pub index: u32,
}

/// A sparsity pattern in compressed sparse column form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SparsityPattern {
    /// The dimension of the square matrix.
    pub n: u32,
    /// The start of every column in `row_idx`, `n + 1` entries.
    pub col_ptr: Vec<u32>,
    /// The row of every entry.
    pub row_idx: Vec<u32>,
}

/// The sparsity pattern of the Jacobian of the right hand side in the parameters of a model
/// (`model_jac_p`), in compressed sparse column form: one column per parameter of the model,
/// the rows of a column the rates which depend on it.
///
/// The matrix is `states x parameters` and not square, so it is no [`SparsityPattern`]. A
/// parameter which is the target of an assignment rule has no column of its own (the rule is
/// evaluated at every step, and what it reads carries its chain), and neither has one no rate
/// depends on: both are empty columns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParameterPattern {
    /// The rows of the matrix, the states of the model.
    pub rows: u32,
    /// The start of every column in `row_idx`, one per parameter and one more.
    pub col_ptr: Vec<u32>,
    /// The row of every entry.
    pub row_idx: Vec<u32>,
}

impl ParameterPattern {
    /// The number of entries.
    pub fn nnz(&self) -> usize {
        self.row_idx.len()
    }

    /// The number of columns, the parameters of the model.
    pub fn columns(&self) -> usize {
        self.col_ptr.len().saturating_sub(1)
    }

    /// The rows of the entries of the column `j`.
    ///
    /// # Panics
    ///
    /// For a column out of range or a pattern which is not a CSC pattern.
    pub fn rows(&self, j: usize) -> &[u32] {
        &self.row_idx[self.col_ptr[j] as usize..self.col_ptr[j + 1] as usize]
    }

    /// Whether the pattern is a CSC pattern of `rows` states and `columns` parameters: the
    /// column pointers from 0, not decreasing, to the number of entries, and every row below
    /// `rows`.
    pub fn is_csc_of(&self, rows: usize, columns: usize) -> bool {
        self.rows as usize == rows
            && self.col_ptr.len() == columns + 1
            && self.col_ptr[0] == 0
            && self.col_ptr.windows(2).all(|w| w[0] <= w[1])
            && self.col_ptr[columns] as usize == self.row_idx.len()
            && self.row_idx.iter().all(|&row| (row as usize) < rows)
            && (0..columns).all(|j| self.rows(j).windows(2).all(|w| w[0] < w[1]))
    }
}

impl SparsityPattern {
    /// The number of entries.
    pub fn nnz(&self) -> usize {
        self.row_idx.len()
    }

    /// The rows of the entries of column `j`.
    ///
    /// # Panics
    ///
    /// For a column out of range or a pattern which is not a CSC pattern.
    pub fn rows(&self, j: usize) -> &[u32] {
        &self.row_idx[self.col_ptr[j] as usize..self.col_ptr[j + 1] as usize]
    }

    /// Whether the pattern is a CSC pattern of `n` states: `n + 1` column pointers from 0, not
    /// decreasing, to the number of entries, and every row below `n`.
    pub fn is_csc_of(&self, n: usize) -> bool {
        self.n as usize == n
            && self.col_ptr.len() == n + 1
            && self.col_ptr[0] == 0
            && self.col_ptr.windows(2).all(|w| w[0] <= w[1])
            && self.col_ptr[n] as usize == self.row_idx.len()
            && self.row_idx.iter().all(|i| (*i as usize) < n)
    }

    /// The greedy coloring of the columns of a CSC pattern, as `JacobianSparsity` of the
    /// sparse difference quotient prototype of libroadrunner (`roadrunner-sparsedq`): a
    /// distance-1 coloring of the column intersection graph, the columns with the most entries
    /// first (ties by column), each the smallest color no column with which it shares a row
    /// has. Two columns of a color share no row, so one evaluation of the right hand side with
    /// the increments of every column of a color gives the differences of all of them.
    ///
    /// # Panics
    ///
    /// For a pattern which is not a CSC pattern ([`SparsityPattern::is_csc_of`]).
    pub fn greedy_colors(&self) -> Vec<u32> {
        let n = self.n as usize;
        // the columns of every row (the transposed pattern)
        let mut row_ptr = vec![0usize; n + 1];
        for &i in &self.row_idx {
            row_ptr[i as usize + 1] += 1;
        }
        for i in 0..n {
            row_ptr[i + 1] += row_ptr[i];
        }
        let mut next = row_ptr.clone();
        let mut columns = vec![0usize; self.row_idx.len()];
        for j in 0..n {
            for &i in self.rows(j) {
                columns[next[i as usize]] = j;
                next[i as usize] += 1;
            }
        }
        let mut order: Vec<usize> = (0..n).collect();
        // a stable sort: columns of as many entries keep their order
        order.sort_by_key(|&j| std::cmp::Reverse(self.rows(j).len()));
        const NONE: u32 = u32::MAX;
        let mut colors = vec![NONE; n];
        // `forbidden[c] == j`: a column which shares a row with `j` has the color `c`
        let mut forbidden = vec![usize::MAX; n + 1];
        for &j in &order {
            for &i in self.rows(j) {
                let i = i as usize;
                for &other in &columns[row_ptr[i]..row_ptr[i + 1]] {
                    if colors[other] != NONE {
                        forbidden[colors[other] as usize] = j;
                    }
                }
            }
            let mut c = 0;
            while forbidden[c] == j {
                c += 1;
            }
            colors[j] = c as u32;
        }
        colors
    }

    /// Checks a coloring of the columns of a CSC pattern: a color below `n` for every column,
    /// and no two columns of a color share a row. The error names the first conflict.
    ///
    /// # Panics
    ///
    /// For a pattern which is not a CSC pattern ([`SparsityPattern::is_csc_of`]).
    pub fn check_colors(&self, colors: &[u32]) -> Result<(), String> {
        let n = self.n as usize;
        if colors.len() != n {
            return Err(format!("{} colors for {n} columns", colors.len()));
        }
        if let Some(j) = colors.iter().position(|c| *c as usize >= n.max(1)) {
            return Err(format!(
                "column {j} has the color {}, at least the number of columns {n}",
                colors[j]
            ));
        }
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&j| colors[j]);
        // the color of the last column which has an entry in the row, by row
        let mut owner: Vec<Option<(u32, usize)>> = vec![None; n];
        for j in order {
            let c = colors[j];
            for &i in self.rows(j) {
                if let Some((owner_color, other)) = owner[i as usize]
                    && owner_color == c
                {
                    return Err(format!(
                        "the columns {other} and {j} of the color {c} share the row {i}"
                    ));
                }
                owner[i as usize] = Some((c, j));
            }
        }
        Ok(())
    }
}

/// How the Jacobian is provided.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JacobianKind {
    /// `model_jac` computes it on the pattern, in its CSC order. A call whose entries are not
    /// all finite (an infinite derivative at a finite state, e.g. of `sqrt(x)` at `x = 0`) is
    /// computed by the engine with the sparse difference quotient over the greedy coloring of
    /// the pattern ([`SparsityPattern::greedy_colors`]) instead.
    Analytic(SparsityPattern),
    /// Difference quotients over the colors of the columns of the pattern; `model_jac` traps.
    ColoredDifference {
        /// The pattern.
        pattern: SparsityPattern,
        /// The color of every column ([`SparsityPattern::greedy_colors`]).
        colors: Vec<u32>,
        /// Why the model has no analytic Jacobian, naming the operator and the element.
        reason: String,
    },
}

impl JacobianKind {
    /// The pattern.
    pub fn pattern(&self) -> &SparsityPattern {
        match self {
            JacobianKind::Analytic(pattern) => pattern,
            JacobianKind::ColoredDifference { pattern, .. } => pattern,
        }
    }
}

/// What the engine needs to know of an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventInfo {
    /// The id of the event, empty for an event without one.
    pub id: String,
    /// Whether the event has a delay.
    pub has_delay: bool,
    /// Whether the event has a priority.
    pub has_priority: bool,
    /// Whether the trigger is persistent.
    pub persistent: bool,
    /// The initial value of the trigger.
    pub initial_value: bool,
    /// Whether the assignments use the values at the time of the trigger.
    pub use_values_from_trigger_time: bool,
    /// The number of assignments.
    pub n_assignments: u32,
    /// The ids of the draws of distrib of the assignments ([`draws`]), in the order of their
    /// sites; absent for an event without draws. The draw `<id>` is the parameter
    /// `distrib__u__<id>`: before the engine evaluates the values of the assignments of the
    /// event (`model_event_values`) it sets each to the next uniform number of (0, 1) of the
    /// stream [`draws::draw_stream`] of the seed of the simulation and the id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub draws: Vec<String>,
}

/// The error of a simulation.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EngineError {
    /// The request or the description is invalid.
    #[error("invalid request: {0}")]
    Request(String),
    /// CVODE failed: its return flag, the time it reached and the message of its last error.
    #[error("integration failed at t = {time} (flag {flag}): {message}")]
    Integration {
        /// The return flag of CVODE.
        flag: i32,
        /// The time CVODE reached.
        time: f64,
        /// The message of the last error SUNDIALS reported.
        message: String,
    },
    /// The engine does not simulate this yet.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// The engine failed in itself: a panic of `engine.wasm`, a trap of its instance (also one
    /// of the model it calls) or a failure of the host around it. The host does not use such an
    /// instance again. Native callback failures are contained and reported here too.
    #[error("internal error of the engine: {0}")]
    Internal(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_carries_forms() {
        let json = r#"{"time":1.0,"values":[],"forms":[{"target":"S","constant":2.0,"terms":[["S",-0.5]]}]}"#;
        let change: Change = serde_json::from_str(json).unwrap();
        assert_eq!(change.forms.len(), 1);
        assert_eq!(change.forms[0].target, "S");
        assert_eq!(change.forms[0].constant, 2.0);
        assert_eq!(change.forms[0].terms, vec![("S".to_string(), -0.5)]);
        // the forms survive a round trip in the shape they were written in
        assert_eq!(serde_json::to_string(&change).unwrap(), json);
        // a change without forms reads as before and writes no key, an unknown field is refused
        let plain: Change = serde_json::from_str(r#"{"time":1.0,"values":[]}"#).unwrap();
        assert!(plain.forms.is_empty());
        assert!(!serde_json::to_string(&plain).unwrap().contains("forms"));
        assert!(serde_json::from_str::<Change>(r#"{"time":1.0,"values":[],"what":1}"#).is_err());
    }

    #[test]
    fn a_fresh_root_guard_writes_its_nan_as_text_and_reads_it_back() {
        let fresh = RootGuardState::fresh(0.0, 6.0);
        let json = serde_json::to_string(&fresh).unwrap();
        assert!(json.contains(r#""restarted_at":"NaN""#), "{json}");
        let back: RootGuardState = serde_json::from_str(&json).unwrap();
        assert!(back.restarted_at.is_nan() && back.root_at.is_nan());
        assert_eq!((back.last, back.stop_at, back.close_stops), (0.0, 0.0, 0));
        assert_eq!(back.resolution(), END_RTOL * 6.0);
        // a request without the field writes none and reads back without it
        let mut request = full_request();
        request.root_guard = None;
        let json = serde_json::to_string(&request).unwrap();
        assert!(!json.contains("root_guard"));
        assert_eq!(
            serde_json::from_str::<SimulationRequest>(&json).unwrap(),
            request
        );
    }

    fn full_request() -> SimulationRequest {
        SimulationRequest {
            contract: SIMULATION_CONTRACT.to_string(),
            start: -1.0,
            end: 10.5,
            output: Output::Times(vec![0.0, 1.0, 2.5]),
            preinit: vec![("k".to_string(), 2.0)],
            changes: vec![Change {
                time: 3.0,
                values: vec![("dose".to_string(), 100.0), ("V".to_string(), 1.5)],
                increments: Vec::new(),
                forms: Vec::new(),
            }],
            steady_state: Some(SteadyState {
                preinit: vec![("x".to_string(), 1.0)],
                absolute_tolerance: 1e-9,
                relative_tolerance: 1e-7,
                sensitivity_relative_tolerance: Some(1e-6),
                max_time: 1e6,
            }),
            steady_state_after: None,
            before_events: false,
            selections: vec!["time".to_string(), "[S]".to_string()],
            settings: IntegratorSettings {
                replay_rate_rules: true,
                relative_tolerance: 1e-8,
                absolute_tolerance: Tolerance::PerState(vec![1e-12, 1e-10]),
                maximum_num_steps: 500,
                maximum_time_step: 0.5,
                initial_time_step: 1e-6,
                stiff: false,
                linear_solver: LinearSolver::Sparse,
                jacobian: JacobianChoice::DifferenceQuotient,
                maximum_bdf_order: 3,
                maximum_adams_order: 8,
                minimum_time_step: 1e-9,
                maximum_error_test_failures: 12,
                maximum_nonlinear_iterations: 5,
                maximum_convergence_failures: 11,
                nonlinear_convergence_coefficient: 0.05,
                stability_limit_detection: true,
                suppress_algebraic: true,
                method: Method::Deterministic,
                maximum_num_firings: None,
                negative_propensity: NegativePropensity::Error,
                system_size: None,
            },
            seed: Some(42),
            sensitivities: vec!["k".to_string(), "V".to_string()],
            linear_sensitivities: Vec::new(),
            local_errors: true,
            root_guard: Some(RootGuardState {
                scale: [-1.0, 10.5],
                last: 2.0,
                restarted_at: 1.5,
                root_at: 2.0,
                root_far: true,
                stop_at: 2.25,
                close_stops: 3,
            }),
        }
    }

    #[test]
    fn request_roundtrips_as_json() {
        let request = full_request();
        let json = serde_json::to_string(&request).unwrap();
        let back: SimulationRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(request, back);
        for output in [Output::Uniform { steps: 7 }, Output::IntegratorSteps] {
            let r = SimulationRequest {
                output,
                ..full_request()
            };
            let back: SimulationRequest =
                serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
            assert_eq!(r, back);
        }
    }

    #[test]
    fn historical_stats_default_the_counters_after_them_to_zero() {
        let words: [u64; SimulationStats::WORDS] = std::array::from_fn(|i| {
            // the words after the counts are the bits of an `f64`, so they are given as one
            if i < SimulationStats::COUNTS {
                i as u64 + 1
            } else {
                (i as f64 + 1.5).to_bits()
            }
        });
        let stats = SimulationStats::from_words(words);
        assert_eq!(stats.words(), words);
        let mut json = serde_json::to_value(stats).unwrap();
        let fields = json.as_object_mut().unwrap();
        for (index, name) in SimulationStats::NAMES.iter().enumerate() {
            if index < SimulationStats::COUNTS {
                assert_eq!(fields[*name], words[index]);
            } else {
                assert_eq!(fields[*name], f64::from_bits(words[index]));
            }
        }
        for name in &SimulationStats::NAMES[13..] {
            fields.remove(*name);
        }
        let historical: SimulationStats = serde_json::from_value(json).unwrap();
        assert_eq!(historical.words()[..13], words[..13]);
        assert_eq!(historical.words()[13..], [0; SimulationStats::WORDS - 13]);
    }

    #[test]
    fn misspelled_field_is_an_error() {
        let mut value = serde_json::to_value(full_request()).unwrap();
        value["sed"] = serde_json::json!(1);
        assert!(serde_json::from_value::<SimulationRequest>(value).is_err());
    }

    #[test]
    fn contract_mismatch_names_both() {
        let message = check_contract("model/1", MODEL_CONTRACT)
            .unwrap_err()
            .to_string();
        assert!(message.contains("model/1") && message.contains("model/2"));
        assert!(check_contract(MODEL_CONTRACT, MODEL_CONTRACT).is_ok());
    }

    #[test]
    fn settings_default_to_roadrunner() {
        let s = IntegratorSettings::default();
        assert_eq!(s.relative_tolerance, 1e-6);
        assert_eq!(s.absolute_tolerance, Tolerance::Scalar(1e-12));
        assert_eq!(s.maximum_num_steps, 20000);
        assert_eq!(s.maximum_time_step, 0.0);
        assert_eq!(s.initial_time_step, 0.0);
        assert!(s.stiff);
        assert_eq!(s.linear_solver, LinearSolver::Auto);
        assert_eq!(s.jacobian, JacobianChoice::Auto);
        let t = SteadyState::default();
        assert_eq!(
            (t.absolute_tolerance, t.relative_tolerance, t.max_time),
            (1e-8, 1e-6, 1e8)
        );
    }

    #[test]
    fn initial_values_which_are_not_finite_roundtrip() {
        let entity = |initial| Entity {
            id: "x".to_string(),
            kind: EntityKind::Parameter,
            initial,
            settable: true,
        };
        for (x, text) in [
            (f64::NAN, r#""NaN""#),
            (f64::INFINITY, r#""inf""#),
            (f64::NEG_INFINITY, r#""-inf""#),
            (0.1, "0.1"),
            (-0.0, "-0.0"),
        ] {
            let json = serde_json::to_string(&entity(x)).unwrap();
            assert!(json.contains(&format!(r#""initial":{text}"#)), "{json}");
            let back: Entity = serde_json::from_str(&json).unwrap();
            assert!(back.initial.to_bits() == x.to_bits() || (x.is_nan() && back.initial.is_nan()));
        }
        let json = r#"{"id":"x","kind":"parameter","initial":"infinity","settable":true}"#;
        let error = serde_json::from_str::<Entity>(json)
            .unwrap_err()
            .to_string();
        assert!(error.contains("no number"), "{error}");
        assert!(serde_json::from_str::<Entity>(&json.replace(r#""infinity""#, "null")).is_err());
    }

    #[test]
    fn description_roundtrips_as_json() {
        let d = ModelDescription {
            jacobian_p: None,
            contract: MODEL_CONTRACT.to_string(),
            compiler: "sbmlsim-compiler 0.1.0".to_string(),
            id: "m".to_string(),
            n_algebraic: 0,
            states: vec![Entity {
                id: "S".to_string(),
                kind: EntityKind::Species {
                    compartment: "c".to_string(),
                    has_only_substance_units: false,
                    stores_concentration: false,
                },
                initial: 1.0,
                settable: true,
            }],
            parameters: vec![],
            selections: vec![Selection {
                id: "[S]".to_string(),
                index: 0,
            }],
            jacobian: JacobianKind::Analytic(SparsityPattern {
                n: 1,
                col_ptr: vec![0, 1],
                row_idx: vec![0],
            }),
            events: vec![EventInfo {
                id: "e".to_string(),
                has_delay: true,
                has_priority: false,
                persistent: false,
                initial_value: true,
                use_values_from_trigger_time: true,
                n_assignments: 2,
                draws: Vec::new(),
            }],
            n_roots: 3,
            n_discontinuity_roots: 1,
            time_roots: Vec::new(),
            n_constants: 2,
            n_delays: 0,
            max_delay: None,
            units: BTreeMap::new(),
            driven: Vec::new(),
            t_ref: None,
            unit_definitions: BTreeMap::from([("u".to_string(), "3.7*second".to_string())]),
            time_unit: Some("60*second".to_string()),
            initial_assignments: vec!["S".to_string()],
            time_dependent: true,
            autonomous: false,
            draws: Vec::new(),
            stochastic: None,
        };
        let sizes = ModelSizes::of(&d);
        assert_eq!(sizes.words(), [1, 0, 1, 1, 3, 2, 1]);
        assert_eq!(sizes.assignments, [2]);
        assert_eq!(
            ModelSizes::from_words(sizes.words(), sizes.assignments.clone()),
            sizes
        );
        let json = serde_json::to_string(&d).unwrap();
        assert!(!json.contains("n_algebraic"));
        // without driven species, the description of before
        assert!(
            !json.contains("driven") && !json.contains("t_ref"),
            "{json}"
        );
        let back: ModelDescription = serde_json::from_str(&json).unwrap();
        assert_eq!(d, back);
        // the additions of 0.45.0 are absent by default, so a description before them reads
        let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let object = value.as_object_mut().unwrap();
        for key in ["time_unit", "initial_assignments", "time_dependent"] {
            assert!(object.remove(key).is_some(), "{key}");
        }
        let before: ModelDescription = serde_json::from_value(value).unwrap();
        assert_eq!(before.time_unit, None);
        assert!(
            before.initial_assignments.is_empty() && !before.time_dependent && !before.autonomous
        );
        let json = serde_json::to_string(&before).unwrap();
        for key in ["time_unit", "initial_assignments", "time_dependent"] {
            assert!(!json.contains(key), "{key}");
        }

        let driven = ModelDescription {
            driven: vec![DrivenSpecies {
                id: "S".to_string(),
                value: 0,
                slope: 1,
                exchange: 0,
                amount: false,
            }],
            t_ref: Some(2),
            ..d
        };
        let json = serde_json::to_string(&driven).unwrap();
        assert!(
            json.contains(
                r#""driven":[{"id":"S","value":0,"slope":1,"exchange":0,"amount":false}],"t_ref":2"#
            ),
            "{json}"
        );
        let back: ModelDescription = serde_json::from_str(&json).unwrap();
        assert_eq!(driven, back);
    }
}
