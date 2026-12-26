//! The code generation of sbmlsim-core: `model.wasm` and its [`ModelDescription`] from the
//! model representation.
//!
//! [`emit`] translates an [`sbmlsim_ir::Model`] into a WebAssembly module of the contract
//! `model/2` (see `sbmlsim_abi`): it imports the memory of the engine as `env.memory` and the
//! functions of mathlib it calls as `math.*`, and exports the fourteen functions of the contract
//! and `model_jac_p` where the model has one.
//! The expressions are emitted as written, without fast math, reassociation or folding of
//! constants (`q / 49` is one `f64.div` by `49`), with the meaning libroadrunner gives every
//! operator (see `math.rs`). [`emit_optimized`] emits the programs of the optimizer of
//! `sbmlsim_ir::optimize` instead (constant folding and the rewrites which are exact in binary64,
//! only the assignment rules a function reads, its common subexpressions once in locals), which
//! give the bits of the code as written; the functions below are those of [`emit_with`].
//!
//! The functions:
//!
//! - `model_defaults` stores the default of every parameter and state.
//! - `model_init` evaluates the initial evaluations of the model in their order, into the
//!   memory, each unless its target is fixed.
//! - `model_rhs` and `model_selections` evaluate the assignment rules into locals in their
//!   order, then the differential rates and algebraic residuals or the selections; they read the targets of the
//!   assignment rules from these locals, so they depend on nothing but `t`, `y` and the other
//!   parameters.
//! - `model_assign` evaluates the assignment rules in their order into the memory.
//! - `model_jac` evaluates the assignment rules into locals, then the derivatives of the rules
//!   ([`JacobianIr::Analytic`]) into locals in their order, then the entries of the Jacobian in
//!   the CSC order of its pattern. For a model without an analytic Jacobian (the description
//!   gives a colored difference quotient, which the engine computes) it traps.
//! - `model_jac_p` evaluates the assignment rules into locals, then branches on the parameter:
//!   the derivatives of the rules which read it into locals, then the entries of its column in
//!   the order of the rows of [`ParameterPattern`](sbmlsim_abi::ParameterPattern). A parameter
//!   no rate reads writes nothing. A model whose math has an operator without a derivative,
//!   which reads its history, or whose column is above the limits of a function carries the
//!   export not at all, and its description no pattern: it is the one function of the contract
//!   which is optional (the engine takes a difference quotient of `model_rhs` without it).
//! - `model_roots` evaluates the assignment rules into locals, then the root functions of the
//!   triggers ([`sbmlsim_ir::Event::root_functions`]) in the order of the events, then those of
//!   the discontinuities of the math ([`sbmlsim_ir::Model::discontinuity_roots`]).
//! - the functions of an event index (`model_trigger`, `model_priority`, `model_delay`,
//!   `model_event_values`, `model_event_apply`) evaluate the assignment rules into locals, then
//!   branch on the index: one `if` per event which returns; an index which is no event gives
//!   false or 0. `model_event_apply` stores the values, the amount of a species of a
//!   concentration from the compartment before the assignments of the event (read into a local
//!   first), and rescales a species which stores its concentration by its compartment before
//!   over after the assignments.
//! - `model_sizes` and `model_event_sizes` store the sizes of the model.
//!
//! Every function is a list of statements (`split.rs`): the local of a let (a rule, a
//! derivative, a common subexpression) is given back after the last statement which reads it and
//! reused, and a function above [`MAX_FUNCTION_BYTES`] (its whole encoded body) or
//! [`MAX_LOCALS`] is split into helper functions of the same parameters: a chain of helpers of
//! consecutive statements, each computing the lets its statements read, or for a function of an
//! event index helpers of consecutive events which it dispatches to by the index. A split
//! function gives the bits of the function as one. Only a statement which alone (with the lets it
//! reads) is above the limits is refused.
//!
//! The crate does no file system or OS access, so it builds for `wasm32-unknown-unknown`.

mod kernel;
mod lu_kernel;
mod math;
pub mod probes;
mod split;
mod wasm;

use std::collections::HashSet;

use sbmlsim_abi::{
    self as abi, Entity, EventInfo, JacobianChoice, JacobianKind, MODEL_CONTRACT, ModelDescription,
    ModelSizes, Selection,
};
use sbmlsim_ir::derive::{self, JacobianIr};
use sbmlsim_ir::optimize::{self, Plan, Program, Statement};
use sbmlsim_ir::{CompileError, EntityKind, Event, Expr, Model, Op, SpeciesValue, Symbol};
use wasm_encoder::Section;
use wasm_encoder::ValType::{F64, I32};

pub use kernel::emit_kernel;
use split::{Branch, End, Guard, Signature, Stmt, Tail};
use wasm::{Ctx, ModuleBuilder};
pub use wasm::{
    LU_REFACTOR_BYTES, Limits, MAX_FUNCTION_BYTES, MAX_LOCALS, MAX_LU_KERNEL_STATEMENTS,
    is_above_the_limits,
};

/// The reason of a difference quotient which was asked for.
pub const DIFFERENCE_REQUESTED: &str = "the difference quotient was requested";

/// Emits `model.wasm` and its description, with the analytic Jacobian where the model has one
/// ([`sbmlsim_ir::derive::jacobian`]), else the colored difference quotient.
///
/// A function above [`MAX_FUNCTION_BYTES`] or [`MAX_LOCALS`] is split into helper functions;
/// refuses a model of which one statement alone (with the lets it reads) is above them.
pub fn emit(model: &Model) -> Result<(Vec<u8>, ModelDescription), CompileError> {
    emit_with(model, JacobianChoice::Auto)
}

/// Emits `model.wasm` and its description with the Jacobian of `choice`: `Auto` as [`emit`],
/// `DifferenceQuotient` the colored difference quotient (with the reason
/// [`DIFFERENCE_REQUESTED`]), `Analytic` the analytic Jacobian, refused (`Unsupported`, with the
/// reason) for a model which has none.
///
/// A `model_jac` of the analytic Jacobian above the limits even when split (an entry or a
/// derivative which alone, with the lets it reads, is above [`MAX_FUNCTION_BYTES`] or
/// [`MAX_LOCALS`]) is the colored difference quotient under `Auto` (with the reason naming its
/// size) and refused under `Analytic`.
pub fn emit_with(
    model: &Model,
    choice: JacobianChoice,
) -> Result<(Vec<u8>, ModelDescription), CompileError> {
    emit_limited(model, choice, Limits::default(), false, true)
}

/// [`emit_with`] with the optimizer ([`sbmlsim_ir::optimize`]): the functions are the programs
/// of [`optimize::plan`] of the model and of its Jacobian as [`emit_with`] derives it, so the
/// module is smaller and faster and gives the bits of the module of [`emit_with`].
///
/// The kind of the Jacobian (and its refusal under `Analytic`) is decided from `model_jac` as
/// written, as in [`emit_with`], so the description is the one of [`emit_with`] also near the
/// limits, where an optimized `model_jac` may be within them and the one as written not. Since
/// the functions are split, that is only where one entry or derivative of `model_jac` as written
/// (with the rules and derivatives it reads) is above them. A module whose common
/// subexpressions put a statement above the limits is emitted without them, and as written when
/// it is above them still.
pub fn emit_optimized(
    model: &Model,
    choice: JacobianChoice,
) -> Result<(Vec<u8>, ModelDescription), CompileError> {
    emit_limited(model, choice, Limits::default(), true, true)
}

/// [`emit_optimized`] (`optimized`) or [`emit_with`] with other limits of the functions than
/// [`MAX_FUNCTION_BYTES`] and [`MAX_LOCALS`]: lower ones split the functions of small models, which
/// the tests of the splitting use (a split module gives the bits of the module as one).
pub fn emit_with_limits(
    model: &Model,
    choice: JacobianChoice,
    optimized: bool,
    limits: Limits,
) -> Result<(Vec<u8>, ModelDescription), CompileError> {
    emit_limited(model, choice, limits, optimized, true)
}

/// Emits a module with explicit optimization, parameter-Jacobian, and function-size options.
///
/// Setting `parameter_jacobian` to false omits the optional `model_jac_p` export and the
/// constants used only by that export. Forward sensitivities retain their numerical
/// parameter-derivative fallback. The other entry points include the export when available.
pub fn emit_with_options(
    model: &Model,
    choice: JacobianChoice,
    optimized: bool,
    parameter_jacobian: bool,
    limits: Limits,
) -> Result<(Vec<u8>, ModelDescription), CompileError> {
    emit_limited(model, choice, limits, optimized, parameter_jacobian)
}

