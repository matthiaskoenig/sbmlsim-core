//! The CUDA target: a model with the Rosenbrock integrator Rodas3 as one CUDA C source, a kernel
//! which advances any number of points (the voxels of a tissue) from `t0` to `t1`, one thread
//! per point.
//!
//! [`generate_cuda`] writes one source over the floating type `REAL` (a macro, `double` unless
//! the compilation defines it, `-DREAL=float`; every literal of the source is cast to it, so a
//! `float` build computes nothing in `double`): the math of the model (`emit.rs` in
//! [`Flavour::Real`]), the constants, the right hand side, the derivative of the right hand side
//! in the time for a model whose rates depend on it, the Jacobian written into the slots of its
//! sparse LU as `I/(gamma h) - J`, the straight-line factorization and solve of that LU
//! ([`SymbolicLu`] in the order of [`min_degree_order`]), then the integrator
//! (`include/sbmlsim_rodas3.h`, written once for every model, its functions and macros of the
//! prefix of the model, `<prefix>rodas3_` and `<prefix>RODAS3_`) and the entry points. Every
//! name of the source but those of the math (guarded) and of `REAL`, `INFINITY`, `NAN` and
//! `SBMLSIM_CUDA_FN` and `SBMLSIM_CUDA_ENTRY` (each defined alike by every source) is of the
//! prefix of the model, so the sources of several models may be one translation unit, or one
//! program of NVRTC:
//!
//! - the per-point entry [`CudaSource::point_function`], `<prefix>rodas3_point(long long i,
//!   long long n, REAL t0, REAL t1, REAL *y, const REAL *p, REAL *h, int *status, int *steps,
//!   REAL rtol, REAL atol, int max_steps)`, stable: the point `i` of `n` of the arrays of the
//!   kernel below, integrated from `t0` to `t1`, which the kernel and the loop of the host call
//!   per point. Under a CUDA compiler a `static inline __host__ __device__` function of the
//!   source, which a kernel of the caller may call where it is compiled in the same translation
//!   unit (the same nvcc source file or NVRTC program, the source of the model included or
//!   pasted before it), not from another one; on the host an `extern "C"` function which a host
//!   build exports. Called with `i = 0` and `n = 1` on the arrays of one point
//!   (the states, the parameters of the point, its step, status and two counts of step
//!   attempts), it integrates that point as the kernel does, and in a host build bit for bit
//!   as the loop of the host;
//! - the kernel [`CudaSource::kernel`], `extern "C" __global__ void <prefix>rodas3(long long n,
//!   REAL t0, REAL t1, REAL *y, const REAL *p, REAL *h, int *status, int *steps, REAL rtol,
//!   REAL atol, int max_steps)`, compiled under a CUDA compiler (`__CUDACC__`, nvcc and NVRTC):
//!   every array a structure of arrays over the `n` points, the number of points, the point of
//!   a thread and every index of the arrays 64-bit (a batch of `n` points of `N` states may hold
//!   more than 2^31 values), the states `y[k * n + i]`
//!   ([`CudaSource::state_ids`]), the parameters `p[k * n + i]` ([`CudaSource::parameter_ids`]),
//!   `h[i]` the step a point starts with (`0` for an estimate) and on return the step its next
//!   interval starts with, `status[i]` 0 at `t1`, 1 where its step fell below `h_min`, 2 where
//!   it made `max_steps` step attempts, `steps[2 i]` and `steps[2 i + 1]` its accepted and
//!   rejected step attempts, added;
//! - on the host (neither `__CUDACC__` nor `__CUDACC_RTC__`), [`CudaSource::host_function`]
//!   `<prefix>rodas3_host` of the same arguments, a loop over the points, and
//!   [`CudaSource::step_host_function`] `<prefix>rodas3_step_host(REAL t, REAL h, const REAL *y,
//!   const REAL *p, REAL *y_new, REAL rtol, REAL atol)`, one step attempt of one point at the
//!   step `h`, which writes the candidate and returns its scaled error (`1e30` where it is not
//!   finite).
//!
//! [`CudaSource::conservation`] are the conservation laws of the states, linear combinations
//! constant along every solution for every value of the parameters of a point (`conservation.rs`):
//! a caller which integrates in `float`, or splits the model from another one, can project the
//! states of a point back onto them.
//!
//! The parameters of a point are the `point_parameters` of the call, each a parameter or a
//! constant compartment of the model, in that order; they stay inputs. Every other parameter
//! which no assignment rule assigns is a number of the source, its value after the
//! initialization of the model at its defaults, so the optimizer folds it (`k * V` of two such
//! parameters is a literal) and the constants behind the parameters of a point
//! ([`sbmlsim_ir::optimize::Constants`]) are computed once per point and call.
//!
//! Under NVRTC (`__CUDACC_RTC__`) the source includes no header and defines `INFINITY` and `NAN`
//! as the `float`s of their bits (`__int_as_float`; NVRTC 12 knows neither `<math.h>` nor the
//! builtins of GCC for them), which convert exactly to `double`, so the math of the model reads
//! no `double` constant; elsewhere it includes `<math.h>`. It compiles on the host as
//! C++17 under `-Wall -Wextra -Werror`, with `REAL` double and float.
//!
//! Refused ([`CError::Unsupported`], naming the feature): events,
//! delays, algebraic rules, a model without states, a model without an analytic Jacobian and a
//! model whose rates depend on the time through an operator without a derivative. A point
//! parameter which is no parameter or constant compartment of the model (a state, a species, or
//! no symbol of the model), which an assignment rule assigns or which is listed twice is a
//! [`CError::Invalid`], and so is a parameter fixed at its initial value which reads a point
//! parameter (the source would fix it at the value of the default of the point parameter).

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use sbmlsim_abi::ModelDescription;
use sbmlsim_abi::draws::{DRAW_U_PREFIX, child_seed, draw_unit};
use sbmlsim_ir::optimize::fold;
use sbmlsim_ir::{Assignment, EntityKind, Expr, Model, Symbol, derive};

