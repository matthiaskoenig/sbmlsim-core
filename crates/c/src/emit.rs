//! The C of a model: the functions of the contract `model/2` as C functions of `t`, `y`, `p`
//! and their outputs.
//!
//! [`generate`] reads the SBML, builds the model representation and emits the programs of the
//! optimizer ([`optimize::plan`] with the common subexpressions, as `model.wasm` of
//! `sbmlsim_codegen::emit_optimized`) and the code as written where the WebAssembly target has
//! it as written (`model_defaults`, `model_event_apply`), statement for statement: a let is a
//! `const double` local, an output a store, a function of an event index a `switch`. Every
//! function is pure, it reads its arguments and writes its outputs, and the source has no
//! global variable, so a caller may run any number of them at once.
//!
//! An expression is the C of the meanings of `sbmlsim_ir::eval` in the order of the operations
//! of `model.wasm`: `+` and `*` the left folds of their arguments (C's `+` is left associative,
//! and the compiler neither reassociates nor contracts them under `-ffp-contract=off
//! -fno-fast-math`), the relations unordered (`a > b` is `!(a <= b)`, true where an operand is
//! NaN), a boolean as a number `1.0` or `0.0` and a number as a boolean `fabs(x) > 0.0`, a
//! `piecewise` the lazy chain of `?:`, NaN without `otherwise`. The operators which read an
//! argument more than once are static inline functions of the source (`sbmlsim_math_*`), so
//! every argument is evaluated once. Every function of the math which is not exact is that of
//! mathlib, as static functions of the source ([`Flavour::Mathlib`]: `exp`, `log` and `pow` of
//! `sbmlsim_mathlib::arm::c_source`, the others of `sbmlsim_mathlib::libm_c::c_source`), so it
//! gives the bits of the WebAssembly model; `fabs`, `floor`, `ceil`, `sqrt` and `fmod`, whose
//! results are exact, are those of `<math.h>`. The QFunction target keeps `<math.h>` for all of
//! them, as its JIT backends compile no tables.
//!
//! A subexpression nested deeper than [`MAX_NESTING`] is computed into a local before its
//! statement (a `piecewise` into a lazy chain of `if`s), so no expression is nested deeper than
//! the parsers of the C compilers take (clang refuses 256 nested brackets).
//!
//! Delay-enabled kernels receive a separate native history context. Generated kernels
//! for ordinary models keep the original function signatures.

use std::collections::HashMap;
use std::fmt::Write as _;

use sbmlsim_abi::{JacobianChoice, ModelDescription, ModelSizes};
use sbmlsim_ir::derive::{self, JacobianIr, TimeDerivatives};
use sbmlsim_ir::eval::{HALF_PI, QUOTIENT_HIGH, QUOTIENT_INVALID, QUOTIENT_LOW, is_boolean};
use sbmlsim_ir::optimize::{self, Branches, Plan, Program, Statement};
use sbmlsim_ir::{Assignment, EntityKind, Event, Expr, Model, Op, SpeciesValue, Symbol};

use crate::CError;

/// The deepest nesting of an expression in a statement; a deeper subexpression is computed
/// into a local before the statement.
pub const MAX_NESTING: usize = 48;

/// Optional C function suffix for the algebraic independence proof of the root functions.
pub(crate) const ROOTS_INDEPENDENT: &str = "roots_independent_of_algebraic";

/// The C of a model and its description.
#[derive(Debug, Clone, PartialEq)]
pub struct CSource {
    /// The C, a translation unit which includes `<math.h>` and `<stdint.h>`.
    pub code: String,
    /// The model dimensions, variables and sparsity patterns, including the parameter
    /// Jacobian pattern when analytic parameter derivatives were emitted.
    pub description: ModelDescription,
}

/// The C of the SBML document `sbml` and its description; refuses a model the C target does
/// not support ([`CError::Unsupported`]) and a model the reader or the model representation
/// refuses ([`CError::Model`]).
pub fn generate(sbml: &str) -> Result<CSource, CError> {
    generate_with(sbml, &[])
}

/// [`generate`] with the species `driven` (SBML ids, in this order) driven
/// ([`sbmlsim_ir::driven::apply`]): each leaves the states and follows the path
/// `X__value + X__slope * (time - driven__t_ref)` of three parameters, which a caller sets
/// between two advances (`Stepper::set_parameters`, whose `assign` computes the constants
/// behind them again), with the accumulator state `X__exchange`. A species the transform
/// refuses is a [`CError::Model`].
pub fn generate_with(sbml: &str, driven: &[String]) -> Result<CSource, CError> {
    let doc = sbmlsim_sbml::read(sbml).map_err(|e| CError::Model(e.to_string()))?;
    generate_document(&doc, driven)
}

/// Generate native C from an already parsed document, including edits made by
/// callers such as PEtab before lowering it to the model representation.
pub fn generate_document(
    document: &sbmlsim_sbml::Document,
    driven: &[String],
) -> Result<CSource, CError> {
    generate_document_with_parameter_jacobian(document, driven, false)
}

/// Generate C with optional analytic parameter derivatives for forward sensitivities.
/// A model with an unsupported or over-budget parameter derivative retains numerical
/// parameter derivatives; its state Jacobian is independent of this choice.
pub fn generate_document_with_parameter_jacobian(
    document: &sbmlsim_sbml::Document,
    driven: &[String],
    parameter_jacobian: bool,
) -> Result<CSource, CError> {
    generate_document_with_options(
        document,
        driven,
        true,
        JacobianChoice::Auto,
        parameter_jacobian,
    )
}

/// Generate native C with the requested symbolic optimization and state and parameter Jacobians.
pub fn generate_document_with_options(
    document: &sbmlsim_sbml::Document,
    driven: &[String],
    optimize: bool,
    jacobian: JacobianChoice,
    parameter_jacobian: bool,
) -> Result<CSource, CError> {
    generate_model_with_options(
        &document_model(document, driven)?,
        optimize,
        jacobian,
        parameter_jacobian,
    )
}

/// The model representation of the SBML document `sbml` with the species `driven` driven.
pub(crate) fn model_of(sbml: &str, driven: &[String]) -> Result<Model, CError> {
    let doc = sbmlsim_sbml::read(sbml).map_err(|e| CError::Model(e.to_string()))?;
    document_model(&doc, driven)
}

/// The model representation of a parsed document with the species `driven` driven, which
/// [`generate_model_with_options`] and the JIT (`crate::jit_model_with_options`) take.
pub fn document_model(doc: &sbmlsim_sbml::Document, driven: &[String]) -> Result<Model, CError> {
    let model = sbmlsim_ir::build(doc).map_err(|e| CError::Model(e.to_string()))?;
    sbmlsim_ir::driven::apply(model, driven).map_err(|e| CError::Model(e.to_string()))
}

/// The C of a model representation and its description (see [`generate`]).
pub fn generate_model(model: &Model) -> Result<CSource, CError> {
    generate_model_with_options(model, true, JacobianChoice::Auto, false)
}

/// The C of a model representation with the options of [`generate_document_with_options`].
pub fn generate_model_with_options(
    model: &Model,
    optimize: bool,
    jacobian: JacobianChoice,
    parameter_jacobian: bool,
) -> Result<CSource, CError> {
    refuse_special(model)?;
    let discontinuities = model
        .try_discontinuity_roots()
        .map_err(|e| CError::Model(e.to_string()))?;
    if reads_history(model, &discontinuities) {
        return crate::history_emit::generate(model, &discontinuities, jacobian);
    }
    let ((plan, refresh), description, independent_roots) = prepare_ordinary(
        model,
        optimize,
        jacobian,
        parameter_jacobian,
        &discontinuities,
    )?;
    let mut code = source(
        model,
        &plan,
        refresh.as_ref(),
        &description,
        independent_roots,
        None,
    );
    if let Some(kernel) =
        crate::lu_kernel::kernel_source(&description, &symbol_prefix(&description.id))
    {
        code.push('\n');
        code.push_str(&kernel);
    }
    Ok(CSource { code, description })
}

