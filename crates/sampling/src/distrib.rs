//! The formulas of the distributions of the fitted parameters, `sbmlsim.distrib`.
//!
//! A fitted parameter carries the distribution of its draws as a formula of the SBML package
//! distrib: `normal(mean, sd[, lower, upper])`, `lognormal(mu, sigma[, lower, upper])` (mu and
//! sigma of the natural logarithm) and `uniform(lower, upper)`, with numbers as arguments,
//! truncated to the bounds of the fit when they are given. [`parse`] is the grammar of these
//! formulas, [`support`] the values their draws can take and [`distribution`] the
//! [`Distribution`] of a formula (`distribution_from_formula` of sbmlsim).
//!
//! A formula is read as sbmlsim reads it: the regular expression `^\s*(\w+)\s*\((.*)\)\s*$` of
//! python and every argument split at the commas and read as `float` of python reads a text
//! (whitespace around it, the underscores between digits, `inf` and `nan` in any case).

use sbmlsim_stats::python::{math_exp, math_expm1, python_pow, python_repr};

use crate::distributions::Distribution;
use crate::{Result, SamplingError};

/// The distributions and their numbers of arguments; the last two of four are the bounds of a
/// truncation.
pub const ARGUMENTS: [(&str, &[usize]); 3] = [
    ("normal", &[2, 4]),
    ("lognormal", &[2, 4]),
    ("uniform", &[2]),
];

/// The largest sigma of a lognormal whose variance is a number: `expm1(sigma**2)` overflows
/// above it, and a lognormal that wide over any bounds is the uniform of a parameter the data
/// do not constrain.
pub const MAX_SIGMA: f64 = 26.0;

/// The id of the dimension of the draws of the fitted parameters of a model.
pub const UNCERTAINTY_DIMENSION: &str = "uncertainty";

/// A formula of a distribution of distrib.
#[derive(Debug, Clone, PartialEq)]
pub struct DistribFormula {
    /// The distribution, a name of [`ARGUMENTS`].
    pub name: String,
    /// The arguments.
    pub args: Vec<f64>,
}

impl DistribFormula {
    /// The bounds of a truncated or uniform distribution, `None` without.
    #[must_use]
    pub fn bounds(&self) -> Option<(f64, f64)> {
        match self.args.as_slice() {
            [.., lower, upper] if self.name == "uniform" || self.args.len() == 4 => {
                Some((*lower, *upper))
            }
            _ => None,
        }
    }
}

/// Whether a character is whitespace as `\s` of python and `str.strip` see it.
fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Whether a character is a word character, `\w` of python.
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The name and the arguments of a formula, `^\s*(\w+)\s*\((.*)\)\s*$` of python: `None` where
/// it does not match.
fn call(formula: &str) -> Option<(&str, &str)> {
    let rest = formula.trim_start_matches(is_space);
    let end = rest.find(|c: char| !is_word(c)).unwrap_or(rest.len());
    let (name, rest) = rest.split_at(end);
    if name.is_empty() {
        return None;
    }
    let rest = rest.trim_start_matches(is_space).strip_prefix('(')?;
    // the tail after the last parenthesis is whitespace, and `.` matches no newline
    let arguments = rest.trim_end_matches(is_space).strip_suffix(')')?;
    (!arguments.contains('\n')).then_some((name, arguments))
}

/// A text as `float` of python reads it, `None` where python raises.
fn python_float(text: &str) -> Option<f64> {
    let text = text.trim_matches(is_space);
    if text.contains('_') {
        // an underscore only between two digits
        let chars: Vec<char> = text.chars().collect();
        let between = |k: usize| {
            k > 0
                && k + 1 < chars.len()
                && chars[k - 1].is_ascii_digit()
                && chars[k + 1].is_ascii_digit()
        };
        if (0..chars.len()).any(|k| chars[k] == '_' && !between(k)) {
            return None;
        }
        return text.replace('_', "").parse().ok();
    }
    // Rust reads `infinity` and `nan` in any case as python does, and no whitespace
    text.parse().ok()
}

