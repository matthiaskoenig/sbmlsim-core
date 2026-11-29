//! The losses of a least squares fit: the loss of its residuals, which is part of its
//! objective, and the robust loss of its optimizer, which is how the optimizer weighs them.
//!
//! - [`ResidualLoss`] is the `loss_function` of sbmlsim, which a request carries as `loss`: the
//!   cost of the fit is `0.5 * sum(rho(r^2))`, written as the residuals
//!   `sign(r) * sqrt(rho(r^2))` ([`ResidualLoss::apply`]), so the residuals and the cost a fit
//!   answers are the ones of the loss, an optimizer of least squares minimizes them as it
//!   minimizes any residuals, and the jacobian of a residual is the one of the residual before
//!   the loss times the derivative of the loss ([`ResidualLoss::derivative`]).
//! - [`Loss`] with its `f_scale` is the `loss` of `scipy.optimize.least_squares`, which leaves
//!   the residuals of the fit as they are and changes the steps of its trust region: the cost
//!   the optimizer minimizes is `0.5 * C^2 * sum(rho(f^2 / C^2))` with `C` the `f_scale`
//!   ([`Loss::rho`]), and it steps on the residuals and the jacobian scaled as scipy scales them
//!   ([`robust_scaling`]).
//!
//! Both are the `rho` of scipy: `soft_l1` `2 (sqrt(1 + z) - 1)`, `huber` `z` up to one and
//! `2 sqrt(z) - 1` above, `cauchy` `ln(1 + z)` and `arctan` `atan(z)`, every transcendental of
//! libm, so a fit gives the same bits on every target.

use serde::{Deserialize, Serialize};

/// The machine epsilon, the floor of the scale of a row of [`robust_scaling`].
const EPS: f64 = f64::EPSILON;

/// The loss of the residuals of a least squares fit, the `loss_function` of sbmlsim.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResidualLoss {
    /// `rho(z) = 2 (sqrt(1 + z) - 1)`, which is linear in a large residual.
    SoftL1,
    /// `rho(z) = ln(1 + z)`, which grows with the logarithm of a large residual.
    Cauchy,
    /// `rho(z) = atan(z)`, which is bounded.
    Arctan,
}

/// The sign of `r`, which is `r` itself for a zero and a `NaN` (`numpy.sign`).
fn sign(r: f64) -> f64 {
    if r > 0.0 {
        1.0
    } else if r < 0.0 {
        -1.0
    } else {
        r
    }
}

impl ResidualLoss {
    /// The loss of a text of a request: `None` for `"linear"`, which is the residuals as they
    /// are.
    ///
    /// # Errors
    ///
    /// A text which is none of `"linear"`, `"soft_l1"`, `"cauchy"` and `"arctan"`.
    pub fn of(name: &str) -> Result<Option<ResidualLoss>, String> {
        match name {
            "linear" => Ok(None),
            "soft_l1" => Ok(Some(ResidualLoss::SoftL1)),
            "cauchy" => Ok(Some(ResidualLoss::Cauchy)),
            "arctan" => Ok(Some(ResidualLoss::Arctan)),
            other => Err(format!(
                "carries the loss function '{other}', which is none of 'linear', 'soft_l1', \
                 'cauchy' and 'arctan'"
            )),
        }
    }

    /// The name of the loss in a request.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            ResidualLoss::SoftL1 => "soft_l1",
            ResidualLoss::Cauchy => "cauchy",
            ResidualLoss::Arctan => "arctan",
        }
    }

    /// A residual through the loss, `sign(r) * sqrt(rho(r^2))`, sbmlsim's
    /// `apply_loss_function`: `soft_l1` is `r * sqrt(2 / (hypot(1, r) + 1))`, which keeps the
    /// gradient of a small residual and does not overflow for a large one, and an infinite
    /// residual of `soft_l1` stays infinite.
    #[must_use]
    pub fn apply(self, r: f64) -> f64 {
        match self {
            ResidualLoss::SoftL1 if r.is_finite() => {
                r * libm::sqrt(2.0 / (libm::hypot(1.0, r) + 1.0))
            }
            ResidualLoss::SoftL1 => r,
            ResidualLoss::Cauchy => sign(r) * libm::sqrt(libm::log1p(r * r)),
            ResidualLoss::Arctan => sign(r) * libm::sqrt(libm::atan(r * r)),
        }
    }

    /// The derivative of [`ResidualLoss::apply`] in the residual, which the jacobian of a
    /// residual before the loss is multiplied by: `rho'(r^2) |r| / sqrt(rho(r^2))`, which is one
    /// at a residual of zero, where every loss is the identity to the first order.
    #[must_use]
    pub fn derivative(self, r: f64) -> f64 {
        let z = r * r;
        if z == 0.0 {
            return 1.0;
        }
        if !z.is_finite() {
            // the limit of a residual which is not finite: soft_l1 stays one of the residual,
            // the others tend to zero
            return match self {
                ResidualLoss::SoftL1 => 1.0,
                _ => 0.0,
            };
        }
        let (rho, slope) = match self {
            ResidualLoss::SoftL1 => {
                let root = libm::sqrt(1.0 + z);
                (2.0 * z / (root + 1.0), 1.0 / root)
            }
            ResidualLoss::Cauchy => (libm::log1p(z), 1.0 / (1.0 + z)),
            ResidualLoss::Arctan => (libm::atan(z), 1.0 / (1.0 + z * z)),
        };
        slope * r.abs() / libm::sqrt(rho)
    }
}

