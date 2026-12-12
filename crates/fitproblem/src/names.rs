//! The ids of the columns the model of a fit carries, sbmlsim's `observable_sbml` and
//! `fit_core` (`observable_id`, `_group_observable`, `_log_observable`, `_noise_observable`)
//! and the SId of a text (`experiment.sids.to_sid`).

use crate::document::FitProblem;

/// The prefix of the parameter of an observable of the model of a fit.
pub const OBSERVABLE_PREFIX: &str = "sbmlsim_observable__";

/// The prefix of a helper parameter of an observable.
pub const HELPER_PREFIX: &str = "sbmlsim_observable_helper__";

/// The prefix of the logarithm of a column.
pub const LOG_PREFIX: &str = "log__";

/// The prefix of the scale of a noise.
pub const NOISE_PREFIX: &str = "noise__";

/// The SId of a text, sbmlsim's `to_sid`: a decimal point between two digits is `p`, every
/// other character an SId does not allow `_`.
pub fn to_sid(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else if c == '.'
                && i > 0
                && chars[i - 1].is_ascii_digit()
                && chars.get(i + 1).is_some_and(char::is_ascii_digit)
            {
                'p'
            } else {
                '_'
            }
        })
        .collect()
}

/// The id of the parameter of the observable of a mapping, sbmlsim's `observable_id`: every
/// character of the key which is no letter, digit or `_` is `_`.
pub fn observable_id(key: &str) -> String {
    let safe: String = key
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{OBSERVABLE_PREFIX}{safe}")
}

/// The key the columns of a mapping in the model of the fit are named by ([`observable_id`],
/// [`noise_observable`] and their rows `__r<n>`): the key of the mapping, unless another mapping
/// of the document has a key of the same columns, e.g. one key in two experiments, then its id
/// (`<experiment>.<key>`), and its id with its position (`__m<k>`) where that id has the
/// columns of another mapping too. The models of the fit of the mappings of one key would else
/// have one column for both, the one of the mapping written last, and each mapping would read
/// the observable or the scale of the noise of the other.
pub(crate) fn column_key(document: &FitProblem, k: usize) -> String {
    // both ids replace a character by one character, so texts of other lengths differ in them
    let same = |a: &str, b: &str| {
        a == b
            || (a.chars().count() == b.chars().count()
                && (to_sid(a) == to_sid(b) || observable_id(a) == observable_id(b)))
    };
    let others = || {
        document
            .mappings
            .iter()
            .enumerate()
            .filter(move |(j, _)| *j != k)
            .map(|(_, mapping)| mapping)
    };
    let mapping = &document.mappings[k];
    if !others().any(|other| same(&other.mapping, &mapping.mapping)) {
        return mapping.mapping.clone();
    }
    if others().any(|other| same(&other.id, &mapping.id) || same(&other.mapping, &mapping.id)) {
        return format!("{}__m{k}", mapping.id);
    }
    mapping.id.clone()
}

/// The id of an observable of a simulation group, sbmlsim's `_group_observable`.
pub fn group_observable(group: usize, observable: &str) -> String {
    format!("{OBSERVABLE_PREFIX}g{group}__{}", to_sid(observable))
}

/// The id of the logarithm of a column, sbmlsim's `_log_observable`.
pub fn log_observable(column: &str) -> String {
    format!("{OBSERVABLE_PREFIX}{LOG_PREFIX}{}", to_sid(column))
}

/// The id of the scale of the noise of a mapping, sbmlsim's `_noise_observable`.
pub fn noise_observable(key: &str) -> String {
    format!("{OBSERVABLE_PREFIX}{NOISE_PREFIX}{}", to_sid(key))
}

/// The prefix of the value of a change which the engine evaluates from the state of the model.
pub const CHANGE_PREFIX: &str = "change__";

/// The prefix of a constant of the model of a fit which holds the value of a parameter.
pub const PARAMETER_PREFIX: &str = "parameter__";

/// The id of the expression of the `n`-th formula at a change of a model which the engine
/// evaluates from its state, a parameter of an assignment rule of the model of the fit.
pub fn change_expression(n: usize) -> String {
    format!("{OBSERVABLE_PREFIX}{CHANGE_PREFIX}{n}")
}

/// The prefix of a constant of the model of a fit which holds the value of a parameter whose
/// target is no entity of the model.
pub const EXTERNAL_PREFIX: &str = "external__";

/// The id of the constant of the model of a fit which holds the value of a parameter whose
/// target is no entity of the model (an external parameter, which only the derived values of
/// the host read): the entity the request sets, which no math of the model reads.
pub fn external_holder(pid: &str) -> String {
    format!("{OBSERVABLE_PREFIX}{EXTERNAL_PREFIX}{}", to_sid(pid))
}

/// The prefix of a constant of the model of the evaluation of a fit which holds the factor of a
/// subject of a target a simulation sets.
pub const FACTOR_PREFIX: &str = "factor__";

/// The id of the constant of the model of the evaluation of a fit which holds the factor of a
/// subject of a predictive check of a target a simulation sets: the varying target of the
/// request of the subjects, which the values of every condition read.
pub fn factor_holder(target: &str) -> String {
    format!("{OBSERVABLE_PREFIX}{FACTOR_PREFIX}{}", to_sid(target))
}

/// The id of the constant of the model of a fit which holds the value of the parameter of a
/// target, which a change of that target reads.
pub fn parameter_holder(target: &str) -> String {
    format!("{OBSERVABLE_PREFIX}{PARAMETER_PREFIX}{}", to_sid(target))
}
