//! The draws of the SBML package distrib in initial assignments.
//!
//! A draw (`uniform(0, k)` of distrib, a csymbol applied to its arguments) is compiled only in
//! an initial assignment; anywhere else the construction refuses it, a number which changes at
//! every evaluation having no deterministic meaning for an ODE. Each site of a draw in an
//! initial assignment of the target `T`, after its function definitions are inlined, is the draw
//! of the id `T__n`, `n` its place among the draws of that math in pre-order from 0, and two
//! hidden parameters of the model:
//!
//! - `distrib__u__T__n`, a uniform number of the open interval (0, 1) which the engine sets
//!   from the seed of the request and the id before the initialization
//!   (`sbmlsim_abi::draws::draw_unit`), NaN in the model itself;
//! - `distrib__x__T__n`, which a new initial assignment sets to the inverse distribution
//!   function of that number ([`inverse`]), and which the site reads.
//!
//! The arguments of a draw are any math of the initial assignment; the initial evaluations are
//! ordered by what they read, so a draw follows the assignments of the symbols its arguments
//! read. The draw is a constant of the model: the math is a function of its parameters alone.
//! The ids of the draws are [`Model::draws`](crate::Model::draws), in the order of their
//! parameters.

use sbmlsim_sbml::math::Distrib;

use crate::{Expr, Op};

fn num(x: f64) -> Expr {
    Expr::Number(x)
}

fn ap(op: Op, args: Vec<Expr>) -> Expr {
    Expr::apply(op, args)
}

fn plus(a: Expr, b: Expr) -> Expr {
    ap(Op::Plus, vec![a, b])
}

fn minus(a: Expr, b: Expr) -> Expr {
    ap(Op::Minus, vec![a, b])
}

fn neg(a: Expr) -> Expr {
    ap(Op::Minus, vec![a])
}

fn times(a: Expr, b: Expr) -> Expr {
    ap(Op::Times, vec![a, b])
}

fn div(a: Expr, b: Expr) -> Expr {
    ap(Op::Divide, vec![a, b])
}

fn call(op: Op, a: Expr) -> Expr {
    ap(op, vec![a])
}

fn gt(a: Expr, b: Expr) -> Expr {
    ap(Op::Gt, vec![a, b])
}

fn leq(a: Expr, b: Expr) -> Expr {
    ap(Op::Leq, vec![a, b])
}

/// `value` where `condition` holds, else NaN.
fn only_if(value: Expr, condition: Expr) -> Expr {
    Expr::Piecewise {
        pieces: vec![(value, condition)],
        otherwise: None,
    }
}

/// `x` within `[lower, upper]`: rounding may carry the inverse distribution function of a
/// truncated draw an ulp past a bound. NaN stays NaN.
fn clamp(x: Expr, lower: Expr, upper: Expr) -> Expr {
    ap(Op::Max, vec![lower, ap(Op::Min, vec![upper, x])])
}

/// The lower bound `lower` of a distribution on the positive numbers: `lower` where it is
/// positive, else `zero` (no bound), NaN for NaN.
fn positive_bound(lower: &Expr, value: Expr, zero: Expr) -> Expr {
    Expr::Piecewise {
        pieces: vec![
            (value, gt(lower.clone(), num(0.0))),
            (zero, leq(lower.clone(), num(0.0))),
        ],
        otherwise: None,
    }
}