/// The robust loss of the optimizer of a least squares fit, the `loss` of
/// `scipy.optimize.least_squares`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Loss {
    /// `rho(z) = z`, the least squares themselves.
    #[default]
    Linear,
    /// `rho(z) = 2 (sqrt(1 + z) - 1)`.
    SoftL1,
    /// `rho(z) = z` for `z <= 1`, `2 sqrt(z) - 1` above.
    Huber,
    /// `rho(z) = ln(1 + z)`.
    Cauchy,
    /// `rho(z) = atan(z)`.
    Arctan,
}

/// The value of the loss of a residual and its first two derivatives in the square of the
/// residual, scaled by the `f_scale` of the loss as scipy scales them: `rho[0]` times `C^2`,
/// `rho[1]` as it is and `rho[2]` divided by `C^2`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rho {
    /// `C^2 rho(f^2 / C^2)`.
    pub value: f64,
    /// `rho'(f^2 / C^2)`.
    pub first: f64,
    /// `rho''(f^2 / C^2) / C^2`.
    pub second: f64,
}

impl Loss {
    /// The loss of a residual `f` of the scale `f_scale`, `construct_loss_function` of scipy.
    #[must_use]
    pub fn rho(self, f: f64, f_scale: f64) -> Rho {
        let ratio = f / f_scale;
        let z = ratio * ratio;
        let (value, first, second) = match self {
            Loss::Linear => (z, 1.0, 0.0),
            Loss::SoftL1 => {
                let t = 1.0 + z;
                (
                    2.0 * (libm::sqrt(t) - 1.0),
                    1.0 / libm::sqrt(t),
                    -0.5 / (t * libm::sqrt(t)),
                )
            }
            Loss::Huber => {
                if z <= 1.0 {
                    (z, 1.0, 0.0)
                } else {
                    let root = libm::sqrt(z);
                    (2.0 * root - 1.0, 1.0 / root, -0.5 / (z * root))
                }
            }
            Loss::Cauchy => {
                let t = 1.0 + z;
                (libm::log1p(z), 1.0 / t, -1.0 / (t * t))
            }
            Loss::Arctan => {
                let t = 1.0 + z * z;
                (libm::atan(z), 1.0 / t, -2.0 * z / (t * t))
            }
        };
        let scale = f_scale * f_scale;
        Rho {
            value: value * scale,
            first,
            second: second / scale,
        }
    }

    /// The cost of residuals through the loss, `0.5 * sum(rho[0])`, and half the sum of their
    /// squares for the linear loss.
    #[must_use]
    pub fn cost(self, f: &[f64], f_scale: f64) -> f64 {
        match self {
            Loss::Linear => 0.5 * dot(f, f),
            _ => 0.5 * f.iter().map(|&r| self.rho(r, f_scale).value).sum::<f64>(),
        }
    }
}