/// Parses a formula of a distribution, e.g. `normal(0.3, 0.05, 0.01, 0.6)`.
///
/// # Errors
///
/// The `ValueError` of sbmlsim of a formula which is no function of numbers, or no
/// distribution of [`ARGUMENTS`] with a supported number of arguments.
pub fn parse(formula: &str) -> Result<DistribFormula> {
    let Some((name, arguments)) = call(formula) else {
        return Err(SamplingError::value(format!(
            "The distribution '{formula}' is no function of numbers."
        )));
    };
    let args = arguments
        .split(',')
        .map(python_float)
        .collect::<Option<Vec<f64>>>()
        .ok_or_else(|| {
            SamplingError::value(format!(
                "The distribution '{formula}' has arguments which are no numbers."
            ))
        })?;
    let supported = ARGUMENTS
        .iter()
        .find(|(known, _)| *known == name)
        .is_some_and(|(_, counts)| counts.contains(&args.len()));
    if !supported {
        return Err(SamplingError::value(format!(
            "The distribution '{formula}' is not supported: lognormal and normal with two or \
             four arguments, uniform with two."
        )));
    }
    Ok(DistribFormula {
        name: name.to_owned(),
        args,
    })
}

/// The support of a distribution, the values its draws can take: the bounds of a truncated or
/// uniform distribution; without bounds `normal` is unbounded and `lognormal` positive; a
/// formula which [`parse`] refuses is unbounded (its values cannot be bounded).
#[must_use]
pub fn support(formula: &str) -> (f64, f64) {
    let Ok(parsed) = parse(formula) else {
        return (f64::NEG_INFINITY, f64::INFINITY);
    };
    match parsed.bounds() {
        Some(bounds) => bounds,
        None if parsed.name == "lognormal" => (0.0, f64::INFINITY),
        None => (f64::NEG_INFINITY, f64::INFINITY),
    }
}

/// The distribution of a formula, truncated if the formula has bounds
/// (`distribution_from_formula` of sbmlsim): a lognormal of mu and sigma is the log-normal
/// distribution of the median `exp(mu)` and the coefficient of variation
/// `sqrt(expm1(sigma²))`.
///
/// # Errors
///
/// The errors of [`parse`], a lognormal whose sigma is so large that its variance is no number
/// ([`MAX_SIGMA`]), the `OverflowError` of python of an `exp(mu)` past the largest double and
/// the errors of the distribution of the arguments.
pub fn distribution(formula: &str) -> Result<Distribution> {
    let parsed = parse(formula)?;
    let args = &parsed.args;
    if parsed.name == "uniform" {
        return Distribution::uniform(args[0], args[1]);
    }
    let inner = if parsed.name == "lognormal" {
        let (mu, sigma) = (args[0], args[1]);
        if sigma >= MAX_SIGMA {
            return Err(SamplingError::value(format!(
                "the sigma of a lognormal must be below {}, got '{}' in '{formula}'; a \
                 parameter which the data do not constrain is a uniform over its bounds, see \
                 `sbmlsim.fit.records`.",
                python_repr(MAX_SIGMA),
                python_repr(sigma)
            )));
        }
        let median = math_exp(mu)?;
        Distribution::log_normal(median, libm::sqrt(math_expm1(python_pow(sigma, 2)?)?))?
    } else {
        Distribution::normal(args[0], args[1])?
    };
    match parsed.bounds() {
        Some((lower, upper)) => Distribution::truncated(inner, lower, upper),
        None => Ok(inner),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_is_matched_as_the_regular_expression_of_python() {
        assert_eq!(call(" normal ( 1, 2 ) \n"), Some(("normal", " 1, 2 ")));
        assert_eq!(call("normal(1, (2))"), Some(("normal", "1, (2)")));
        assert_eq!(call("normal(1,\n2)"), None);
        assert_eq!(call("normal 1, 2"), None);
        assert_eq!(call("(1, 2)"), None);
    }

    #[test]
    fn an_argument_is_read_as_float_of_python() {
        assert_eq!(python_float(" 1_000.5 "), Some(1000.5));
        assert_eq!(python_float("1__0"), None);
        assert_eq!(python_float("_1"), None);
        assert_eq!(python_float("-Infinity"), Some(f64::NEG_INFINITY));
        assert!(python_float("NaN").is_some_and(f64::is_nan));
        assert_eq!(python_float(""), None);
        assert_eq!(python_float("1e5"), Some(1e5));
    }
}
