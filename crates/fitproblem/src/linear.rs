//! The linear form of a formula, `constant + Σ factor * symbol`, sbmlsim's
//! `simulator.formula.linear_form`: the one place which tells a formula the engine evaluates
//! from its state (a form of a change, a derived value of a condition) from any other.
//!
//! The form is read off the parse tree of the math of PEtab: a sum or a difference of forms, a
//! product of a form and a number, a quotient of a form by a number, a negation, a number and
//! a symbol. Python reads the coefficients with sympy off the expression of the parser of
//! PEtab, which reads every number as a float of 53 bits (`x/10 + x/10 + x/10` is
//! `0.30000000000000004`, not `3/10`), and whose quotient by a number is the product with the
//! double of its reciprocal; so a coefficient is the double of the operations of the formula
//! in its order, with a quotient written as that product (the tests pin the values of sbmlsim
//! 0.57). A formula of a higher degree, of a function or of a symbol which is neither a target
//! nor known is no form.

use std::collections::BTreeMap;

use sbmlsim_fit::{Expression, Op as Fit};
use sbmlsim_sbml::math::{Node, Op};

/// The symbol of the time in a form.
pub(crate) const TIME: &str = "time";

/// A form being read: the constant and the factor of every symbol, by its escaped name.
#[derive(Debug, Clone)]
struct Affine {
    constant: f64,
    terms: BTreeMap<String, f64>,
}

impl Affine {
    fn number(value: f64) -> Affine {
        Affine {
            constant: value,
            terms: BTreeMap::new(),
        }
    }

    fn symbol(name: &str) -> Affine {
        Affine {
            constant: 0.0,
            terms: BTreeMap::from([(name.to_string(), 1.0)]),
        }
    }

    fn as_number(&self) -> Option<f64> {
        self.terms.is_empty().then_some(self.constant)
    }

    fn plus(mut self, other: Affine, sign: f64) -> Affine {
        self.constant += sign * other.constant;
        for (symbol, factor) in other.terms {
            let entry = self.terms.entry(symbol).or_insert(0.0);
            *entry += sign * factor;
        }
        self
    }

    fn scaled(mut self, by: f64) -> Affine {
        self.constant *= by;
        for factor in self.terms.values_mut() {
            *factor *= by;
        }
        self
    }
}

/// The form of a parse tree, a symbol's value substituted by `known` where it has one.
fn affine(node: &Node, known: &dyn Fn(&str) -> Option<f64>) -> Option<Affine> {
    match node {
        Node::Number { value, .. } => Some(Affine::number(*value)),
        Node::Symbol(name) => Some(match known(name) {
            Some(value) => Affine::number(value),
            None => Affine::symbol(name),
        }),
        Node::CsymbolTime => Some(match known(TIME) {
            Some(value) => Affine::number(value),
            None => Affine::symbol(TIME),
        }),
        Node::Apply { op, args } => match (op, args.as_slice()) {
            (Op::Plus, args) => {
                let mut sum = Affine::number(0.0);
                for (k, arg) in args.iter().enumerate() {
                    let term = affine(arg, known)?;
                    sum = if k == 0 { term } else { sum.plus(term, 1.0) };
                }
                Some(sum)
            }
            (Op::Minus, [arg]) => Some(affine(arg, known)?.scaled(-1.0)),
            (Op::Minus, [left, right]) => {
                Some(affine(left, known)?.plus(affine(right, known)?, -1.0))
            }
            (Op::Times, args) if !args.is_empty() => {
                let mut product = affine(&args[0], known)?;
                for arg in &args[1..] {
                    let factor = affine(arg, known)?;
                    product = match (product.as_number(), factor.as_number()) {
                        (Some(a), Some(b)) => Affine::number(a * b),
                        (Some(a), None) => factor.scaled(a),
                        (None, Some(b)) => product.scaled(b),
                        (None, None) => return None,
                    };
                }
                Some(product)
            }
            (Op::Divide, [left, right]) => {
                // sympy writes a quotient as the product with the power `-1` of the divisor,
                // which it evaluates into the double of the reciprocal: `x / 3` is
                // `x * 0.3333333333333333`, so `10 * x / 3` is `3.333333333333333`
                let by = affine(right, known)?.as_number()?;
                Some(affine(left, known)?.scaled(1.0 / by))
            }
            _ => None,
        },
        _ => None,
    }
}

