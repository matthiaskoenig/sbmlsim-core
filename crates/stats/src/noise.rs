//! The prediction band of the observations of a fitted error model over the draws of a fit, as
//! `sbmlsim.fit.error_model` defines the noise of an observation.
//!
//! The draw `d` of the parameters gives the value `f_d` of an observable at a time. The
//! observation of that draw follows the error model of its group at the fitted noise parameters,
//! without a known SD of its own:
//!
//! | kind | the observation `y` given `f` |
//! | --- | --- |
//! | `additive` | `N(f, a^2)` |
//! | `proportional` | `N(f, (b f)^2)` |
//! | `combined` | `N(f, a^2 + (b f)^2)` |
//! | `log` | `ln y ~ N(ln f, s^2)` |
//!
//! The prediction of an observation is the mixture of these over the draws, with equal weights,
//! and its band the quantiles of that mixture: the roots of its distribution function, found by
//! Newton's steps inside the bracket of the smallest and the largest quantile of the members
//! (bisections where a step leaves it), in the logarithm for `log`. The quantiles are exact, no
//! sample of the noise is drawn, so one draw (or equal draws) gives `f + z sd` and `f e^(z s)`.
//!
//! A draw which is no member: a value which is not finite (`NaN` of a draw which did not
//! integrate) and, for `log`, a value which is not positive (the log-normal noise has none). A member of no spread (a
//! proportional noise at `f = 0`) is a point mass. A time without a member has no band, `NaN`.
//!
//! Every operation is an operation of IEEE doubles (`sqrt` included, which is correctly rounded on
//! every host) or a function of `sbmlsim_mathlib` (`normal_cdf`, `normal_ppf`, `exp`, `log`), in a
//! fixed order, so the band is the same bits natively, in wasm and in the JavaScript of the panel
//! endpoint, which mirrors this kernel on the exports of `mathlib.wasm` (`js/noise.mjs`).

use sbmlsim_mathlib::f::{math_exp, math_log, math_normal_cdf, math_normal_ppf};

use crate::{Result, StatsError};

/// The kinds of an error model, `ErrorModel.kind` of sbmlsim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseKind {
    /// `N(f, a^2)`.
    Additive,
    /// `N(f, (b f)^2)`.
    Proportional,
    /// `N(f, a^2 + (b f)^2)`.
    Combined,
    /// `ln y ~ N(ln f, s^2)`.
    Log,
}

impl NoiseKind {
    /// The kinds by their names, in the order of sbmlsim.
    pub const NAMES: [&'static str; 4] = ["additive", "proportional", "combined", "log"];

    /// The kind of its name, `additive`, `proportional`, `combined` or `log`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "additive" => Some(Self::Additive),
            "proportional" => Some(Self::Proportional),
            "combined" => Some(Self::Combined),
            "log" => Some(Self::Log),
            _ => None,
        }
    }
}

/// The noise of an observation: the kind of its error model and its fitted parameters, `a` the
/// additive SD (in the unit of the values), `b` the proportional SD and `s` the SD of the
/// logarithm. A parameter which the kind has not is not read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObservationNoise {
    /// The kind of the error model.
    pub kind: NoiseKind,
    /// The additive SD.
    pub a: f64,
    /// The proportional SD.
    pub b: f64,
    /// The SD of the logarithm.
    pub s: f64,
}

impl ObservationNoise {
    /// The noise of a kind of its name and its parameters.
    ///
    /// # Errors
    ///
    /// An unknown kind and a parameter of the kind which is not finite and not negative.
    pub fn new(kind: &str, a: f64, b: f64, s: f64) -> Result<Self> {
        let Some(kind) = NoiseKind::from_name(kind) else {
            return Err(StatsError::value(format!(
                "The kind of an error model is one of {:?}, not '{kind}'.",
                NoiseKind::NAMES
            )));
        };
        let roles: &[(&str, f64)] = match kind {
            NoiseKind::Additive => &[("a", a)],
            NoiseKind::Proportional => &[("b", b)],
            NoiseKind::Combined => &[("a", a), ("b", b)],
            NoiseKind::Log => &[("s", s)],
        };
        for (role, value) in roles {
            if !(value.is_finite() && *value >= 0.0) {
                return Err(StatsError::value(format!(
                    "The parameter '{role}' of an error model is finite and not negative, not \
                     {value}."
                )));
            }
        }
        Ok(Self { kind, a, b, s })
    }

