//! A formula of the values a curve reads: the columns of its condition at a row and the
//! reductions of columns, sbmlsim's `Formula` observable of a group which keeps its output, e.g.
//! `max(Aurine) - min(Aurine)` (a value per simulation) or `Aurine / max(Aurine)` (a timecourse,
//! the formula at every row and then interpolated at the times of the measurements).
//!
//! The expression is the one of the host, its operations as written (left to right, a quotient
//! a division), evaluated with the functions of the platform, so a value is the one numpy gives
//! for the same operations; its derivative in the targets of the sensitivities is the chain
//! rule over the derivatives of its arguments (forward mode).

use serde::{Deserialize, Serialize};

/// An operation of an [`Expression`].
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    /// The sum of the arguments, from the first to the last.
    Plus,
    /// The negative of one argument, the difference of two.
    Minus,
    /// The product of the arguments, from the first to the last.
    Times,
    /// The quotient of two arguments.
    Divide,
    /// The first argument to the power of the second.
    Power,
    /// The exponential of one argument.
    Exp,
    /// The natural logarithm of one argument.
    Ln,
    /// The logarithm of the base ten of one argument.
    Log10,
    /// The square root of one argument.
    Sqrt,
    /// The absolute value of one argument.
    Abs,
}

/// An expression over the arguments of a [`crate::FormulaReduction`].
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Expression {
    /// A number.
    Number(f64),
    /// The value of an argument, by its position.
    Argument(usize),
    /// An operation of expressions.
    Apply {
        /// The operation.
        op: Op,
        /// Its operands.
        args: Vec<Expression>,
    },
}

impl Expression {
    /// Checks the arity of every operation and that every argument is one of `arguments`.
    pub(crate) fn check(&self, arguments: usize) -> Result<(), String> {
        match self {
            Expression::Number(_) => Ok(()),
            Expression::Argument(at) if *at < arguments => Ok(()),
            Expression::Argument(at) => Err(format!(
                "reads the argument {at} of a formula of {arguments} arguments"
            )),
            Expression::Apply { op, args } => {
                let fits = match op {
                    Op::Plus | Op::Times => !args.is_empty(),
                    Op::Minus => args.len() == 1 || args.len() == 2,
                    Op::Divide | Op::Power => args.len() == 2,
                    _ => args.len() == 1,
                };
                if !fits {
                    return Err(format!(
                        "applies {op:?} to {} operands, which is not its arity",
                        args.len()
                    ));
                }
                args.iter().try_for_each(|a| a.check(arguments))
            }
        }
    }

    /// Whether the expression reads one of the arguments for which `which` is true.
    pub(crate) fn reads(&self, which: &impl Fn(usize) -> bool) -> bool {
        match self {
            Expression::Number(_) => false,
            Expression::Argument(at) => which(*at),
            Expression::Apply { args, .. } => args.iter().any(|a| a.reads(which)),
        }
    }

    /// The value at the values of the arguments.
    pub(crate) fn value(&self, values: &[f64]) -> f64 {
        match self {
            Expression::Number(x) => *x,
            Expression::Argument(at) => values[*at],
            Expression::Apply { op, args } => {
                let a = |k: usize| args[k].value(values);
                match op {
                    Op::Plus => (1..args.len()).fold(a(0), |sum, k| sum + a(k)),
                    Op::Times => (1..args.len()).fold(a(0), |product, k| product * a(k)),
                    Op::Minus if args.len() == 1 => -a(0),
                    Op::Minus => a(0) - a(1),
                    Op::Divide => a(0) / a(1),
                    Op::Power => a(0).powf(a(1)),
                    Op::Exp => a(0).exp(),
                    Op::Ln => a(0).ln(),
                    Op::Log10 => a(0).log10(),
                    Op::Sqrt => a(0).sqrt(),
                    Op::Abs => a(0).abs(),
                }
            }
        }
    }

