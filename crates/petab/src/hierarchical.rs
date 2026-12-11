//! The hierarchical optimization of a problem: the offsets, scaling factors and standard
//! deviations of the noise of its observables, which a fit solves in closed form instead of
//! searching them (see [`sbmlsim_fit::Inner`]).
//!
//! A parameter is an inner parameter when the problem marks it, in the column
//! `parameterType` of the parameter table (`offset`, `scaling` or `sigma`, the extension of
//! pyPESTO) or in the extension `sbmlsim` (`parameters.<id>.parameter_type`), and when it is
//! estimated; a parameter of a type which is not estimated is a parameter as any other at its
//! nominal value. The plan reads every measurement which reads an inner parameter in its
//! observable or its noise formula, with its placeholders replaced:
//!
//! - an offset `b` and a scaling `s` enter the observable linearly, as
//!   `s * y + c + b` with a constant `c` the scaling does not multiply (`y + b` without a
//!   scaling), `y` reading no inner parameter; the plan adds `y` to its model as a column of
//!   its own,
//! - a sigma is the noise formula itself, and the noise of an observable with an offset or a
//!   scaling does not read the observable,
//! - the noise is normal, which the closed forms are of.
//!
//! An inner parameter is read by nothing else: no model, no condition and no prior. A problem
//! which marks parameters and breaks one of these rules is planned and fitted as it is, and a
//! hierarchical fit of it is refused, naming the parameter and the rule.

use std::collections::HashMap;

use sbmlsim_fit::InnerKind;
use sbmlsim_sbml::math::{Node, Op};

use crate::math::{self, Formula};

/// The inner parameters of a plan and what every measurement reads of them.
#[derive(Debug, Clone)]
pub struct InnerPlan {
    /// The inner parameters: the index of each in [`crate::Plan::parameters`] and its kind.
    pub parameters: Vec<(usize, InnerKind)>,
    /// What every measurement reads of them, in the order of [`crate::Plan::measurements`];
    /// `None` for a measurement which reads none.
    pub measurements: Vec<Option<InnerMeasurementPlan>>,
}

/// What a measurement reads of the inner parameters: `h = s * y + c + b` of a normal noise.
#[derive(Debug, Clone, PartialEq)]
pub struct InnerMeasurementPlan {
    /// The column of the simulated value `y`: the observable without its offset and its
    /// scaling, the observable itself for a measurement of a sigma alone.
    pub column: String,
    /// The constant `c` the scaling does not multiply, 0 without a scaling.
    pub constant: f64,
    /// The offset, its index in [`InnerPlan::parameters`].
    pub offset: Option<usize>,
    /// The scaling, its index in [`InnerPlan::parameters`].
    pub scaling: Option<usize>,
    /// The sigma, its index in [`InnerPlan::parameters`]; the noise of the measurement when
    /// it has none ([`crate::PlannedMeasurement::noise`]).
    pub sigma: Option<usize>,
}

/// What the plan knows of the inner parameters of a problem: none, the ones it can solve, or
/// why it cannot.
#[derive(Debug, Clone, Default)]
pub enum Hierarchical {
    /// The problem marks no estimated parameter as an inner parameter.
    #[default]
    None,
    /// The inner parameters and their measurements.
    Ready(InnerPlan),
    /// Why a hierarchical fit of the problem is refused, naming the parameter and the rule.
    Refused(String),
}

/// An expression which is linear in a scaling `s` and an offset `b`:
/// `scaled * s + offset * b + rest`.
#[derive(Debug, Clone)]
struct Linear {
    /// The factor of the scaling, `None` for zero.
    scaled: Option<Node>,
    /// The factor of the offset.
    offset: f64,
    /// What reads neither of them, `None` for zero.
    rest: Option<Node>,
}

fn apply(op: Op, args: Vec<Node>) -> Node {
    Node::Apply { op, args }
}

fn sum(a: Option<Node>, b: Option<Node>) -> Option<Node> {
    match (a, b) {
        (None, b) => b,
        (a, None) => a,
        (Some(a), Some(b)) => Some(apply(Op::Plus, vec![a, b])),
    }
}