/// Refuses a model with a draw of distrib whose quantile has no closed form: the C of mathlib
/// has the functions of the other draws alone; the JIT and the wasm target call the ones of
/// mathlib itself.
fn refuse_special(model: &Model) -> Result<(), CError> {
    match model.special_function() {
        Some(special) => Err(CError::Unsupported {
            feature: format!(
                "the function {} of a draw of distrib of the gamma, chisquare, binomial or \
                 poisson distribution (the JIT and the wasm target compile it)",
                special.name()
            ),
        }),
        None => Ok(()),
    }
}

/// The programs of the optimizer of a model and its description; refuses a model which reads
/// its history and a model without an analytic Jacobian.
pub(crate) fn prepare(
    model: &Model,
    optimized: bool,
    choice: JacobianChoice,
    parameter_jacobian: bool,
) -> Result<(Plan, ModelDescription, bool), CError> {
    refuse_special(model)?;
    let discontinuities = model
        .try_discontinuity_roots()
        .map_err(|e| CError::Model(e.to_string()))?;
    if reads_history(model, &discontinuities) {
        return Err(CError::Unsupported {
            feature: "a model which reads its history (delay)".to_string(),
        });
    }
    let ((plan, _), description, independent_roots) = prepare_ordinary(
        model,
        optimized,
        choice,
        parameter_jacobian,
        &discontinuities,
    )?;
    Ok((plan, description, independent_roots))
}

pub(crate) type NativePlan = (Plan, Option<Program>);

pub(crate) fn prepare_ordinary(
    model: &Model,
    optimized: bool,
    choice: JacobianChoice,
    parameter_jacobian: bool,
    discontinuities: &[Expr],
) -> Result<(NativePlan, ModelDescription, bool), CError> {
    let analysis = derive::JacobianAnalysis::new(model);
    let jacobian = if choice == JacobianChoice::DifferenceQuotient {
        let pattern = analysis.pattern();
        JacobianIr::ColoredDifference {
            colors: pattern.greedy_colors(),
            pattern,
            reason: sbmlsim_codegen::DIFFERENCE_REQUESTED.into(),
        }
    } else {
        analysis.jacobian()
    };
    if choice == JacobianChoice::Analytic
        && let JacobianIr::ColoredDifference { reason, .. } = &jacobian
    {
        return Err(CError::Unsupported {
            feature: format!("a model without an analytic Jacobian: {reason}"),
        });
    }
    let parameters = parameter_jacobian
        .then(|| analysis.parameter_jacobian().ok())
        .flatten();
    let (plan, refresh) = if optimized {
        optimize::native_plan(model, &jacobian, parameters.as_ref(), discontinuities)
    } else {
        (
            crate::written::plan(model, &jacobian, parameters.as_ref(), discontinuities),
            None,
        )
    };
    let description = sbmlsim_codegen::description(
        model,
        jacobian,
        parameters.map(|p| p.pattern),
        discontinuities,
        plan.n_constants(),
        0,
        None,
    );
    let independent_roots =
        sbmlsim_codegen::roots_independent_of_algebraic(model, discontinuities, 0);
    Ok(((plan, refresh), description, independent_roots))
}

/// `INFINITY` and `NAN` for NVRTC, which has neither `<math.h>` nor the builtins of GCC for them
/// (`__builtin_huge_val`, `__builtin_nan`): the `float`s of their bits, which convert exactly
/// to `double`, each defined only where nothing defined it before. A literal, for `concat!`.
macro_rules! nvrtc_infinity_nan {
    () => {
        "#ifndef INFINITY
#define INFINITY __int_as_float(0x7f800000)
#endif
#ifndef NAN
#define NAN __int_as_float(0x7fc00000)
#endif
"
    };
}
pub(crate) use nvrtc_infinity_nan;

/// The program of the derivative of the rates in the time, `dfdt` of `model`: the assignment
/// rules and their derivatives as lets, only those the derivatives of the rates read, and the
/// derivative of every rate (zero where it does not depend on the time) as the outputs, with the
/// common subexpressions.
pub(crate) fn dfdt_program(model: &Model, dfdt: &TimeDerivatives) -> Program {
    let lets: Vec<Assignment> = model
        .assignment_rules
        .iter()
        .cloned()
        .chain(dfdt.rules.iter().map(|(j, d)| Assignment {
            target: Symbol::Derivative(*j),
            expr: d.clone(),
        }))
        .collect();
    let outputs: Vec<Expr> = dfdt
        .rates
        .iter()
        .map(|d| d.clone().unwrap_or(Expr::Number(0.0)))
        .collect();
    optimize::program(&lets, &outputs, true, &mut 0)
}

/// The prefix of the C functions of the model of the id `id`: `sbmlsim_model_<id>_`, every
/// character of the id which may not be in a C identifier `_`.
pub fn symbol_prefix(id: &str) -> String {
    let id: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("sbmlsim_model_{id}_")
}

/// Whether an expression of the model reads its history.
pub(crate) fn reads_history(model: &Model, discontinuities: &[Expr]) -> bool {
    fn reads(e: &Expr) -> bool {
        match e {
            Expr::Number(_) | Expr::Bool(_) | Expr::Symbol(_) => false,
            Expr::Apply { op, args } => {
                matches!(op, Op::Delay | Op::HistoryQuery) || args.iter().any(reads)
            }
            Expr::Piecewise { pieces, otherwise } => {
                pieces.iter().any(|(v, c)| reads(v) || reads(c))
                    || otherwise.as_deref().is_some_and(reads)
            }
        }
    }
    let events = model.events.iter().flat_map(|e| {
        std::iter::once(&e.trigger)
            .chain(&e.delay)
            .chain(&e.priority)
            .chain(e.assignments.iter().map(|a| &a.value))
    });
    model
        .rates
        .iter()
        .chain(model.assignment_rules.iter().map(|a| &a.expr))
        .chain(model.initial.iter().map(|a| &a.expr))
        .chain(model.selections.iter().map(|s| &s.expr))
        .chain(events)
        .chain(discontinuities)
        .any(reads)
}

/// The operators of the model representation which are more than an expression of
/// `<math.h>`, as `model.wasm` computes them, each argument evaluated once; guarded, so the
/// C of several models may be one translation unit.
///
/// A template of [`render_math`]: `$Q` the qualifier of the functions, `$G` the guard, `$F` the
/// floating type, `$I` the integer type of the quotient, and `$(x)` a literal (`x` a number as
/// written, or a name of a number of `sbmlsim_ir::eval`).
const MATH: &str = r#"#ifndef $G
#define $G
$Q int sbmlsim_math_eq($F a, $F b) { return !(a < b || a > b); }
$Q int sbmlsim_math_neq($F a, $F b) { return a != b; }
$Q int sbmlsim_math_gt($F a, $F b) { return !(a <= b); }
$Q int sbmlsim_math_lt($F a, $F b) { return !(a >= b); }
$Q int sbmlsim_math_geq($F a, $F b) { return !(a < b); }
$Q int sbmlsim_math_leq($F a, $F b) { return !(a > b); }
$Q $F sbmlsim_math_max($F a, $F b) { return a > b ? a : b; }
$Q $F sbmlsim_math_min($F a, $F b) { return a < b ? a : b; }
$Q $F sbmlsim_math_xorsign($F a, $F b) {
    $F left = (a < $(0.0) - b) ? a : $(0.0) - b;
    $F right = ($(0.0) - a < b) ? $(0.0) - a : b;
    return left > right ? left : right;
}
$Q $F sbmlsim_math_quotient($F a, $F b) {
    $F q = a / b;
    return (q > $(QUOTIENT_LOW) && q < $(QUOTIENT_HIGH)) ? ($F)($I)q : $(QUOTIENT_INVALID);
}
$Q $F sbmlsim_math_factorial($F x) {
    if (x != x) return NAN;
    if (x <= $(0.0) || x == INFINITY) return $(1.0);
    if (x >= $(171.0)) return INFINITY;
    $F terms[172];
    int n = 0;
    for ($F a = x; a > $(0.0); a -= $(1.0)) terms[n++] = a;
    $F r = $(1.0);
    while (n > 0) r *= terms[--n];
    return r;
}
$Q $F sbmlsim_math_coth($F x) { return $COSH(x) / $SINH(x); }
$Q $F sbmlsim_math_arccot($F x) { return x == $(0.0) ? $(HALF_PI) : $ATAN($(1.0) / x); }
$Q $F sbmlsim_math_arcsinh($F x) { return $LOG(x + sqrt(x * x + $(1.0))); }
$Q $F sbmlsim_math_arccosh($F x) { return $LOG(x + sqrt(x * x - $(1.0))); }
$Q $F sbmlsim_math_half_log_ratio($F r) {
    return ($LOG($(1.0) + r) - $LOG($(1.0) - r)) * $(0.5);
}
$Q $F sbmlsim_math_arcsech($F x) {
    $F r = $(1.0) / x;
    return $LOG(r + sqrt(r - $(1.0)) * sqrt(r + $(1.0)));
}
$Q $F sbmlsim_math_arccsch($F x) {
    return $LOG($(1.0) / x + sqrt($(1.0) / (x * x) + $(1.0)));
}
#endif
"#;

