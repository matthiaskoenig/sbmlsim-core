//! The JIT target: the functions of `model/2` and the kernels of the sparse solver of a model,
//! compiled in the process with [Cranelift](https://cranelift.dev) into native code of the
//! signatures of the C target, so a [`CModel`] calls them as it calls a library of the C
//! target, without a C compiler.
//!
//! The functions are those of the C of [`crate::generate`] from the same programs of the
//! optimizer (`emit.rs`, `prepare_ordinary`): the same operations in the same order, the
//! functions of mathlib for `exp`, `log`, `pow` and the others (`expr.rs`), and neither fused
//! multiply adds nor any other rewrite which is not exact, so a model gives the bits of the C
//! target, and of `model.wasm`, and simulates to the bits and the counters of either. The
//! kernels of the sparse solver are the operations of `Numeric::write_refactor` and
//! `Numeric::write_solve` of `sbmlsim-sparse-lu` (`kernel.rs`), as the C target writes them.
//!
//! A model which reads its history (delay) is refused ([`CError::JitUnsupported`]): the C target
//! compiles it. The JIT takes milliseconds for a small model and half a second for one of
//! hundreds of states, where the C compiler takes seconds to minutes, and its code runs at
//! about the speed of the C (`docs/rust.md`, The JIT target).

mod expr;
mod kernel;

use std::collections::HashMap;
use std::sync::Arc;

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{AbiParam, InstBuilder, MemFlagsData, Signature, Value, types};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Linkage, Module, default_libcall_names};
use sbmlsim_abi::{JacobianChoice, ModelDescription, ModelSizes};
use sbmlsim_engine::ModelFns as _;
use sbmlsim_ir::optimize::{Plan, Program};
use sbmlsim_ir::{Model, Symbol};
use sbmlsim_sparse_lu::{Kernel, Numeric, RefactorFn, SolveFn};

use crate::CError;
use crate::model::{Callback, Code as ModelCode, Functions};
use expr::{Access, Body, EventBody, F64, MATH, math_address};

/// The machine code of a model, which lives as long as a clone of its [`CModel`]: the module of
/// its functions and the module of the kernels of its sparse solver.
pub(crate) struct Code {
    modules: Vec<JITModule>,
    direct: DirectSelections,
}

/// (output, source) pairs for selections that are plain memory reads. Emitting two
/// basic blocks per weight made register allocation dominate large model loads.
/// Computed outputs still use the masked callback, including assignment rules.
#[derive(Default)]
struct DirectSelections {
    states: Vec<(u32, u32)>,
    parameters: Vec<(u32, u32)>,
}

impl Code {
    pub(crate) fn copy_selections(&self, y: &[f64], p: &[f64], mask: &[u8], out: &mut [f64]) {
        for (copies, source) in [(&self.direct.states, y), (&self.direct.parameters, p)] {
            for &(dst, src) in copies {
                if mask[dst as usize] != 0 {
                    out[dst as usize] = source[src as usize];
                }
            }
        }
    }
}

// SAFETY: the module is only touched again to free its memory when the last clone of the
// model which calls its functions is dropped; its functions are pure functions of their
// arguments and callable from any thread.
unsafe impl Send for Code {}
unsafe impl Sync for Code {}

impl Drop for Code {
    fn drop(&mut self) {
        for module in self.modules.drain(..) {
            // SAFETY: no function of the module is called again: the model which held their
            // addresses is gone with its last clone, which held this code.
            unsafe { module.free_memory() };
        }
    }
}

/// A model the JIT compiled: its functions and its description.
#[derive(Debug, Clone)]
pub struct JitModel {
    /// The functions, as the [`ModelFns`](sbmlsim_engine::ModelFns) of the engine.
    pub model: crate::CModel,
    /// The description of the model, the one the C target gives it.
    pub description: ModelDescription,
}

/// The JIT of the SBML document `sbml` (see [`crate::generate`]).
pub fn jit(sbml: &str) -> Result<JitModel, CError> {
    let doc = sbmlsim_sbml::read(sbml).map_err(|e| CError::Model(e.to_string()))?;
    jit_document(&doc, &[], false)
}

/// The JIT of a parsed document with the species `driven` driven and optional analytic
/// parameter derivatives, as [`crate::generate_document_with_parameter_jacobian`].
pub fn jit_document(
    document: &sbmlsim_sbml::Document,
    driven: &[String],
    parameter_jacobian: bool,
) -> Result<JitModel, CError> {
    jit_document_with_options(
        document,
        driven,
        true,
        JacobianChoice::Auto,
        parameter_jacobian,
    )
}