/// [`emit_with`] or [`emit_optimized`] with the limits of the functions given (lower ones in
/// tests).
fn emit_limited(
    model: &Model,
    choice: JacobianChoice,
    limits: Limits,
    optimized: bool,
    parameter_jacobian: bool,
) -> Result<(Vec<u8>, ModelDescription), CompileError> {
    // Discover delay operands in generated event and discontinuity roots as well as SBML math.
    let discontinuities = model.try_discontinuity_roots()?;
    let d = &discontinuities;
    let history = probes::HistoryPlan::build(model, root_functions(model, d))?;
    let analysis = derive::JacobianAnalysis::new(model);
    let jacobian = if history.sites.is_empty() {
        choose_jacobian(model, &analysis, choice, limits)?
    } else {
        if choice == JacobianChoice::Analytic {
            return Err(CompileError::Unsupported {
                feature: "an analytic Jacobian of a delay model".into(),
                element: model.id.clone().unwrap_or_default(),
            });
        }
        let pattern = analysis.pattern();
        JacobianIr::ColoredDifference {
            colors: pattern.greedy_colors(),
            pattern,
            reason: "the model reads its history".into(),
        }
    };
    // the Jacobian of the right hand side in the parameters, which `model_jac_p` evaluates
    // column by column: the forward sensitivities of the engine take a difference quotient of
    // the right hand side without it, so a model which has none (an operator without a
    // derivative, a budget, a history) carries the export not at all
    let parameters = if parameter_jacobian && history.sites.is_empty() {
        analysis.parameter_jacobian().ok()
    } else {
        None
    };
    // the kernels of the sparse LU, built once for every module tried below
    let lu = lu_kernel::LuKernel::build(
        model.states.len(),
        model.n_algebraic,
        !history.queries.is_empty(),
        jacobian.pattern(),
        limits,
    );
    let emit = |parameters: Option<&derive::ParameterJacobianIr>, propensity: bool| {
        if optimized && history.sites.is_empty() {
            // the common subexpressions add locals: without them when a function is above the
            // limits with them, and as written when it is above them still (the folding of a
            // literal boolean may add bytes), whose model_jac is known to be within them
            let plan = |cse| optimize::plan(model, &jacobian, parameters, d, cse);
            let within =
                |result: Result<(Vec<u8>, u32), CompileError>, next: &dyn Fn() -> _| match result {
                    Err(error) if wasm::is_above_the_limits(&error) => next(),
                    other => other,
                };
            within(
                module(
                    model,
                    &jacobian,
                    parameters,
                    d,
                    &history,
                    limits,
                    Some(&plan(true)),
                    lu.as_ref(),
                    propensity,
                ),
                &|| {
                    within(
                        module(
                            model,
                            &jacobian,
                            parameters,
                            d,
                            &history,
                            limits,
                            Some(&plan(false)),
                            lu.as_ref(),
                            propensity,
                        ),
                        &|| {
                            module(
                                model,
                                &jacobian,
                                parameters,
                                d,
                                &history,
                                limits,
                                None,
                                lu.as_ref(),
                                propensity,
                            )
                        },
                    )
                },
            )
        } else {
            module(
                model,
                &jacobian,
                parameters,
                d,
                &history,
                limits,
                None,
                lu.as_ref(),
                propensity,
            )
        }
    };
    // a `model_jac_p` above the limits is left out, as the only function of the module which
    // is optional at all
    // and so is a `model_propensity` above them, without which a stochastic simulation
    // evaluates the kinetic laws as selections
    let laws = model.propensity_laws().is_some();
    let attempt = |parameters: Option<&derive::ParameterJacobianIr>| match emit(parameters, laws) {
        Err(error) if wasm::is_above_the_limits(&error) && laws => {
            emit(parameters, false).map(|module| (module, false))
        }
        other => other.map(|module| (module, laws)),
    };
    let (wasm, parameters) = match attempt(parameters.as_ref()) {
        Err(error) if wasm::is_above_the_limits(&error) && parameters.is_some() => {
            (attempt(None)?, None)
        }
        other => (other?, parameters),
    };
    let ((mut wasm, n_constants), propensity) = wasm;
    let n_delays = history.queries.len() as u32;
    if roots_independent_of_algebraic(model, d, n_delays) {
        let mut certificate = [1, 0, 0, 0, 0];
        certificate[1..].copy_from_slice(&model.n_algebraic.to_le_bytes());
        wasm_encoder::CustomSection {
            name: abi::ROOTS_SECTION.into(),
            data: certificate.as_slice().into(),
        }
        .append_to(&mut wasm);
    }
    let mut description = description(
        model,
        jacobian,
        parameters.map(|parameters| parameters.pattern),
        d,
        n_constants,
        n_delays,
        history.max_delay,
    );
    if let Some(stochastic) = &mut description.stochastic {
        stochastic.propensity = propensity;
    }
    Ok((wasm, description))
}

/// Adds `model_jac(t, y, p, values)` as written to the module: the rules, their derivatives, the
/// entries; it traps for the colored difference quotient.
fn written_jac(
    m: &mut ModuleBuilder,
    model: &Model,
    jacobian: &JacobianIr,
) -> Result<(), CompileError> {
    match jacobian {
        JacobianIr::Analytic {
            derivatives,
            entries,
            ..
        } => {
            let mut stmts: Vec<Stmt<'_>> = Vec::new();
            if !entries.is_empty() {
                stmts.extend(rule_lets(model));
            }
            stmts.extend(
                derivatives
                    .iter()
                    .enumerate()
                    .map(|(k, d)| Stmt::Let(Symbol::Derivative(k as u32), d)),
            );
            stmts.extend(entries.iter().enumerate().map(|(k, e)| Stmt::StoreAt {
                ptr: 3,
                k: k as u32,
                expr: e,
            }));
            m.sequence(&sig(abi::JAC, &[F64, I32, I32, I32], &[], VECTORS), &stmts)
        }
        JacobianIr::ColoredDifference { .. } => trap(m, abi::JAC),
    }
}

/// Adds `model_jac_p(j, t, y, p, values)` as written to the module: the rules any column
/// reads, then the column of every parameter, the derivatives of its rules and its entries.
fn written_jac_p(
    m: &mut ModuleBuilder,
    model: &Model,
    parameters: &derive::ParameterJacobianIr,
) -> Result<(), CompileError> {
    let branches: Vec<Option<Branch<'_>>> = parameters
        .columns
        .iter()
        .map(|column| {
            if column.entries.is_empty() {
                return None;
            }
            let mut stmts: Vec<Stmt<'_>> = column
                .derivatives
                .iter()
                .enumerate()
                .map(|(k, d)| Stmt::Let(Symbol::Derivative(k as u32), d))
                .collect();
            stmts.extend(
                column
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(k, e)| Stmt::StoreAt {
                        ptr: 4,
                        k: k as u32,
                        expr: e,
                    }),
            );
            Some(Branch::Program {
                stmts,
                end: End::Return,
            })
        })
        .collect();
    let prefix: Vec<Stmt<'_>> = if parameters.pattern.nnz() == 0 {
        Vec::new()
    } else {
        rule_lets(model).collect()
    };
    m.indexed(
        &sig(abi::JAC_P, &[I32, F64, I32, I32, I32], &[], INDEXED),
        &prefix,
        &branches,
        Tail::Nothing,
    )
}

/// A function of `(t, y, p, out)` which traps (`model_jac` of the difference quotient).
fn trap(m: &mut ModuleBuilder, export: &'static str) -> Result<(), CompileError> {
    let mut f = m.function(export, &[F64, I32, I32, I32], &[], VECTORS);
    f.unreachable();
    f.finish().map(|_| ())
}

/// The context of `(t, y, p, ...)`.
const VECTORS: Ctx = Ctx { t: 0, y: 1, p: 2 };

/// The context of `(i, t, y, p, ...)`, the functions of an event index.
const INDEXED: Ctx = Ctx { t: 1, y: 2, p: 3 };

/// The signature of a function of `model/2`.
fn sig<'a>(
    export: &'static str,
    params: &'a [wasm_encoder::ValType],
    results: &'a [wasm_encoder::ValType],
    ctx: Ctx,
) -> Signature<'a> {
    Signature {
        name: export,
        exported: true,
        params,
        results,
        ctx,
    }
}

/// Every assignment rule into a local, in their order.
fn rule_lets(model: &Model) -> impl Iterator<Item = Stmt<'_>> {
    model
        .assignment_rules
        .iter()
        .map(|a| Stmt::Let(a.target, &a.expr))
}

/// A conservative bound for an unsplit arithmetic Jacobian. Every supported expression node
/// emits a literal, a local or vector read, or operations on its children without temporary
/// locals. Sixteen bytes cover a node (including its parent's n-ary add/multiply instruction),
/// and sixteen more cover the local write or vector store of a statement. For other operators
/// or near either limit, the ordinary emitter determines the exact size after splitting.
fn arithmetic_jac_fits(
    model: &Model,
    derivatives: &[Expr],
    entries: &[Expr],
    limits: Limits,
) -> bool {
    fn fits(e: &Expr, units: &mut usize) -> bool {
        if *units == 0 {
            return false;
        }
        *units -= 1;
        match e {
            Expr::Number(_) | Expr::Bool(_) | Expr::Symbol(_) => true,
            Expr::Apply {
                op:
                    Op::Plus
                    | Op::Times
                    | Op::Minus
                    | Op::Divide
                    | Op::Power
                    | Op::Root
                    | Op::Abs
                    | Op::Exp
                    | Op::Ln
                    | Op::Floor
                    | Op::Ceiling,
                args,
            } => args.iter().all(|arg| fits(arg, units)),
            _ => false,
        }
    }

    let rules = if entries.is_empty() {
        &[]
    } else {
        model.assignment_rules.as_slice()
    };
    let lets = rules.len().saturating_add(derivatives.len());
    if lets.saturating_add(4) > limits.locals {
        return false;
    }
    // Eight bytes cover the local declarations (one f64 group with a u32 count) and end.
    let Some(bytes) = limits.bytes.checked_sub(8) else {
        return false;
    };
    let Some(mut units) = (bytes / 16).checked_sub(lets.saturating_add(entries.len())) else {
        return false;
    };
    rules
        .iter()
        .map(|a| &a.expr)
        .chain(derivatives)
        .chain(entries)
        .all(|e| fits(e, &mut units))
}

