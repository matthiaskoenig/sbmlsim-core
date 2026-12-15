//! The native targets of sbmlsim-core: the functions of a model as native code for the engine,
//! without WebAssembly, compiled in the process (the JIT target) or as C with the C compiler of
//! the machine (the C target), a model with a Rosenbrock integrator as a libCEED QFunction (the
//! QFunction target), and a model with the integrator Rodas3 as a CUDA kernel of one thread per
//! point (the CUDA target).
//!
//! [`jit`] (and [`jit_document`], [`jit_model`] and their variants of options) compiles the
//! functions of the C target and the kernels of its sparse solver with Cranelift into native code
//! of the same signatures, in milliseconds to half a second and without a C compiler, as a [`CModel`] which gives
//! the bits of the C (`jit/`); a model which reads its history is refused
//! ([`CError::JitUnsupported`]), which the C target compiles.
//!
//! [`generate`] translates an SBML document into C (`emit.rs`): the functions of the contract
//! `model/2` (`defaults`, `init`, `rhs`, `jac`, `roots`, `trigger`, `priority`, `delay`,
//! `event_values`, `event_apply`, `selections`, `assign`, and `sizes` and `event_sizes`), each
//! named with the prefix of the model ([`symbol_prefix`]), a pure function of `t`, pointers to
//! `y` and `p` and its outputs, and the [`ModelDescription`](sbmlsim_abi::ModelDescription) the
//! WebAssembly target gives the model. [`generate_document_with_parameter_jacobian`] can
//! additionally emit analytic sparse parameter derivatives for forward sensitivities. [`Library::build`] compiles the C with the C
//! compiler of the machine into a shared library, cached across processes, and loads it;
//! [`CModel`] is its functions as the [`ModelFns`](sbmlsim_engine::ModelFns) of the engine:
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let sbml = std::fs::read_to_string("model.xml")?;
//! let source = sbmlsim_c::generate(&sbml)?;
//! let library = sbmlsim_c::Library::build(&source.code)?;
//! let model = sbmlsim_c::CModel::new(library, &source.description)?;
//! let engine = sbmlsim_engine::Engine::new(Box::new(model), source.description)?;
//! # Ok(())
//! # }
//! ```
//!
//! The math is the one of the WebAssembly model, operation for operation, and every function of
//! it is that of mathlib, written into the C: `exp`, `log` and `pow` of ARM optimized-routines
//! (`sbmlsim_mathlib::arm::c_source`), the trigonometric and hyperbolic functions, `log1p`,
//! `expm1`, `erf` and `erfc` of libm (`sbmlsim_mathlib::libm_c::c_source`). Only the exact
//! functions (`fabs`, `floor`, `ceil`, `sqrt`, `fmod`) are those of `<math.h>`. So a model gives
//! the bits of `model.wasm` whatever the C library and the processor (glibc takes other variants
//! on a processor with fused multiply adds, and its `sin` rounds differently from libm's), and
//! simulates to the bits and the counters of `engine.wasm`.
//!
//! Native models support history reads through a separate per-instance context, and
//! colored RHS differences when analytic state derivatives are unavailable. The QFunction
//! and CUDA kernels retain their restrictions on delay models and Jacobians.
//!
//! [`generate_with`] and [`generate_qfunction_with`] drive species ([`sbmlsim_ir::driven`]): each
//! follows a path of three parameters, which a caller sets per interval (and per point for the
//! QFunction), and the constants behind the parameters are computed again from them, by
//! `assign` of the native model and by every application of the QFunction.
//!
//! [`generate_qfunction`] is the second target: the model with a Rosenbrock integrator (RODAS4)
//! as one libCEED QFunction which advances any number of points (the cells of a tissue) by up to
//! a number of step attempts each per application, for libCEED's CPU backends and its JIT backends
//! (`qfunction.rs`); [`run_points`] runs it as libCEED calls it, without libCEED.
//!
//! [`SymbolicLu`] is the sparse LU of the Jacobian for the CUDA target (`sparse.rs`): the
//! states in the order of [`min_degree_order`], the fill of the elimination, and the
//! factorization and the solve as straight-line C over `REAL`.
//!
//! [`generate_cuda`] is the third target (`cuda.rs`): the model with the integrator Rodas3 as one
//! CUDA C source over the floating type `REAL` (double or float), a kernel which advances any
//! number of points by an interval each, one thread per point, with the sparse LU of
//! [`SymbolicLu`]; the source compiles on the host as C++ too, a loop over the points. Its
//! per-point entry ([`CudaSource::point_function`]) is stable, for a kernel of the caller in the
//! same translation unit and for a host build alike, and [`CudaSource::conservation`] holds the conservation laws of the
//! model ([`ConservationLaw`], `conservation.rs`).

mod build;
mod conservation;
mod cuda;
mod emit;
mod history;
mod history_emit;
mod jit;
mod lu_kernel;
mod model;
mod qfunction;
mod sparse;
mod written;

pub use build::{BuildOptions, FLAGS, Library};
pub use conservation::ConservationLaw;
pub use cuda::{CudaSource, generate_cuda, generate_cuda_model};
pub use emit::{
    CSource, MAX_NESTING, document_model, generate, generate_document,
    generate_document_with_options, generate_document_with_parameter_jacobian, generate_model,
    generate_model_with_options, generate_with, symbol_prefix,
};
pub use jit::{
    JitModel, jit, jit_document, jit_document_with_options, jit_model, jit_model_with_options,
};
pub use lu_kernel::MAX_KERNEL_STATEMENTS;
pub use model::CModel;
pub use qfunction::{
    CONTROL, CONTROL_DONE, CONTROL_FAILED, CONTROL_H, CONTROL_T, COUNTS, INPUTS, OUTPUTS, Points,
    QSource, ROSENBROCK_ORDER, RosenbrockContext, apply_points, generate_qfunction,
    generate_qfunction_model, generate_qfunction_with, run_points,
};
pub use sparse::{SymbolicLu, min_degree_order};

/// A failure of the C target.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CError {
    /// A model the C target does not support.
    #[error("the C target does not support {feature}")]
    Unsupported {
        /// The feature.
        feature: String,
    },
    /// A model the JIT does not compile, which the C target compiles.
    #[error("the JIT does not support {feature}")]
    JitUnsupported {
        /// The feature.
        feature: String,
    },
    /// The JIT failed (an unsupported host, or executable memory refused).
    #[error("the JIT failed: {0}")]
    Jit(String),
    /// The C compiler does not start.
    #[error("the C compiler `{command}` was not found (set CC to a C compiler)")]
    NoCompiler {
        /// The compiler, as `CC` gives it.
        command: String,
    },
    /// The C compiler failed.
    #[error("the C compiler `{command}` failed: {stderr}")]
    Compiler {
        /// The compiler, as `CC` gives it.
        command: String,
        /// What it wrote to its standard error.
        stderr: String,
    },
    /// The library cannot be written to the cache or loaded.
    #[error("the compiled model does not load: {0}")]
    Load(String),
    /// A model the reader or the model representation refuses, or a library of another model.
    #[error("{0}")]
    Model(String),
    /// An input of the harness of a QFunction ([`run_points`], [`apply_points`]) which does not
    /// fit its model, or points which do not finish; or a point parameter of the CUDA target
    /// ([`generate_cuda`]) which is no parameter or constant compartment of its model (a state, a
    /// species, or no symbol of the model), which is listed twice, or which an assignment rule
    /// assigns, and a parameter not per point fixed at an initial value which reads a point
    /// parameter.
    #[error("{0}")]
    Invalid(String),
}