/// The linear form of a parse tree over the symbols `targets` names, sbmlsim's `linear_form`.
///
/// `targets` gives the position of a symbol the form may read and `known` the value of a
/// symbol which is substituted before the form is read. The terms are in the order of the
/// names of their symbols, as sympy sorts the free symbols; a symbol whose factor is zero is
/// no term.
///
/// Returns `None` for a parse tree which is no linear form over those symbols alone, for one of
/// no symbol (a number, which a caller folds itself) and for a form whose coefficients are not
/// finite.
pub(crate) fn linear_form(
    node: &Node,
    targets: &dyn Fn(&str) -> Option<usize>,
    known: &dyn Fn(&str) -> Option<f64>,
) -> Option<(f64, Vec<(usize, f64)>)> {
    // every symbol is a target or known, also one whose terms cancel, as sbmlsim checks
    // the free symbols of the expression before it reads the form
    if !symbols_of(node)
        .iter()
        .all(|s| targets(s).is_some() || known(s).is_some())
    {
        return None;
    }
    let form = affine(node, known)?;
    let terms: Vec<(&String, f64)> = form
        .terms
        .iter()
        .filter(|(_, factor)| **factor != 0.0)
        .map(|(symbol, factor)| (symbol, *factor))
        .collect();
    if terms.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(terms.len());
    for (symbol, factor) in terms {
        out.push((targets(symbol)?, factor));
    }
    if !form.constant.is_finite() || out.iter().any(|(_, f)| !f.is_finite()) {
        return None;
    }
    Some((form.constant, out))
}

/// The expression of a parse tree over the symbols `targets` names, its operations as written,
/// a symbol of a target its [`Expression::Argument`] of the position `targets` gives and a
/// symbol `known` gives a value its [`Expression::Number`]: the value of a formula which is no
/// linear form of the targets, which the engine evaluates where the host evaluated the formula
/// with its numpy code (the operations as written, the numbers as the doubles of their text).
///
/// Returns `None` for a parse tree which reads no target, which reads a symbol which is neither
/// a target nor known, the time, or an operation the engine has no [`Op`] of (the operations
/// of a formula reduction: `+ - * / ^ exp ln log10 sqrt abs`).
pub(crate) fn expression_of(
    node: &Node,
    targets: &dyn Fn(&str) -> Option<usize>,
    known: &dyn Fn(&str) -> Option<f64>,
) -> Option<Expression> {
    let expression = expression(node, targets, known)?;
    expression_reads(&expression).then_some(expression)
}

/// Whether an expression reads an argument.
fn expression_reads(expression: &Expression) -> bool {
    match expression {
        Expression::Number(_) => false,
        Expression::Argument(_) => true,
        Expression::Apply { args, .. } => args.iter().any(expression_reads),
    }
}

fn expression(
    node: &Node,
    targets: &dyn Fn(&str) -> Option<usize>,
    known: &dyn Fn(&str) -> Option<f64>,
) -> Option<Expression> {
    Some(match node {
        Node::Number { value, .. } => Expression::Number(*value),
        Node::Symbol(name) => match targets(name) {
            Some(at) => Expression::Argument(at),
            None => Expression::Number(known(name)?),
        },
        Node::Apply { op, args } => {
            let op = match (op, args.len()) {
                (Op::Plus, n) if n > 0 => Fit::Plus,
                (Op::Minus, 1 | 2) => Fit::Minus,
                (Op::Times, n) if n > 0 => Fit::Times,
                (Op::Divide, 2) => Fit::Divide,
                (Op::Power, 2) => Fit::Power,
                (Op::Exp, 1) => Fit::Exp,
                (Op::Ln, 1) => Fit::Ln,
                (Op::Abs, 1) => Fit::Abs,
                (Op::Root, 1) => Fit::Sqrt,
                (Op::Log, 2) if is_ten(&args[0]) => {
                    return Some(Expression::Apply {
                        op: Fit::Log10,
                        args: vec![expression(&args[1], targets, known)?],
                    });
                }
                _ => return None,
            };
            Expression::Apply {
                op,
                args: args
                    .iter()
                    .map(|a| expression(a, targets, known))
                    .collect::<Option<Vec<_>>>()?,
            }
        }
        _ => return None,
    })
}

/// The constant, the terms and the expression of a derived value, see [`derived_form`].
pub(crate) type DerivedForm = (f64, Vec<(usize, f64)>, Option<Expression>);

/// Whether a node is the number ten, the base of `log10`.
fn is_ten(node: &Node) -> bool {
    matches!(node, Node::Number { value, .. } if *value == 10.0)
}

/// A value before an initialization which follows the parameters of the fit: the linear form
/// of its formula ([`linear_form`]), else its expression ([`expression_of`]) with the constant
/// zero and no term; `None` for a formula which is neither, which a request would hold at a
/// number. The builder of the derived values and the gaps of the values read it alike.
pub(crate) fn derived_form(
    node: &Node,
    targets: &dyn Fn(&str) -> Option<usize>,
    known: &dyn Fn(&str) -> Option<f64>,
) -> Option<DerivedForm> {
    if let Some((constant, terms)) = linear_form(node, targets, known) {
        return Some((constant, terms, None));
    }
    let expression = expression_of(node, targets, known)?;
    Some((0.0, Vec::new(), Some(expression)))
}

/// The symbols of a parse tree, `time` among them where it reads the time.
fn symbols_of(node: &Node) -> Vec<String> {
    let mut out = Vec::new();
    collect(node, &mut out);
    out
}