use crate::conservation::conservation_laws;
use crate::emit::{self, Access, Body, Flavour, symbol_prefix};
use crate::{CError, ConservationLaw, SymbolicLu, min_degree_order};

/// The integrator, pasted into every source.
const RODAS3: &str = include_str!("../include/sbmlsim_rodas3.h");

/// The floating type, the math and the qualifier of the functions of the source.
const PRELUDE: &str = concat!(
    r#"#ifndef REAL
#define REAL double
#endif
#ifdef __CUDACC_RTC__
/* NVRTC has no <math.h> and none of the builtins of GCC for these: the float of their bits */
"#,
    emit::nvrtc_infinity_nan!(),
    r#"#else
#include <math.h>
#endif
/* every function of the source, unused ones without a warning of nvcc; the per-point entry
   exported from a host build */
#ifdef __CUDACC__
#define SBMLSIM_CUDA_FN [[maybe_unused]] static inline __host__ __device__
#define SBMLSIM_CUDA_ENTRY SBMLSIM_CUDA_FN
#else
#define SBMLSIM_CUDA_FN [[maybe_unused]] static inline
#define SBMLSIM_CUDA_ENTRY extern "C"
#endif

"#
);

/// The CUDA source of a model: its code, the names of its kernel and of its host functions, the
/// ids of the states and of the parameters of a point in the order of the arrays, the
/// description of the model, and the sizes of its Jacobian and of its sparse LU.
#[derive(Debug, Clone, PartialEq)]
pub struct CudaSource {
    /// The CUDA C, see the module documentation.
    pub code: String,
    /// For a model with draws, launch this kernel once before integration.
    /// Arguments are `(long long n, REAL t, REAL *y, REAL *p, const double *u)`.
    /// Fill the first columns of `p` with the requested point parameters,
    /// and `u` with [Self::draw_inputs]. The initializer writes the initial
    /// states and fills the remaining parameter columns, also on the host.
    pub initializer: Option<String>,
    /// The name of the kernel: `<prefix>rodas3`, the prefix of [`symbol_prefix`].
    pub kernel: String,
    /// The name of the per-point entry, `<prefix>rodas3_point`, see the module documentation.
    pub point_function: String,
    /// The name of the loop over the points of a host build: `<prefix>rodas3_host`.
    pub host_function: String,
    /// The name of the step attempt of one point of a host build: `<prefix>rodas3_step_host`.
    pub step_host_function: String,
    /// The states, in the order of the array `y`.
    pub state_ids: Vec<String>,
    /// The parameters of a point, in the order of the array `p`: the point parameters of the
    /// call followed by the parameters computed by the initializer.
    pub parameter_ids: Vec<String>,
    /// The description of the model with its other parameters folded into the code. Its
    /// parameters are those of the model, not those of a point: [`parameter_ids`](Self::parameter_ids)
    /// defines the layout of `p`.
    pub description: ModelDescription,
    /// The conservation laws of the states, see [`ConservationLaw`] and the module documentation.
    pub conservation: Vec<ConservationLaw>,
    /// The entries of the sparsity pattern of the Jacobian.
    pub jacobian_nnz: usize,
    /// The slots of the sparse LU of the Jacobian, its fill included.
    pub lu_nnz: usize,
}

