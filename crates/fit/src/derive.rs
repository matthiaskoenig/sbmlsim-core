//! The derived values of the host of a fit: the question of the targets a function of the host
//! derives from the parameters of the conditions of an evaluation, and its answer, see
//! [`sbmlsim_abi::HostDerive`] and [`crate::Problem::with_derive`].

#[cfg(feature = "native")]
use std::collections::BTreeMap;

use sbmlsim_abi::{HostDerive, HostDerived};
#[cfg(feature = "native")]
use sbmlsim_abi::{HostDerivePoint, SimulationRequest};

#[cfg(feature = "native")]
use crate::FitError;

/// The function of a host which answers the question of the derived values of the conditions
/// of an evaluation of a fit ([`crate::Condition::host`]); an error fails the evaluation.
pub type Derive = dyn Fn(&HostDerive) -> Result<HostDerived, String> + Send + Sync;

/// The refusal of a fit whose conditions derive values of the host and which has no function of
/// the host which answers them.
#[cfg(feature = "native")]
pub(crate) const NO_DERIVE: &str = "has conditions whose targets the host derives from the \
                                    parameters (the hybridizations of sbmlsim), and no \
                                    function of the host which derives them: give one \
                                    (`derive=` of python, `Problem::with_derive`)";

/// One point of the question: what the condition sets before the initialization at the values
/// of its varying targets without the ones of the host, the pre-initialization of its request
/// and then those values, a later value of a target winning, without the targets of the host.
#[cfg(feature = "native")]
pub(crate) fn point(
    index: usize,
    condition: usize,
    request: &SimulationRequest,
    varying: &[String],
    values: &[f64],
    targets: &[String],
) -> HostDerivePoint {
    let mut set: BTreeMap<String, f64> = BTreeMap::new();
    for (id, value) in &request.preinit {
        set.insert(id.clone(), *value);
    }
    if let Some(steady) = &request.steady_state {
        for (id, value) in &steady.preinit {
            set.insert(id.clone(), *value);
        }
    }
    for (id, value) in varying.iter().zip(values) {
        set.insert(id.clone(), *value);
    }
    // what the host derives is no value it reads, as sbmlsim leaves out what its hooks write
    for target in targets {
        set.remove(target);
    }
    HostDerivePoint {
        index,
        condition,
        targets: targets.to_vec(),
        values: set,
    }
}

/// The values the host derived of every point of a question, in its order: `None` for a point
/// whose function failed or whose answer is not one value per target, which fails its
/// simulation as a failed integration does.
///
/// # Errors
///
/// A function of the host which fails as a whole, or an answer of another number of points.
#[cfg(feature = "native")]
pub(crate) fn ask(
    derive: &Derive,
    question: &HostDerive,
) -> Result<Vec<Option<Vec<f64>>>, FitError> {
    let answer = derive(question)
        .map_err(|message| FitError::Request(format!("the host failed to derive: {message}")))?;
    if answer.values.len() != question.points.len() {
        return Err(FitError::Request(format!(
            "the host derived {} points of the {} of its question",
            answer.values.len(),
            question.points.len()
        )));
    }
    Ok(question
        .points
        .iter()
        .zip(answer.values)
        .map(|(point, values)| {
            let failed = answer.errors.iter().any(|error| error.index == point.index);
            (!failed && values.len() == point.targets.len()).then_some(values)
        })
        .collect())
}

/// The refusal of a fit ask/tell ([`crate::Asking`], [`crate::Telling`]) of conditions whose
/// targets the host derives: the rounds of a host which simulates itself ask for simulations
/// and observables, and no round asks for derived values, so such a fit runs natively, where
/// a function of the host derives them ([`crate::Problem::with_derive`]).
pub const ASK_DERIVE: &str = "has conditions whose targets the host derives from the \
                              parameters (the hybridizations of sbmlsim), which a fit ask/tell \
                              does not ask for: fit it natively with a function of the host \
                              which derives them (`derive=` of python, `Problem::with_derive`)";
