//! The moments of the distribution of an uncertain value, `Uncertain.mean()` and
//! `Uncertain.sd()` of `sbmlsim.uncertainty.quantity`, in the unit of the value.
//!
//! A normal distribution of a mean and a standard deviation and a log-normal distribution of a
//! median and a coefficient of variation have their moments in closed form, the ones sbmlsim
//! computes (`mean = median exp(sigma^2 / 2)`, `sd = mean cv` of the log-normal, `sigma^2 =
//! log1p(cv^2)`). An empirical distribution has the mean and the standard deviation of its
//! values (each of the same probability), a fixed one its value and no spread. Every other
//! distribution, a truncated one above all, has the moments of its quantile function over the
//! unit interval, `E[X] = int_0^1 ppf(u) du` and `E[X^2] = int_0^1 ppf(u)^2 du`, which sbmlsim
//! integrated with `scipy.integrate.quad`: here with an adaptive Gauss-Kronrod rule of 21
//! points (the rule and the error estimate of QUADPACK's `qk21`), which bisects the interval of
//! the largest error until the error is below [`RTOL`] of the integral, so the moments agree
//! with sbmlsim's within 1e-9 relative (`quad` has a tolerance of 1.49e-8 and reaches far
//! better on these smooth integrands). The quantile function is the one of
//! [`Distribution::ppf`], the bits of sbmlsim's, whose probabilities 0 and 1 are clipped, so the
//! integrand is finite.

use sbmlsim_stats::python::{python_pow, python_repr};

use crate::datum::Number;
use crate::distributions::{Distribution, Shape, unit_factor};
use crate::{Result, SamplingError};

/// The relative tolerance of an integral of the moments.
pub const RTOL: f64 = 1e-13;

/// The most subintervals of an integral, after which its estimate is the moment.
pub const MAX_INTERVALS: usize = 2000;

/// The tolerance of an integral which sbmlsim asked of `scipy.integrate.quad` (its `epsabs` and
/// `epsrel`, 1.49e-8): an integral which stops at [`MAX_INTERVALS`] or at an interval which
/// cannot be bisected with an estimated error above it gives a warning, as `quad` warns.
pub const WARN_TOLERANCE: f64 = 1.49e-8;

/// The mean and the standard deviation of a distribution, and the warnings of their integrals.
#[derive(Debug, Clone, PartialEq)]
pub struct Moments {
    /// The mean.
    pub mean: f64,
    /// The standard deviation.
    pub sd: f64,
    /// An integral which did not reach the tolerance of `quad` ([`WARN_TOLERANCE`]), with its
    /// estimate and its error, which the host logs.
    pub warnings: Vec<String>,
}

impl Moments {
    /// Moments without warnings.
    fn exact(mean: f64, sd: f64) -> Self {
        Self {
            mean,
            sd,
            warnings: Vec::new(),
        }
    }
}

/// The abscissae of the Kronrod rule of 21 points on `[-1, 1]`, the positive ones and 0
/// (QUADPACK `qk21`); the odd indices are the abscissae of the Gauss rule of 10 points.
#[allow(clippy::excessive_precision)] // the digits of QUADPACK, which round to the doubles
const XGK: [f64; 11] = [
    0.995_657_163_025_808_080_735_527_280_689_003,
    0.973_906_528_517_171_720_077_964_012_084_452,
    0.930_157_491_355_708_226_001_207_180_059_508,
    0.865_063_366_688_984_510_732_096_688_423_493,
    0.780_817_726_586_416_897_063_717_578_345_042,
    0.679_409_568_299_024_406_234_327_365_114_874,
    0.562_757_134_668_604_683_339_000_099_272_694,
    0.433_395_394_129_247_190_799_265_943_165_784,
    0.294_392_862_701_460_198_131_126_603_103_866,
    0.148_874_338_981_631_210_884_826_001_129_720,
    0.0,
];

/// The weights of the Kronrod rule of 21 points.
#[allow(clippy::excessive_precision)] // the digits of QUADPACK, which round to the doubles
const WGK: [f64; 11] = [
    0.011_694_638_867_371_874_278_064_396_062_192,
    0.032_558_162_307_964_727_478_818_972_459_390,
    0.054_755_896_574_351_996_031_381_300_244_580,
    0.075_039_674_810_919_952_767_043_140_916_190,
    0.093_125_454_583_697_605_535_065_465_083_366,
    0.109_387_158_802_297_641_899_210_590_325_805,
    0.123_491_976_262_065_851_077_208_977_815_805,
    0.134_709_217_311_473_325_928_054_001_771_707,
    0.142_775_938_577_060_080_797_094_273_138_717,
    0.147_739_104_901_338_491_374_841_515_972_068,
    0.149_445_554_002_916_905_664_936_468_389_821,
];

