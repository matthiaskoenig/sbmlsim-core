//! The round of the derived values of the host (sbmlsim's hybridizations): the values a
//! function of the host derives from the parameters of a fit for the conditions of an
//! evaluation, e.g. the outputs of a neural network which set parameters and initial values of
//! the model, in the shapes a fit (`sbmlsim-fit`) asks and the host answers.
//!
//! A condition of a fit may carry targets whose values the host derives: before every
//! simulation of such a condition the fit asks the host for their values at the values the
//! optimizer is at, and sets them on their targets before the initialization, after the values
//! of the parameters and the derived values of the condition, as the host would set them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The question of the derived values of the host: one point per condition of an evaluation
/// whose targets the host derives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostDerive {
    /// The points, in the order of the evaluations and then of the conditions.
    pub points: Vec<HostDerivePoint>,
}

/// One condition of an evaluation whose targets the host derives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostDerivePoint {
    /// `evaluation * conditions + condition` of the evaluations of one batch, which the answer
    /// names a failed point by.
    pub index: usize,
    /// The condition, its position in the conditions of the fit.
    pub condition: usize,
    /// The targets whose values the host answers, in this order.
    pub targets: Vec<String>,
    /// What the condition sets before the initialization at this point, by the id of the
    /// target: the values of the pre-initialization of its request and then the values of its
    /// varying targets (the targets of the parameters of the fit at the values the optimizer is
    /// at and the derived values of the condition), a later value of a target winning; the
    /// targets the host derives are none of them.
    pub values: BTreeMap<String, f64>,
}

/// What the host derived: the values of the targets of every point, in the order of
/// [`HostDerive::points`] and of the targets of each, and the points whose function failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostDerived {
    /// Per point the value of every target in the unit of the model; the values of a point of
    /// an error are ignored.
    pub values: Vec<Vec<f64>>,
    /// The points whose function failed; the simulation of such a point fails, as a failed
    /// integration does.
    #[serde(default)]
    pub errors: Vec<HostDeriveError>,
}

/// A function of the host which failed on a point of the question of derived values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostDeriveError {
    /// The index of the point, [`HostDerivePoint::index`].
    pub index: usize,
    /// The error: its type and its message, `ValueError: ...`.
    pub message: String,
}