impl CudaSource {
    /// Uniforms for the initialization kernel, one column per draw, in point order.
    /// Use the same child stream as a batch, independently of launch geometry.
    #[must_use]
    pub fn draw_inputs(&self, seed: u64, n: usize) -> Vec<f64> {
        self.description
            .draws
            .iter()
            .flat_map(|id| (0..n).map(move |i| draw_unit(child_seed(seed, i as u64), id)))
            .collect()
    }
}

/// Keep draw-dependent parameters alive across intervals. Initial assignments
/// are evaluated once, never on a restart of Rodas3 or a rejected step.
fn draw_parameters(model: &Model, slots: &mut [Option<u32>], ids: &mut Vec<String>) {
    let rules: HashSet<_> = model.assignment_rules.iter().map(|a| a.target).collect();
    for a in &model.initial {
        if let Symbol::Param(i) = a.target
            && !rules.contains(&a.target)
            && slots[i as usize].is_none()
        {
            slots[i as usize] = Some(ids.len() as u32);
            ids.push(model.parameters[i as usize].id.clone());
        }
    }
}

/// Emit a separate initializer with the same structure of arrays as the
/// integrator. Only the leading user parameter columns are inputs.
fn initializer(model: &Model, slots: &[Option<u32>], inputs: usize, name: &str) -> String {
    // Keep uniforms in (0, 1) through the inverse CDF even for float kernels.
    let mut body = Body::new(model.parameters.len() as u32, Access::vectors());
    body.line(&format!(
        "double p[{}], y[{}];",
        model.parameters.len(),
        model.states.len()
    ));
    body.line("(void)t;");
    for (i, state) in model.states.iter().enumerate() {
        body.store(&format!("y[{i}]"), &Expr::Number(state.default));
    }
    for (i, param) in model.parameters.iter().enumerate() {
        if let Some(id) = param.id.strip_prefix(DRAW_U_PREFIX)
            && let Some(k) = model.draws.iter().position(|draw| draw == id)
        {
            body.line(&format!("p[{i}] = u[{k}LL * n + j];"));
        } else if let Some(k) = slots[i].filter(|&k| (k as usize) < inputs) {
            body.line(&format!("p[{i}] = params[{k}LL * n + j];"));
        } else {
            body.store(&format!("p[{i}]"), &Expr::Number(param.default));
        }
    }
    for a in &model.initial {
        let target = body.address(a.target);
        body.store(&target, &a.expr);
    }
    for (i, slot) in slots.iter().enumerate() {
        if let Some(k) = slot {
            body.line(&format!("params[{k}LL * n + j] = p[{i}];"));
        }
    }
    for i in 0..model.states.len() {
        body.line(&format!("states[{i}LL * n + j] = y[{i}];"));
    }
    let body = body.finish();
    format!(
        r#"
SBMLSIM_CUDA_FN void {name}_point(long long j, long long n, REAL t, REAL *states, REAL *params, const double *u) {{
{body}}}
#ifdef __CUDACC__
extern "C" __global__ void {name}(long long n, REAL t, REAL *states, REAL *params, const double *u) {{
    const long long j = (long long)blockIdx.x * blockDim.x + threadIdx.x;
    if (j < n) {name}_point(j, n, t, states, params, u);
}}
#else
extern "C" void {name}(long long n, REAL t, REAL *states, REAL *params, const double *u) {{
    for (long long j = 0; j < n; ++j) {name}_point(j, n, t, states, params, u);
}}
#endif
"#
    )
}

