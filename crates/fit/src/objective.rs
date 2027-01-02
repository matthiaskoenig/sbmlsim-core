//! What an optimizer of a fit asks of its objective: the residuals of points, and the jacobian
//! of the engine where the objective has one.
//!
//! The optimizers of [`crate::trf`] and [`crate::evolution`] are written against this trait
//! and nothing else, so the same arithmetic runs on the batch of the engine
//! (`ProblemObjective`), on the evaluations a host told ([`crate::Asking`]) and on a function
//! of a test ([`crate::minimize`]). The points of one call are independent of each other (the members of a
//! generation, the columns of a difference quotient), which is what lets the batch run them
//! next to each other and a host simulate them together.

use crate::problem::FitError;
#[cfg(feature = "native")]
use crate::problem::{JacobianChoice, Problem};

/// The objective of a least squares optimizer, [`crate::minimize`].
pub trait Objective {
    /// The error of an evaluation, which carries the errors of the optimizer as well.
    type Error: From<FitError>;

    /// The residuals of points of the search space, in their order.
    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, Self::Error>;

    /// Evaluate a trust-region trial. Implementations may retain its predictions
    /// for the immediately following finite differences. A new trial or a
    /// completed step discards them.
    fn trial(&mut self, x: &[f64]) -> Result<Vec<f64>, Self::Error> {
        Ok(self.residuals(&[x.to_vec()])?.remove(0))
    }

    /// Whether the jacobian of a point is the one of the engine ([`Objective::jacobian`]): its
    /// sensitivities or its central differences; else the optimizer takes the forward
    /// differences of the residuals.
    fn sensitive(&self) -> bool;

    /// The jacobian of the engine at a point, row major, for an objective which is
    /// [`Objective::sensitive`].
    fn jacobian(&mut self, x: &[f64]) -> Result<Vec<f64>, Self::Error>;

    /// Called after every completed step of an optimizer, whose later steps need none of the
    /// evaluations it asked for again.
    fn completed(&mut self) {}
}

/// A [`Problem`] on the batch of the engine: the points of a call are one batch, with one
/// question of the host for all of them.
#[cfg(feature = "native")]
pub(crate) struct ProblemObjective<'a> {
    pub problem: &'a Problem,
    pub noise: Option<crate::problem::trial::NoiseTrial<'a>>,
}

#[cfg(feature = "native")]
impl Objective for ProblemObjective<'_> {
    type Error = FitError;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, FitError> {
        match &mut self.noise {
            Some(noise) => Ok(noise
                .probes(points)?
                .into_iter()
                .map(|(rows, _)| rows)
                .collect()),
            None => self.problem.residuals_many(points),
        }
    }

    fn trial(&mut self, x: &[f64]) -> Result<Vec<f64>, FitError> {
        match &mut self.noise {
            Some(noise) => Ok(noise.trial(x)?.0),
            None => self.problem.residuals(x),
        }
    }

    fn completed(&mut self) {
        if let Some(noise) = &mut self.noise {
            noise.discard();
        }
    }

    fn sensitive(&self) -> bool {
        self.problem.jacobian_of() != JacobianChoice::DifferenceQuotient
    }

    fn jacobian(&mut self, x: &[f64]) -> Result<Vec<f64>, FitError> {
        self.problem.optimizer_jacobian(x)
    }
}
