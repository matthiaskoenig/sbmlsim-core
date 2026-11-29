//! The gaps of a problem: what keeps it out of the fit of the engine, sbmlsim's
//! `fit_core.gaps_of`, by the codes of sbmlsim.

use sbmlsim_scan::ModelInfo;

use crate::document::FitProblem;
use crate::error::Gap;
use crate::plans::GroupPlan;

/// The gaps of a problem, empty for a problem the engine fits.
pub(crate) fn gaps_of(
    _document: &FitProblem,
    _groups: &[GroupPlan],
    _models: &[ModelInfo],
) -> Vec<Gap> {
    Vec::new()
}
