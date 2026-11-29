//! The scale of the variables of a least squares optimizer, the `x_scale` of
//! `scipy.optimize.least_squares`, and the relative step of its finite differences, its
//! `diff_step`.
//!
//! A scale is the characteristic size of a step in a variable: the trust region of a scaled
//! optimizer is a ball in `x / x_scale`, so a variable of a larger scale takes larger steps.
//! `"jac"` takes the scale of every variable from the norms of the columns of the jacobian,
//! once at the start and then never smaller than it was ([`jacobian_scale`]).

use serde::de::{self, Deserializer, Visitor};
use serde::{Deserialize, Serialize, Serializer};

/// The scale of the variables of a least squares optimizer.
#[derive(Clone, Debug, PartialEq)]
pub enum XScale {
    /// One scale for every variable, positive and finite; one is the unscaled optimizer.
    One(f64),
    /// A scale per variable, every one positive and finite.
    Each(Vec<f64>),
    /// The inverse norms of the columns of the jacobian, `"jac"`.
    Jacobian,
}

impl Default for XScale {
    /// One, the unscaled optimizer, which is the default of scipy's `trf`.
    fn default() -> XScale {
        XScale::One(1.0)
    }
}

impl XScale {
    /// Whether the scale is one for every variable, which is the default of scipy's `trf`.
    #[must_use]
    pub fn is_one(&self) -> bool {
        matches!(self, XScale::One(scale) if *scale == 1.0)
    }

    /// The scale of `n` variables, or `None` for `"jac"`.
    ///
    /// # Errors
    ///
    /// A scale which is not positive and finite, and a scale per variable of another number
    /// of variables.
    pub(crate) fn values(&self, n: usize) -> Result<Option<Vec<f64>>, String> {
        let values = match self {
            XScale::Jacobian => return Ok(None),
            XScale::One(scale) => vec![*scale; n],
            XScale::Each(values) => {
                if values.len() != n {
                    return Err(format!(
                        "has an x_scale of {} values for {n} parameters",
                        values.len()
                    ));
                }
                values.clone()
            }
        };
        if let Some(bad) = values.iter().find(|v| !v.is_finite() || **v <= 0.0) {
            return Err(format!(
                "has the x_scale {bad}, and a scale is positive and finite"
            ));
        }
        Ok(Some(values))
    }
}

impl Serialize for XScale {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            XScale::One(scale) => serializer.serialize_f64(*scale),
            XScale::Each(values) => values.serialize(serializer),
            XScale::Jacobian => serializer.serialize_str("jac"),
        }
    }
}