/// The Jacobian of a model for `choice`, decided from the model as written: the analytic one
/// where the model has one, unless the difference quotient is asked for or `model_jac` as
/// written is above the limits also when it is split, i.e. one of its entries or derivatives
/// with the lets it reads (then the colored difference quotient under `Auto`, with the reason
/// naming the size of that statement, and refused under `Analytic`).
///
/// The size of a function does not depend on the others: an import of mathlib has an index
/// below 128 in any order of the imports, one byte in the code, and the index of a helper
/// function is padded to five bytes.
fn choose_jacobian(
    model: &Model,
    analysis: &derive::JacobianAnalysis<'_>,
    choice: JacobianChoice,
    limits: Limits,
) -> Result<JacobianIr, CompileError> {
    if choice == JacobianChoice::DifferenceQuotient {
        let pattern = analysis.pattern();
        return Ok(JacobianIr::ColoredDifference {
            colors: pattern.greedy_colors(),
            pattern,
            reason: DIFFERENCE_REQUESTED.into(),
        });
    }
    let jacobian = match (analysis.jacobian(), choice) {
        (JacobianIr::ColoredDifference { reason, .. }, JacobianChoice::Analytic) => {
            return Err(CompileError::Unsupported {
                feature: format!("an analytic Jacobian: {reason}"),
                element: model.id.clone().unwrap_or_default(),
            });
        }
        (jacobian, _) => jacobian,
    };
    let JacobianIr::Analytic {
        derivatives,
        entries,
        ..
    } = &jacobian
    else {
        return Ok(jacobian);
    };
    if arithmetic_jac_fits(model, derivatives, entries, limits) {
        return Ok(jacobian);
    }
    let mut m = ModuleBuilder::default();
    m.limits = limits;
    match written_jac(&mut m, model, &jacobian) {
        Ok(()) => Ok(jacobian),
        // the analytic Jacobian is too large for one function: the difference quotient, which
        // needs no model_jac, unless the analytic one was asked for
        Err(CompileError::Unsupported { feature, .. }) if choice == JacobianChoice::Auto => {
            Ok(jacobian.into_difference(format!("model_jac would be {feature}")))
        }
        Err(error) => Err(error),
    }
}

/// The statements of a program: a let into a local, the output `k` the statement of `output`.
fn program_stmts<'e>(
    program: &'e Program,
    mut output: impl FnMut(u32, &'e Expr) -> Stmt<'e>,
) -> Vec<Stmt<'e>> {
    let mut k = 0;
    program
        .statements
        .iter()
        .map(|statement| match statement {
            Statement::Let(symbol, e) => Stmt::Let(*symbol, e),
            Statement::Output(e) => {
                k += 1;
                output(k - 1, e)
            }
        })
        .collect()
}

/// The branch of a program of one output with `end` (a trigger, a priority, a delay).
fn returning<'e>(program: &'e Program, end: fn(&'e Expr) -> End<'e>) -> Branch<'e> {
    let mut stmts = Vec::new();
    let mut value = None;
    for statement in &program.statements {
        match statement {
            Statement::Let(symbol, e) => stmts.push(Stmt::Let(*symbol, e)),
            Statement::Output(e) => value = Some(e),
        }
    }
    Branch::Program {
        stmts,
        end: end(value.expect("a branch of one output")),
    }
}

/// The module of a model with the root functions of its discontinuities
/// ([`Model::discontinuity_roots`]): the code as written, or the programs of `plan` (the
/// optimizer).
// the parts of a model the module is written from, each of its own kind
#[allow(clippy::too_many_arguments)]
fn module(
    model: &Model,
    jacobian: &JacobianIr,
    parameters: Option<&derive::ParameterJacobianIr>,
    discontinuities: &[Expr],
    history: &probes::HistoryPlan,
    limits: Limits,
    plan: Option<&Plan>,
    lu: Option<&lu_kernel::LuKernel>,
    propensity: bool,
) -> Result<(Vec<u8>, u32), CompileError> {
    if let Some(plan) = plan {
        let wasm = optimized_module(
            model,
            jacobian,
            parameters,
            discontinuities,
            limits,
            plan,
            lu,
            propensity,
        )?;
        return Ok((wasm, plan.n_constants()));
    }
    let mut m = ModuleBuilder::default();
    m.limits = limits;

    let n_constants = u32::from(!history.sites.is_empty());
    m.history_slots = history.queries.len() as u32;
    m.history(model, &history.sites)?;
    defaults(&mut m, model)?;

    // model_init(t, p, y, fixed): fixed has a byte per parameter, then per state
    let init: Vec<Stmt<'_>> = model
        .initial
        .iter()
        .map(|a| Stmt::Block {
            guard: Guard::Unfixed {
                fixed: 3,
                k: fixed_index(model, a.target),
            },
            body: vec![Stmt::Store(a.target, &a.expr)],
        })
        .collect();
    m.sequence(&sig(abi::INIT, &[F64, I32, I32, I32], &[], INIT), &init)?;

    // model_rhs(t, y, p, ydot)
    let lets_for = |operands: &[Expr]| -> Vec<Stmt<'_>> {
        if n_constants == 0 {
            return rule_lets(model).collect();
        }
        wasm::live_assignments(&model.assignment_rules, operands.iter())
            .into_iter()
            .map(|a| Stmt::Let(a.target, &a.expr))
            .collect()
    };
    let mut rhs = lets_for(&model.rates);
    rhs.extend(outputs(3, &model.rates));
    m.sequence(&sig(abi::RHS, &[F64, I32, I32, I32], &[], VECTORS), &rhs)?;

    written_jac(&mut m, model, jacobian)?;
    if let Some(parameters) = parameters {
        written_jac_p(&mut m, model, parameters)?;
    }

    // model_roots(t, y, p, g): the root functions of the triggers, in the order of the events,
    // then those of the discontinuities
    let roots = root_functions(model, discontinuities);
    let mut stmts: Vec<Stmt<'_>> = Vec::new();
    if history.queries.is_empty() {
        if !roots.is_empty() {
            stmts.extend(lets_for(&roots));
        }
    } else {
        stmts.extend(
            wasm::live_assignments(
                &model.assignment_rules,
                roots.iter().chain(&history.queries),
            )
            .into_iter()
            .map(|a| Stmt::Let(a.target, &a.expr)),
        );
    }
    stmts.extend(outputs(3, &roots));
    for (i, query) in history.queries.iter().enumerate() {
        stmts.push(Stmt::HistoryRoots {
            index: i as u32,
            output: (roots.len() + abi::history::ROOTS_PER_QUERY * i) as u32,
            query,
        });
    }
    m.sequence(
        &sig(abi::ROOTS, &[F64, I32, I32, I32], &[], VECTORS),
        &stmts,
    )?;

    // the functions of an event index `i` (the local 0): a branch per event, which returns;
    // an index which is no event gives false, 0, or nothing
    let events = &model.events;
    let prefix = |any: bool| -> Vec<Stmt<'_>> {
        if any {
            rule_lets(model).collect()
        } else {
            Vec::new()
        }
    };

    // model_trigger(i, t, y, p) -> i32
    let branches: Vec<Option<Branch<'_>>> = events
        .iter()
        .map(|e| {
            Some(Branch::Program {
                stmts: Vec::new(),
                end: End::Bool(&e.trigger),
            })
        })
        .collect();
    m.indexed(
        &sig(abi::TRIGGER, &[I32, F64, I32, I32], &[I32], INDEXED),
        &prefix(!events.is_empty()),
        &branches,
        Tail::I32Zero,
    )?;

    // model_priority(i, t, y, p) -> f64 and model_delay(i, t, y, p) -> f64, 0 without
    for (name, part) in [
        (
            abi::PRIORITY,
            (|e: &Event| e.priority.as_ref()) as fn(&Event) -> Option<&Expr>,
        ),
        (abi::DELAY, |e: &Event| e.delay.as_ref()),
    ] {
        let branches: Vec<Option<Branch<'_>>> = events
            .iter()
            .map(|e| {
                part(e).map(|x| Branch::Program {
                    stmts: Vec::new(),
                    end: End::F64(x),
                })
            })
            .collect();
        m.indexed(
            &sig(name, &[I32, F64, I32, I32], &[F64], INDEXED),
            &prefix(events.iter().any(|e| part(e).is_some())),
            &branches,
            Tail::F64Zero,
        )?;
    }

    // model_propensity(j, t, y, p) -> f64: the kinetic law of the reaction `j` after the
    // assignment rules it reads
    if let Some(laws) = model.propensity_laws().filter(|_| propensity) {
        let branches: Vec<Option<Branch<'_>>> = laws
            .into_iter()
            .map(|law| {
                Some(Branch::Program {
                    stmts: optimize::rules_read(&model.assignment_rules, law)
                        .into_iter()
                        .map(|a| Stmt::Let(a.target, &a.expr))
                        .collect(),
                    end: End::F64(law),
                })
            })
            .collect();
        m.searched(
            &sig(abi::PROPENSITY, &[I32, F64, I32, I32], &[F64], INDEXED),
            &branches,
            Tail::F64Zero,
        )?;
    }

    // model_event_values(i, t, y, p, out)
    let branches: Vec<Option<Branch<'_>>> = events
        .iter()
        .map(|e| {
            Some(Branch::Program {
                stmts: e
                    .assignments
                    .iter()
                    .enumerate()
                    .map(|(j, a)| Stmt::StoreAt {
                        ptr: 4,
                        k: j as u32,
                        expr: &a.value,
                    })
                    .collect(),
                end: End::Return,
            })
        })
        .collect();
    m.indexed(
        &sig(abi::EVENT_VALUES, &[I32, F64, I32, I32, I32], &[], INDEXED),
        &prefix(!events.is_empty()),
        &branches,
        Tail::Nothing,
    )?;

    event_apply_function(&mut m, model)?;

    // model_selections(t, y, p, mask, out)
    let selections: Vec<Stmt<'_>> = rule_lets(model)
        .chain(
            model
                .selections
                .iter()
                .enumerate()
                .map(|(k, s)| selection(k as u32, &s.expr)),
        )
        .collect();
    m.sequence(
        &sig(abi::SELECTIONS, &[F64, I32, I32, I32, I32], &[], VECTORS),
        &selections,
    )?;

    m.selection_batch(model.states.len(), model.selections.len());

    // model_assign(t, y, p)
    let assign: Vec<Stmt<'_>> = model
        .assignment_rules
        .iter()
        .map(|a| Stmt::Store(a.target, &a.expr))
        .collect();
    m.sequence(&sig(abi::ASSIGN, &[F64, I32, I32], &[], VECTORS), &assign)?;

    size_functions(&mut m, model, jacobian, discontinuities, n_constants)?;
    if let Some(kernel) = lu {
        kernel.add(&mut m);
    }
    Ok((m.finish(), n_constants))
}

