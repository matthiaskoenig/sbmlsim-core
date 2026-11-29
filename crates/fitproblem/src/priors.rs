//! The priors of a request `fit/1`, sbmlsim's `fit_core._priors_of`.

use sbmlsim_fit::{CorrelationRequest, PriorRequest};

use crate::FitProblemError;
use crate::document::{FitProblem, Objective};

/// The priors of a request and its correlated priors.
///
/// # Errors
///
/// A prior this planner does not write.
pub(crate) fn priors_of(
    document: &FitProblem,
) -> Result<(Vec<PriorRequest>, Option<CorrelationRequest>), FitProblemError> {
    if document.settings.objective != Objective::Posterior {
        return Ok((Vec::new(), None));
    }
    Err(FitProblemError::unsupported("the priors of a posterior"))
}

/// The number of rows of the priors, which follow every row of the curves.
pub(crate) fn prior_rows(
    priors: &[PriorRequest],
    correlation: Option<&CorrelationRequest>,
) -> usize {
    priors.len()
        + correlation.map_or(0, |c| {
            c.parameters.len() + c.log.iter().filter(|log| **log).count()
        })
}