    /// The location and the scale of the observation of a value, in the logarithm for `log`;
    /// `None` for a value which is no member (see the module).
    #[must_use]
    pub fn member(&self, f: f64) -> Option<(f64, f64)> {
        if !f.is_finite() {
            return None;
        }
        match self.kind {
            NoiseKind::Additive => Some((f, self.a)),
            NoiseKind::Proportional => Some((f, self.b * f.abs())),
            NoiseKind::Combined => Some((f, hypot(self.a, self.b * f))),
            NoiseKind::Log => (f > 0.0).then(|| (math_log(f), self.s)),
        }
    }
}

/// `sqrt(x^2 + y^2)` without its overflow and underflow: the larger times `sqrt(1 + r^2)` of the
/// ratio `r` of the smaller to it, the operations `noise.mjs` repeats (`f64::hypot` is not the
/// same bits in JavaScript).
fn hypot(x: f64, y: f64) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    let (large, small) = if x >= y { (x, y) } else { (y, x) };
    if large == 0.0 {
        return 0.0;
    }
    let r = small / large;
    large * (1.0 + r * r).sqrt()
}

/// `1 / sqrt(2 pi)`.
const INV_SQRT_2PI: f64 = 0.398_942_280_401_432_7;

/// The distribution function and the density of the mixture of members `(location, scale)` with
/// equal weights at `z`; a member of no scale is a point mass.
fn mixture_at(members: &[(f64, f64)], z: f64) -> (f64, f64) {
    let mut cdf = 0.0;
    let mut pdf = 0.0;
    for &(location, scale) in members {
        if scale > 0.0 {
            let u = (z - location) / scale;
            cdf += math_normal_cdf(u);
            pdf += math_exp(-0.5 * u * u) * INV_SQRT_2PI / scale;
        } else if z >= location {
            cdf += 1.0;
        }
    }
    let n = members.len() as f64;
    (cdf / n, pdf / n)
}

/// The quantile `q` in `(0, 1)` of the mixture of normal members `(location, scale)` with equal
/// weights, `NaN` without members: the smallest `z` whose distribution function is at least `q`,
/// to a tolerance of `4 eps` of the larger end of its first bracket.
///
/// The root lies between the smallest and the largest quantile of the members, the bracket, whose
/// lower end has a distribution function of at most `q` and its upper end of at least `q`. The
/// steps are Newton's from the middle of the bracket where they stay inside it and are at most
/// half of the step before (else bisections, so a step on a narrow member, whose density is large
/// where its distribution function is far from `q`, does not stall); a Newton step below the
/// tolerance is a step of the tolerance towards the root, which brackets the root within it or
/// moves on. It ends when the bracket is within the tolerance, at its upper end, which takes at
/// most about 110 steps of `f64`; 200 bound them.
#[must_use]
pub fn mixture_quantile(members: &[(f64, f64)], q: f64) -> f64 {
    if members.is_empty() {
        return f64::NAN;
    }
    let zq = math_normal_ppf(q);
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &(location, scale) in members {
        let quantile = location + scale * zq;
        if quantile < lo {
            lo = quantile;
        }
        if quantile > hi {
            hi = quantile;
        }
    }
    if lo >= hi {
        return lo;
    }
    let tolerance = 4.0 * f64::EPSILON * lo.abs().max(hi.abs());
    let mut step = hi - lo;
    let mut z = lo + 0.5 * (hi - lo);
    for _ in 0..200 {
        let (cdf, pdf) = mixture_at(members, z);
        let g = cdf - q;
        if g == 0.0 {
            return z;
        }
        if g < 0.0 {
            lo = z;
        } else {
            hi = z;
        }
        if hi - lo <= tolerance {
            return hi;
        }
        let newton = z - g / pdf;
        let mut next = lo + 0.5 * (hi - lo);
        if pdf > 0.0 && newton > lo && newton < hi && (newton - z).abs() <= 0.5 * step {
            next = newton;
            if (newton - z).abs() < tolerance {
                // a step of the tolerance towards the root, inside the bracket
                let towards = if g < 0.0 {
                    z + tolerance
                } else {
                    z - tolerance
                };
                if towards > lo && towards < hi {
                    next = towards;
                }
            }
        }
        step = (next - z).abs();
        z = next;
    }
    hi
}

