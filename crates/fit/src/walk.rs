//! What a profile of the likelihood walks, a field of the request `fit/1`.

use serde::{Deserialize, Serialize};

/// The rise of the cost which bounds a parameter at 95 %, `chi2(0.95, 1) / 2`.
///
/// The cost of a fit is half the sum of the squares of its residuals, so the likelihood ratio
/// of a parameter is twice the rise of the cost and the quantile of the chi square
/// distribution of one degree of freedom is halved here.
pub const DELTA_95: f64 = 1.920_729_410_347_062;

/// What a profile walks and where it stops.
///
/// A walk steps away from the optimum until the cost reaches the threshold of the parameter,
/// which is where the profile bounds it, and the step is the one of the rise of the cost: a
/// step which raises the cost by more than [`Walk::rise`] of [`Walk::delta`] is reduced by
/// the curvature its own rise gives and walked again, and one which raises it by little is
/// enlarged by [`Walk::factor`], so the points of a profile lie where it bends and not where
/// it is flat. A side which does not reach the threshold
/// walks [`Walk::points`] points or the bound of the parameter, whichever comes first, which
/// is what a parameter the data does not determine does.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Walk {
    /// The most points of the profile on each side of the optimum.
    pub points: usize,
    /// The first step of a side, in the space the parameter is searched: a decade for a
    /// parameter of the scale `log10`, the value itself for a linear one.
    pub step: f64,
    /// The smallest step a walk reduces to, which it steps with where the cost rises faster
    /// than [`Walk::rise`] allows.
    pub min_step: f64,
    /// The largest step a walk enlarges to.
    pub max_step: f64,
    /// What a step which rises slowly is enlarged by, larger than one. A step which rises
    /// too fast is not reduced by it but by the curvature of the profile, see the loop of
    /// `profile`.
    pub factor: f64,
    /// The most a single step may raise the cost, as a fraction of [`Walk::delta`]: a step
    /// which raises it by more is reduced and walked again, so a side of a profile has about
    /// `1 / rise` points between the optimum and the threshold.
    pub rise: f64,
    /// The rise of the cost which bounds the parameter, [`DELTA_95`] by default.
    pub delta: f64,
}

impl Default for Walk {
    fn default() -> Walk {
        Walk {
            points: 50,
            step: 0.1,
            min_step: 0.01,
            max_step: 1.0,
            factor: 2.0,
            rise: 0.2,
            delta: DELTA_95,
        }
    }
}