/// The context of `model_init(t, p, y, fixed)`.
const INIT: Ctx = Ctx { t: 0, y: 2, p: 1 };

/// The index of the byte of `fixed` of a target: a byte per parameter, then per state.
fn fixed_index(model: &Model, target: Symbol) -> u32 {
    match target {
        Symbol::Param(i) => i,
        Symbol::State(i) => model.parameters.len() as u32 + i,
        Symbol::Time | Symbol::Derivative(_) | Symbol::Common(_) | Symbol::Constant(_) => {
            unreachable!("{target:?} is no target")
        }
    }
}

/// The statement of the selection `k` of `model_selections(t, y, p, mask, out)`: `out[k] = e`,
/// in the block `if mask[k] != 0` unless `e` is cheap (a literal, a symbol, or the product or
/// quotient of two of them, as the amount and the concentration of a species): a block per
/// selection makes the compilation of a module of thousands of selections by the engines of
/// the hosts several times slower, and saves nothing where the value is a load or two.
fn selection(k: u32, e: &Expr) -> Stmt<'_> {
    let leaf = |e: &Expr| matches!(e, Expr::Number(_) | Expr::Symbol(_));
    let cheap = match e {
        Expr::Apply {
            op: Op::Times | Op::Divide,
            args,
        } => args.len() == 2 && args.iter().all(leaf),
        _ => leaf(e),
    };
    if cheap {
        Stmt::StoreAt { ptr: 4, k, expr: e }
    } else {
        Stmt::Masked {
            mask: 3,
            ptr: 4,
            k,
            expr: e,
        }
    }
}

/// `out[k] = e` of the expressions, `out` the pointer in the local `ptr`.
fn outputs(ptr: u32, exprs: &[Expr]) -> impl Iterator<Item = Stmt<'_>> {
    exprs.iter().enumerate().map(move |(k, e)| Stmt::StoreAt {
        ptr,
        k: k as u32,
        expr: e,
    })
}

/// `model_defaults(p, y)`: the default of every parameter and state.
fn defaults(m: &mut ModuleBuilder, model: &Model) -> Result<(), CompileError> {
    let stmts: Vec<Stmt<'_>> = model
        .parameters
        .iter()
        .enumerate()
        .map(|(i, e)| Stmt::Constant(Symbol::Param(i as u32), e.default))
        .chain(
            model
                .states
                .iter()
                .enumerate()
                .map(|(i, e)| Stmt::Constant(Symbol::State(i as u32), e.default)),
        )
        .collect();
    let ctx = Ctx { t: 0, y: 1, p: 0 };
    m.sequence(&sig(abi::DEFAULTS, &[I32, I32], &[], ctx), &stmts)
}

/// `model_event_apply(i, t, values, y, p)`, as written (the values in the local 2).
fn event_apply_function(m: &mut ModuleBuilder, model: &Model) -> Result<(), CompileError> {
    let branches: Vec<Option<Branch<'_>>> = model
        .events
        .iter()
        .map(|e| {
            Some(Branch::Custom(Box::new(move |f: &mut wasm::Body<'_>| {
                event_apply(model, e, f)
            })))
        })
        .collect();
    let apply = Ctx { t: 1, y: 3, p: 4 };
    m.indexed(
        &sig(abi::EVENT_APPLY, &[I32, F64, I32, I32, I32], &[], apply),
        &[],
        &branches,
        Tail::Nothing,
    )
}

/// `model_sizes(out)` and `model_event_sizes(out)`.
fn size_functions(
    m: &mut ModuleBuilder,
    model: &Model,
    jacobian: &JacobianIr,
    discontinuities: &[Expr],
    n_constants: u32,
) -> Result<(), CompileError> {
    let mut sizes = sizes(model, jacobian, discontinuities, n_constants);
    sizes.roots += abi::history::ROOTS_PER_QUERY as u32 * m.history_slots;
    let none = Ctx { t: 0, y: 0, p: 0 };
    let words: Vec<Stmt<'_>> = sizes
        .words()
        .into_iter()
        .enumerate()
        .map(|(k, x)| Stmt::I32At {
            ptr: 0,
            k: k as u32,
            x,
        })
        .collect();
    m.sequence(&sig(abi::SIZES, &[I32], &[], none), &words)?;
    let counts: Vec<Stmt<'_>> = sizes
        .assignments
        .iter()
        .enumerate()
        .map(|(k, x)| Stmt::I32At {
            ptr: 0,
            k: k as u32,
            x: *x,
        })
        .collect();
    m.sequence(&sig(abi::EVENT_SIZES, &[I32], &[], none), &counts)
}