/// The JIT with the options of [`crate::generate_document_with_options`].
pub fn jit_document_with_options(
    document: &sbmlsim_sbml::Document,
    driven: &[String],
    optimize: bool,
    jacobian: JacobianChoice,
    parameter_jacobian: bool,
) -> Result<JitModel, CError> {
    let model = crate::emit::document_model(document, driven)?;
    jit_model_with_options(&model, optimize, jacobian, parameter_jacobian)
}

/// The JIT of a model representation.
pub fn jit_model(model: &Model) -> Result<JitModel, CError> {
    jit_model_with_options(model, true, JacobianChoice::Auto, false)
}

/// The JIT of a model representation with the options of
/// [`crate::generate_document_with_options`].
pub fn jit_model_with_options(
    model: &Model,
    optimize: bool,
    jacobian: JacobianChoice,
    parameter_jacobian: bool,
) -> Result<JitModel, CError> {
    let discontinuities = model
        .try_discontinuity_roots()
        .map_err(|e| CError::Model(e.to_string()))?;
    if crate::emit::reads_history(model, &discontinuities) {
        return Err(CError::JitUnsupported {
            feature: "a model which reads its history (delay)".to_string(),
        });
    }
    let ((plan, refresh), description, independent_roots) = crate::emit::prepare_ordinary(
        model,
        optimize,
        jacobian,
        parameter_jacobian,
        &discontinuities,
    )?;
    let numeric = crate::lu_kernel::kernel_numeric(&description);
    // a panic of Cranelift (an unsupported host) is an error of the JIT, which a caller can
    // answer with the C target
    let compiled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        compile(
            model,
            &plan,
            refresh.as_ref(),
            &description,
            numeric.as_ref(),
        )
    }))
    .map_err(|panic| {
        let message = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("a panic");
        CError::Jit(format!("Cranelift panicked: {message}"))
    })??;
    let (functions, kernel, code) = compiled;
    let sizes = ModelSizes::of(&description);
    let roots_independent_of_algebraic = description.n_algebraic > 0
        && description.n_discontinuity_roots > 0
        && description.n_delays == 0
        && independent_roots;
    let model = crate::CModel::assemble(
        functions,
        sizes,
        roots_independent_of_algebraic,
        kernel,
        false,
        ModelCode::Jit(Arc::new(code)),
    );
    debug_assert_eq!(model.sizes(), ModelSizes::of(&description));
    Ok(JitModel { model, description })
}

/// The types of the parameters of a function: `f` an `f64`, `i` an `i32`, `p` a pointer.
fn signature(module: &JITModule, params: &str, ret: Option<types::Type>) -> Signature {
    let pointer = module.target_config().pointer_type();
    let mut sig = module.make_signature();
    for c in params.chars() {
        sig.params.push(AbiParam::new(match c {
            'f' => F64,
            'i' => types::I32,
            'p' => pointer,
            _ => unreachable!("{c} is no type of a parameter"),
        }));
    }
    if let Some(ret) = ret {
        sig.returns.push(AbiParam::new(ret));
    }
    sig
}

/// The module being compiled: its functions as they are defined.
struct Unit {
    module: JITModule,
    math: HashMap<&'static str, FuncId>,
    builder: FunctionBuilderContext,
    n_params: u32,
    count: usize,
}

impl Unit {
    /// An empty module for the machine, of the optimization level `opt_level` of Cranelift, for
    /// a model of `n_params` parameters.
    fn new(opt_level: &str, n_params: u32) -> Result<Unit, CError> {
        let mut flags = settings::builder();
        flags.set("opt_level", opt_level).map_err(jit_error)?;
        let verifier = if cfg!(debug_assertions) {
            "true"
        } else {
            "false"
        };
        flags.set("enable_verifier", verifier).map_err(jit_error)?;
        flags
            .set("use_colocated_libcalls", "false")
            .map_err(jit_error)?;
        flags.set("is_pic", "false").map_err(jit_error)?;
        let isa = cranelift_native::builder()
            .map_err(jit_error)?
            .finish(settings::Flags::new(flags))
            .map_err(jit_error)?;
        let mut builder = JITBuilder::with_isa(isa, default_libcall_names());
        for (name, _) in MATH {
            builder.symbol(name, math_address(name));
        }
        builder.symbol("tanh_batch", expr::tanh_batch as *const u8);
        let mut module = JITModule::new(builder);
        let mut math = HashMap::new();
        let sig = signature(&module, "pi", None);
        let tanh = module
            .declare_function("tanh_batch", Linkage::Import, &sig)
            .map_err(jit_error)?;
        math.insert("tanh_batch", tanh);
        for (name, arity) in MATH {
            let mut sig = module.make_signature();
            sig.params.extend((0..arity).map(|_| AbiParam::new(F64)));
            sig.returns.push(AbiParam::new(F64));
            let id = module
                .declare_function(name, Linkage::Import, &sig)
                .map_err(jit_error)?;
            math.insert(name, id);
        }
        Ok(Unit {
            module,
            math,
            builder: FunctionBuilderContext::new(),
            n_params,
            count: 0,
        })
    }