/// The CUDA source of the SBML document `sbml` with the parameters `point_parameters` (SBML
/// ids) per point; refuses a model the CUDA target does not support ([`CError::Unsupported`]),
/// a point parameter which is no parameter or constant compartment of the model, or a parameter
/// fixed at an initial value which reads one ([`CError::Invalid`]), and a model the reader or
/// the model representation refuses ([`CError::Model`]).
pub fn generate_cuda(sbml: &str, point_parameters: &[String]) -> Result<CudaSource, CError> {
    generate_cuda_model(&emit::model_of(sbml, &[])?, point_parameters)
}

/// The CUDA source of a model representation (see [`generate_cuda`]).
pub fn generate_cuda_model(
    model: &Model,
    point_parameters: &[String],
) -> Result<CudaSource, CError> {
    let unsupported = |feature: &str| CError::Unsupported {
        feature: format!(
            "{feature} in the CUDA target, which integrates ordinary differential equations \
             without events, delays and algebraic rules (the engine integrates such a model)"
        ),
    };
    if !model.events.is_empty() {
        return Err(unsupported("a model with events"));
    }
    if model.n_algebraic > 0 {
        return Err(unsupported("a model with algebraic rules"));
    }
    if model.states.is_empty() {
        return Err(unsupported("a model without states"));
    }
    let mut slots = point_slots(model, point_parameters)?;
    let mut parameter_ids = point_parameters.to_vec();
    if !model.draws.is_empty() {
        draw_parameters(model, &mut slots, &mut parameter_ids);
    }
    refuse_fixed_readers(model, &slots)?;
    let model = &folded(model, &slots);
    let conservation = conservation_laws(model);
    let (plan, description, _) =
        emit::prepare(model, true, sbmlsim_abi::JacobianChoice::Analytic, false)?;
    let dfdt = derive::time_derivatives(model).map_err(|op| CError::Unsupported {
        feature: format!(
            "a model whose rates depend on the time through an operator without a derivative \
             ({op:?}) in the CUDA target"
        ),
    })?;
    let pattern = description.jacobian.pattern();
    let lu = SymbolicLu::new(pattern, &min_degree_order(pattern));
    let n = model.states.len();
    let n_parameters = parameter_ids.len();
    let prefix = symbol_prefix(&description.id);
    let functions = Functions {
        slots: &slots,
        n_model: model.parameters.len() as u32,
        n_parameters: n_parameters as u32,
    };

    let mut code = String::new();
    writeln!(
        code,
        "/* The CUDA source of the model `{}` of sbmlsim-core (sbmlsim-c {}): the model with the \
         Rosenbrock integrator Rodas3, one thread per point. */",
        description.id.replace("*/", "* /"),
        env!("CARGO_PKG_VERSION"),
    )
    .unwrap();
    code.push_str(PRELUDE);
    code.push_str(&emit::math_real("SBMLSIM_CUDA_FN"));
    code.push('\n');

    let initializer = (!model.draws.is_empty()).then(|| {
        let name = format!("{prefix}initialize");
        code.push_str(
            &emit::NORMAL
                .replace("$Q", "SBMLSIM_CUDA_FN")
                .replace("sbmlsim_mathlib_erf", "erf")
                .replace("sbmlsim_mathlib_libm_log", "log"),
        );
        code.push_str(&initializer(model, &slots, point_parameters.len(), &name));
        name
    });

    // the constants behind the parameters of a point
    functions.write(&mut code, &prefix, "constants", "REAL *p", |b| {
        b.line("(void)p;");
        b.program(&plan.constants, |b, k, e| {
            let lvalue = b.address(Symbol::Constant(k));
            b.store(&lvalue, e);
        });
    });
    const VECTORS: &str = "REAL t, const REAL *y, const REAL *p, REAL *out";
    // the arguments a function of a model may not read
    const UNUSED: [&str; 3] = ["(void)t;", "(void)y;", "(void)p;"];
    let unused = |b: &mut Body| UNUSED.iter().for_each(|line| b.line(line));
    functions.write(&mut code, &prefix, "rhs", VECTORS, |b| {
        unused(b);
        b.program(&plan.rhs, |b, k, e| b.store(&format!("out[{k}]"), e));
    });
    if let Some(dfdt) = &dfdt {
        let program = emit::dfdt_program(model, dfdt);
        functions.write(&mut code, &prefix, "dfdt", VECTORS, |b| {
            unused(b);
            b.program(&program, |b, k, e| b.store(&format!("out[{k}]"), e));
        });
    }

    // jac_into_lu(t, y, p, g, A): g I - J into the slots of the LU; the entries of the
    // Jacobian come in the CSC order of its pattern
    let mut position = vec![0u32; n];
    for (k, &state) in lu.order.iter().enumerate() {
        position[state as usize] = k as u32;
    }
    let slot = |row: u32, column: u32| {
        lu.slot[&(position[row as usize], position[column as usize])] as usize
    };
    let mut entries = Vec::with_capacity(pattern.row_idx.len());
    for column in 0..n {
        let range = pattern.col_ptr[column] as usize..pattern.col_ptr[column + 1] as usize;
        for &row in &pattern.row_idx[range] {
            entries.push((slot(row, column as u32), row == column as u32));
        }
    }
    let jac = plan.jac.as_ref().expect("an analytic Jacobian");
    functions.write(
        &mut code,
        &prefix,
        "jac_into_lu",
        "REAL t, const REAL *y, const REAL *p, REAL g, REAL *A",
        |b| {
            unused(b);
            // the slots without an entry: the fill 0, the diagonal g
            let given: HashSet<usize> = entries.iter().map(|&(s, _)| s).collect();
            let diagonal: HashSet<usize> = (0..n as u32).map(|i| slot(i, i)).collect();
            for s in (0..lu.nnz).filter(|s| !given.contains(s)) {
                let value = if diagonal.contains(&s) {
                    "g"
                } else {
                    "((REAL)0e0)"
                };
                b.line(&format!("A[{s}] = {value};"));
            }
            b.program(jac, |b, k, e| {
                let (s, on_diagonal) = entries[k as usize];
                let value = b.f64(e);
                let g = if on_diagonal { "g " } else { "" };
                b.line(&format!("A[{s}] = {g}- ({value});"));
            });
        },
    );
    writeln!(
        code,
        "SBMLSIM_CUDA_FN void {prefix}lu_factor(REAL *A) {{\n{}}}\n",
        lu.emit_factor()
    )
    .unwrap();
    writeln!(
        code,
        "SBMLSIM_CUDA_FN void {prefix}lu_solve(const REAL *A, REAL *b) {{\n{}}}\n",
        lu.emit_solve()
    )
    .unwrap();

    // the integrator of the model: its functions and macros of the prefix of the model
    let memory = (n_parameters + description.n_constants as usize).max(1);
    let lu_nnz = lu.nnz;
    let kernel = format!("{prefix}rodas3");
    let macros = format!("{prefix}RODAS3");
    write!(
        code,
        "#define {macros}_N {n}\n\
         #define {macros}_N_PARAMETERS {n_parameters}\n\
         #define {macros}_N_MEMORY {memory}\n\
         #define {macros}_LU_NNZ {lu_nnz}\n\
         #define {macros}_CONSTANTS {prefix}constants\n\
         #define {macros}_RHS {prefix}rhs\n\
         #define {macros}_JAC_INTO_LU {prefix}jac_into_lu\n\
         #define {macros}_LU_FACTOR {prefix}lu_factor\n\
         #define {macros}_LU_SOLVE {prefix}lu_solve\n"
    )
    .unwrap();
    if dfdt.is_some() {
        writeln!(code, "#define {macros}_DFDT {prefix}dfdt").unwrap();
    }
    code.push('\n');
    code.push_str(
        &RODAS3
            .replace("sbmlsim_rodas3_", &format!("{kernel}_"))
            .replace("SBMLSIM_RODAS3_", &format!("{macros}_")),
    );
    let point_function = format!("{kernel}_point");
    let host_function = format!("{kernel}_host");
    let step_host_function = format!("{kernel}_step_host");
    write!(
        code,
        r#"
#ifdef __CUDACC__
/* The kernel: one thread per point. */
extern "C" __global__ void {kernel}(long long n, REAL t0, REAL t1, REAL *y, const REAL *p, REAL *h, int *status, int *steps, REAL rtol, REAL atol, int max_steps) {{
    const long long i = (long long)blockIdx.x * (long long)blockDim.x + (long long)threadIdx.x;
    if (i < n) {kernel}_point(i, n, t0, t1, y, p, h, status, steps, rtol, atol, max_steps);
}}
#endif

#if !defined(__CUDACC__) && !defined(__CUDACC_RTC__)
/* The kernel on the host: a loop over the points. */
extern "C" void {host_function}(long long n, REAL t0, REAL t1, REAL *y, const REAL *p, REAL *h, int *status, int *steps, REAL rtol, REAL atol, int max_steps) {{
    for (long long i = 0; i < n; i++) {kernel}_point(i, n, t0, t1, y, p, h, status, steps, rtol, atol, max_steps);
}}

/* One step attempt of one point (y of the states, p of its parameters) at the step h: the
   candidate into y_new, its scaled error the result. */
extern "C" REAL {step_host_function}(REAL t, REAL h, const REAL *y, const REAL *p, REAL *y_new, REAL rtol, REAL atol) {{
    return {kernel}_point_step(t, h, y, p, y_new, rtol, atol);
}}
#endif
"#
    )
    .unwrap();

    Ok(CudaSource {
        code,
        kernel,
        point_function,
        host_function,
        step_host_function,
        state_ids: description.states.iter().map(|e| e.id.clone()).collect(),
        parameter_ids,
        initializer,
        conservation,
        jacobian_nnz: pattern.row_idx.len(),
        lu_nnz,
        description,
    })
}