/// The standard normal distribution of the inverse distribution functions of the draws of
/// distrib, as mathlib computes it: the distribution function of `erf` around zero and `erfc` in
/// the tails, and the quantile of the algorithm AS 241 of Wichura with the constants and the
/// order of the operations of mathlib, since `<math.h>` has no quantile. Shared by C and CUDA. `$Q` the qualifier.
pub(crate) const NORMAL: &str = r#"#ifndef SBMLSIM_C_NORMAL
#define SBMLSIM_C_NORMAL
$Q double sbmlsim_math_normal_cdf(double x) {
    double z = x * 0.7071067811865476;
    if (fabs(z) < 0.7071067811865476) return 0.5 + 0.5 * sbmlsim_mathlib_erf(z);
    double tail = 0.5 * sbmlsim_mathlib_erfc(fabs(z));
    return z > 0.0 ? 1.0 - tail : tail;
}
$Q double sbmlsim_math_normal_quantile(double p) {

    if (!(p > 0.0 && p < 1.0)) return NAN;
    double q = p - 0.5;
    if (fabs(q) <= 0.425) {
        double r = 0.180625 - q * q;
        return q
            * (((((((2.5090809287301227e3 * r + 3.343057558358813e4) * r
                + 6.72657709270087e4)
                * r
                + 4.592195393154987e4)
                * r
                + 1.373169376550946e4)
                * r
                + 1.9715909503065513e3)
                * r
                + 1.3314166789178438e2)
                * r
                + 3.3871328727963665)
            / (((((((5.226495278852545e3 * r + 2.8729085735721943e4) * r
                + 3.930789580009271e4)
                * r
                + 2.1213794301586597e4)
                * r
                + 5.394196021424751e3)
                * r
                + 6.871870074920579e2)
                * r
                + 4.231333070160091e1)
                * r
                + 1.0);
    }
    double tail = q < 0.0 ? p : 1.0 - p;
    double r = sqrt(-sbmlsim_mathlib_libm_log(tail));
    double value;
    if (r <= 5.0) {
        r -= 1.6;
        value = (((((((7.745450142783414e-4 * r + 2.2723844989269184e-2) * r
            + 2.417807251774506e-1)
            * r
            + 1.2704582524523684)
            * r
            + 3.6478483247632045)
            * r
            + 5.769497221460691)
            * r
            + 4.630337846156546)
            * r
            + 1.4234371107496835)
            / (((((((1.0507500716444168e-9 * r + 5.475938084995345e-4) * r
                + 1.5198666563616457e-2)
                * r
                + 1.4810397642748008e-1)
                * r
                + 6.897673349851e-1)
                * r
                + 1.6763848301838038)
                * r
                + 2.053191626637759)
                * r
                + 1.0);
    } else {
        r -= 5.0;
        value = (((((((2.0103343992922881e-7 * r + 2.7115555687434876e-5) * r
            + 1.2426609473880784e-3)
            * r
            + 2.6532189526576124e-2)
            * r
            + 2.965605718285049e-1)
            * r
            + 1.7848265399172913)
            * r
            + 5.463784911164114)
            * r
            + 6.657904643501103)
            / (((((((2.0442631033899397e-15 * r + 1.421511758316446e-7) * r
                + 1.8463183175100548e-5)
                * r
                + 7.868691311456133e-4)
                * r
                + 1.4875361290850615e-2)
                * r
                + 1.369298809227358e-1)
                * r
                + 5.99832206555888e-1)
                * r
                + 1.0);
    }
    return q < 0.0 ? -value : value;

}
$Q double sbmlsim_math_normal_ppf(double p) {
    if (p == 0.0) return -INFINITY;
    if (p == 1.0) return INFINITY;
    return sbmlsim_math_normal_quantile(p);
}
#endif
"#;

/// The operators of [`MATH`] in `double` with the numbers of `sbmlsim_ir::eval`, each function
/// declared `qualifier` (`static inline`, or `CEED_QFUNCTION_HELPER` in a QFunction).
pub(crate) fn math(qualifier: &str) -> String {
    render_math(MATH, Flavour::Double, qualifier)
}

/// The operators of [`MATH`] in `double` for the C target of a native model, whose logarithm,
/// `cosh`, `sinh` and `atan` are those of mathlib (see [`mathlib_source`] and
/// [`libm_source`]); guarded on its own.
pub(crate) fn math_mathlib(qualifier: &str) -> String {
    render_math(MATH, Flavour::Mathlib, qualifier)
}

/// The prefix of the functions of mathlib in the C of a native model.
pub(crate) const MATHLIB_PREFIX: &str = "sbmlsim_mathlib_";

/// The C of `exp`, `log` and `pow` of mathlib, which the C target calls in place of those of
/// `<math.h>`, so a native model computes the bits of `model.wasm` (see
/// `sbmlsim_mathlib::arm::c_source`).
pub(crate) fn mathlib_source() -> String {
    sbmlsim_mathlib::arm::c_source(MATHLIB_PREFIX)
}

/// The C of the functions of mathlib which are those of the crate libm (the trigonometric and
/// hyperbolic functions, `log1p`, `expm1`, `erf`, `erfc` and the `exp` and `log` of libm), which
/// the C target calls in place of those of `<math.h>` (see `sbmlsim_mathlib::libm_c::c_source`).
pub(crate) fn libm_source() -> String {
    sbmlsim_mathlib::libm_c::c_source(MATHLIB_PREFIX)
}

/// The operators of [`MATH`] in `REAL` (see [`Flavour::Real`]), each function declared
/// `qualifier`: every literal cast to `REAL`, the quotient truncated through an `int` (no
/// `<stdint.h>` under NVRTC), guarded on its own.
pub(crate) fn math_real(qualifier: &str) -> String {
    render_math(MATH, Flavour::Real, qualifier)
}

