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

use crate::{Expr, Op, Special};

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

fn lt(a: Expr, b: Expr) -> Expr {
    ap(Op::Lt, vec![a, b])
}

fn geq(a: Expr, b: Expr) -> Expr {
    ap(Op::Geq, vec![a, b])
}

fn and(a: Expr, b: Expr) -> Expr {
    ap(Op::And, vec![a, b])
}

fn sqrt(a: Expr) -> Expr {
    ap(Op::Root, vec![a])
}

fn special<const N: usize>(f: Special, args: [Expr; N]) -> Expr {
    ap(Op::Special(f), args.to_vec())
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

/// The gamma distribution of `shape` and `scale` between `lower` and `upper` at `u`: as
/// [`truncated_standard`], `u` mapped into the mass between the bounds, of `P` up to the mean
/// (the shape, of the scale one) and of `Q`, the upper tail, above it, where the mass does not
/// cancel.
fn truncated_gamma(u: Expr, shape: &Expr, scale: &Expr, lower: &Expr, upper: &Expr) -> Expr {
    let a = positive_bound(lower, lower.clone(), num(0.0));
    let standard = |x: &Expr| div(x.clone(), scale.clone());
    let (l, h) = (standard(&a), standard(upper));
    let of = |f: Special, x: &Expr| special(f, [shape.clone(), x.clone()]);
    let tail = gt(l.clone(), shape.clone());
    let upper_mass = minus(of(Special::GammaQ, &l), of(Special::GammaQ, &h));
    let lower_mass = minus(of(Special::GammaP, &h), of(Special::GammaP, &l));
    let z = Expr::Piecewise {
        pieces: vec![(
            of(
                Special::GammaQInv,
                &minus(
                    of(Special::GammaQ, &l),
                    times(u.clone(), upper_mass.clone()),
                ),
            ),
            tail.clone(),
        )],
        otherwise: Some(Box::new(of(
            Special::GammaPInv,
            &plus(of(Special::GammaP, &l), times(u, lower_mass.clone())),
        ))),
    };
    let mass = Expr::Piecewise {
        pieces: vec![(upper_mass, tail)],
        otherwise: Some(Box::new(lower_mass)),
    };
    only_if(
        clamp(times(scale.clone(), z), a, upper.clone()),
        and(gt(mass, num(0.0)), gt(scale.clone(), num(0.0))),
    )
}

/// The quantile of the Laplace distribution of the location zero and the scale one at `u`:
/// `ln(2u)` below the median, `-ln(2 (1 - u))` above.
fn laplace_standard(u: Expr) -> Expr {
    let ln = |x: Expr| call(Op::Ln, x);
    Expr::Piecewise {
        pieces: vec![(ln(times(num(2.0), u.clone())), lt(u.clone(), num(0.5)))],
        otherwise: Some(Box::new(neg(ln(times(num(2.0), minus(num(1.0), u)))))),
    }
}

/// The standard Laplace quantile of `u` between the standardized bounds `l` and `h`, and the
/// mass of the interval. An interval on one side of the median is the one of an exponential
/// distribution, which is truncated without loss (as `exponential` of [`inverse`]): above the
/// median `l - log1p(-u F(h - l))` with `F(w) = -expm1(-w)`, below it the mirror image from
/// `h`. An interval around the median maps `u` into the mass between the distribution function
/// at its bounds.
fn truncated_laplace(u: Expr, l: Expr, h: Expr) -> (Expr, Expr) {
    let width = minus(h.clone(), l.clone());
    let side_mass = neg(call(Op::Expm1, neg(width)));
    let step = |v: Expr| call(Op::Log1p, neg(times(v, side_mass.clone())));
    let above = minus(l.clone(), step(u.clone()));
    let below = plus(h.clone(), step(minus(num(1.0), u.clone())));
    // around the median: F(l) = e^l / 2, F(h) = 1 - e^-h / 2
    let fl = times(num(0.5), call(Op::Exp, l.clone()));
    let fh = minus(num(1.0), times(num(0.5), call(Op::Exp, neg(h.clone()))));
    let around_mass = minus(fh, fl.clone());
    let around = laplace_standard(plus(fl, times(u, around_mass.clone())));
    let is_above = geq(l, num(0.0));
    let is_below = leq(h, num(0.0));
    let z = Expr::Piecewise {
        pieces: vec![(above, is_above.clone()), (below, is_below.clone())],
        otherwise: Some(Box::new(around)),
    };
    let mass = Expr::Piecewise {
        pieces: vec![(side_mass.clone(), is_above), (side_mass, is_below)],
        otherwise: Some(Box::new(around_mass)),
    };
    (z, mass)
}

/// The draw of a distribution of counts with the distribution function `cdf` and the quantile
/// `ppf` between `lower` and `upper`, both within: the quantile of `u` mapped into the mass
/// from the distribution function below the first count, `ceil(lower) - 1`, to the one at the
/// last, `floor(upper)`. NaN where no count of a mass lies between the bounds.
fn truncated_counts(
    u: Expr,
    cdf: &dyn Fn(Expr) -> Expr,
    ppf: &dyn Fn(Expr) -> Expr,
    lower: &Expr,
    upper: &Expr,
) -> Expr {
    let first = call(Op::Ceiling, lower.clone());
    let last = call(Op::Floor, upper.clone());
    let below = cdf(minus(first.clone(), num(1.0)));
    let mass = minus(cdf(last.clone()), below.clone());
    let x = ppf(plus(below, times(u, mass.clone())));
    only_if(clamp(x, first, last), gt(mass, num(0.0)))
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
///   bounds in the wrong order included), which the engine refuses.
/// - `gamma(shape, scale)`: `scale` times the `x` of `P(shape, x) = u`; `chisquare(k)` is
///   `gamma(k / 2, 2)`; their truncated forms as the one of `normal` ([`truncated_gamma`]).
/// - `cauchy(location, scale)`: `location + scale tan(π (u - 1/2))`, truncated the tangent of
///   an angle uniform between the ones of the bounds; `cauchy(scale)` has the location zero.
/// - `laplace(location, scale)`: `location + scale ln(2u)` below the median and
///   `location - scale ln(2 (1 - u))` above it, truncated by [`truncated_laplace`];
///   `laplace(scale)` has the location zero.
/// - `rayleigh(scale)`: `scale sqrt(-2 log1p(-u))`, truncated through the exponential
///   distribution of `x² / (2 scale²)`.
/// - `bernoulli(p)`: one where `u > 1 - p`, else zero.
/// - `binomial(n, p)` and `poisson(rate)`: the smallest count whose distribution function
///   reaches `u`; truncated, both bounds within ([`truncated_counts`]).
///
/// A scale which is not positive and a probability outside of `[0, 1]` give NaN.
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
        (Distrib::Gamma, [shape, scale]) => only_if(
            times(
                scale.clone(),
                special(Special::GammaPInv, [shape.clone(), u]),
            ),
            gt(scale.clone(), num(0.0)),
        ),
        (Distrib::Gamma, [shape, scale, lower, upper]) => {
            truncated_gamma(u, shape, scale, lower, upper)
        }
        // the chi-squared distribution of `k` degrees of freedom is the gamma distribution of
        // the shape `k / 2` and the scale 2
        (Distrib::ChiSquare, [k]) => {
            inverse(Distrib::Gamma, u, &[div(k.clone(), num(2.0)), num(2.0)])
        }
        (Distrib::ChiSquare, [k, lower, upper]) => {
            let args = [
                div(k.clone(), num(2.0)),
                num(2.0),
                lower.clone(),
                upper.clone(),
            ];
            inverse(Distrib::Gamma, u, &args)
        }
        (Distrib::Cauchy, [scale]) => inverse(distrib, u, &[num(0.0), scale.clone()]),
        (Distrib::Cauchy, [location, scale]) => {
            let angle = times(num(std::f64::consts::PI), minus(u, num(0.5)));
            only_if(
                plus(location.clone(), times(scale.clone(), call(Op::Tan, angle))),
                gt(scale.clone(), num(0.0)),
            )
        }
        (Distrib::Cauchy, [location, scale, lower, upper]) => {
            // the angle `atan((x - location) / scale)` is uniform between the ones of the
            // bounds
            let angle = |x: &Expr| {
                call(
                    Op::Arctan,
                    div(minus(x.clone(), location.clone()), scale.clone()),
                )
            };
            let (l, h) = (angle(lower), angle(upper));
            let mass = minus(h, l.clone());
            let x = plus(
                location.clone(),
                times(
                    scale.clone(),
                    call(Op::Tan, plus(l, times(u, mass.clone()))),
                ),
            );
            only_if(
                clamp(x, lower.clone(), upper.clone()),
                and(gt(mass, num(0.0)), gt(scale.clone(), num(0.0))),
            )
        }
        (Distrib::Laplace, [scale]) => inverse(distrib, u, &[num(0.0), scale.clone()]),
        (Distrib::Laplace, [location, scale]) => only_if(
            plus(location.clone(), times(scale.clone(), laplace_standard(u))),
            gt(scale.clone(), num(0.0)),
        ),
        (Distrib::Laplace, [location, scale, lower, upper]) => {
            let standard = |x: &Expr| div(minus(x.clone(), location.clone()), scale.clone());
            let (z, mass) = truncated_laplace(u, standard(lower), standard(upper));
            let x = plus(location.clone(), times(scale.clone(), z));
            only_if(
                clamp(x, lower.clone(), upper.clone()),
                and(gt(mass, num(0.0)), gt(scale.clone(), num(0.0))),
            )
        }
        // the square of a Rayleigh variable over `2 scale²` is exponential of the rate one
        (Distrib::Rayleigh, [scale]) => only_if(
            times(
                scale.clone(),
                sqrt(times(num(-2.0), call(Op::Log1p, neg(u)))),
            ),
            gt(scale.clone(), num(0.0)),
        ),
        (Distrib::Rayleigh, [scale, lower, upper]) => {
            let a = positive_bound(lower, lower.clone(), num(0.0));
            let energy = |x: &Expr| {
                let z = div(x.clone(), scale.clone());
                times(num(0.5), times(z.clone(), z))
            };
            let (el, eh) = (energy(&a), energy(upper));
            let mass = neg(call(Op::Expm1, neg(minus(eh, el.clone()))));
            let e = minus(el, call(Op::Log1p, neg(times(u, mass.clone()))));
            let x = times(scale.clone(), sqrt(times(num(2.0), e)));
            only_if(
                clamp(x, a, upper.clone()),
                and(
                    and(gt(mass, num(0.0)), gt(upper.clone(), num(0.0))),
                    gt(scale.clone(), num(0.0)),
                ),
            )
        }
        // one above the quantile `1 - p`: with the probability `p`
        (Distrib::Bernoulli, [p]) => only_if(
            Expr::Piecewise {
                pieces: vec![(num(1.0), gt(u, minus(num(1.0), p.clone())))],
                otherwise: Some(Box::new(num(0.0))),
            },
            and(geq(p.clone(), num(0.0)), leq(p.clone(), num(1.0))),
        ),
        (Distrib::Binomial, [n, p]) => special(Special::BinomialPpf, [n.clone(), p.clone(), u]),
        (Distrib::Binomial, [n, p, lower, upper]) => {
            let cdf = |k: Expr| special(Special::BinomialCdf, [n.clone(), p.clone(), k]);
            let ppf = |q: Expr| special(Special::BinomialPpf, [n.clone(), p.clone(), q]);
            truncated_counts(u, &cdf, &ppf, lower, upper)
        }
        (Distrib::Poisson, [rate]) => special(Special::PoissonPpf, [rate.clone(), u]),
        (Distrib::Poisson, [rate, lower, upper]) => {
            let cdf = |k: Expr| special(Special::PoissonCdf, [rate.clone(), k]);
            let ppf = |q: Expr| special(Special::PoissonPpf, [rate.clone(), q]);
            truncated_counts(u, &cdf, &ppf, lower, upper)
        }
        _ => unreachable!("the reader checks the number of arguments of a draw"),
    }
}