/// The weights of the Gauss rule of 10 points, of the abscissae `XGK[1], XGK[3], ...`.
#[allow(clippy::excessive_precision)] // the digits of QUADPACK, which round to the doubles
const WG: [f64; 5] = [
    0.066_671_344_308_688_137_593_568_809_893_332,
    0.149_451_349_150_580_593_145_776_339_657_697,
    0.219_086_362_515_982_043_995_534_934_228_163,
    0.269_266_719_309_996_355_091_226_921_569_469,
    0.295_524_224_714_752_870_173_892_994_651_338,
];

/// The mean and the standard deviation of a distribution in the unit of the value, see the
/// module.
///
/// `unit` is the unit of the uncertain value, `None` for a number: a quantity of the
/// distribution is converted into it.
///
/// # Errors
///
/// A quantity which does not fit the unit (`The value 1.0 second does not fit the unit
/// milligram of the value.`), one of a number which is not dimensionless, and the errors of
/// [`Distribution::ppf`], e.g. of a relative distribution, which has no reference here.
pub fn moments(distribution: &Distribution, unit: Option<&str>) -> Result<Moments> {
    match distribution.shape() {
        Shape::Normal {
            mean: Some(mean),
            sd: Some(sd),
            ..
        } => Ok(Moments::exact(magnitude(mean, unit)?, magnitude(sd, unit)?)),
        Shape::LogNormal {
            median: Some(median),
            cv: Some(cv),
        } => {
            let median = magnitude(median, unit)?;
            let sigma2 = libm::log1p(python_pow(cv.value, 2)?);
            let mean = median * libm::exp(sigma2 / 2.0);
            Ok(Moments::exact(mean, mean * cv.value))
        }
        Shape::Fixed { value } => Ok(Moments::exact(magnitude(value, unit)?, 0.0)),
        Shape::Empirical { values, unit: own } => {
            let factor = factor(own, unit)?;
            #[allow(clippy::cast_precision_loss)]
            let n = values.len() as f64;
            let mean = values.iter().map(|v| v * factor).sum::<f64>() / n;
            let second = values
                .iter()
                .map(|v| (v * factor - mean).powi(2))
                .sum::<f64>()
                / n;
            Ok(Moments::exact(mean, libm::sqrt(second)))
        }
        _ => {
            let value = |u: &[f64]| -> Result<Vec<f64>> {
                let q = distribution.ppf(u, None)?;
                let factor = factor(q.unit.as_deref(), unit)?;
                Ok(q.values.iter().map(|v| v * factor).collect())
            };
            let mean = integrate(&value)?;
            let second = integrate(&|u: &[f64]| Ok(value(u)?.iter().map(|v| v * v).collect()))?;
            let warnings = [("E[X]", mean), ("E[X^2]", second)]
                .into_iter()
                .filter(|(_, integral)| !integral.converged)
                .map(|(what, integral)| {
                    format!(
                        "The integral of {what} of {distribution} did not reach the tolerance \
                         {WARN_TOLERANCE:e}: its estimate {} has the estimated error {} after \
                         {} subintervals.",
                        python_repr(integral.value),
                        python_repr(integral.error),
                        integral.intervals
                    )
                })
                .collect();
            Ok(Moments {
                mean: mean.value,
                sd: libm::sqrt((second.value - mean.value * mean.value).max(0.0)),
                warnings,
            })
        }
    }
}

/// The factor of the values of a unit into the unit of the value, `x.to(unit).magnitude` of
/// pint (1 of a plain number and of a value without a unit).
fn factor(from: Option<&str>, to: Option<&str>) -> Result<f64> {
    match (from.filter(|u| !u.is_empty()), to.filter(|u| !u.is_empty())) {
        (Some(from), Some(to)) if from != to => unit_factor(from, to).map_err(|_| {
            SamplingError::value(format!(
                "The values in {from} do not fit the unit {to} of the value."
            ))
        }),
        _ => Ok(1.0),
    }
}

/// A number of a distribution in the unit of the value, `_in_unit(x, unit, "value")` of a
/// quantity and the number itself otherwise.
fn magnitude(number: &Number, unit: Option<&str>) -> Result<f64> {
    let Some(from) = number.unit.as_deref() else {
        return Ok(number.value);
    };
    match unit {
        Some(to) => match unit_factor(from, to) {
            Ok(factor) => Ok(number.value * factor),
            Err(_) => Err(SamplingError::value(format!(
                "The value {} does not fit the unit {to} of the value.",
                number.text()
            ))),
        },
        None => match unit_factor(from, "dimensionless") {
            Ok(factor) => Ok(number.value * factor),
            Err(_) => Err(SamplingError::value(format!(
                "The value {} has a unit, the value has none.",
                number.text()
            ))),
        },
    }
}

/// A subinterval of an integral with its estimate and its error.
#[derive(Debug, Clone, Copy)]
struct Piece {
    a: f64,
    b: f64,
    result: f64,
    error: f64,
}