/// The text of a template of the math ([`MATH`]) in `flavour`, its functions declared
/// `qualifier`.
///
/// # Panics
///
/// For a literal `$(` without its `)`.
fn render_math(template: &str, flavour: Flavour, qualifier: &str) -> String {
    let (guard, int, log) = match flavour {
        Flavour::Double => ("SBMLSIM_C_MATH", "int32_t", "log"),
        Flavour::Mathlib => ("SBMLSIM_C_MATH_MATHLIB", "int32_t", "sbmlsim_mathlib_log"),
        Flavour::Real => ("SBMLSIM_C_MATH_REAL", "int", "log"),
    };
    let text = template
        .replace("$LOG", log)
        .replace("$COSH", flavour.libm("cosh"))
        .replace("$SINH", flavour.libm("sinh"))
        .replace("$ATAN", flavour.libm("atan"))
        .replace("$Q", qualifier)
        .replace("$G", guard)
        .replace("$F", flavour.float())
        .replace("$I", int);
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(start) = rest.find("$(") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after
            .find(')')
            .expect("a literal of the template ends with `)`");
        let value = match &after[..end] {
            "QUOTIENT_LOW" => number(QUOTIENT_LOW),
            "QUOTIENT_HIGH" => number(QUOTIENT_HIGH),
            "QUOTIENT_INVALID" => number(QUOTIENT_INVALID),
            "HALF_PI" => number(HALF_PI),
            written => written.to_string(),
        };
        out.push_str(&flavour.literal(&value));
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// A double as a C literal of its bits: the shortest decimal which reads back as it (a
/// negative one in parentheses), `NAN` and `INFINITY` of `<math.h>`.
pub(crate) fn number(x: f64) -> String {
    if x.is_nan() {
        "NAN".to_string()
    } else if x.is_infinite() {
        if x > 0.0 { "INFINITY" } else { "(-INFINITY)" }.to_string()
    } else if x.is_sign_negative() {
        format!("({x:e})")
    } else {
        format!("{x:e}")
    }
}

/// The floating type of the arithmetic of a printed function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flavour {
    /// `double`, every literal as [`number`] writes it, the math functions of `<math.h>`: the
    /// QFunction target.
    Double,
    /// `double` as [`Flavour::Double`], with the functions of mathlib ([`mathlib_source`],
    /// [`libm_source`]) in place of those of `<math.h>` but the exact ones: the C target of a
    /// native model.
    Mathlib,
    /// `REAL`, a macro of the source (`double` or `float`), every literal cast to it,
    /// `((REAL)1e0)`, so a `float` build computes nothing in `double`: the CUDA target.
    Real,
}

impl Flavour {
    /// The floating type.
    pub(crate) fn float(self) -> &'static str {
        match self {
            Flavour::Double | Flavour::Mathlib => "double",
            Flavour::Real => "REAL",
        }
    }

    /// A literal of the C (`1.0`, `NAN`, a [`number`]) in the floating type.
    pub(crate) fn literal(self, text: &str) -> String {
        match self {
            Flavour::Double | Flavour::Mathlib => text.to_string(),
            Flavour::Real => format!("((REAL){text})"),
        }
    }

    /// The name of a function of `<math.h>` in the C: that of mathlib in [`Flavour::Mathlib`],
    /// else the function itself.
    pub(crate) fn libm(self, name: &'static str) -> &'static str {
        match (self, name) {
            (Flavour::Mathlib, "exp") => "sbmlsim_mathlib_exp",
            (Flavour::Mathlib, "log") => "sbmlsim_mathlib_log",
            (Flavour::Mathlib, "pow") => "sbmlsim_mathlib_pow",
            (Flavour::Mathlib, "sin") => "sbmlsim_mathlib_sin",
            (Flavour::Mathlib, "cos") => "sbmlsim_mathlib_cos",
            (Flavour::Mathlib, "tan") => "sbmlsim_mathlib_tan",
            (Flavour::Mathlib, "asin") => "sbmlsim_mathlib_asin",
            (Flavour::Mathlib, "acos") => "sbmlsim_mathlib_acos",
            (Flavour::Mathlib, "atan") => "sbmlsim_mathlib_atan",
            (Flavour::Mathlib, "sinh") => "sbmlsim_mathlib_sinh",
            (Flavour::Mathlib, "cosh") => "sbmlsim_mathlib_cosh",
            (Flavour::Mathlib, "tanh") => "sbmlsim_mathlib_tanh",
            (Flavour::Mathlib, "log1p") => "sbmlsim_mathlib_log1p",
            (Flavour::Mathlib, "expm1") => "sbmlsim_mathlib_expm1",
            _ => name,
        }
    }
}

/// How a function reads the time, the states and the parameters (the constants behind them).
pub(crate) struct Access {
    /// The time.
    pub time: String,
    /// The state of an index.
    pub state: Box<dyn Fn(u32) -> String>,
    /// The parameter of an index of `p`, the constants behind the parameters.
    pub param: Box<dyn Fn(u32) -> String>,
}

impl Access {
    /// `t`, `y[i]` and `p[i]`, the arguments of the functions of `model/2`.
    pub(crate) fn vectors() -> Access {
        Access {
            time: "t".to_string(),
            state: Box::new(|i| format!("y[{i}]")),
            param: Box::new(|i| format!("p[{i}]")),
        }
    }
}

/// The body of a C function being written: its lines, the locals of its lets, and how it reads
/// the symbols which are no lets.
pub(crate) struct Body {
    code: String,
    indent: usize,
    lets: HashMap<Symbol, String>,
    saved: Vec<HashMap<Symbol, String>>,
    locals: u32,
    n_params: u32,
    access: Access,
    flavour: Flavour,
    pub(crate) sites: Option<std::sync::Arc<HashMap<String, usize>>>,
}

impl Body {
    /// An empty body of a model of `n_params` parameters (the first constant is `p[n_params]`).
    pub(crate) fn new(n_params: u32, access: Access) -> Body {
        Body {
            code: String::new(),
            indent: 1,
            lets: HashMap::new(),
            saved: Vec::new(),
            locals: 0,
            n_params,
            access,
            flavour: Flavour::Double,
            sites: None,
        }
    }

    /// The body in the floating type of `flavour` (a new body is [`Flavour::Double`]).
    pub(crate) fn with_flavour(mut self, flavour: Flavour) -> Body {
        self.flavour = flavour;
        self
    }

    /// A number as a literal of the floating type.
    fn number(&self, x: f64) -> String {
        self.flavour.literal(&number(x))
    }

    /// The lines written.
    pub(crate) fn finish(self) -> String {
        self.code
    }

    /// A line at the indentation of the block.
    pub(crate) fn line(&mut self, text: &str) {
        for _ in 0..self.indent {
            self.code.push_str("    ");
        }
        self.code.push_str(text);
        self.code.push('\n');
    }

    /// Opens a block after `header` (`if (...)`, `case 3:`); the lets of the block end with it.
    pub(crate) fn open(&mut self, header: &str) {
        self.line(&format!("{header} {{"));
        self.indent += 1;
        self.saved.push(self.lets.clone());
    }

    /// Closes the block, followed by `suffix`.
    pub(crate) fn close(&mut self, suffix: &str) {
        self.lets = self.saved.pop().expect("an open block");
        self.indent -= 1;
        self.line(&format!("}}{suffix}"));
    }

    /// A new name of a local.
    fn fresh(&mut self, stem: &str) -> String {
        self.locals += 1;
        format!("{stem}{}", self.locals)
    }

    /// The memory of a state, a parameter or a constant.
    pub(crate) fn address(&self, s: Symbol) -> String {
        match s {
            Symbol::State(i) => (self.access.state)(i),
            Symbol::Param(i) => (self.access.param)(i),
            Symbol::Constant(k) => (self.access.param)(self.n_params + k),
            Symbol::Time | Symbol::Derivative(_) | Symbol::Common(_) => {
                unreachable!("{s:?} is no entity of the memory")
            }
        }
    }

    /// The value of a symbol: its let, else the time or its memory.
    fn read(&self, s: Symbol) -> String {
        if let Some(local) = self.lets.get(&s) {
            return local.clone();
        }
        match s {
            Symbol::Time => self.access.time.clone(),
            Symbol::Derivative(_) | Symbol::Common(_) => unreachable!("{s:?} read before its let"),
            _ => self.address(s),
        }
    }

    /// `const double v = e;`, which later expressions read for `symbol`.
    pub(crate) fn let_(&mut self, symbol: Symbol, e: &Expr) {
        let local = self.keep(e);
        self.lets.insert(symbol, local);
    }