/// The module of a model from the programs of the optimizer, with the outputs of the code as
/// written (see [`module`]); `model_defaults`, `model_event_apply` and the sizes are the code
/// as written.
#[allow(clippy::too_many_arguments)]
fn optimized_module(
    model: &Model,
    jacobian: &JacobianIr,
    parameters: Option<&derive::ParameterJacobianIr>,
    discontinuities: &[Expr],
    limits: Limits,
    plan: &Plan,
    lu: Option<&lu_kernel::LuKernel>,
    propensity: bool,
) -> Result<Vec<u8>, CompileError> {
    let mut m = ModuleBuilder::default();
    m.limits = limits;
    m.constants = model.parameters.len() as u32;

    defaults(&mut m, model)?;

    // the constants behind the parameters, each stored before the next one reads it
    let constants = program_stmts(&plan.constants, |k, e| Stmt::Store(Symbol::Constant(k), e));

    // model_init(t, p, y, fixed): each initial evaluation in the block of its target, then the
    // constants
    let init: Vec<Stmt<'_>> = model
        .initial
        .iter()
        .zip(&plan.init)
        .map(|(a, program)| Stmt::Block {
            guard: Guard::Unfixed {
                fixed: 3,
                k: fixed_index(model, a.target),
            },
            body: program_stmts(program, |_, e| Stmt::Store(a.target, e)),
        })
        .chain(constants.iter().cloned())
        .collect();
    m.sequence(&sig(abi::INIT, &[F64, I32, I32, I32], &[], INIT), &init)?;

    // model_rhs(t, y, p, ydot), model_jac(t, y, p, values), model_roots(t, y, p, g)
    let out = |k, e| Stmt::StoreAt { ptr: 3, k, expr: e };
    let vectors = |export| sig(export, &[F64, I32, I32, I32], &[], VECTORS);
    m.sequence(&vectors(abi::RHS), &program_stmts(&plan.rhs, out))?;
    match (jacobian, &plan.jac) {
        (JacobianIr::Analytic { .. }, Some(program)) => {
            m.sequence(&vectors(abi::JAC), &program_stmts(program, out))?
        }
        (JacobianIr::ColoredDifference { .. }, None) => trap(&mut m, abi::JAC)?,
        _ => unreachable!("the plan is of another Jacobian"),
    }
    m.sequence(&vectors(abi::ROOTS), &program_stmts(&plan.roots, out))?;

    // the functions of an event index `i` (the local 0)
    let lets = |program| program_stmts(program, |_, _| unreachable!("a let"));

    // model_jac_p(j, t, y, p, values): the column of the parameter `j`
    if parameters.is_some() {
        let branches: Vec<Option<Branch<'_>>> = plan
            .jac_p
            .branches
            .iter()
            .map(|b| {
                b.as_ref().map(|b| Branch::Program {
                    stmts: program_stmts(b, |k, e| Stmt::StoreAt { ptr: 4, k, expr: e }),
                    end: End::Return,
                })
            })
            .collect();
        m.indexed(
            &sig(abi::JAC_P, &[I32, F64, I32, I32, I32], &[], INDEXED),
            &lets(&plan.jac_p.prefix),
            &branches,
            Tail::Nothing,
        )?;
    }

    // model_trigger(i, t, y, p) -> i32
    let branches: Vec<Option<Branch<'_>>> = plan
        .trigger
        .branches
        .iter()
        .map(|b| {
            let b = b.as_ref().expect("every event has a trigger");
            Some(returning(b, End::Bool))
        })
        .collect();
    m.indexed(
        &sig(abi::TRIGGER, &[I32, F64, I32, I32], &[I32], INDEXED),
        &lets(&plan.trigger.prefix),
        &branches,
        Tail::I32Zero,
    )?;

    // model_priority(i, t, y, p) -> f64 and model_delay(i, t, y, p) -> f64, 0 without
    for (name, part) in [(abi::PRIORITY, &plan.priority), (abi::DELAY, &plan.delay)] {
        let branches: Vec<Option<Branch<'_>>> = part
            .branches
            .iter()
            .map(|b| b.as_ref().map(|b| returning(b, End::F64)))
            .collect();
        m.indexed(
            &sig(name, &[I32, F64, I32, I32], &[F64], INDEXED),
            &lets(&part.prefix),
            &branches,
            Tail::F64Zero,
        )?;
    }

    // model_propensity(j, t, y, p) -> f64: the kinetic law of the reaction `j`
    if propensity && !plan.propensity.branches.is_empty() {
        let branches: Vec<Option<Branch<'_>>> = plan
            .propensity
            .branches
            .iter()
            .map(|b| b.as_ref().map(|b| returning(b, End::F64)))
            .collect();
        debug_assert!(plan.propensity.prefix.statements.is_empty());
        m.searched(
            &sig(abi::PROPENSITY, &[I32, F64, I32, I32], &[F64], INDEXED),
            &branches,
            Tail::F64Zero,
        )?;
    }

    // model_event_values(i, t, y, p, out)
    let branches: Vec<Option<Branch<'_>>> = plan
        .event_values
        .branches
        .iter()
        .map(|b| {
            let b = b.as_ref().expect("every event has its values");
            Some(Branch::Program {
                stmts: program_stmts(b, |j, e| Stmt::StoreAt {
                    ptr: 4,
                    k: j,
                    expr: e,
                }),
                end: End::Return,
            })
        })
        .collect();
    m.indexed(
        &sig(abi::EVENT_VALUES, &[I32, F64, I32, I32, I32], &[], INDEXED),
        &lets(&plan.event_values.prefix),
        &branches,
        Tail::Nothing,
    )?;

    // model_event_apply(i, t, values, y, p), as written
    event_apply_function(&mut m, model)?;

    // model_selections(t, y, p, mask, out): the selections of the mask
    m.sequence(
        &sig(abi::SELECTIONS, &[F64, I32, I32, I32, I32], &[], VECTORS),
        &program_stmts(&plan.selections, selection),
    )?;

    m.selection_batch(model.states.len(), model.selections.len());

    // model_assign(t, y, p): every rule stored before the next one reads the memory, then the
    // constants
    let rules = &model.assignment_rules;
    let mut assign = program_stmts(&plan.assign, |k, e| {
        Stmt::Store(rules[k as usize].target, e)
    });
    assign.extend(constants);
    m.sequence(&sig(abi::ASSIGN, &[F64, I32, I32], &[], VECTORS), &assign)?;

    size_functions(&mut m, model, jacobian, discontinuities, plan.n_constants())?;
    if let Some(kernel) = lu {
        kernel.add(&mut m);
    }
    Ok(m.finish())
}

/// The root functions of `model_roots`: those of the triggers of the events in their order,
/// then those of the discontinuities of the math (`discontinuities`).
fn root_functions(model: &Model, discontinuities: &[Expr]) -> Vec<Expr> {
    model
        .events
        .iter()
        .flat_map(|e| e.root_functions())
        .chain(discontinuities.iter().cloned())
        .collect()
}

/// The root functions of the discontinuities of `model_roots` (their indices, ascending) which
/// are affine functions of the time alone ([`abi::ModelDescription::time_roots`]): `a·t + b`
/// with `a` and `b` of numbers
/// and of the parameters which no rule which varies assigns (one which reads the time, a state
/// or such a parameter, also through another rule). The parameters change only where the
/// integration starts again (a change, an event), where the engine locates the zeros again.
/// None for a model with delays, whose history marks the zeros CVODE locates.
pub fn time_roots(model: &Model, discontinuities: &[Expr], n_delays: u32) -> Vec<u32> {
    if n_delays != 0 {
        return Vec::new();
    }
    let mut varying = HashSet::new();
    for rule in &model.assignment_rules {
        // rules are in dependency order: a rule reads the ones before it
        let mut varies = false;
        rule.expr.visit_symbols(&mut |s| {
            varies |= !matches!(s, Symbol::Param(_)) || varying.contains(&s);
        });
        if varies {
            varying.insert(rule.target);
        }
    }
    let fixed = |s: Symbol| match s {
        Symbol::Param(i) => (i as usize) < model.parameters.len() && !varying.contains(&s),
        _ => false,
    };
    let first = root_functions(model, &[]).len();
    discontinuities
        .iter()
        .enumerate()
        .filter(|(_, root)| affine_in_time(root, &fixed) == Some(true))
        .map(|(index, _)| (first + index) as u32)
        .collect()
}

/// Whether `expr` is an affine function of the time whose coefficients read numbers and the
/// symbols `fixed` accepts alone: `Some(true)` for one which reads the time, `Some(false)` for
/// one which does not (a coefficient), `None` for anything else.
fn affine_in_time(expr: &Expr, fixed: &impl Fn(Symbol) -> bool) -> Option<bool> {
    match expr {
        Expr::Number(_) | Expr::Bool(_) => Some(false),
        Expr::Symbol(Symbol::Time) => Some(true),
        Expr::Symbol(s) => fixed(*s).then_some(false),
        Expr::Apply { op, args } => {
            let parts = args
                .iter()
                .map(|a| affine_in_time(a, fixed))
                .collect::<Option<Vec<bool>>>()?;
            let timed = parts.iter().filter(|t| **t).count();
            if timed == 0 {
                return (!matches!(op, Op::Delay | Op::HistoryQuery)).then_some(false);
            }
            match op {
                Op::Plus | Op::Minus => Some(true),
                Op::Times if timed == 1 => Some(true),
                Op::Divide if parts == [true, false] => Some(true),
                _ => None,
            }
        }
        Expr::Piecewise { pieces, otherwise } => {
            let coefficient = pieces
                .iter()
                .flat_map(|(value, condition)| [value, condition])
                .chain(otherwise.as_deref())
                .all(|e| affine_in_time(e, fixed) == Some(false));
            coefficient.then_some(false)
        }
    }
}

/// IDA's consistent-state projection holds differential states and parameters fixed. A root
/// that reads only those values and time has the same value before and after projection.
/// Returns false when history or the absence of mathematical discontinuities makes the
/// certificate inapplicable. Both code generators attach the proof to the compiled module.
pub fn roots_independent_of_algebraic(
    model: &Model,
    discontinuities: &[Expr],
    n_delays: u32,
) -> bool {
    if model.n_algebraic == 0 || discontinuities.is_empty() || n_delays != 0 {
        return false;
    }
    let Some(first_algebraic) = model.states.len().checked_sub(model.n_algebraic as usize) else {
        return false;
    };
    let depends = |expr: &Expr, assigned: &HashSet<Symbol>| {
        let mut dependent = false;
        expr.visit_symbols(&mut |s| {
            dependent |= match s {
                Symbol::State(i) => i as usize >= first_algebraic || assigned.contains(&s),
                Symbol::Param(i) => i as usize >= model.parameters.len() || assigned.contains(&s),
                Symbol::Time => false,
                Symbol::Derivative(_) | Symbol::Common(_) | Symbol::Constant(_) => true,
            }
        });
        dependent
    };
    let mut assigned = HashSet::new();
    for rule in &model.assignment_rules {
        // Rules are in dependency order, and IR construction has already expanded rateOf.
        if depends(&rule.expr, &assigned) {
            assigned.insert(rule.target);
        }
    }
    discontinuities.iter().all(|e| !depends(e, &assigned))
        && model
            .events
            .iter()
            .flat_map(Event::root_functions)
            .all(|e| !depends(&e, &assigned))
}