    /// Defines a function of `params` (see [`signature`]) whose body `body` writes from the
    /// values of its parameters.
    fn define(
        &mut self,
        params: &str,
        ret: Option<types::Type>,
        body: impl FnOnce(
            &mut FunctionBuilder<'_>,
            &mut JITModule,
            &HashMap<&'static str, FuncId>,
            &[Value],
        ) -> Result<(), CError>,
    ) -> Result<FuncId, CError> {
        let sig = signature(&self.module, params, ret);
        let mut ctx = self.module.make_context();
        ctx.func.signature = sig.clone();
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut self.builder);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            b.seal_block(entry);
            let args = b.block_params(entry).to_vec();
            body(&mut b, &mut self.module, &self.math, &args)?;
            b.seal_all_blocks();
            b.finalize(self.module.target_config());
        }
        self.count += 1;
        let id = self
            .module
            .declare_function(&format!("f{}", self.count), Linkage::Local, &sig)
            .map_err(jit_error)?;
        self.module
            .define_function(id, &mut ctx)
            .map_err(|e| CError::Jit(format!("{e:?}")))?;
        self.module.clear_context(&mut ctx);
        Ok(id)
    }

    /// A function of `params` whose body is a [`Body`] of `access` with the arguments `t`,
    /// `y` and `p` at the positions `at` (`None` for one it does not have).
    fn function(
        &mut self,
        params: &str,
        ret: Option<types::Type>,
        access: Access,
        at: [Option<usize>; 3],
        body: impl FnOnce(&mut Body<'_, '_>, &[Value]) -> Result<(), CError>,
    ) -> Result<FuncId, CError> {
        let n_params = self.n_params;
        self.define(params, ret, |b, module, math, args| {
            let pick = |i: Option<usize>| i.map(|i| args[i]);
            let mut body_ = Body::new(
                b,
                module,
                math,
                access,
                n_params,
                pick(at[0]),
                pick(at[1]),
                pick(at[2]),
            );
            body(&mut body_, args)
        })
    }
}

fn jit_error(e: impl std::fmt::Display) -> CError {
    CError::Jit(e.to_string())
}

/// The function of `(t, y, p, out)` of `program`: its outputs into `out`.
fn vectors(unit: &mut Unit, program: &Program) -> Result<FuncId, CError> {
    unit.function(
        "fppp",
        None,
        Access::Pure,
        [Some(0), Some(1), Some(2)],
        |b, args| {
            let out = args[3];
            b.program(program, |b, k, e| b.store_output(out, k, e))?;
            b.b.ins().return_(&[]);
            Ok(())
        },
    )
}

/// A switch on the event index `i` over `cases`: the body of a case writes its block and
/// ends it (a return); then the default block is current.
fn switch(
    b: &mut Body<'_, '_>,
    i: Value,
    cases: &[usize],
    mut case: impl FnMut(&mut Body<'_, '_>, usize) -> Result<(), CError>,
) -> Result<(), CError> {
    let mut sw = Switch::new();
    let default = b.b.create_block();
    let blocks: Vec<_> = cases
        .iter()
        .map(|&k| {
            let block = b.b.create_block();
            sw.set_entry(k as u128, block);
            (k, block)
        })
        .collect();
    sw.emit(b.b, i, default);
    for (k, block) in blocks {
        b.b.switch_to_block(block);
        b.open();
        case(b, k)?;
        b.close();
    }
    b.b.switch_to_block(default);
    Ok(())
}

type Compiled = (Functions, Option<Kernel>, Code);