    /// The value of `e` in a new local.
    pub(crate) fn keep(&mut self, e: &Expr) -> String {
        let value = self.f64(e);
        self.keep_text(&value)
    }

    /// The value of a C expression in a new local.
    fn keep_text(&mut self, value: &str) -> String {
        let local = self.fresh("v");
        let float = self.flavour.float();
        self.line(&format!("const {float} {local} = {value};"));
        local
    }

    /// `lvalue = e;`.
    pub(crate) fn store(&mut self, lvalue: &str, e: &Expr) {
        let value = self.f64(e);
        self.line(&format!("{lvalue} = {value};"));
    }

    /// Evaluates the assignment rules into locals, which later expressions read for their
    /// targets; the locals of an earlier evaluation are forgotten.
    pub(crate) fn assign_locals(&mut self, model: &Model) {
        self.lets.clear();
        for a in &model.assignment_rules {
            self.let_(a.target, &a.expr);
        }
    }

    /// Forgets the locals of the assignment rules: later expressions read the memory.
    fn forget_rules(&mut self) {
        self.lets.clear();
    }

    /// The statements of a program, the output `k` written by `output`.
    pub(crate) fn program(
        &mut self,
        program: &Program,
        mut output: impl FnMut(&mut Body, u32, &Expr),
    ) {
        let mut k = 0;
        for statement in &program.statements {
            match statement {
                Statement::Let(symbol, e) => self.let_(*symbol, e),
                Statement::Output(e) => {
                    output(self, k, e);
                    k += 1;
                }
            }
        }
    }

    /// The C of an expression as a double.
    pub(crate) fn f64(&mut self, e: &Expr) -> String {
        self.value(e, 0)
    }

    /// The C of an expression as a boolean (an `int`, 0 or 1).
    pub(crate) fn bool(&mut self, e: &Expr) -> String {
        self.boolean(e, 0)
    }

    /// An expression as a double at the nesting `level` of its statement.
    fn value(&mut self, e: &Expr, level: usize) -> String {
        if level > MAX_NESTING && !is_leaf(e) {
            return self.hoist_value(e);
        }
        match e {
            Expr::Number(x) => self.number(*x),
            Expr::Bool(b) => self.flavour.literal(if *b { "1.0" } else { "0.0" }),
            Expr::Symbol(s) => self.read(*s),
            Expr::Apply { op, .. } if is_boolean(*op) => {
                let float = self.flavour.float();
                format!("(({float}){})", self.boolean(e, level + 1))
            }
            Expr::Apply { op, args } => self.apply(*op, args, level),
            Expr::Piecewise { pieces, otherwise } => {
                let mut text = String::from("(");
                let mut level = level;
                for (value, condition) in pieces {
                    level += 1;
                    let condition = self.boolean(condition, level);
                    let value = self.value(value, level);
                    write!(text, "{condition} ? {value} : ").unwrap();
                }
                match otherwise {
                    Some(o) => text.push_str(&self.value(o, level + 1)),
                    None => text.push_str(&self.flavour.literal("NAN")),
                }
                text.push(')');
                text
            }
        }
    }

    /// An expression as a double in a local before the statement: a `piecewise` as the lazy
    /// chain of its pieces.
    fn hoist_value(&mut self, e: &Expr) -> String {
        match e {
            Expr::Piecewise { pieces, otherwise } => {
                let local = self.fresh("v");
                let float = self.flavour.float();
                self.line(&format!("{float} {local};"));
                self.open("do");
                for (value, condition) in pieces {
                    let condition = self.boolean(condition, 0);
                    self.open(&format!("if ({condition})"));
                    self.store(&local, value);
                    self.line("break;");
                    self.close("");
                }
                match otherwise {
                    Some(o) => self.store(&local, o),
                    None => {
                        let nan = self.flavour.literal("NAN");
                        self.line(&format!("{local} = {nan};"));
                    }
                }
                self.close(" while (0);");
                local
            }
            _ => {
                let value = self.value(e, 0);
                self.keep_text(&value)
            }
        }
    }

    /// An expression as a boolean at the nesting `level` of its statement.
    fn boolean(&mut self, e: &Expr, level: usize) -> String {
        if level > MAX_NESTING && !is_leaf(e) {
            let value = self.boolean(e, 0);
            let local = self.fresh("b");
            self.line(&format!("const int {local} = {value};"));
            return local;
        }
        let next = level + 1;
        match e {
            Expr::Bool(b) => if *b { "1" } else { "0" }.to_string(),
            Expr::Apply { op, args } if is_boolean(*op) => match op {
                Op::And | Op::Or | Op::Xor => {
                    let (identity, join) = match op {
                        Op::And => ("1", " && "),
                        Op::Or => ("0", " || "),
                        _ => ("0", " ^ "),
                    };
                    if args.is_empty() {
                        return identity.to_string();
                    }
                    let parts: Vec<String> = args.iter().map(|a| self.boolean(a, next)).collect();
                    format!("({})", parts.join(join))
                }
                Op::Not => format!("(!{})", self.boolean(&args[0], next)),
                Op::Implies => {
                    let a = self.boolean(&args[0], next);
                    let b = self.boolean(&args[1], next);
                    format!("(!{a} || {b})")
                }
                _ => self.relation(*op, args, level),
            },
            _ => {
                let zero = self.flavour.literal("0.0");
                format!("(fabs({}) > {zero})", self.value(e, next))
            }
        }
    }

    /// An unordered relation over its arguments, a chain over more than two (each argument
    /// evaluated once, into a local).
    fn relation(&mut self, op: Op, args: &[Expr], level: usize) -> String {
        let name = match op {
            Op::Eq => "eq",
            Op::Neq => "neq",
            Op::Gt => "gt",
            Op::Lt => "lt",
            Op::Geq => "geq",
            Op::Leq => "leq",
            _ => unreachable!("{op:?} is no relation"),
        };
        match args {
            [] | [_] => "1".to_string(),
            [a, b] => {
                let a = self.value(a, level + 1);
                let b = self.value(b, level + 1);
                format!("sbmlsim_math_{name}({a}, {b})")
            }
            _ => {
                let locals: Vec<String> = args.iter().map(|a| self.keep(a)).collect();
                let pairs: Vec<String> = locals
                    .windows(2)
                    .map(|w| format!("sbmlsim_math_{name}({}, {})", w[0], w[1]))
                    .collect();
                format!("({})", pairs.join(" && "))
            }
        }
    }

    /// A call of a function of one argument.
    fn call(&mut self, function: &str, arg: &Expr, level: usize) -> String {
        format!("{function}({})", self.value(arg, level + 1))
    }

    /// A left fold of `function` of two arguments; every [`MAX_NESTING`] arguments the
    /// accumulated value goes into a local.
    fn fold(&mut self, function: &str, first: &Expr, rest: &[Expr], level: usize) -> String {
        let mut acc = self.value(first, level + 1);
        for (k, e) in rest.iter().enumerate() {
            if k > 0 && k % MAX_NESTING == 0 {
                acc = self.keep_text(&acc);
            }
            let b = self.value(e, level + 1 + k % MAX_NESTING);
            acc = format!("{function}({acc}, {b})");
        }
        acc
    }