/// The sizes of the module of a model; the entries of the Jacobian are those of its pattern.
fn sizes(
    model: &Model,
    jacobian: &JacobianIr,
    discontinuities: &[Expr],
    n_constants: u32,
) -> ModelSizes {
    ModelSizes {
        states: model.states.len() as u32,
        parameters: model.parameters.len() as u32,
        selections: model.selections.len() as u32,
        jacobian_entries: jacobian.pattern().nnz() as u32,
        roots: model
            .events
            .iter()
            .map(|e| e.root_functions().len() as u32)
            .sum::<u32>()
            + discontinuities.len() as u32,
        constants: n_constants,
        events: model.events.len() as u32,
        assignments: model
            .events
            .iter()
            .map(|e| e.assignments.len() as u32)
            .collect(),
    }
}

/// The body of `model_event_apply` for the event `e`; the values are in the local 2.
///
/// As libroadrunner 2.11 (probed): the assignments are stored in document
/// order, those of compartments last; a species of a concentration gets the amount of its value
/// times its compartment as it is at its turn (a compartment the event assigns is still the one
/// before the event, one of an assignment rule follows the assignments before it); every other
/// species keeps its amount. For a species which stores its concentration (the target of a
/// rate rule) that is its concentration times its compartment before over after the event, when
/// the compartment changed (also through an assignment rule).
fn event_apply(model: &Model, e: &Event, f: &mut wasm::Body<'_>) {
    const VALUES: u32 = 2;
    let is_compartment = |s: Symbol| matches!(model.entity(s).kind, EntityKind::Compartment);
    let is_rule_target = |s: Symbol| model.assignment_rules.iter().any(|a| a.target == s);
    // the states which store a concentration, with their compartments
    let stored: Vec<(Symbol, Symbol)> = (0..model.states.len())
        .map(|i| Symbol::State(i as u32))
        .filter_map(|s| match &model.entity(s).kind {
            EntityKind::Species {
                compartment,
                value: SpeciesValue::Concentration,
                ..
            } => Some((s, *compartment)),
            _ => None,
        })
        .collect();
    let mut compartments: Vec<Symbol> = Vec::new();
    for (_, c) in &stored {
        if !compartments.contains(c) {
            compartments.push(*c);
        }
    }
    let lookup = |list: &[(Symbol, u32)], c: Symbol| {
        list.iter()
            .find(|(s, _)| *s == c)
            .map(|(_, l)| *l)
            .expect("a compartment of the list")
    };
    // the compartments before the assignments
    let mut rules_current = false;
    let before: Vec<(Symbol, u32)> = if compartments.is_empty() {
        Vec::new()
    } else {
        f.assign_locals(&model.assignment_rules);
        rules_current = true;
        compartments
            .iter()
            .map(|c| (*c, f.keep(&Expr::Symbol(*c))))
            .collect()
    };
    // the assignments in document order, the compartments last; the amounts of the species
    // which store their concentration are kept in locals until the compartments are known
    let mut amounts: Vec<(Symbol, u32, u32)> = Vec::new();
    let order = e
        .assignments
        .iter()
        .enumerate()
        .filter(|(_, a)| !is_compartment(a.target))
        .chain(
            e.assignments
                .iter()
                .enumerate()
                .filter(|(_, a)| is_compartment(a.target)),
        );
    for (j, a) in order {
        let j = j as u32;
        let Some(c) = a.compartment else {
            f.store_scaled(a.target, VALUES, Some(j), None, None);
            rules_current = false;
            continue;
        };
        // the compartment at the turn of this assignment
        if is_rule_target(c) && !rules_current {
            f.assign_locals(&model.assignment_rules);
            rules_current = true;
        }
        if stored.iter().any(|(s, _)| *s == a.target) {
            let now = f.keep(&Expr::Symbol(c));
            amounts.push((a.target, j, now));
        } else {
            let now = f.keep(&Expr::Symbol(c));
            f.store_scaled(a.target, VALUES, Some(j), Some(now), None);
            rules_current = false;
        }
    }
    if stored.is_empty() {
        f.forget_rules();
        return;
    }
    // the compartments after the assignments
    f.assign_locals(&model.assignment_rules);
    let after: Vec<(Symbol, u32)> = compartments
        .iter()
        .map(|c| (*c, f.keep(&Expr::Symbol(*c))))
        .collect();
    f.forget_rules();
    for (s, c) in &stored {
        let to = lookup(&after, *c);
        match amounts.iter().find(|(t, _, _)| t == s) {
            // value * now / after, the value itself when the compartment did not change
            Some((_, j, now)) => f.store_rescaled(*s, VALUES, Some(*j), *now, to),
            // the amount is kept: y * before / after, when the compartment changed
            None => f.store_rescaled(*s, VALUES, None, lookup(&before, *c), to),
        }
    }
}

/// The values of the parameters and states as loaded, `(p, y)`: the defaults, then the initial
/// evaluations at the time 0, evaluated natively with the operations of `model_init`, so they
/// are its bits.
pub fn initial_values(model: &Model) -> (Vec<f64>, Vec<f64>) {
    let mut p: Vec<f64> = model.parameters.iter().map(|e| e.default).collect();
    let mut y: Vec<f64> = model.states.iter().map(|e| e.default).collect();
    if !wasm::delay_sites(model, &[]).is_empty() {
        for a in &model.initial {
            let value = historical_initial(model, &a.expr, 0.0, &y, &p, 0);
            match a.target {
                Symbol::State(i) => y[i as usize] = value,
                Symbol::Param(i) => p[i as usize] = value,
                _ => unreachable!("only entities take initial values"),
            }
        }
        return (p, y);
    }
    for a in &model.initial {
        let value = math::eval(&a.expr, &|s| match s {
            Symbol::State(i) => y[i as usize],
            Symbol::Param(i) => p[i as usize],
            Symbol::Time => 0.0,
            Symbol::Derivative(_) => unreachable!("an initial value reads no derivative"),
            Symbol::Common(_) | Symbol::Constant(_) => {
                unreachable!("an initial value as written reads no symbol of the optimizer")
            }
        });
        match a.target {
            Symbol::State(i) => y[i as usize] = value,
            Symbol::Param(i) => p[i as usize] = value,
            Symbol::Time | Symbol::Derivative(_) | Symbol::Common(_) | Symbol::Constant(_) => {
                unreachable!("{:?} is no target", a.target)
            }
        }
    }
    (p, y)
}

// The native initial-value metadata follows the same historical dependency closure as Wasm.
fn historical_initial(
    model: &Model,
    expr: &Expr,
    t: f64,
    y: &[f64],
    p: &[f64],
    depth: usize,
) -> f64 {
    sbmlsim_ir::eval::eval_history(
        expr,
        &|s| match s {
            Symbol::Time => t,
            Symbol::State(i) => y[i as usize],
            Symbol::Param(i) => p[i as usize],
            _ => unreachable!("unoptimized initial history"),
        },
        &|operand, lag| {
            if !lag.is_finite() || lag < 0. || depth >= abi::history::MAX_FRAMES {
                return f64::NAN;
            }
            let past = t - lag;
            if lag == 0.0 {
                return historical_initial(model, operand, t, y, p, depth + 1);
            }
            let mut hy: Vec<_> = model.states.iter().map(|s| s.default).collect();
            let mut hp: Vec<_> = model.parameters.iter().map(|s| s.default).collect();
            for a in wasm::closure(&model.initial, operand) {
                let v = historical_initial(model, &a.expr, past, &hy, &hp, depth + 1);
                match a.target {
                    Symbol::State(i) => hy[i as usize] = v,
                    Symbol::Param(i) => hp[i as usize] = v,
                    _ => unreachable!("only entities take initial values"),
                }
            }
            historical_initial(model, operand, past, &hy, &hp, depth + 1)
        },
    )
}

/// The compiler and its version which [`ModelDescription::compiler`] records (the version of the
/// workspace, which the compiler crates share).
pub const COMPILER: &str = concat!("sbmlsim-compiler ", env!("CARGO_PKG_VERSION"));