/// The prediction band of the observations of draws, see the module.
///
/// # Arguments
///
/// * `noise`: the noise of an observation.
/// * `values`: the values of the draws, row major of the shape `(draws, times)`.
/// * `times`: the times of a draw.
/// * `probabilities`: the probabilities of the quantiles, each in `(0, 1)`.
///
/// # Returns
///
/// The quantiles, row major of the shape `(probabilities, times)`.
///
/// # Errors
///
/// Values which are not a whole number of draws of `times` and a probability outside of `(0, 1)`.
pub fn prediction_band(
    noise: &ObservationNoise,
    values: &[f64],
    times: usize,
    probabilities: &[f64],
) -> Result<Vec<f64>> {
    if let Some(q) = probabilities.iter().find(|q| !(**q > 0.0 && **q < 1.0)) {
        return Err(StatsError::value(format!(
            "The probability of a quantile of a prediction band is in (0, 1), not {q}."
        )));
    }
    if times == 0 {
        if values.is_empty() {
            return Ok(Vec::new());
        }
        return Err(StatsError::value(
            "The values of a prediction band of no times are empty.".to_string(),
        ));
    }
    if !values.len().is_multiple_of(times) {
        return Err(StatsError::value(format!(
            "The {} values of a prediction band are no whole number of draws of {times} times.",
            values.len()
        )));
    }
    let draws = values.len() / times;
    let mut band = vec![f64::NAN; probabilities.len() * times];
    let mut members = Vec::with_capacity(draws);
    for t in 0..times {
        members.clear();
        members.extend((0..draws).filter_map(|d| noise.member(values[d * times + t])));
        for (k, &q) in probabilities.iter().enumerate() {
            let root = mixture_quantile(&members, q);
            band[k * times + t] = if noise.kind == NoiseKind::Log {
                math_exp(root)
            } else {
                root
            };
        }
    }
    Ok(band)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::special::normal_ppf;

    fn close(found: f64, expected: f64, rtol: f64) {
        assert!(
            (found - expected).abs() <= rtol * expected.abs().max(1e-300),
            "{found} != {expected}"
        );
    }

    fn band(noise: &ObservationNoise, values: &[f64], times: usize, qs: &[f64]) -> Vec<f64> {
        prediction_band(noise, values, times, qs).unwrap()
    }

    #[test]
    fn one_draw_is_the_quantile_of_its_noise_for_every_kind() {
        let z = normal_ppf(0.975);
        let f = 3.0;
        let cases = [
            (
                ObservationNoise::new("additive", 0.5, 0.0, 0.0).unwrap(),
                f - z * 0.5,
                f + z * 0.5,
            ),
            (
                ObservationNoise::new("proportional", 0.0, 0.2, 0.0).unwrap(),
                f - z * 0.2 * f,
                f + z * 0.2 * f,
            ),
            (
                ObservationNoise::new("combined", 0.5, 0.2, 0.0).unwrap(),
                f - z * (0.25f64 + 0.36).sqrt(),
                f + z * (0.25f64 + 0.36).sqrt(),
            ),
            (
                ObservationNoise::new("log", 0.0, 0.0, 0.3).unwrap(),
                f * (-z * 0.3f64).exp(),
                f * (z * 0.3f64).exp(),
            ),
        ];
        for (noise, low, high) in cases {
            let found = band(&noise, &[f], 1, &[0.025, 0.975]);
            close(found[0], low, 1e-14);
            close(found[1], high, 1e-14);
        }
    }

    #[test]
    fn equal_draws_are_one_draw() {
        let noise = ObservationNoise::new("log", 0.0, 0.0, 0.4).unwrap();
        let one = band(&noise, &[2.0], 1, &[0.05, 0.95]);
        let many = band(&noise, &[2.0; 50], 1, &[0.05, 0.95]);
        close(many[0], one[0], 1e-12);
        close(many[1], one[1], 1e-12);
    }

    #[test]
    fn the_band_solves_the_distribution_function_of_the_mixture() {
        // two draws far apart: the 0.05 quantile solves (F1 + F2) / 2 = 0.05
        let noise = ObservationNoise::new("additive", 1.0, 0.0, 0.0).unwrap();
        let found = band(&noise, &[0.0, 10.0], 1, &[0.05, 0.95]);
        let (cdf, _) = mixture_at(&[(0.0, 1.0), (10.0, 1.0)], found[0]);
        close(cdf, 0.05, 1e-12);
        let (cdf, _) = mixture_at(&[(0.0, 1.0), (10.0, 1.0)], found[1]);
        close(cdf, 0.95, 1e-12);
        // essentially the 0.1 and 0.9 quantiles of the members alone
        close(found[0], normal_ppf(0.1), 1e-9);
        close(found[1], 10.0 + normal_ppf(0.9), 1e-9);
    }

    #[test]
    fn draws_which_are_no_members_are_left_out() {
        let noise = ObservationNoise::new("log", 0.0, 0.0, 0.3).unwrap();
        let alone = band(&noise, &[2.0], 1, &[0.05, 0.95]);
        let found = band(&noise, &[f64::NAN, 2.0, 0.0, -1.0], 1, &[0.05, 0.95]);
        assert_eq!(found, alone);
        // a time without a member has no band
        let found = band(&noise, &[0.0, 1.0, 0.0, 2.0], 2, &[0.05, 0.95]);
        assert!(found[0].is_nan() && found[2].is_nan());
        assert!(found[1].is_finite() && found[3].is_finite());
    }

    #[test]
    fn a_member_of_no_spread_is_a_point_mass() {
        let noise = ObservationNoise::new("proportional", 0.0, 0.2, 0.0).unwrap();
        assert_eq!(band(&noise, &[0.0, 0.0], 1, &[0.05, 0.95]), vec![0.0, 0.0]);
        // half of the mass at 0, half spread around 1: the 0.25 quantile is 0, to the
        // tolerance of the root of the larger end of its bracket
        let found = band(&noise, &[0.0, 1.0], 1, &[0.25, 0.75]);
        assert!(
            found[0] >= 0.0 && found[0] <= 4.0 * f64::EPSILON,
            "{}",
            found[0]
        );
        let (cdf, _) = mixture_at(&[(0.0, 0.0), (1.0, 0.2)], found[1]);
        close(cdf, 0.75, 1e-12);
    }

    #[test]
    fn a_narrow_member_does_not_stall_the_root() {
        // a Newton step on the member of 1e-17, whose density is large where the distribution
        // function is far from q, is no root: the root is the one of a point mass at 0
        let noise = ObservationNoise::new("proportional", 0.0, 1.0, 0.0).unwrap();
        let narrow = band(&noise, &[-1.0, 1e-17, 1.0, 1.0, 1.0], 1, &[0.5]);
        let point = band(&noise, &[-1.0, 0.0, 1.0, 1.0, 1.0], 1, &[0.5]);
        close(narrow[0], point[0], 1e-12);
        let members: Vec<(f64, f64)> = [-1.0, 1e-17, 1.0, 1.0, 1.0]
            .iter()
            .filter_map(|&f| noise.member(f))
            .collect();
        close(mixture_at(&members, narrow[0]).0, 0.5, 1e-12);
        let combined = ObservationNoise::new("combined", 1e-17, 1.0, 0.0).unwrap();
        let found = band(&combined, &[-1.0, 1e-17, 1.0, 1.0, 1.0], 1, &[0.5]);
        close(found[0], point[0], 1e-12);
    }

    #[test]
    fn the_scale_of_combined_noise_neither_overflows_nor_underflows() {
        let large = ObservationNoise::new("combined", 1e200, 1.0, 0.0).unwrap();
        assert_eq!(large.member(1e200), Some((1e200, 1e200 * 2f64.sqrt())));
        let small = ObservationNoise::new("combined", 1e-200, 1e-10, 0.0).unwrap();
        let (_, scale) = small.member(1e-190).unwrap();
        close(scale, 1e-200 * 2f64.sqrt(), 1e-15);
        let found = band(&large, &[1e200, 2e200], 2, &[0.05, 0.95]);
        assert!(found.iter().all(|v| v.is_finite()), "{found:?}");
    }

    #[test]
    fn the_coverage_of_synthetic_observations_is_the_level() {
        // draws of f from a log-normal, an observation of each draw with log noise: the band of
        // the mixture holds the level of the observations
        let mut stream = sbmlsim_sensitivity::random::Stream::new(7);
        let draws = 200;
        let f: Vec<f64> = (0..draws)
            .map(|_| (0.2 * normal_ppf(stream.uniform())).exp() * 5.0)
            .collect();
        let noise = ObservationNoise::new("log", 0.0, 0.0, 0.35).unwrap();
        let found = band(&noise, &f, 1, &[0.05, 0.95]);
        let n = 100_000;
        let inside = (0..n)
            .filter(|_| {
                let d = ((stream.uniform() * draws as f64) as usize).min(draws - 1);
                let y = f[d] * (0.35 * normal_ppf(stream.uniform())).exp();
                found[0] <= y && y <= found[1]
            })
            .count();
        let coverage = inside as f64 / n as f64;
        assert!((coverage - 0.9).abs() < 0.005, "coverage {coverage}");
    }

    #[test]
    fn refuses_what_is_no_band() {
        assert!(ObservationNoise::new("poisson", 0.0, 0.0, 0.0).is_err());
        assert!(ObservationNoise::new("log", 0.0, 0.0, f64::NAN).is_err());
        assert!(ObservationNoise::new("additive", -1.0, 0.0, 0.0).is_err());
        let noise = ObservationNoise::new("additive", 1.0, 0.0, 0.0).unwrap();
        assert!(prediction_band(&noise, &[1.0, 2.0, 3.0], 2, &[0.5]).is_err());
        assert!(prediction_band(&noise, &[1.0], 1, &[1.0]).is_err());
        assert!(prediction_band(&noise, &[1.0], 1, &[0.0]).is_err());
    }
}