    /// An arithmetic operator or a function.
    fn apply(&mut self, op: Op, args: &[Expr], level: usize) -> String {
        let next = level + 1;
        let one = self.number(1.0);
        match op {
            Op::HistoryQuery => {
                let lag = self.f64(&args[0]);
                format!("hist_clock(ctx, t, {lag})")
            }
            Op::Delay => {
                if matches!(args[1], Expr::Number(v) if v == 0.0) {
                    return self.f64(&args[0]);
                }
                let index =
                    self.sites.as_ref().expect("history operand")[&optimize::tree_key(&args[0])];
                let lag = self.keep(&args[1]);
                if matches!(args[1], Expr::Number(_)) {
                    return format!("hist_operand_{index}(ctx,t,{lag})");
                }
                let result = self.fresh("delayed");
                self.line(&format!("double {result};"));
                self.open(&format!("if ({lag} == 0.0)"));
                self.store(&result, &args[0]);
                self.close("");
                self.open("else");
                self.line(&format!("{result} = hist_operand_{index}(ctx,t,{lag});"));
                self.close("");
                result
            }
            Op::Plus | Op::Times => match args {
                [] => self.number(if op == Op::Plus { 0.0 } else { 1.0 }),
                [a] => self.value(a, level),
                _ => {
                    let join = if op == Op::Plus { " + " } else { " * " };
                    let parts: Vec<String> = args.iter().map(|a| self.value(a, next)).collect();
                    format!("({})", parts.join(join))
                }
            },
            Op::Minus if args.len() == 1 => {
                format!("({} - {})", self.number(0.0), self.value(&args[0], next))
            }
            Op::Minus | Op::Divide => {
                let a = self.value(&args[0], next);
                let b = self.value(&args[1], next);
                let operator = if op == Op::Minus { '-' } else { '/' };
                format!("({a} {operator} {b})")
            }
            Op::Power => {
                let a = self.value(&args[0], next);
                let b = self.value(&args[1], next);
                format!("{}({a}, {b})", self.flavour.libm("pow"))
            }
            Op::Root if args.len() == 1 => {
                let x = self.value(&args[0], next);
                format!("{}({x}, {})", self.flavour.libm("pow"), self.number(0.5))
            }
            Op::Root => {
                let x = self.value(&args[1], next);
                let n = self.value(&args[0], next + 1);
                format!("{}({x}, ({one} / {n}))", self.flavour.libm("pow"))
            }
            Op::Abs => self.call("fabs", &args[0], level),
            Op::Floor => self.call("floor", &args[0], level),
            Op::Ceiling => self.call("ceil", &args[0], level),
            Op::Log if args.len() == 1 => {
                let x = self.value(&args[0], next);
                let log = self.flavour.libm("log");
                format!("({log}({x}) / {log}({}))", self.number(10.0))
            }
            Op::Log => {
                let x = self.value(&args[1], next);
                let b = self.value(&args[0], next);
                let log = self.flavour.libm("log");
                format!("({log}({x}) / {log}({b}))")
            }
            Op::Exp => self.call(self.flavour.libm("exp"), &args[0], level),
            Op::Ln => self.call(self.flavour.libm("log"), &args[0], level),
            Op::Factorial => self.call("sbmlsim_math_factorial", &args[0], level),
            Op::Special(special) => unreachable!(
                "{} is refused before the C of a model is written",
                special.name()
            ),
            Op::NormalPpf => self.call("sbmlsim_math_normal_ppf", &args[0], level),
            Op::NormalCdf => self.call("sbmlsim_math_normal_cdf", &args[0], level),
            Op::Log1p => self.call(self.flavour.libm("log1p"), &args[0], level),
            Op::Expm1 => self.call(self.flavour.libm("expm1"), &args[0], level),
            Op::Sin => self.call(self.flavour.libm("sin"), &args[0], level),
            Op::Cos => self.call(self.flavour.libm("cos"), &args[0], level),
            Op::Tan => self.call(self.flavour.libm("tan"), &args[0], level),
            Op::Sinh => self.call(self.flavour.libm("sinh"), &args[0], level),
            Op::Cosh => self.call(self.flavour.libm("cosh"), &args[0], level),
            Op::Tanh => self.call(self.flavour.libm("tanh"), &args[0], level),
            Op::Arcsin => self.call(self.flavour.libm("asin"), &args[0], level),
            Op::Arccos => self.call(self.flavour.libm("acos"), &args[0], level),
            Op::Arctan => self.call(self.flavour.libm("atan"), &args[0], level),
            Op::Sec | Op::Csc | Op::Cot | Op::Sech | Op::Csch => {
                let function = match op {
                    Op::Sec => "cos",
                    Op::Csc => "sin",
                    Op::Cot => "tan",
                    Op::Sech => "cosh",
                    _ => "sinh",
                };
                format!(
                    "({one} / {})",
                    self.call(self.flavour.libm(function), &args[0], next)
                )
            }
            Op::Coth => self.call("sbmlsim_math_coth", &args[0], level),
            Op::Arcsec | Op::Arccsc => {
                let function = self
                    .flavour
                    .libm(if op == Op::Arcsec { "acos" } else { "asin" });
                let x = self.value(&args[0], next + 1);
                format!("{function}(({one} / {x}))")
            }
            Op::Arccot => self.call("sbmlsim_math_arccot", &args[0], level),
            Op::Arcsinh => self.call("sbmlsim_math_arcsinh", &args[0], level),
            Op::Arccosh => self.call("sbmlsim_math_arccosh", &args[0], level),
            Op::Arctanh => self.call("sbmlsim_math_half_log_ratio", &args[0], level),
            Op::Arccoth => {
                let x = self.value(&args[0], next + 1);
                format!("sbmlsim_math_half_log_ratio(({one} / {x}))")
            }
            Op::Arcsech => self.call("sbmlsim_math_arcsech", &args[0], level),
            Op::Arccsch => self.call("sbmlsim_math_arccsch", &args[0], level),
            Op::XorSign => match args.split_first() {
                None => self.number(-1.0),
                Some((first, rest)) => self.fold("sbmlsim_math_xorsign", first, rest, level),
            },
            Op::Max | Op::Min => match args.split_first() {
                None => self.number(if op == Op::Max {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }),
                Some((first, [])) => self.value(first, level),
                Some((first, rest)) => {
                    let function = if op == Op::Max {
                        "sbmlsim_math_max"
                    } else {
                        "sbmlsim_math_min"
                    };
                    self.fold(function, first, rest, level)
                }
            },
            Op::Rem => {
                let a = self.value(&args[0], next);
                let b = self.value(&args[1], next);
                format!("fmod({a}, {b})")
            }
            Op::Quotient => {
                let a = self.value(&args[0], next);
                let b = self.value(&args[1], next);
                format!("sbmlsim_math_quotient({a}, {b})")
            }
            _ => unreachable!("{op:?} is boolean"),
        }
    }
}

/// Whether an expression is a literal or a symbol.
fn is_leaf(e: &Expr) -> bool {
    matches!(e, Expr::Number(_) | Expr::Bool(_) | Expr::Symbol(_))
}

/// The translation unit being written: its code, the prefix of its functions, the number of
/// parameters of the model and the qualifier of its functions (empty, or
/// `CEED_QFUNCTION_HELPER ` in a QFunction).
pub(crate) struct Unit {
    pub code: String,
    pub prefix: String,
    pub n_params: u32,
    pub qualifier: &'static str,
    /// The arithmetic of the functions: [`Flavour::Mathlib`] in the C target,
    /// [`Flavour::Double`] in the QFunction target.
    pub(crate) flavour: Flavour,
    pub(crate) sites: Option<std::sync::Arc<HashMap<String, usize>>>,
}

impl Unit {
    /// Adds the function `<qualifier><result> <prefix><name><arguments>` whose body `body`
    /// writes.
    pub(crate) fn function(
        &mut self,
        result: &str,
        name: &str,
        arguments: &str,
        body: impl FnOnce(&mut Body),
    ) {
        let mut b = Body::new(self.n_params, Access::vectors()).with_flavour(self.flavour);
        b.sites = self.sites.clone();
        let context = self.sites.is_some() && !matches!(name, "event_sizes" | "sizes" | "defaults");
        let extra = if context { "History *ctx, " } else { "" };
        let suffix = if context { "_history" } else { "" };
        body(&mut b);
        let (qualifier, prefix) = (self.qualifier, &self.prefix);
        writeln!(
            self.code,
            "{qualifier}{result} {prefix}{name}{suffix}({extra}{arguments}) {{"
        )
        .unwrap();
        self.code.push_str(&b.finish());
        self.code.push_str("}\n\n");
    }
}