/// The description of a model with the Jacobian `jacobian` (and `jacobian_p`, the pattern of
/// its `model_jac_p`), the root functions of its discontinuities ([`Model::discontinuity_roots`]),
/// its number of constants (`optimize::Plan::n_constants` of the programs of its functions, 0
/// as written) and of the delays it reads (with the longest of them): the one of every target
/// of the model representation, `model.wasm` and the native code of `sbmlsim-c` alike.
pub fn description(
    model: &Model,
    jacobian: JacobianIr,
    jacobian_p: Option<abi::ParameterPattern>,
    discontinuities: &[Expr],
    n_constants: u32,
    n_delays: u32,
    max_delay: Option<f64>,
) -> ModelDescription {
    let history_roots = abi::history::ROOTS_PER_QUERY as u32 * n_delays;
    let n_roots = sizes(model, &jacobian, discontinuities, n_constants).roots + history_roots;
    let n_discontinuity_roots = discontinuities.len() as u32 + history_roots;
    let (p, y) = initial_values(model);
    let entity = |e: &sbmlsim_ir::Entity, initial: f64| Entity {
        id: e.id.clone(),
        kind: match &e.kind {
            EntityKind::Species {
                compartment,
                has_only_substance_units,
                value,
                ..
            } => abi::EntityKind::Species {
                compartment: model.entity(*compartment).id.clone(),
                has_only_substance_units: *has_only_substance_units,
                stores_concentration: *value == SpeciesValue::Concentration,
            },
            EntityKind::Compartment => abi::EntityKind::Compartment,
            EntityKind::Parameter => abi::EntityKind::Parameter,
            EntityKind::SpeciesReference => abi::EntityKind::SpeciesReference,
        },
        initial,
        settable: e.settable,
    };
    let time_dependent = time_dependent(model);
    ModelDescription {
        jacobian_p,
        contract: MODEL_CONTRACT.to_string(),
        compiler: COMPILER.to_string(),
        id: model.id.clone().unwrap_or_default(),
        n_algebraic: model.n_algebraic,
        n_delays,
        max_delay,
        states: model
            .states
            .iter()
            .zip(y)
            .map(|(e, v)| entity(e, v))
            .collect(),
        parameters: model
            .parameters
            .iter()
            .zip(p)
            .map(|(e, v)| entity(e, v))
            .collect(),
        selections: model
            .selections
            .iter()
            .enumerate()
            .map(|(index, s)| Selection {
                id: s.id.clone(),
                index: index as u32,
            })
            .collect(),
        jacobian: match jacobian {
            JacobianIr::Analytic { pattern, .. } => JacobianKind::Analytic(pattern),
            JacobianIr::ColoredDifference {
                pattern,
                colors,
                reason,
            } => JacobianKind::ColoredDifference {
                pattern,
                colors,
                reason,
            },
        },
        events: model
            .events
            .iter()
            .map(|e| EventInfo {
                id: e.id.clone().unwrap_or_default(),
                has_delay: e.delay.is_some(),
                has_priority: e.priority.is_some(),
                persistent: e.persistent,
                initial_value: e.initial_value,
                use_values_from_trigger_time: e.use_values_from_trigger_time,
                n_assignments: e.assignments.len() as u32,
                draws: e.draws.clone(),
            })
            .collect(),
        n_roots,
        n_discontinuity_roots,
        time_roots: time_roots(model, discontinuities, n_delays),
        n_constants,
        units: model.units.clone(),
        driven: model.driven.clone(),
        t_ref: model.t_ref,
        unit_definitions: model.unit_definitions.clone(),
        time_unit: model.time_unit.clone(),
        initial_assignments: initial_assignments(model),
        time_dependent,
        autonomous: !time_dependent && model.driven.is_empty(),
        draws: model.draws.clone(),
        stochastic: stochastic(model),
    }
}

/// The reactions of the model for a stochastic simulation: those of the representation, with
/// the driven species of the model among the refused features (their paths follow the time).
fn stochastic(model: &Model) -> Option<sbmlsim_abi::Stochastic> {
    let mut stochastic = model.stochastic.clone()?;
    if !model.driven.is_empty() {
        stochastic.refused.push("a driven species".to_string());
    }
    stochastic.propensity = model.propensity_laws().is_some();
    Some(stochastic)
}

/// The parameters, compartments and species references (no species) whose value as loaded an
/// initial assignment computes: the targets of the initial evaluations which no assignment rule
/// assigns, since the other initial evaluations of the model are those of the assignment rules
/// and the other quantity of a species ([`Model::initial`]). In the order of the states and then
/// of the parameters.
fn initial_assignments(model: &Model) -> Vec<String> {
    let ruled: Vec<Symbol> = model.assignment_rules.iter().map(|a| a.target).collect();
    let assigned = |symbol: Symbol| {
        model.initial.iter().any(|a| a.target == symbol) && !ruled.contains(&symbol)
    };
    let entities = model
        .states
        .iter()
        .enumerate()
        .map(|(i, e)| (Symbol::State(i as u32), e))
        .chain(
            model
                .parameters
                .iter()
                .enumerate()
                .map(|(i, e)| (Symbol::Param(i as u32), e)),
        );
    entities
        .filter(|(symbol, e)| !matches!(e.kind, EntityKind::Species { .. }) && assigned(*symbol))
        .map(|(_, e)| e.id.clone())
        .collect()
}