    /// The value and its derivative in every target at the values of the arguments and their
    /// derivatives (`derivatives[k]` of the argument `k`, one per target).
    pub(crate) fn gradient(
        &self,
        values: &[f64],
        derivatives: &[&[f64]],
        targets: usize,
    ) -> (f64, Vec<f64>) {
        match self {
            Expression::Number(x) => (*x, vec![0.0; targets]),
            Expression::Argument(at) => (values[*at], derivatives[*at].to_vec()),
            Expression::Apply { op, args } => {
                let operands: Vec<(f64, Vec<f64>)> = args
                    .iter()
                    .map(|a| a.gradient(values, derivatives, targets))
                    .collect();
                let (a, da) = (&operands[0].0, &operands[0].1);
                let scaled = |factor: f64, d: &[f64]| d.iter().map(|x| factor * x).collect();
                match op {
                    Op::Plus => operands[1..]
                        .iter()
                        .fold((*a, da.clone()), |(v, d), (w, e)| {
                            (v + w, d.iter().zip(e).map(|(x, y)| x + y).collect())
                        }),
                    Op::Times => operands[1..]
                        .iter()
                        .fold((*a, da.clone()), |(v, d), (w, e)| {
                            (v * w, d.iter().zip(e).map(|(x, y)| x * w + v * y).collect())
                        }),
                    Op::Minus if operands.len() == 1 => (-a, scaled(-1.0, da)),
                    Op::Minus => {
                        let (b, db) = (&operands[1].0, &operands[1].1);
                        (a - b, da.iter().zip(db).map(|(x, y)| x - y).collect())
                    }
                    Op::Divide => {
                        let (b, db) = (&operands[1].0, &operands[1].1);
                        let q = a / b;
                        (q, da.iter().zip(db).map(|(x, y)| (x - q * y) / b).collect())
                    }
                    Op::Power => {
                        let (b, db) = (&operands[1].0, &operands[1].1);
                        let v = a.powf(*b);
                        let d = da
                            .iter()
                            .zip(db)
                            .map(|(x, y)| {
                                let base = if *x == 0.0 {
                                    0.0
                                } else {
                                    b * a.powf(b - 1.0) * x
                                };
                                let exponent = if *y == 0.0 { 0.0 } else { v * a.ln() * y };
                                base + exponent
                            })
                            .collect();
                        (v, d)
                    }
                    Op::Exp => {
                        let v = a.exp();
                        (v, scaled(v, da))
                    }
                    Op::Ln => (a.ln(), scaled(1.0 / a, da)),
                    Op::Log10 => (a.log10(), scaled(1.0 / (a * std::f64::consts::LN_10), da)),
                    Op::Sqrt => {
                        let v = a.sqrt();
                        (v, scaled(0.5 / v, da))
                    }
                    Op::Abs => (a.abs(), scaled(if *a < 0.0 { -1.0 } else { 1.0 }, da)),
                }
            }
        }
    }
}

/// A derived value of a condition which is an [`Expression`] of the parameters of a fit, the
/// [`crate::Form`] of a [`crate::DerivedRequest::expression`]: its argument `k` is the value of
/// the parameter `k` on the linear scale.
#[derive(Debug)]
pub(crate) struct ExpressionForm {
    expression: Expression,
    /// The parameters the expression reads, ascending.
    parameters: Vec<usize>,
}

// the request of the contract `fit/1`, which makes the form, is native
#[cfg_attr(not(feature = "native"), allow(dead_code))]
impl ExpressionForm {
    /// The form of an expression over the `n` parameters of a fit.
    pub(crate) fn new(expression: Expression, n: usize) -> Result<ExpressionForm, String> {
        expression.check(n)?;
        let parameters = (0..n)
            .filter(|k| expression.reads(&|at| at == *k))
            .collect();
        Ok(ExpressionForm {
            expression,
            parameters,
        })
    }
}

impl crate::Form for ExpressionForm {
    fn parameters(&self) -> &[usize] {
        &self.parameters
    }

    fn value(&self, parameters: &[f64]) -> f64 {
        self.expression.value(parameters)
    }

    fn gradient(&self, parameters: &[f64]) -> Vec<f64> {
        // the derivative of the argument `k` in the parameters read, a unit vector of its own
        let targets = self.parameters.len();
        let units: Vec<Vec<f64>> = (0..parameters.len())
            .map(|k| {
                let mut unit = vec![0.0; targets];
                if let Some(at) = self.parameters.iter().position(|p| *p == k) {
                    unit[at] = 1.0;
                }
                unit
            })
            .collect();
        let derivatives: Vec<&[f64]> = units.iter().map(Vec::as_slice).collect();
        self.expression
            .gradient(parameters, &derivatives, targets)
            .1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(op: Op, args: Vec<Expression>) -> Expression {
        Expression::Apply { op, args }
    }

    #[test]
    fn the_gradient_is_the_one_of_the_value() {
        // (a - b) / b + exp(a) * a^2
        let a = || Expression::Argument(0);
        let b = || Expression::Argument(1);
        let e = apply(
            Op::Plus,
            vec![
                apply(Op::Divide, vec![apply(Op::Minus, vec![a(), b()]), b()]),
                apply(
                    Op::Times,
                    vec![
                        apply(Op::Exp, vec![a()]),
                        apply(Op::Power, vec![a(), Expression::Number(2.0)]),
                    ],
                ),
            ],
        );
        let x = [0.7, 1.3];
        let (value, d) = e.gradient(&x, &[&[1.0, 0.0], &[0.0, 1.0]], 2);
        // the form of a derived value is the same expression over the parameters
        let form = ExpressionForm::new(e.clone(), 2).unwrap();
        // an argument which is no parameter of the fit is refused
        assert!(ExpressionForm::new(e.clone(), 1).is_err());
        assert_eq!(crate::Form::value(&form, &x), value);
        assert_eq!(crate::Form::gradient(&form, &x), d);
        assert_eq!(value, e.value(&x));
        for (k, analytic) in d.iter().enumerate() {
            let h = 1e-6;
            let mut up = x;
            let mut down = x;
            up[k] += h;
            down[k] -= h;
            let numeric = (e.value(&up) - e.value(&down)) / (2.0 * h);
            assert!(
                (analytic - numeric).abs() < 1e-8,
                "{k}: {analytic} != {numeric}"
            );
        }
    }
}
