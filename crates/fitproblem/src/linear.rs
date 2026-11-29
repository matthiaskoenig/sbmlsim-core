//! The linear form of a formula, `constant + Σ factor * symbol`, sbmlsim's
//! `simulator.formula.linear_form`: the one place which tells a formula the engine evaluates
//! from its state (a form of a change, a derived value of a condition) from any other.
//!
//! The form is read off the parse tree of the math of PEtab: a sum or a difference of forms, a
//! product of a form and a number, a quotient of a form by a number, a negation, a number and
//! a symbol. Python reads the coefficients with sympy, whose arithmetic of floats of 53 bits
//! rounds as the doubles do for the formulas of a fit (`50 * ke + 5 * ka`, `0.5 * Aurine`,
//! `PODOSE + 25`); a formula of a higher degree, of a function or of a symbol which is neither
//! a target nor known is no form.

use std::collections::BTreeMap;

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

    fn divided(mut self, by: f64) -> Affine {
        self.constant /= by;
        for factor in self.terms.values_mut() {
            *factor /= by;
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
                let by = affine(right, known)?.as_number()?;
                Some(affine(left, known)?.divided(by))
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