/// The slot of every parameter of the model in the parameters of a point, `None` for one which
/// is not per point; a point parameter which is no parameter or constant compartment of the
/// model (a state, a species, or no symbol of the model), which an assignment rule assigns, or
/// which is listed twice, is a [`CError::Invalid`].
fn point_slots(model: &Model, point_parameters: &[String]) -> Result<Vec<Option<u32>>, CError> {
    let mut slots = vec![None; model.parameters.len()];
    for (k, id) in point_parameters.iter().enumerate() {
        let invalid = |why: &str| CError::Invalid(format!("the point parameter `{id}` {why}"));
        let i = match model.symbol(id) {
            Some(Symbol::Param(i)) => i as usize,
            Some(_) => return Err(invalid("is a state of the model")),
            None => return Err(invalid("is no parameter or compartment of the model")),
        };
        match model.parameters[i].kind {
            EntityKind::Parameter | EntityKind::Compartment => {}
            EntityKind::Species { .. } => {
                return Err(invalid(
                    "is a species; the CUDA target takes parameters and compartments per point",
                ));
            }
            _ => return Err(invalid("is no parameter or compartment of the model")),
        }
        if model
            .assignment_rules
            .iter()
            .any(|a| a.target == Symbol::Param(i as u32))
        {
            return Err(invalid("is assigned by a rule, it is not constant"));
        }
        if slots[i].is_some() {
            return Err(invalid("is listed twice"));
        }
        slots[i] = Some(k as u32);
    }
    Ok(slots)
}