/// The arguments of the functions of `(t, y, p, out)`.
const VECTORS: &str =
    "double t, const double *restrict y, const double *restrict p, double *restrict out";
/// The arguments of the functions of an event index `(i, t, y, p)`.
const INDEXED: &str = "uint32_t i, double t, const double *restrict y, const double *restrict p";

/// The C of the model: the functions of `model/2` from the programs of `plan`.
pub(crate) fn source(
    model: &Model,
    plan: &Plan,
    constants_after_assign: Option<&Program>,
    description: &ModelDescription,
    independent_roots: bool,
    history: Option<&sbmlsim_codegen::probes::HistoryPlan>,
) -> String {
    let mut unit = Unit {
        code: String::new(),
        prefix: symbol_prefix(&description.id),
        n_params: model.parameters.len() as u32,
        qualifier: "",
        flavour: Flavour::Mathlib,
        sites: history.map(|h| {
            std::sync::Arc::new(
                h.sites
                    .iter()
                    .enumerate()
                    .map(|(i, e)| (optimize::tree_key(e), i))
                    .collect(),
            )
        }),
    };
    writeln!(
        unit.code,
        "/* The model `{}` of sbmlsim-core (sbmlsim-c {}): the functions of the contract {}. */",
        description.id.replace("*/", "* /"),
        env!("CARGO_PKG_VERSION"),
        sbmlsim_abi::MODEL_CONTRACT
    )
    .unwrap();
    unit.code
        .push_str("#include <math.h>\n#include <stdint.h>\n\n");
    unit.code.push_str(&mathlib_source());
    unit.code.push_str(&libm_source());
    unit.code.push_str(&math_mathlib("static inline"));
    unit.code.push_str(&NORMAL.replace("$Q", "static inline"));
    unit.code.push('\n');

    if let Some(h) = history {
        crate::history_emit::helpers(&mut unit, model, h);
    }

    if independent_roots {
        unit.function("uint32_t", ROOTS_INDEPENDENT, "void", |b| {
            b.line(&format!("return {}u;", model.n_algebraic));
        });
    }

    // defaults(p, y): the default of every parameter and state
    unit.function(
        "void",
        "defaults",
        "double *restrict p, double *restrict y",
        |b| {
            for (i, e) in model.parameters.iter().enumerate() {
                let lvalue = b.address(Symbol::Param(i as u32));
                b.line(&format!("{lvalue} = {};", number(e.default)));
            }
            for (i, e) in model.states.iter().enumerate() {
                let lvalue = b.address(Symbol::State(i as u32));
                b.line(&format!("{lvalue} = {};", number(e.default)));
            }
        },
    );

    // init(t, p, y, fixed): each initial evaluation unless its target is fixed, then the
    // constants
    let constants = |b: &mut Body, program: &Program| {
        b.program(program, |b, k, e| {
            let lvalue = b.address(Symbol::Constant(k));
            b.store(&lvalue, e);
        });
    };
    unit.function(
        "void",
        "init",
        "double t, double *restrict p, double *restrict y, const uint8_t *restrict fixed",
        |b| {
            for (a, program) in model.initial.iter().zip(&plan.init) {
                let k = match a.target {
                    Symbol::Param(i) => i,
                    Symbol::State(i) => model.parameters.len() as u32 + i,
                    other => unreachable!("{other:?} is no target"),
                };
                b.open(&format!("if (fixed[{k}] == 0)"));
                let lvalue = b.address(a.target);
                b.program(program, |b, _, e| b.store(&lvalue, e));
                b.close("");
            }
            constants(b, &plan.constants);
        },
    );

    // rhs, jac, roots of (t, y, p, out)
    // The engine uses colored RHS differences when the compiler supplies no analytic
    // Jacobian. Keep the required ABI entrypoint empty for those models.
    let empty = Program::default();
    let jac = plan.jac.as_ref().unwrap_or(&empty);
    for (name, program) in [("rhs", &plan.rhs), ("jac", jac), ("roots", &plan.roots)] {
        unit.function("void", name, VECTORS, |b| {
            b.program(program, |b, k, e| b.store(&format!("out[{k}]"), e));
            if name == "roots"
                && let Some(h) = history
            {
                let regular = ModelSizes::of(description).roots as usize
                    - h.queries.len() * sbmlsim_abi::history::ROOTS_PER_QUERY;
                for (i, q) in h.queries.iter().enumerate() {
                    let value = b.f64(q);
                    let at = regular + i * sbmlsim_abi::history::ROOTS_PER_QUERY;
                    b.line(&format!("hist_roots(ctx, {i}, {value}, out + {at});"));
                }
            }
        });
    }

    if let Some(pattern) = &description.jacobian_p {
        // Both the column index and the output length cross the native ABI.
        // Validate them using the actual compiled column counts before writing.
        unit.function(
            "int",
            "jac_p_checked",
            &format!("{INDEXED}, double *restrict out, uint32_t len"),
            |b| {
                b.program(&plan.jac_p.prefix, |_, _, _| unreachable!("a let"));
                b.open("switch (i)");
                for (j, branch) in plan.jac_p.branches.iter().enumerate() {
                    if let Some(column) = branch {
                        b.open(&format!("case {j}:"));
                        b.line(&format!("if (len != {}u) return 0;", pattern.rows(j).len()));
                        b.program(column, |b, k, e| b.store(&format!("out[{k}]"), e));
                        b.line("return 1;");
                        b.close("");
                    }
                }
                b.close("");
                b.line(&format!("return i < {}u && len == 0;", pattern.columns()));
            },
        );
    }

    // the functions of an event index
    indexed(
        &mut unit,
        "int",
        "trigger",
        INDEXED,
        &plan.trigger,
        "0",
        |b, e| {
            let value = b.bool(e);
            b.line(&format!("return {value};"));
        },
    );
    for (name, part) in [("priority", &plan.priority), ("delay", &plan.delay)] {
        indexed(&mut unit, "double", name, INDEXED, part, "0.0", |b, e| {
            let value = b.f64(e);
            b.line(&format!("return {value};"));
        });
    }
    // propensity(i, t, y, p): the kinetic law of a reaction of a stochastic simulation
    if description
        .stochastic
        .as_ref()
        .is_some_and(|s| s.propensity)
    {
        let part = &plan.propensity;
        indexed(
            &mut unit,
            "double",
            "propensity",
            INDEXED,
            part,
            "0.0",
            |b, e| {
                let value = b.f64(e);
                b.line(&format!("return {value};"));
            },
        );
    }
    let arguments = format!("{INDEXED}, double *restrict out");
    unit.function("void", "event_values", &arguments, |b| {
        b.program(&plan.event_values.prefix, |_, _, _| unreachable!("a let"));
        b.open("switch (i)");
        for (k, branch) in plan.event_values.branches.iter().enumerate() {
            let branch = branch.as_ref().expect("every event has its values");
            b.open(&format!("case {k}:"));
            b.program(branch, |b, j, e| b.store(&format!("out[{j}]"), e));
            b.line("return;");
            b.close("");
        }
        b.close("");
    });

    // event_apply(i, t, values, y, p), as written
    unit.function(
        "void",
        "event_apply",
        "uint32_t i, double t, const double *restrict values, double *restrict y, \
         double *restrict p",
        |b| {
            b.open("switch (i)");
            for (k, e) in model.events.iter().enumerate() {
                b.open(&format!("case {k}:"));
                event_apply(model, e, b);
                b.line("return;");
                b.close("");
            }
            b.close("");
        },
    );

    // selections(t, y, p, mask, out): the selections of the mask
    unit.function(
        "void",
        "selections",
        "double t, const double *restrict y, const double *restrict p, \
         const uint8_t *restrict mask, double *restrict out",
        |b| {
            b.program(&plan.selections, |b, k, e| {
                b.open(&format!("if (mask[{k}] != 0)"));
                b.store(&format!("out[{k}]"), e);
                b.close("");
            });
        },
    );

    // assign(t, y, p): every rule stored before the next one reads the memory, then the
    // constants
    unit.function(
        "void",
        "assign",
        "double t, double *restrict y, double *restrict p",
        |b| {
            let rules = &model.assignment_rules;
            b.program(&plan.assign, |b, k, e| {
                let lvalue = b.address(rules[k as usize].target);
                b.store(&lvalue, e);
            });
            constants(b, constants_after_assign.unwrap_or(&plan.constants));
        },
    );

    // sizes(out) and event_sizes(out): the sizes of the description
    let sizes = ModelSizes::of(description);
    unit.function("void", "sizes", "uint32_t *out", |b| {
        for (k, x) in sizes.words().iter().enumerate() {
            b.line(&format!("out[{k}] = {x};"));
        }
    });
    unit.function("void", "event_sizes", "uint32_t *out", |b| {
        for (k, x) in sizes.assignments.iter().enumerate() {
            b.line(&format!("out[{k}] = {x};"));
        }
    });
    if let Some(h) = history {
        crate::history_emit::finish(&mut unit, h.sites.len());
    }
    unit.code
}