/// The value of an expression which reads no symbol and no time.
fn constant(node: &Node) -> Option<f64> {
    if !math::symbols(node).is_empty() || math::reads_time(node) {
        return None;
    }
    Some(Formula::new(node).ok()?.evaluate(&[], 0.0))
}

impl Linear {
    fn of(node: Node) -> Linear {
        Linear {
            scaled: None,
            offset: 0.0,
            rest: Some(node),
        }
    }

    fn negated(self) -> Linear {
        let negate = |node: Node| apply(Op::Minus, vec![node]);
        Linear {
            scaled: self.scaled.map(negate),
            offset: -self.offset,
            rest: self.rest.map(negate),
        }
    }

    fn plus(self, other: Linear) -> Linear {
        Linear {
            scaled: sum(self.scaled, other.scaled),
            offset: self.offset + other.offset,
            rest: sum(self.rest, other.rest),
        }
    }

    /// The expression times a factor which reads neither inner parameter; `divide` divides by
    /// it instead.
    fn times(self, factor: &Node, divide: bool) -> Result<Linear, String> {
        let op = if divide { Op::Divide } else { Op::Times };
        let scale = |node: Node| apply(op.clone(), vec![node, factor.clone()]);
        let offset = if self.offset == 0.0 {
            0.0
        } else {
            let value = constant(factor).ok_or_else(|| {
                "the offset is multiplied by an expression which is not constant".to_string()
            })?;
            if divide {
                self.offset / value
            } else {
                self.offset * value
            }
        };
        Ok(Linear {
            scaled: self.scaled.map(&scale),
            offset,
            rest: self.rest.map(&scale),
        })
    }
}

/// The linear form of an expression in a scaling and an offset, by their symbols.
fn linear(node: &Node, scaling: Option<&str>, offset: Option<&str>) -> Result<Linear, String> {
    let reads = |node: &Node| {
        math::symbols(node)
            .iter()
            .any(|symbol| Some(symbol.as_str()) == scaling || Some(symbol.as_str()) == offset)
    };
    if !reads(node) {
        return Ok(Linear::of(node.clone()));
    }
    let nonlinear = || "enters the observable other than linearly".to_string();
    match node {
        Node::Symbol(symbol) if Some(symbol.as_str()) == scaling => Ok(Linear {
            scaled: Some(Node::number(1.0)),
            offset: 0.0,
            rest: None,
        }),
        Node::Symbol(_) => Ok(Linear {
            scaled: None,
            offset: 1.0,
            rest: None,
        }),
        Node::Apply { op, args } => match (op, args.as_slice()) {
            (Op::Plus, _) => args.iter().try_fold(
                Linear {
                    scaled: None,
                    offset: 0.0,
                    rest: None,
                },
                |total, arg| Ok(total.plus(linear(arg, scaling, offset)?)),
            ),
            (Op::Minus, [a]) => Ok(linear(a, scaling, offset)?.negated()),
            (Op::Minus, [a, b]) => {
                Ok(linear(a, scaling, offset)?.plus(linear(b, scaling, offset)?.negated()))
            }
            (Op::Times, _) => {
                let reading: Vec<&Node> = args.iter().filter(|arg| reads(arg)).collect();
                let [inner] = reading.as_slice() else {
                    return Err(
                        "is multiplied by itself or by the other inner parameter".to_string()
                    );
                };
                let others: Vec<Node> = args.iter().filter(|arg| !reads(arg)).cloned().collect();
                let factor = match others.len() {
                    0 => return linear(inner, scaling, offset),
                    1 => others.into_iter().next().expect("one factor"),
                    _ => apply(Op::Times, others),
                };
                linear(inner, scaling, offset)?.times(&factor, false)
            }
            (Op::Divide, [a, b]) if !reads(b) => linear(a, scaling, offset)?.times(b, true),
            _ => Err(nonlinear()),
        },
        _ => Err(nonlinear()),
    }
}