/// The dot product of two vectors.
pub(crate) fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// The residuals and the jacobian of a robust loss, `scale_for_robust_loss_function` of
/// scipy: a row is scaled by `sqrt(rho' + 2 rho'' f^2)` (at least the square root of the
/// machine epsilon), and its residual by `rho'` over that scale, so the Gauss-Newton model of
/// the scaled residuals is the one of the loss. The jacobian is row major, `f.len()` rows.
pub(crate) fn robust_scaling(loss: Loss, f_scale: f64, f: &mut [f64], jacobian: &mut [f64]) {
    let n = if f.is_empty() {
        0
    } else {
        jacobian.len() / f.len()
    };
    for (row, value) in f.iter_mut().enumerate() {
        let rho = loss.rho(*value, f_scale);
        let mut scale = rho.first + 2.0 * rho.second * *value * *value;
        if scale < EPS {
            scale = EPS;
        }
        let scale = libm::sqrt(scale);
        *value *= rho.first / scale;
        for entry in &mut jacobian[row * n..(row + 1) * n] {
            *entry *= scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::{Loss, ResidualLoss, robust_scaling};

    const RECORD: &str = include_str!("../tests/data/scipy_least_squares.json");

    fn number(value: &Value) -> f64 {
        value.as_f64().expect("a number")
    }

    fn numbers(value: &Value) -> Vec<f64> {
        value.as_array().unwrap().iter().map(number).collect()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 4.0 * f64::EPSILON * a.abs().max(b.abs())
    }

    /// The scaled residuals and jacobian take a few operations more, whose powers numpy
    /// computes with `pow` and the loss with square roots.
    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-13 * a.abs().max(b.abs())
    }

    #[test]
    fn the_rho_of_every_loss_and_its_scaling_are_the_ones_of_scipy() {
        let record: Value = serde_json::from_str(RECORD).unwrap();
        for case in record["losses"].as_array().unwrap() {
            let loss: Loss = serde_json::from_value(case["loss"].clone()).unwrap();
            let f_scale = number(&case["f_scale"]);
            let f = numbers(&case["f"]);
            let rho: Vec<Vec<f64>> = case["rho"]
                .as_array()
                .unwrap()
                .iter()
                .map(numbers)
                .collect();
            for (i, &r) in f.iter().enumerate() {
                let got = loss.rho(r, f_scale);
                for (name, value, expected) in [
                    ("rho", got.value, rho[0][i]),
                    ("rho'", got.first, rho[1][i]),
                    ("rho''", got.second, rho[2][i]),
                ] {
                    assert!(
                        close(value, expected),
                        "{loss:?} {f_scale} {name}({r}) = {value}, scipy {expected}"
                    );
                }
            }
            let cost = loss.cost(&f, f_scale);
            assert!(
                close(cost, number(&case["cost"])),
                "{loss:?} {f_scale} cost {cost}"
            );
            let mut scaled_f = f.clone();
            let mut jacobian: Vec<f64> = case["jacobian"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(numbers)
                .collect();
            robust_scaling(loss, f_scale, &mut scaled_f, &mut jacobian);
            let expected_f = numbers(&case["scaled_f"]);
            let expected_j: Vec<f64> = case["scaled_jacobian"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(numbers)
                .collect();
            for (got, expected) in scaled_f.iter().zip(&expected_f) {
                assert!(
                    near(*got, *expected),
                    "{loss:?} {f_scale} f {got} {expected}"
                );
            }
            for (got, expected) in jacobian.iter().zip(&expected_j) {
                assert!(
                    near(*got, *expected),
                    "{loss:?} {f_scale} J {got} {expected}"
                );
            }
        }
    }

    #[test]
    fn a_residual_through_its_loss_has_the_cost_of_the_loss() {
        // `0.5 * r'^2` is `0.5 * rho(r^2)` of the loss of scipy of a scale of one
        for (residual, robust) in [
            (ResidualLoss::SoftL1, Loss::SoftL1),
            (ResidualLoss::Cauchy, Loss::Cauchy),
            (ResidualLoss::Arctan, Loss::Arctan),
        ] {
            for r in [-3.0, -0.5, -1e-9, 0.0, 1e-3, 0.7, 2.0, 40.0] {
                let through = residual.apply(r);
                let rho = robust.rho(r, 1.0).value;
                assert!(
                    // scipy's soft_l1 of a small residual cancels (to zero for a tiny one), the
                    // rationalized one does not
                    (through * through - rho).abs() <= 1e-9 * rho + 1e-16,
                    "{residual:?} {r}: {} {rho}",
                    through * through
                );
                assert_eq!(
                    through.signum(),
                    if r == 0.0 {
                        through.signum()
                    } else {
                        r.signum()
                    }
                );
            }
        }
    }

    #[test]
    fn the_derivative_of_a_residual_through_its_loss_is_its_difference_quotient() {
        for loss in [
            ResidualLoss::SoftL1,
            ResidualLoss::Cauchy,
            ResidualLoss::Arctan,
        ] {
            for r in [-3.0, -0.5, 0.0, 1e-4, 0.7, 2.0, 40.0] {
                let h = 1e-6 * f64::max(1.0, f64::abs(r));
                let quotient = (loss.apply(r + h) - loss.apply(r - h)) / (2.0 * h);
                let derivative = loss.derivative(r);
                assert!(
                    (derivative - quotient).abs() <= 1e-7 * derivative.abs().max(1e-3),
                    "{loss:?} {r}: {derivative} {quotient}"
                );
            }
        }
    }
}