/// A function of an event index which returns a value: the lets of the prefix, then a case
/// per event which has the part, which returns its value (`end`); `tail` without.
fn indexed(
    unit: &mut Unit,
    result: &str,
    name: &str,
    arguments: &str,
    part: &Branches,
    tail: &str,
    end: impl Fn(&mut Body, &Expr),
) {
    unit.function(result, name, arguments, |b| {
        b.program(&part.prefix, |_, _, _| unreachable!("a let"));
        b.open("switch (i)");
        for (k, branch) in part.branches.iter().enumerate() {
            let Some(branch) = branch else { continue };
            b.open(&format!("case {k}:"));
            b.program(branch, |b, _, e| end(b, e));
            b.close("");
        }
        b.close("");
        b.line(&format!("return {tail};"));
    });
}

/// The statements of `event_apply` of one event, written by the C target ([`Body`]) and by the
/// JIT (`jit.rs`) alike, so both apply an event with the same operations in the same order.
pub(crate) trait EventSink {
    /// A value kept for the rest of the event.
    type Local: Clone;
    /// Evaluates the assignment rules into locals, which later reads of their targets take.
    fn assign_locals(&mut self, model: &Model);
    /// Forgets the locals of the assignment rules: later reads take the memory.
    fn forget_rules(&mut self);
    /// The value of `s` now (its local, else its memory), kept.
    fn keep_symbol(&mut self, s: Symbol) -> Self::Local;
    /// `target = values[j]`.
    fn store_value(&mut self, target: Symbol, j: usize);
    /// `target = values[j] * now`.
    fn store_scaled(&mut self, target: Symbol, j: usize, now: &Self::Local);
    /// `target = now != to ? values[j] * now / to : values[j]`.
    fn store_rescaled(&mut self, target: Symbol, j: usize, now: &Self::Local, to: &Self::Local);
    /// `if (from != to) target = target * from / to`.
    fn rescale(&mut self, target: Symbol, from: &Self::Local, to: &Self::Local);
}

impl EventSink for Body {
    type Local = String;
    fn assign_locals(&mut self, model: &Model) {
        Body::assign_locals(self, model);
    }
    fn forget_rules(&mut self) {
        Body::forget_rules(self);
    }
    fn keep_symbol(&mut self, s: Symbol) -> String {
        self.keep(&Expr::Symbol(s))
    }
    fn store_value(&mut self, target: Symbol, j: usize) {
        let target = self.address(target);
        self.line(&format!("{target} = values[{j}];"));
    }
    fn store_scaled(&mut self, target: Symbol, j: usize, now: &String) {
        let target = self.address(target);
        self.line(&format!("{target} = values[{j}] * {now};"));
    }
    fn store_rescaled(&mut self, target: Symbol, j: usize, now: &String, to: &String) {
        let target = self.address(target);
        self.open(&format!("if ({now} != {to})"));
        self.line(&format!("{target} = values[{j}] * {now} / {to};"));
        self.close("");
        self.open("else");
        self.line(&format!("{target} = values[{j}];"));
        self.close("");
    }
    fn rescale(&mut self, target: Symbol, from: &String, to: &String) {
        let target = self.address(target);
        self.open(&format!("if ({from} != {to})"));
        self.line(&format!("{target} = {target} * {from} / {to};"));
        self.close("");
    }
}

/// The body of `event_apply` for the event `e`, as `model_event_apply` of `model.wasm`
/// (`sbmlsim_codegen`): the assignments in document order, those of compartments last; a
/// species of a concentration gets the amount of its value times its compartment as it is at
/// its turn; a species which stores its concentration is rescaled by its compartment before
/// over after the event, when the compartment changed. The values are in `values`.
pub(crate) fn event_apply<S: EventSink>(model: &Model, e: &Event, f: &mut S) {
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
    let lookup = |list: &[(Symbol, S::Local)], c: Symbol| {
        list.iter()
            .find(|(s, _)| *s == c)
            .map(|(_, l)| l.clone())
            .expect("a compartment of the list")
    };
    // the compartments before the assignments
    let mut rules_current = false;
    let before: Vec<(Symbol, S::Local)> = if compartments.is_empty() {
        Vec::new()
    } else {
        f.assign_locals(model);
        rules_current = true;
        compartments
            .iter()
            .map(|c| (*c, f.keep_symbol(*c)))
            .collect()
    };
    // the assignments in document order, the compartments last; the amounts of the species
    // which store their concentration are kept in locals until the compartments are known
    let mut amounts: Vec<(Symbol, usize, S::Local)> = Vec::new();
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
        let Some(c) = a.compartment else {
            f.store_value(a.target, j);
            rules_current = false;
            continue;
        };
        // the compartment at the turn of this assignment
        if is_rule_target(c) && !rules_current {
            f.assign_locals(model);
            rules_current = true;
        }
        let now = f.keep_symbol(c);
        if stored.iter().any(|(s, _)| *s == a.target) {
            amounts.push((a.target, j, now));
        } else {
            f.store_scaled(a.target, j, &now);
            rules_current = false;
        }
    }
    if stored.is_empty() {
        f.forget_rules();
        return;
    }
    // the compartments after the assignments
    f.assign_locals(model);
    let after: Vec<(Symbol, S::Local)> = compartments
        .iter()
        .map(|c| (*c, f.keep_symbol(*c)))
        .collect();
    f.forget_rules();
    for (s, c) in &stored {
        let to = lookup(&after, *c);
        match amounts.iter().find(|(t, _, _)| t == s) {
            // value * now / after, the value itself when the compartment did not change
            Some((_, j, now)) => f.store_rescaled(*s, *j, now, &to),
            // the amount is kept: y * before / after, when the compartment changed
            None => {
                let from = lookup(&before, *c);
                f.rescale(*s, &from, &to);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A literal of a template, with an exponent or a name of a number, is cast to `REAL` whole in
    /// [`Flavour::Real`] and written as it is in [`Flavour::Double`].
    #[test]
    fn literals_of_the_math_template() {
        let template = "$Q $F f($F x) { return x * $(2.5e-3) + $(1e10) - $(HALF_PI); }";
        let half_pi = number(HALF_PI);
        assert_eq!(
            render_math(template, Flavour::Real, "static inline"),
            format!(
                "static inline REAL f(REAL x) {{ return x * ((REAL)2.5e-3) + ((REAL)1e10) - \
                 ((REAL){half_pi}); }}"
            )
        );
        assert_eq!(
            render_math(template, Flavour::Double, "static inline"),
            format!("static inline double f(double x) {{ return x * 2.5e-3 + 1e10 - {half_pi}; }}")
        );
        for flavour in [math("static inline"), math_real("static inline")] {
            assert!(!flavour.contains('$'), "{flavour}");
        }
    }
}