/// The function pointer `F` of the address of a compiled function.
///
/// # Safety
///
/// The function at `address` has the signature of `F`.
unsafe fn cast<F: Copy>(address: *const u8) -> F {
    assert_eq!(size_of::<F>(), size_of::<*const u8>());
    // SAFETY: `F` is a function pointer of the size of an address, of the function there
    unsafe { std::mem::transmute_copy(&address) }
}

fn compile(
    model: &Model,
    plan: &Plan,
    constants_after_assign: Option<&Program>,
    description: &ModelDescription,
    numeric: Option<&Numeric>,
) -> Result<Compiled, CError> {
    let mut unit = Unit::new("speed", model.parameters.len() as u32)?;

    // defaults(p, y)
    let defaults = unit.function(
        "pp",
        None,
        Access::Mutating,
        [None, Some(1), Some(0)],
        |b, _| {
            let m = model;
            for (i, e) in m.parameters.iter().enumerate() {
                let v = b.num(e.default);
                b.store_value_at(Symbol::Param(i as u32), v);
            }
            for (i, e) in m.states.iter().enumerate() {
                let v = b.num(e.default);
                b.store_value_at(Symbol::State(i as u32), v);
            }
            b.b.ins().return_(&[]);
            Ok(())
        },
    )?;

    // init(t, p, y, fixed): each initial evaluation unless its target is fixed, then the
    // constants
    let init = unit.function(
        "fppp",
        None,
        Access::Mutating,
        [Some(0), Some(2), Some(1)],
        |b, args| {
            let fixed = args[3];
            let m = model;
            for (a, program) in m.initial.iter().zip(&plan.init) {
                let k = match a.target {
                    Symbol::Param(i) => i,
                    Symbol::State(i) => m.parameters.len() as u32 + i,
                    other => unreachable!("{other:?} is no target"),
                };
                let flag =
                    b.b.ins()
                        .uload8(types::I32, MemFlagsData::trusted(), fixed, k as i32);
                let evaluate = b.b.create_block();
                let next = b.b.create_block();
                b.b.ins().brif(flag, next, &[], evaluate, &[]);
                b.b.seal_block(evaluate);
                b.b.switch_to_block(evaluate);
                b.open();
                let target = a.target;
                b.program(program, |b, _, e| b.store_symbol(target, e))?;
                b.close();
                b.b.ins().jump(next, &[]);
                b.b.seal_block(next);
                b.b.switch_to_block(next);
            }
            b.program(&plan.constants, |b, k, e| {
                b.store_symbol(Symbol::Constant(k), e)
            })?;
            b.b.ins().return_(&[]);
            Ok(())
        },
    )?;

    // rhs, jac, roots of (t, y, p, out); a model without an analytic Jacobian has an empty one
    let empty = Program::default();
    let rhs = vectors(&mut unit, &plan.rhs)?;
    let jac = vectors(&mut unit, plan.jac.as_ref().unwrap_or(&empty))?;
    let roots = vectors(&mut unit, &plan.roots)?;

    // jac_p_checked(i, t, y, p, out, len): the column of a parameter, refused unless `len` is
    // its length
    let jac_p = match &description.jacobian_p {
        Some(pattern) => Some(unit.function(
            "ifpppi",
            Some(types::I32),
            Access::Pure,
            [Some(1), Some(2), Some(3)],
            |b, args| {
                let (i, out, len) = (args[0], args[4], args[5]);
                b.program(&plan.jac_p.prefix, |_, _, _| unreachable!("a let"))?;
                let cases: Vec<usize> = plan
                    .jac_p
                    .branches
                    .iter()
                    .enumerate()
                    .filter_map(|(j, c)| c.as_ref().map(|_| j))
                    .collect();
                switch(b, i, &cases, |b, j| {
                    let rows = pattern.rows(j).len() as i64;
                    let wrong = b.b.ins().icmp_imm_u(IntCC::NotEqual, len, rows);
                    let refuse = b.b.create_block();
                    let write = b.b.create_block();
                    b.b.ins().brif(wrong, refuse, &[], write, &[]);
                    b.b.seal_block(refuse);
                    b.b.seal_block(write);
                    b.b.switch_to_block(refuse);
                    let zero = b.b.ins().iconst(types::I32, 0);
                    b.b.ins().return_(&[zero]);
                    b.b.switch_to_block(write);
                    let column = plan.jac_p.branches[j].as_ref().expect("a column");
                    b.program(column, |b, k, e| b.store_output(out, k, e))?;
                    let one = b.b.ins().iconst(types::I32, 1);
                    b.b.ins().return_(&[one]);
                    Ok(())
                })?;
                // return i < columns && len == 0
                let columns = pattern.columns() as i64;
                let inside = b.b.ins().icmp_imm_u(IntCC::UnsignedLessThan, i, columns);
                let empty = b.b.ins().icmp_imm_u(IntCC::Equal, len, 0);
                let both = b.b.ins().band(inside, empty);
                let result = b.b.ins().uextend(types::I32, both);
                b.b.ins().return_(&[result]);
                Ok(())
            },
        )?),
        None => None,
    };

    // the functions of an event index: trigger, priority, delay
    let indexed = |unit: &mut Unit, part: &sbmlsim_ir::optimize::Branches, boolean: bool| {
        let ret = if boolean { types::I32 } else { F64 };
        unit.function(
            "ifpp",
            Some(ret),
            Access::Pure,
            [Some(1), Some(2), Some(3)],
            |b, args| {
                let i = args[0];
                b.program(&part.prefix, |_, _, _| unreachable!("a let"))?;
                let cases: Vec<usize> = part
                    .branches
                    .iter()
                    .enumerate()
                    .filter_map(|(k, c)| c.as_ref().map(|_| k))
                    .collect();
                switch(b, i, &cases, |b, k| {
                    let branch = part.branches[k].as_ref().expect("a branch");
                    let mut returned = false;
                    b.program(branch, |b, _, e| {
                        if returned {
                            return Ok(());
                        }
                        returned = true;
                        let v = if boolean {
                            let c = b.boolean(e)?;
                            b.b.ins().uextend(types::I32, c)
                        } else {
                            b.value(e)?
                        };
                        b.b.ins().return_(&[v]);
                        Ok(())
                    })?;
                    assert!(returned, "the branch of event {k} returns its value");
                    Ok(())
                })?;
                let tail = if boolean {
                    b.b.ins().iconst(types::I32, 0)
                } else {
                    b.num(0.0)
                };
                b.b.ins().return_(&[tail]);
                Ok(())
            },
        )
    };
    let trigger = indexed(&mut unit, &plan.trigger, true)?;
    let priority = indexed(&mut unit, &plan.priority, false)?;
    let delay = indexed(&mut unit, &plan.delay, false)?;
    // propensity(i, t, y, p): the kinetic law of a reaction of a stochastic simulation
    let propensity = if description
        .stochastic
        .as_ref()
        .is_some_and(|s| s.propensity)
    {
        Some(indexed(&mut unit, &plan.propensity, false)?)
    } else {
        None
    };

    // event_values(i, t, y, p, out)
    let event_values = unit.function(
        "ifppp",
        None,
        Access::Pure,
        [Some(1), Some(2), Some(3)],
        |b, args| {
            let (i, out) = (args[0], args[4]);
            b.program(&plan.event_values.prefix, |_, _, _| unreachable!("a let"))?;
            let cases: Vec<usize> = (0..plan.event_values.branches.len()).collect();
            switch(b, i, &cases, |b, k| {
                let branch = plan.event_values.branches[k]
                    .as_ref()
                    .expect("every event has its values");
                b.program(branch, |b, j, e| b.store_output(out, j, e))?;
                b.b.ins().return_(&[]);
                Ok(())
            })?;
            b.b.ins().return_(&[]);
            Ok(())
        },
    )?;

    // event_apply(i, t, values, y, p), as written
    let event_apply = unit.function(
        "ifppp",
        None,
        Access::Mutating,
        [Some(1), Some(3), Some(4)],
        |b, args| {
            let (i, values) = (args[0], args[2]);
            let m = model;
            let cases: Vec<usize> = (0..m.events.len()).collect();
            switch(b, i, &cases, |b, k| {
                let mut sink = EventBody {
                    body: b,
                    values,
                    error: None,
                };
                crate::emit::event_apply(m, &m.events[k], &mut sink);
                if let Some(e) = sink.error {
                    return Err(e);
                }
                b.b.ins().return_(&[]);
                Ok(())
            })?;
            b.b.ins().return_(&[]);
            Ok(())
        },
    )?;

    // selections(t, y, p, mask, out): the selections of the mask
    let mut direct = DirectSelections::default();
    let selections = unit.function(
        "fpppp",
        None,
        Access::Pure,
        [Some(0), Some(1), Some(2)],
        |b, args| {
            let (mask, out) = (args[3], args[4]);
            b.program(&plan.selections, |b, k, e| {
                match b.direct_selection(e) {
                    Some(Symbol::State(i)) => {
                        direct.states.push((k, i));
                        return Ok(());
                    }
                    Some(Symbol::Param(i)) => {
                        direct.parameters.push((k, i));
                        return Ok(());
                    }
                    _ => {}
                }
                let flag =
                    b.b.ins()
                        .uload8(types::I32, MemFlagsData::trusted(), mask, k as i32);
                let write = b.b.create_block();
                let next = b.b.create_block();
                b.b.ins().brif(flag, write, &[], next, &[]);
                b.b.seal_block(write);
                b.b.switch_to_block(write);
                b.open();
                b.store_output(out, k, e)?;
                b.close();
                b.b.ins().jump(next, &[]);
                b.b.seal_block(next);
                b.b.switch_to_block(next);
                Ok(())
            })?;
            b.b.ins().return_(&[]);
            Ok(())
        },
    )?;

    // assign(t, y, p): every rule stored before the next one reads the memory, then the
    // constants
    let assign = unit.function(
        "fpp",
        None,
        Access::Mutating,
        [Some(0), Some(1), Some(2)],
        |b, _| {
            let m = model;
            let rules = &m.assignment_rules;
            b.program(&plan.assign, |b, k, e| {
                b.store_symbol(rules[k as usize].target, e)
            })?;
            b.program(
                constants_after_assign.unwrap_or(&plan.constants),
                |b, k, e| b.store_symbol(Symbol::Constant(k), e),
            )?;
            b.b.ins().return_(&[]);
            Ok(())
        },
    )?;

    // the kernels of the sparse solver, in a module of their own without the optimizations of
    // Cranelift: the operations are straight-line code already, which its optimizer only
    // reorders into longer lives of values (twice the time of a refactorization of a model of
    // 500 states, and twice the time of its compilation)
    let mut kernels = Unit::new("none", 0)?;
    let kernel_ids = match numeric {
        Some(numeric) => {
            let refactor = kernels.define("ppppppfi", Some(types::I32), |b, _, _, args| {
                kernel::refactor(b, args, numeric);
                Ok(())
            })?;
            let solve = kernels.define("pppppp", None, |b, _, _, args| {
                kernel::solve(b, args, numeric);
                Ok(())
            })?;
            Some((numeric.fingerprint(), refactor, solve))
        }
        None => None,
    };

    let mut module = unit.module;
    module.finalize_definitions().map_err(jit_error)?;
    let mut kernel_module = kernels.module;
    kernel_module.finalize_definitions().map_err(jit_error)?;
    let address = |id: FuncId| module.get_finalized_function(id);
    let kernel_address = |id: FuncId| kernel_module.get_finalized_function(id);
    // SAFETY: every function has the signature of the field it is transmuted to (the
    // parameters of its `define` above), the one of the function of the C target of the name.
    let functions = unsafe {
        Functions {
            defaults: cast(address(defaults)),
            init: Callback::Plain(cast(address(init))),
            rhs: Callback::Plain(cast(address(rhs))),
            jac: Callback::Plain(cast(address(jac))),
            jac_p: jac_p.map(|id| cast(address(id))),
            roots: Callback::Plain(cast(address(roots))),
            trigger: Callback::Plain(cast(address(trigger))),
            priority: Callback::Plain(cast(address(priority))),
            delay: Callback::Plain(cast(address(delay))),
            propensity: propensity.map(|id| cast(address(id))),
            event_values: Callback::Plain(cast(address(event_values))),
            event_apply: Callback::Plain(cast(address(event_apply))),
            selections: Callback::Plain(cast(address(selections))),
            assign: Callback::Plain(cast(address(assign))),
        }
    };
    let kernel = kernel_ids.map(|(fingerprint, refactor, solve)| Kernel {
        fingerprint,
        // SAFETY: the signatures of `RefactorFn` and `SolveFn` (`define` above)
        refactor: unsafe { cast::<RefactorFn>(kernel_address(refactor)) },
        solve: unsafe { cast::<SolveFn>(kernel_address(solve)) },
    });
    Ok((
        functions,
        kernel,
        Code {
            modules: vec![module, kernel_module],
            direct,
        },
    ))
}