/// The standard normal quantile of `u` between the standardized bounds `l` and `h`: `z` with
/// `Φ(z) = Φ(l) + u (Φ(h) - Φ(l))`, and the mass `Φ(h) - Φ(l)` of the interval. Above zero (the
/// upper tail) both come from the survival function, `Φ(-x)`, where the mass does not cancel,
/// so a narrow interval far out keeps its precision.
fn truncated_standard(u: Expr, l: Expr, h: Expr) -> (Expr, Expr) {
    let cdf = |x: Expr| call(Op::NormalCdf, x);
    let ppf = |x: Expr| call(Op::NormalPpf, x);
    let upper = gt(l.clone(), num(0.0));
    let (sl, sh) = (cdf(neg(l.clone())), cdf(neg(h.clone())));
    let (fl, fh) = (cdf(l), cdf(h));
    let upper_mass = minus(sl.clone(), sh);
    let lower_mass = minus(fh, fl.clone());
    let z = Expr::Piecewise {
        pieces: vec![(
            neg(ppf(minus(sl, times(u.clone(), upper_mass.clone())))),
            upper.clone(),
        )],
        otherwise: Some(Box::new(ppf(plus(fl, times(u, lower_mass.clone()))))),
    };
    let mass = Expr::Piecewise {
        pieces: vec![(upper_mass, upper)],
        otherwise: Some(Box::new(lower_mass)),
    };
    (z, mass)
}

/// The value of the draw `distrib` of the arguments `args` at the uniform number `u` of (0, 1):
/// its inverse distribution function at `u`.
///
/// - `uniform(a, b)`: `a + (b - a) u`.
/// - `normal(m, s)`: `m + s z(u)`, `z` the standard normal quantile.
/// - `lognormal(m, s)`: `exp(m + s z(u))`, `m` and `s` of the natural logarithm.
/// - `exponential(r)`: `-log1p(-u) / r`.
/// - `normal(m, s, lower, upper)`: `u` mapped into the mass between the bounds, in the tail
///   where it does not cancel (see [`truncated_standard`]); `lognormal` the same on the
///   logarithm of the bounds; `exponential(r, lower, upper)` by its lack of memory as `lower`
///   plus the exponential truncated to `upper - lower`, `lower - log1p(-u F(upper - lower)) / r`
///   with `F(w) = -expm1(-r w)`, which keeps its precision everywhere. An infinite bound is no
///   bound, a lower bound below zero of the distributions of the positive numbers is zero. A
///   truncated draw is clamped to its bounds, and is NaN where the interval has no mass (the
///   bounds in the wrong order included), which the engine refuses at the initialization.
pub(crate) fn inverse(distrib: Distrib, u: Expr, args: &[Expr]) -> Expr {
    let ppf = |x: Expr| call(Op::NormalPpf, x);
    match (distrib, args) {
        (Distrib::Uniform, [a, b]) => plus(a.clone(), times(minus(b.clone(), a.clone()), u)),
        (Distrib::Normal, [m, s]) => plus(m.clone(), times(s.clone(), ppf(u))),
        (Distrib::LogNormal, [m, s]) => call(Op::Exp, plus(m.clone(), times(s.clone(), ppf(u)))),
        (Distrib::Normal | Distrib::LogNormal, [m, s, lower, upper]) => {
            let log = distrib == Distrib::LogNormal;
            let (l, h) = if log {
                let ln = |x: &Expr| call(Op::Ln, x.clone());
                let l = positive_bound(lower, ln(lower), num(f64::NEG_INFINITY));
                (l, ln(upper))
            } else {
                (lower.clone(), upper.clone())
            };
            let standard = |x: Expr| div(minus(x, m.clone()), s.clone());
            let (z, mass) = truncated_standard(u, standard(l), standard(h));
            let x = plus(m.clone(), times(s.clone(), z));
            let x = if log { call(Op::Exp, x) } else { x };
            only_if(clamp(x, lower.clone(), upper.clone()), gt(mass, num(0.0)))
        }
        (Distrib::Exponential, [r]) => div(neg(call(Op::Log1p, neg(u))), r.clone()),
        (Distrib::Exponential, [r, lower, upper]) => {
            let a = positive_bound(lower, lower.clone(), num(0.0));
            let mass = neg(call(
                Op::Expm1,
                neg(times(r.clone(), minus(upper.clone(), a.clone()))),
            ));
            let x = minus(
                a.clone(),
                div(call(Op::Log1p, neg(times(u, mass.clone()))), r.clone()),
            );
            only_if(clamp(x, a, upper.clone()), gt(mass, num(0.0)))
        }
        _ => unreachable!("the reader checks the number of arguments of a draw"),
    }
}