/// Refuses ([`CError::Invalid`], naming both) a parameter which is not per point and which no
/// assignment rule assigns, so the source fixes it at its initial value, where that value reads
/// a point parameter, directly or through other initial values and assignment rules: the source
/// would fix it at the value of the default of the point parameter.
fn refuse_fixed_readers(model: &Model, slots: &[Option<u32>]) -> Result<(), CError> {
    // the point parameter which every symbol reads, directly or through others
    let mut reads: HashMap<Symbol, u32> = slots
        .iter()
        .enumerate()
        .filter(|(_, slot)| slot.is_some())
        .map(|(i, _)| (Symbol::Param(i as u32), i as u32))
        .collect();
    let definitions: Vec<&Assignment> = model
        .initial
        .iter()
        .chain(&model.assignment_rules)
        .collect();
    loop {
        let mut changed = false;
        for a in &definitions {
            if reads.contains_key(&a.target) {
                continue;
            }
            if let Some(&source) = a.expr.symbols().iter().find_map(|s| reads.get(s)) {
                reads.insert(a.target, source);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let assigned: HashSet<Symbol> = model.assignment_rules.iter().map(|a| a.target).collect();
    for a in &model.initial {
        let Symbol::Param(i) = a.target else { continue };
        if slots[i as usize].is_some() || assigned.contains(&a.target) {
            continue;
        }
        if let Some(&source) = reads.get(&a.target) {
            return Err(CError::Invalid(format!(
                "the parameter `{}` is fixed at its initial value, which reads the point \
                 parameter `{}`: list it as a point parameter too",
                model.parameters[i as usize].id, model.parameters[source as usize].id
            )));
        }
    }
    Ok(())
}

/// The model with every parameter which is neither per point (`slots`) nor assigned by a rule
/// read as the number of its value after the initialization at the defaults, in the assignment
/// rules, the rates and the selections (the expressions of which the optimizer takes the
/// constants; the model has no events), each folded ([`fold`]), so a subtree of numbers is a
/// number of the source and not a constant computed per point. A rule which folds to a number
/// is read as it too by the rules after it (they are in their order of dependency) and by the
/// rates.
fn folded(model: &Model, slots: &[Option<u32>]) -> Model {
    let (values, _) = sbmlsim_codegen::initial_values(model);
    let mut fixed: Vec<Option<f64>> = slots
        .iter()
        .zip(&values)
        .map(|(slot, &v)| slot.is_none().then_some(v))
        .collect();
    for a in &model.assignment_rules {
        if let Symbol::Param(i) = a.target {
            fixed[i as usize] = None;
        }
    }
    let mut folded = model.clone();
    for rule in &mut folded.assignment_rules {
        rule.expr = fold(&substitute(&rule.expr, &fixed));
        if let (Symbol::Param(i), Expr::Number(x)) = (rule.target, &rule.expr) {
            fixed[i as usize] = Some(*x);
        }
    }
    for rate in &mut folded.rates {
        *rate = fold(&substitute(rate, &fixed));
    }
    for selection in &mut folded.selections {
        selection.expr = fold(&substitute(&selection.expr, &fixed));
    }
    folded
}

/// The expression with every parameter of a value in `fixed` read as that number.
fn substitute(e: &Expr, fixed: &[Option<f64>]) -> Expr {
    match e {
        Expr::Symbol(Symbol::Param(i)) => match fixed[*i as usize] {
            Some(x) => Expr::Number(x),
            None => e.clone(),
        },
        Expr::Number(_) | Expr::Bool(_) | Expr::Symbol(_) => e.clone(),
        Expr::Apply { op, args } => {
            Expr::apply(*op, args.iter().map(|a| substitute(a, fixed)).collect())
        }
        Expr::Piecewise { pieces, otherwise } => Expr::Piecewise {
            pieces: pieces
                .iter()
                .map(|(v, c)| (substitute(v, fixed), substitute(c, fixed)))
                .collect(),
            otherwise: otherwise.as_deref().map(|o| Box::new(substitute(o, fixed))),
        },
    }
}

/// The writer of the functions of the source over `REAL`: a parameter of a point `p[k]`, a
/// constant behind them `p[n_parameters + k]`.
struct Functions<'a> {
    /// The slot of every parameter of the model among those of a point.
    slots: &'a [Option<u32>],
    /// The number of the parameters of the model.
    n_model: u32,
    /// The number of the parameters of a point.
    n_parameters: u32,
}

impl Functions<'_> {
    /// Adds `SBMLSIM_CUDA_FN void <prefix><name>(<arguments>)` whose body `body` writes.
    fn write(
        &self,
        code: &mut String,
        prefix: &str,
        name: &str,
        arguments: &str,
        body: impl FnOnce(&mut Body),
    ) {
        let slots = self.slots.to_vec();
        let (n_model, n_parameters) = (self.n_model, self.n_parameters);
        let access = Access {
            time: "t".to_string(),
            state: Box::new(|i| format!("y[{i}]")),
            param: Box::new(move |i| {
                if i >= n_model {
                    return format!("p[{}]", n_parameters + i - n_model);
                }
                match slots[i as usize] {
                    Some(k) => format!("p[{k}]"),
                    None => unreachable!("the parameter {i} is a number of the source"),
                }
            }),
        };
        let mut b = Body::new(self.n_model, access).with_flavour(Flavour::Real);
        body(&mut b);
        writeln!(code, "SBMLSIM_CUDA_FN void {prefix}{name}({arguments}) {{").unwrap();
        code.push_str(&b.finish());
        code.push_str("}\n\n");
    }
}