impl<'de> Deserialize<'de> for XScale {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<XScale, D::Error> {
        struct Of;
        impl<'de> Visitor<'de> for Of {
            type Value = XScale;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a number, a list of numbers or \"jac\"")
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> Result<XScale, E> {
                Ok(XScale::One(value))
            }
            #[allow(clippy::cast_precision_loss)]
            fn visit_i64<E: de::Error>(self, value: i64) -> Result<XScale, E> {
                Ok(XScale::One(value as f64))
            }
            #[allow(clippy::cast_precision_loss)]
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<XScale, E> {
                Ok(XScale::One(value as f64))
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<XScale, E> {
                if value == "jac" {
                    Ok(XScale::Jacobian)
                } else {
                    Err(E::custom(format!(
                        "the x_scale '{value}' is no number, list of numbers or \"jac\""
                    )))
                }
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<XScale, A::Error> {
                let mut values = Vec::new();
                while let Some(value) = seq.next_element::<f64>()? {
                    values.push(value);
                }
                Ok(XScale::Each(values))
            }
        }
        deserializer.deserialize_any(Of)
    }
}

/// The scale of the variables from a jacobian (row major, `n` columns), `compute_jac_scale`
/// of scipy: the norm of every column is the inverse of its scale, a column of zeros a scale
/// of one at the start, and a norm never smaller than the one before it (`previous`) after.
/// Gives the scale and its inverse.
pub(crate) fn jacobian_scale(
    jacobian: &[f64],
    n: usize,
    previous: Option<&[f64]>,
) -> (Vec<f64>, Vec<f64>) {
    let mut inverse = vec![0.0; n];
    for row in jacobian.chunks(n) {
        for (sum, value) in inverse.iter_mut().zip(row) {
            *sum += value * value;
        }
    }
    for (column, value) in inverse.iter_mut().enumerate() {
        *value = libm::sqrt(*value);
        match previous {
            None if *value == 0.0 => *value = 1.0,
            None => {}
            Some(previous) => *value = value.max(previous[column]),
        }
    }
    (inverse.iter().map(|value| 1.0 / value).collect(), inverse)
}

/// The steps of the forward differences of a point, `2-point` of scipy's `approx_derivative`
/// with the relative step `relative` and the bounds of the variables.
///
/// The step of a variable is `relative * sign(x) * |x|` (the sign of zero is one), and where
/// that step is no step in floating point `default * sign(x) * max(1, |x|)`: scipy's rule of a
/// given `diff_step`, whose default is the square root of the machine epsilon. Without a
/// relative step (`None`) every step is `default * sign(x) * max(1, |x|)`, scipy's rule of no
/// `diff_step`, which is not smaller than `default` next to zero, where a relative step would
/// measure the noise of the integrator. A step which leaves the bounds is reversed when it
/// fits on the other side, else it is the distance to the farther bound. The difference of a
/// column is taken over `(x + h) - x`, the step the point really took.
pub(crate) fn forward_steps(
    x: &[f64],
    relative: Option<f64>,
    default: f64,
    lower: &[f64],
    upper: &[f64],
) -> Vec<f64> {
    let mut steps: Vec<f64> = x
        .iter()
        .map(|&value| {
            let sign = if value >= 0.0 { 1.0 } else { -1.0 };
            let fallback = default * sign * value.abs().max(1.0);
            match relative {
                None => fallback,
                Some(relative) => {
                    let step = relative * sign * value.abs();
                    if (value + step) - value == 0.0 {
                        fallback
                    } else {
                        step
                    }
                }
            }
        })
        .collect();
    let unbounded = lower
        .iter()
        .zip(upper)
        .all(|(l, u)| *l == f64::NEG_INFINITY && *u == f64::INFINITY);
    if unbounded {
        return steps;
    }
    for (k, step) in steps.iter_mut().enumerate() {
        let lower_distance = x[k] - lower[k];
        let upper_distance = upper[k] - x[k];
        let moved = x[k] + *step;
        let violated = moved < lower[k] || moved > upper[k];
        let fitting = step.abs() <= lower_distance.max(upper_distance);
        if violated && fitting {
            *step = -*step;
        } else if !fitting {
            *step = if upper_distance >= lower_distance {
                upper_distance
            } else {
                -lower_distance
            };
        }
    }
    steps
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::{XScale, forward_steps, jacobian_scale};

    const RECORD: &str = include_str!("../tests/data/scipy_least_squares.json");

    fn number(value: &Value) -> f64 {
        match value {
            Value::String(text) if text == "inf" => f64::INFINITY,
            Value::String(text) if text == "-inf" => f64::NEG_INFINITY,
            other => other.as_f64().expect("a number"),
        }
    }

    fn numbers(value: &Value) -> Vec<f64> {
        value.as_array().unwrap().iter().map(number).collect()
    }

    fn matrix(value: &Value) -> Vec<f64> {
        value.as_array().unwrap().iter().flat_map(numbers).collect()
    }

    #[test]
    fn the_scale_of_jac_is_the_one_of_scipy() {
        let record: Value = serde_json::from_str(RECORD).unwrap();
        for case in record["jacobian_scales"].as_array().unwrap() {
            let n = case["scale"].as_array().unwrap().len();
            let (scale, inverse) = jacobian_scale(&matrix(&case["jacobian"]), n, None);
            assert_eq!(scale, numbers(&case["scale"]));
            assert_eq!(inverse, numbers(&case["scale_inv"]));
            let (later, later_inverse) =
                jacobian_scale(&matrix(&case["later_jacobian"]), n, Some(&inverse));
            assert_eq!(later, numbers(&case["later_scale"]));
            assert_eq!(later_inverse, numbers(&case["later_scale_inv"]));
        }
    }

    #[test]
    fn the_steps_of_the_differences_are_the_ones_of_scipy() {
        let record: Value = serde_json::from_str(RECORD).unwrap();
        for case in record["steps"].as_array().unwrap() {
            // no `diff_step` of scipy is a relative step of zero, which falls back to the
            // square root of the machine epsilon
            let relative = case["rel_step"].as_f64().unwrap_or(0.0);
            let steps = forward_steps(
                &numbers(&case["x"]),
                Some(relative),
                f64::EPSILON.sqrt(),
                &numbers(&case["lower"]),
                &numbers(&case["upper"]),
            );
            assert_eq!(steps, numbers(&case["steps"]), "{}", case["rel_step"]);
        }
    }

    #[test]
    fn a_scale_is_a_number_a_list_or_jac() {
        let of = |text: &str| serde_json::from_str::<XScale>(text);
        assert_eq!(of("2.5").unwrap(), XScale::One(2.5));
        assert_eq!(of("[1, 2.0]").unwrap(), XScale::Each(vec![1.0, 2.0]));
        assert_eq!(of("\"jac\"").unwrap(), XScale::Jacobian);
        assert!(of("\"other\"").is_err());
        assert_eq!(serde_json::to_string(&XScale::Jacobian).unwrap(), "\"jac\"");
        assert!(XScale::One(0.0).values(2).is_err());
        assert!(XScale::Each(vec![1.0]).values(2).is_err());
    }
}