fn collect(node: &Node, out: &mut Vec<String>) {
    match node {
        Node::Symbol(name) => out.push(name.clone()),
        Node::CsymbolTime => out.push(TIME.to_string()),
        Node::Apply { args, .. } => args.iter().for_each(|a| collect(a, out)),
        Node::Piecewise { pieces, otherwise } => {
            for (value, condition) in pieces {
                collect(value, out);
                collect(condition, out);
            }
            if let Some(otherwise) = otherwise {
                collect(otherwise, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The form of a formula over `x` and `y`, nothing known.
    fn form(text: &str) -> Option<(f64, Vec<(usize, f64)>)> {
        let node = sbmlsim_petab::math::parse(text).unwrap();
        let targets = |s: &str| match s {
            "x" => Some(0),
            "y" => Some(1),
            _ => None,
        };
        linear_form(&node, &targets, &|_| None)
    }

    /// A formula, the constant and the terms of its form.
    type Case<'a> = (&'a str, f64, &'a [(usize, f64)]);

    #[test]
    fn the_coefficients_are_the_ones_of_sbmlsim() {
        // `sbmlsim.simulator.formula.linear_form` of sbmlsim 0.57: the parser of PEtab reads
        // every number as a float of 53 bits, so the coefficients are the doubles of the
        // operations of the formula in its order, `x/10 + x/10 + x/10` included
        let cases: &[Case<'_>] = &[
            ("x/10 + x/10 + x/10", 0.0, &[(0, 0.300_000_000_000_000_04)]),
            ("0.1*x + 0.2*x", 0.0, &[(0, 0.300_000_000_000_000_04)]),
            ("2*x/3", 0.0, &[(0, 0.666_666_666_666_666_6)]),
            (
                "(x + 1)/3",
                0.333_333_333_333_333_3,
                &[(0, 0.333_333_333_333_333_3)],
            ),
            ("x*2.0/3 + x/3", 0.0, &[(0, 1.0)]),
            (
                "x/3 + x/3 + x/3 + 1/10 + 1/10 + 1/10",
                0.300_000_000_000_000_04,
                &[(0, 1.0)],
            ),
            ("50 * x + 5 * y", 0.0, &[(0, 50.0), (1, 5.0)]),
            ("0.5 * x + 10 * y", 0.0, &[(0, 0.5), (1, 10.0)]),
            (
                "-(x - 3)/7",
                0.428_571_428_571_428_55,
                &[(0, -0.142_857_142_857_142_85)],
            ),
            ("x + 25", 25.0, &[(0, 1.0)]),
            ("1e1*x/3", 0.0, &[(0, 3.333_333_333_333_333)]),
        ];
        for (text, constant, terms) in cases {
            let (c, t) = form(text).unwrap();
            assert_eq!(c.to_bits(), constant.to_bits(), "{text}: {c}");
            assert_eq!(t.len(), terms.len(), "{text}");
            for ((i, f), (j, g)) in t.iter().zip(terms.iter()) {
                assert_eq!((i, f.to_bits()), (j, g.to_bits()), "{text}: {f}");
            }
        }
    }

    #[test]
    fn a_formula_which_is_no_form_is_an_expression_of_its_operations() {
        let targets = |s: &str| (s == "x").then_some(0);
        let known = |s: &str| (s == "k").then_some(2.0);
        let of = |text: &str| {
            let node = sbmlsim_petab::math::parse(text).unwrap();
            derived_form(&node, &targets, &known)
        };
        // a linear form stays one
        let (c, t, e) = of("2 * x + k").unwrap();
        assert_eq!((c, t, e.is_none()), (2.0, vec![(0, 2.0)], true));
        // a product of the target, the operations as written
        let (c, t, e) = of("x * x / k").unwrap();
        assert_eq!((c, t.len()), (0.0, 0));
        let e = e.unwrap();
        let x = 0.3_f64;
        let value = match &e {
            Expression::Apply {
                op: Fit::Divide,
                args,
            } => match &args[..] {
                [
                    Expression::Apply { op: Fit::Times, .. },
                    Expression::Number(k),
                ] => x * x / k,
                _ => panic!("{e:?}"),
            },
            _ => panic!("{e:?}"),
        };
        assert_eq!(value.to_bits(), (x * x / 2.0).to_bits());
        // a symbol neither a target nor known, the time and no target at all are none
        assert!(of("x * z").is_none());
        assert!(of("x * time").is_none());
        assert!(of("k * k").is_none());
        assert!(of("sin(x)").is_none());
    }

    #[test]
    fn a_formula_of_another_degree_or_symbol_is_no_form() {
        assert!(form("x * x").is_none());
        assert!(form("x / y").is_none());
        assert!(form("x + z").is_none());
        assert!(form("3").is_none());
        assert!(form("exp(x)").is_none());
    }
}