/// The Gauss-Kronrod rule of 21 points of a function on `[a, b]`, QUADPACK's `qk21`: the
/// estimate of the Kronrod rule and the error estimate of QUADPACK.
fn kronrod(f: &dyn Fn(&[f64]) -> Result<Vec<f64>>, a: f64, b: f64) -> Result<Piece> {
    let centre = 0.5 * (a + b);
    let half = 0.5 * (b - a);
    let mut nodes = Vec::with_capacity(21);
    nodes.push(centre);
    for x in &XGK[..10] {
        nodes.push(centre - half * x);
        nodes.push(centre + half * x);
    }
    let values = f(&nodes)?;
    let fc = values[0];
    let pair = |j: usize| (values[1 + 2 * j], values[2 + 2 * j]);
    let mut gauss = 0.0;
    let mut result = WGK[10] * fc;
    let mut absolute = result.abs();
    for (j, w) in WG.iter().enumerate() {
        let index = 2 * j + 1;
        let (f1, f2) = pair(index);
        gauss += w * (f1 + f2);
        result += WGK[index] * (f1 + f2);
        absolute += WGK[index] * (f1.abs() + f2.abs());
    }
    for j in 0..5 {
        let index = 2 * j;
        let (f1, f2) = pair(index);
        result += WGK[index] * (f1 + f2);
        absolute += WGK[index] * (f1.abs() + f2.abs());
    }
    let mean = 0.5 * result;
    let mut spread = WGK[10] * (fc - mean).abs();
    for (index, w) in WGK[..10].iter().enumerate() {
        let (f1, f2) = pair(index);
        spread += w * ((f1 - mean).abs() + (f2 - mean).abs());
    }
    let width = half.abs();
    let (absolute, spread) = (absolute * width, spread * width);
    let mut error = ((result - gauss) * half).abs();
    if spread != 0.0 && error != 0.0 {
        error = spread * libm::pow(200.0 * error / spread, 1.5).min(1.0);
    }
    if absolute > f64::MIN_POSITIVE / (50.0 * f64::EPSILON) {
        error = error.max(50.0 * f64::EPSILON * absolute);
    }
    Ok(Piece {
        a,
        b,
        result: result * half,
        error,
    })
}

/// An integral, its estimated error, its subintervals and whether it reached the tolerance of
/// `quad` ([`WARN_TOLERANCE`]).
#[derive(Debug, Clone, Copy)]
struct Integral {
    value: f64,
    error: f64,
    intervals: usize,
    converged: bool,
}

/// The integral of a function over the unit interval by the adaptive rule of the module.
fn integrate(f: &dyn Fn(&[f64]) -> Result<Vec<f64>>) -> Result<Integral> {
    let mut pieces = vec![kronrod(f, 0.0, 1.0)?];
    let integral = |pieces: &[Piece]| {
        let value: f64 = pieces.iter().map(|p| p.result).sum();
        let error: f64 = pieces.iter().map(|p| p.error).sum();
        Integral {
            value,
            error,
            intervals: pieces.len(),
            converged: error <= WARN_TOLERANCE.max(WARN_TOLERANCE * value.abs()),
        }
    };
    loop {
        let total: f64 = pieces.iter().map(|p| p.result).sum();
        let error: f64 = pieces.iter().map(|p| p.error).sum();
        if !total.is_finite() || error <= RTOL * total.abs() || pieces.len() >= MAX_INTERVALS {
            return Ok(integral(&pieces));
        }
        // the piece of the largest error, the first of equal ones
        let worst = pieces
            .iter()
            .enumerate()
            .fold(0, |w, (k, p)| if p.error > pieces[w].error { k } else { w });
        let Piece { a, b, .. } = pieces[worst];
        let middle = 0.5 * (a + b);
        if !(a < middle && middle < b) {
            // the interval cannot be bisected further
            return Ok(integral(&pieces));
        }
        pieces[worst] = kronrod(f, a, middle)?;
        pieces.push(kronrod(f, middle, b)?);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_integrates_a_polynomial_and_a_steep_function() {
        let square = |u: &[f64]| Ok(u.iter().map(|x| x * x).collect());
        assert!((integrate(&square).unwrap().value - 1.0 / 3.0).abs() < 1e-15);
        // the quantile of a normal distribution near 1, a logarithmic singularity clipped
        let steep = |u: &[f64]| {
            Ok(u.iter()
                .map(|x| -libm::log(1.0 - x.min(1.0 - 1e-12)))
                .collect())
        };
        assert!((integrate(&steep).unwrap().value - 1.0).abs() < 1e-10);
    }

    #[test]
    fn an_integral_past_its_subintervals_is_reported() {
        // 5000 alternating steps, which the subintervals cannot resolve to the tolerance of quad
        let steps = |u: &[f64]| {
            Ok(u.iter()
                .map(|x| libm::fmod(libm::floor(x * 5000.0), 2.0))
                .collect())
        };
        let integral = integrate(&steps).unwrap();
        assert_eq!(integral.intervals, MAX_INTERVALS);
        assert!(!integral.converged, "{integral:?}");
    }
}