/// An observable with its placeholders replaced, split into `s * y + c + b`: the simulated
/// value `y`, which reads neither the scaling nor the offset, and the constant `c` of a
/// scaling (`y` is everything but the offset without a scaling).
///
/// # Errors
///
/// An observable in which the scaling or the offset enters other than as `s * y + c + b`,
/// with the reason.
pub(crate) fn split(
    observed: &Node,
    scaling: Option<&str>,
    offset: Option<&str>,
) -> Result<(Node, f64), String> {
    let form = linear(observed, scaling, offset)?;
    if offset.is_some() && form.offset != 1.0 {
        return Err(format!(
            "the offset enters with the factor {}, where the observable is `... + offset`",
            form.offset
        ));
    }
    let rest = form.rest.unwrap_or_else(|| Node::number(0.0));
    if scaling.is_none() {
        return Ok((rest, 0.0));
    }
    let Some(scaled) = form.scaled else {
        return Err("the scaling multiplies nothing".to_string());
    };
    let unscaled = constant(&rest).ok_or_else(|| {
        "the observable has terms which the scaling does not multiply and which are not \
         constant, where it is `scaling * (...) + constant + offset`"
            .to_string()
    })?;
    Ok((scaled, unscaled))
}

/// The marks of the inner parameters of a problem: the kind of every estimated parameter
/// which the column `parameterType` or the extension `sbmlsim` marks, by its index in the
/// parameters of the plan.
///
/// # Errors
///
/// A type which is none of `offset`, `scaling` and `sigma`, and a parameter the column and
/// the extension give different types.
pub(crate) fn marks(
    parameters: &[(String, bool, Option<String>)],
    extension: &HashMap<String, String>,
) -> Result<Vec<(usize, InnerKind)>, String> {
    let mut out = Vec::new();
    for (at, (id, estimate, column)) in parameters.iter().enumerate() {
        let given = match (column, extension.get(id)) {
            (Some(a), Some(b)) if !a.trim().eq_ignore_ascii_case(b.trim()) => {
                return Err(format!(
                    "the parameter '{id}' has the parameterType '{a}' in its table and '{b}' in \
                     the extension 'sbmlsim'"
                ));
            }
            (Some(name), _) | (None, Some(name)) => name,
            (None, None) => continue,
        };
        let kind = InnerKind::from_name(given).ok_or_else(|| {
            format!(
                "the parameter '{id}' has the parameterType '{given}', which is none of \
                 'offset', 'scaling' and 'sigma'"
            )
        })?;
        if *estimate {
            out.push((at, kind));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(
        formula: &str,
        scaling: Option<&str>,
        offset: Option<&str>,
    ) -> Result<(f64, f64), String> {
        let node = math::parse(formula).unwrap();
        let (y, c) = split(&node, scaling, offset)?;
        // the simulated value at x = 2, read back
        let value = Formula::new(&math::substitute(&y, &|symbol| {
            (symbol == "x").then(|| Node::number(2.0))
        }))
        .unwrap()
        .evaluate(&[], 0.0);
        Ok((value, c))
    }

    #[test]
    fn splits_the_linear_observables() {
        assert_eq!(parts("s * x + b", Some("s"), Some("b")), Ok((2.0, 0.0)));
        assert_eq!(parts("b + x * s * 3", Some("s"), Some("b")), Ok((6.0, 0.0)));
        assert_eq!(
            parts("(s * x) / 4 + 1 + b", Some("s"), Some("b")),
            Ok((0.5, 1.0))
        );
        assert_eq!(parts("s * (x + 1) - 2", Some("s"), None), Ok((3.0, -2.0)));
        assert_eq!(parts("x^2 + b", None, Some("b")), Ok((4.0, 0.0)));
        assert_eq!(parts("s * x + s * x", Some("s"), None), Ok((4.0, 0.0)));
    }

    #[test]
    fn refuses_the_other_observables() {
        let refused = |formula: &str, scaling: Option<&str>, offset: Option<&str>| {
            parts(formula, scaling, offset).unwrap_err()
        };
        assert!(refused("s * b * x", Some("s"), Some("b")).contains("multiplied by"));
        assert!(refused("s * x + x", Some("s"), None).contains("not constant"));
        assert!(refused("exp(s) * x", Some("s"), None).contains("other than linearly"));
        assert!(refused("x / s", Some("s"), None).contains("other than linearly"));
        assert!(refused("x - b", None, Some("b")).contains("factor -1"));
        assert!(refused("x * (y + b)", None, Some("b")).contains("not constant"));
    }
}