/// Whether a math of the model reads the time or a delay, or an event has a delay (sbmlsim's
/// `ModelSymbols.time_dependent`).
fn time_dependent(model: &Model) -> bool {
    fn reads_time(e: &Expr) -> bool {
        match e {
            Expr::Number(_) | Expr::Bool(_) => false,
            Expr::Symbol(s) => *s == Symbol::Time,
            Expr::Apply { op, args } => *op == Op::Delay || args.iter().any(reads_time),
            Expr::Piecewise { pieces, otherwise } => {
                pieces.iter().any(|(v, c)| reads_time(v) || reads_time(c))
                    || otherwise.as_deref().is_some_and(reads_time)
            }
        }
    }
    let events = model.events.iter().any(|e| {
        e.delay.is_some()
            || reads_time(&e.trigger)
            || e.priority.as_ref().is_some_and(reads_time)
            || e.assignments.iter().any(|a| reads_time(&a.value))
    });
    events
        || model.initial.iter().any(|a| reads_time(&a.expr))
        || model.assignment_rules.iter().any(|a| reads_time(&a.expr))
        || model.rates.iter().any(reads_time)
        || model.selections.iter().any(|s| reads_time(&s.expr))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MATH: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;

    /// `x' = -(b * c * x * 1)` with the rules `b = x * x + y` and `c = x * y + y` and `y' = 1`: an
    /// entry of `model_jac` reads both rules and their derivatives at once, one more local than
    /// any statement of another function (`model_selections` has five parameters); the rate as
    /// written (with `* 1`, which the optimizer folds) is the largest statement of `model_rhs`.
    fn product() -> Model {
        let xml = format!(
            r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">
<listOfParameters><parameter id="x" value="1" constant="false"/><parameter id="y" value="1" constant="false"/><parameter id="b" constant="false"/><parameter id="c" constant="false"/></listOfParameters>
<listOfRules>
<assignmentRule variable="b"><math {MATH}><apply><plus/><apply><times/><ci>x</ci><ci>x</ci></apply><ci>y</ci></apply></math></assignmentRule>
<assignmentRule variable="c"><math {MATH}><apply><plus/><apply><times/><ci>x</ci><ci>y</ci></apply><ci>y</ci></apply></math></assignmentRule>
<rateRule variable="x"><math {MATH}><apply><minus/><apply><times/><ci>b</ci><ci>c</ci><ci>x</ci><cn>1</cn></apply></apply></math></rateRule>
<rateRule variable="y"><math {MATH}><cn>1</cn></math></rateRule>
</listOfRules></model></sbml>"#
        );
        sbmlsim_ir::build(&sbmlsim_sbml::read(&xml).unwrap()).unwrap()
    }

    /// `x' = exp(x) + exp(x)`, `y' = exp(y) * exp(y)`: the common subexpressions add a local
    /// per rate to `model_rhs`.
    fn shared() -> Model {
        let xml = format!(
            r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">
<listOfParameters><parameter id="x" value="1" constant="false"/><parameter id="y" value="1" constant="false"/></listOfParameters>
<listOfRules>
<rateRule variable="x"><math {MATH}><apply><plus/><apply><exp/><ci>x</ci></apply><apply><exp/><ci>x</ci></apply></apply></math></rateRule>
<rateRule variable="y"><math {MATH}><apply><times/><apply><exp/><ci>y</ci></apply><apply><exp/><ci>y</ci></apply></apply></math></rateRule>
</listOfRules></model></sbml>"#
        );
        sbmlsim_ir::build(&sbmlsim_sbml::read(&xml).unwrap()).unwrap()
    }

    #[test]
    fn algebraic_projection_checks_every_root_and_transitive_rule() {
        let mut model = product();
        model.n_algebraic = 1;
        let time = Expr::Symbol(Symbol::Time);
        let differential = Expr::Symbol(Symbol::State(0));
        let algebraic = Expr::Symbol(Symbol::State(1));
        model.assignment_rules[0].expr = algebraic.clone();
        model.assignment_rules[1].expr = Expr::Symbol(model.assignment_rules[0].target);
        let rule_value = Expr::Symbol(model.assignment_rules[1].target);
        model.events.push(Event {
            id: None,
            draws: Vec::new(),
            trigger: differential.clone(),
            initial_value: false,
            persistent: true,
            use_values_from_trigger_time: true,
            delay: None,
            priority: None,
            assignments: vec![],
        });
        let eligible = |model: &Model, root: &Expr| {
            roots_independent_of_algebraic(model, std::slice::from_ref(root), 0)
        };
        assert!(eligible(&model, &time));
        assert!(!eligible(&model, &algebraic));
        assert!(!eligible(&model, &rule_value));
        model.events[0].trigger = rule_value;
        assert!(!eligible(&model, &time));
        model.assignment_rules[0].expr = differential;
        assert!(eligible(&model, &time));
        assert!(!roots_independent_of_algebraic(&model, &[], 0));
        assert!(!roots_independent_of_algebraic(
            &model,
            std::slice::from_ref(&time),
            1
        ));
        model.n_algebraic = 0;
        assert!(!eligible(&model, &time));
    }

    #[test]
    fn arithmetic_size_bound_preserves_the_written_limit_check() {
        let model = product();
        let jac = derive::jacobian(&model);
        let JacobianIr::Analytic {
            derivatives,
            entries,
            ..
        } = &jac
        else {
            panic!()
        };
        let fits = |limits| arithmetic_jac_fits(&model, derivatives, entries, limits);
        assert!(fits(Limits::default()));
        assert!(!fits(Limits {
            bytes: 100,
            ..Limits::default()
        }));
        assert!(!fits(Limits {
            locals: 4,
            ..Limits::default()
        }));
        // Find the tightest bounds accepted by the fast path. The actual function must fit.
        let mut limits = Limits {
            bytes: 0,
            locals: 4 + model.assignment_rules.len() + derivatives.len(),
            ..Limits::default()
        };
        while !fits(limits) {
            limits.bytes += 1;
        }
        let mut module = ModuleBuilder::default();
        module.limits = limits;
        written_jac(&mut module, &model, &jac).unwrap();
    }

    #[test]
    fn an_optimized_module_above_the_limits_has_no_common_subexpressions() {
        let m = shared();
        // the calls of mathlib (of math_exp) in model_rhs, the third function of the module
        let exps = |wasm: &[u8]| {
            let bodies: Vec<wasmparser::FunctionBody> = wasmparser::Parser::new(0)
                .parse_all(wasm)
                .filter_map(|p| match p.unwrap() {
                    wasmparser::Payload::CodeSectionEntry(body) => Some(body),
                    _ => None,
                })
                .collect();
            bodies[2]
                .get_operators_reader()
                .unwrap()
                .into_iter()
                .filter(|op| matches!(op.as_ref().unwrap(), wasmparser::Operator::Call { .. }))
                .count()
        };
        // with the common subexpressions model_rhs has 4 parameters and 1 local (exp(x), given
        // back after the rate of x and then exp(y)), model_jac 2 locals
        let (wasm, d) =
            emit_limited(&m, JacobianChoice::Auto, Limits::default(), true, true).unwrap();
        assert_eq!(exps(&wasm), 2);
        assert!(matches!(d.jacobian, JacobianKind::Analytic(_)));
        // above 5 locals (model_jac): without them, every exp of the code as written
        let limits = Limits {
            bytes: MAX_FUNCTION_BYTES,
            locals: 5,
            ..Limits::default()
        };
        let (wasm, d) = emit_limited(&m, JacobianChoice::Auto, limits, true, true).unwrap();
        assert_eq!(exps(&wasm), 4);
        assert!(matches!(d.jacobian, JacobianKind::Analytic(_)));
        let (written, _) = emit_limited(&m, JacobianChoice::Auto, limits, false, true).unwrap();
        assert_eq!(exps(&written), 4);
        // a module of 4 locals (the parameters) at most is an error with and without them
        let tight = Limits {
            bytes: MAX_FUNCTION_BYTES,
            locals: 3,
            ..Limits::default()
        };
        assert!(emit_limited(&m, JacobianChoice::Auto, tight, true, true).is_err());
    }

    /// The kind of the Jacobian and the description do not depend on the optimizer, at, below
    /// and above the limits of bytes and of locals, also where only `model_jac` as written is
    /// above them.
    #[test]
    fn the_jacobian_is_chosen_from_the_model_as_written() {
        let m = product();
        let mut limits: Vec<Limits> = (1..=10)
            .map(|locals| Limits {
                bytes: MAX_FUNCTION_BYTES,
                locals,
                ..Limits::default()
            })
            .collect();
        limits.extend((1..=200).map(|bytes| Limits {
            bytes,
            locals: MAX_LOCALS,
            ..Limits::default()
        }));
        let mut compared = 0;
        for limits in limits {
            for choice in [
                JacobianChoice::Auto,
                JacobianChoice::Analytic,
                JacobianChoice::DifferenceQuotient,
            ] {
                let written = emit_limited(&m, choice, limits, false, true);
                let optimized = emit_limited(&m, choice, limits, true, true);
                match (written, optimized) {
                    (Ok((_, a)), Ok((_, b))) => {
                        assert_eq!(a, b, "{limits:?} {choice:?}");
                        compared += 1;
                    }
                    (Err(a), Err(b)) => assert_eq!(a, b, "{limits:?} {choice:?}"),
                    // a function as written above the limits which the optimizer makes smaller
                    (Err(a), Ok((_, b))) => {
                        assert!(
                            !matches!(&a, CompileError::Unsupported { element, .. } if element == abi::JAC),
                            "{limits:?} {choice:?}: {a:?}"
                        );
                        assert_eq!(
                            b.jacobian.pattern(),
                            derive::jacobian(&m).pattern(),
                            "{limits:?} {choice:?}"
                        );
                    }
                    (Ok(_), Err(b)) => panic!("{limits:?} {choice:?}: only optimized {b:?}"),
                }
            }
        }
        assert!(compared > 300, "{compared}");

        // 6 locals: the entry of model_jac reads the rules b and c and a derivative (7 locals with
        // the parameters); the optimized module is within them (the rules are folded into the
        // entry with the common subexpressions or not), model_jac as written decides
        let limits = Limits {
            bytes: MAX_FUNCTION_BYTES,
            locals: 6,
            ..Limits::default()
        };
        let analytic = derive::jacobian(&m);
        let mut written = ModuleBuilder::default();
        written.limits = limits;
        assert!(written_jac(&mut written, &m, &analytic).is_err());
        let reason = "model_jac would be a function above the limits of WebAssembly engines (one \
                      statement: 132 bytes, 7 locals; at most 1000000 bytes and 6 locals)";
        for optimized in [false, true] {
            let (_, d) = emit_limited(&m, JacobianChoice::Auto, limits, optimized, true).unwrap();
            let JacobianKind::ColoredDifference { reason: r, .. } = &d.jacobian else {
                panic!("{:?}", d.jacobian)
            };
            assert_eq!(r, reason);
            let error =
                emit_limited(&m, JacobianChoice::Analytic, limits, optimized, true).unwrap_err();
            assert!(
                matches!(&error, CompileError::Unsupported { element, .. } if element == abi::JAC),
                "{error:?}"
            );
        }

        // bytes: where model_jac as written is above the limits and the optimized one within
        // them, the optimized module is the colored difference quotient as well
        let mut only_written = 0;
        for bytes in 1..=200 {
            let limits = Limits {
                bytes,
                locals: MAX_LOCALS,
                ..Limits::default()
            };
            let mut written = ModuleBuilder::default();
            written.limits = limits;
            let mut optimized = ModuleBuilder::default();
            optimized.limits = limits;
            let plan = optimize::plan(&m, &analytic, None, &m.discontinuity_roots(), true);
            let program = plan.jac.as_ref().unwrap();
            let out = |k, e| Stmt::StoreAt { ptr: 3, k, expr: e };
            let jac = sig(abi::JAC, &[F64, I32, I32, I32], &[], VECTORS);
            if written_jac(&mut written, &m, &analytic).is_err()
                && optimized
                    .sequence(&jac, &program_stmts(program, out))
                    .is_ok()
            {
                only_written += 1;
                if let Ok((_, d)) = emit_limited(&m, JacobianChoice::Auto, limits, true, true) {
                    assert!(
                        matches!(d.jacobian, JacobianKind::ColoredDifference { .. }),
                        "{bytes}"
                    );
                }
            }
        }
        assert!(only_written > 0);
    }

    #[test]
    fn a_model_jac_above_the_limits_is_the_difference_quotient_under_auto() {
        let m = product();
        let JacobianIr::Analytic { derivatives, .. } = derive::jacobian(&m) else {
            panic!()
        };
        assert_eq!(derivatives.len(), 2);
        // 4 parameters of model_jac, the rules and a derivative: 7 locals; every other
        // function has at most 6 (model_selections: 5 parameters, the rules given back early)
        let limits = Limits {
            bytes: MAX_FUNCTION_BYTES,
            locals: 6,
            ..Limits::default()
        };
        let (_, d) = emit_limited(&m, JacobianChoice::Auto, limits, false, true).unwrap();
        let JacobianKind::ColoredDifference {
            pattern, reason, ..
        } = &d.jacobian
        else {
            panic!("{:?}", d.jacobian)
        };
        assert_eq!(pattern.row_idx, [0, 0]);
        assert_eq!(
            reason,
            "model_jac would be a function above the limits of WebAssembly engines (one \
             statement: 132 bytes, 7 locals; at most 1000000 bytes and 6 locals)"
        );
        // the analytic Jacobian asked for is refused with the error of the limits
        let error = emit_limited(&m, JacobianChoice::Analytic, limits, false, true).unwrap_err();
        assert!(
            matches!(&error, CompileError::Unsupported { element, .. } if element == abi::JAC),
            "{error:?}"
        );
        // within the limits it is analytic
        let (_, d) =
            emit_limited(&m, JacobianChoice::Auto, Limits::default(), false, true).unwrap();
        assert!(matches!(d.jacobian, JacobianKind::Analytic(_)));
        // a function other than model_jac above the limits stays an error
        let tight = Limits {
            bytes: MAX_FUNCTION_BYTES,
            locals: 4,
            ..Limits::default()
        };
        let error = emit_limited(&m, JacobianChoice::Auto, tight, false, true).unwrap_err();
        assert!(
            matches!(&error, CompileError::Unsupported { element, .. } if element != abi::JAC),
            "{error:?}"
        );
    }
}
