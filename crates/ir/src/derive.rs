//! The Jacobian of the right hand side with respect to the states.
//!
//! [`jacobian`] gives the conservative sparsity pattern of `J[i][j] = d rate_i / d y_j` and
//! either the analytic entries ([`JacobianIr::Analytic`]) or, for a model of which a rate
//! depends on a state through an operator without a derivative, the coloring of the columns of
//! the pattern for a sparse difference quotient ([`JacobianIr::ColoredDifference`]) with the
//! reason. Events and the changes of a simulation are not differentiated: the engine
//! reinitializes CVODE after them.
//!
//! # The pattern
//!
//! A state `y_j` can influence the rate of `y_i` where the rate reads `y_j`, or reads the target
//! of an assignment rule which reads `y_j`, directly or through other rules (anywhere in the
//! math, also in a condition of a `piecewise` or in the argument of `floor`, so the pattern holds
//! every entry a difference quotient can see). The pattern is in CSC order, the rows of a
//! column ascending, as the sparse solver takes it; a matrix of `n` states with every entry has `n * n`
//! entries, a sparse model only its own.
//!
//! # The assignment rules
//!
//! The rules are differentiated rule by rule, in their order of dependency (the chain rule over
//! the rules, not the rules inlined into the rates): the derivative of the target of a rule `r`
//! with respect to `y_j`, for every `y_j` the pattern of the rule holds, is an expression of the
//! rule's math and of the derivatives of the rules it reads. Such a derivative which is a number
//! or a symbol is used where it is read; every other one is an entry of
//! [`JacobianIr::Analytic::derivatives`], which later derivatives and the entries read as
//! [`Symbol::Derivative`] of its index, so a rule read by many rates is differentiated once.
//! Only the rules a rate reads, directly or through other rules, are differentiated.
//!
//! # The derivatives of the operators
//!
//! `u'` is the derivative of the argument `u` (of `a`, `b`, ...); a term whose derivative is
//! structurally zero (it reads no state, directly or through a rule) is left out, and a factor
//! which is the number `1` is left out of a product (`1 * x` is `x` for every double), nothing
//! else is simplified or folded but `c - 1` of a number `c`, whose double is the one the
//! operation gives. The math is the one `sbmlsim-codegen` emits for every operator (its
//! `math.rs`):
//!
//! | operator | derivative |
//! |---|---|
//! | `a + b + ...` | `a' + b' + ...` |
//! | `-u`, `a - b` | `-u'`, `a' - b'` |
//! | `a * b * c` | `a' * b * c + a * b' * c + a * b * c'` |
//! | `a / b` | `a' / b - (a * b') / (b * b)` |
//! | `pow(a, b)` | `b * pow(a, b - 1) * a' + pow(a, b) * ln(a) * b'` (without the second term where `b` reads no state, so `x^c` at `x = 0` is no NaN) |
//! | `root(n, x)`, `root(x)` | the derivative of `pow(x, 1 / n)`, `pow(x, 0.5)` (the code of the value) |
//! | `abs(u)` | `-u'` where `u < 0`, else `u'` (also at `u = 0`) |
//! | `exp(u)` | `exp(u) * u'` |
//! | `ln(u)` | `u' / u` |
//! | `log(b, x)`, `log(x)` | the derivative of `ln(x) / ln(b)`, `ln(x) / ln(10)` (the code of the value) |
//! | `floor`, `ceiling`, `quotient` | 0 (between the jumps) |
//! | `rem(a, b)` | `a' - ((a - rem(a, b)) / b) * b'`, the derivative of `a - b * trunc(a / b)` between the jumps |
//! | `factorial(u)` | none: a model where `u` reads a state has no analytic Jacobian |
//! | `sin`, `cos`, `tan` | `cos(u) * u'`, `-(sin(u) * u')`, `u' / (cos(u) * cos(u))` |
//! | `sec`, `csc`, `cot` | `(sin(u) * u') / (cos(u) * cos(u))`, `-((cos(u) * u') / (sin(u) * sin(u)))`, `-(u' / (sin(u) * sin(u)))` |
//! | `sinh`, `cosh`, `tanh` | `cosh(u) * u'`, `sinh(u) * u'`, `u' / (cosh(u) * cosh(u))` |
//! | `sech`, `csch`, `coth` | `-((sinh(u) * u') / (cosh(u) * cosh(u)))`, `-((cosh(u) * u') / (sinh(u) * sinh(u)))`, `-(u' / (sinh(u) * sinh(u)))` |
//! | `arcsin`, `arccos` | `u' / sqrt(1 - u * u)`, `-(u' / sqrt(1 - u * u))` |
//! | `arctan`, `arccot` | `u' / (1 + u * u)`, `-(u' / (1 + u * u))` |
//! | `arcsec`, `arccsc` | `u' / (abs(u) * sqrt(u * u - 1))`, `-(u' / (abs(u) * sqrt(u * u - 1)))` |
//! | `arcsinh`, `arccosh` | `u' / sqrt(u * u + 1)`, `u' / (sqrt(u - 1) * sqrt(u + 1))` |
//! | `arctanh`, `arccoth` | `u' / (1 - u * u)` (both) |
//! | `arcsech`, `arccsch` | `-(u' / (u * sqrt(1 - u * u)))`, `-(u' / (abs(u) * sqrt(1 + u * u)))` |
//! | `max(a, b)`, `min(a, b)` | `a'` where `a > b` (`a < b`), else `b'`: the derivative of the argument the value takes, on a tie the later one; a left fold over more arguments |
//! | `piecewise` | the piecewise of the derivatives of the values with the same conditions (not differentiated), without `otherwise` none (the value is NaN there) |
//! | relations, `and`, `or`, `xor`, `not`, `implies`, numbers, `time` | 0 |
//!
//! `sqrt(x)` is `root(x)`, so `pow(x, 0.5)` as the value. The relations of the conditions are the
//! unordered ones of the emitted code, so at a NaN the derivative of `abs` and of `max` may take
//! the other branch than the value; the value is NaN there.
//!
//! The crate does no file system or OS access.

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap};

use sbmlsim_abi::{ParameterPattern, SparsityPattern};

use crate::{Expr, Model, Op, Symbol, index};

/// The Jacobian of a model.
#[derive(Debug, Clone, PartialEq)]
pub enum JacobianIr {
    /// The analytic Jacobian.
    Analytic {
        /// The conservative pattern, in CSC order.
        pattern: SparsityPattern,
        /// The derivatives of the assignment rules the entries read, in this order, the
        /// derivative of index `k` as [`Symbol::Derivative`]`(k)`; one may read those before it.
        derivatives: Vec<Expr>,
        /// The entries in the CSC order of the pattern, over the states, the parameters (the
        /// targets of the assignment rules as their values), the time and the derivatives.
        entries: Vec<Expr>,
    },
    /// A difference quotient over the colors of the columns of the pattern.
    ColoredDifference {
        /// The conservative pattern, in CSC order.
        pattern: SparsityPattern,
        /// The color of every column ([`SparsityPattern::greedy_colors`]).
        colors: Vec<u32>,
        /// Why the model has no analytic Jacobian, naming the operator and the element.
        reason: String,
    },
}

impl JacobianIr {
    /// The pattern.
    pub fn pattern(&self) -> &SparsityPattern {
        match self {
            JacobianIr::Analytic { pattern, .. } => pattern,
            JacobianIr::ColoredDifference { pattern, .. } => pattern,
        }
    }

    /// The difference quotient over the pattern of this Jacobian, with the reason.
    pub fn into_difference(self, reason: impl Into<String>) -> JacobianIr {
        match self {
            JacobianIr::Analytic { pattern, .. } => JacobianIr::ColoredDifference {
                colors: pattern.greedy_colors(),
                pattern,
                reason: reason.into(),
            },
            difference => difference,
        }
    }
}

/// The Jacobian of the right hand side of a model with respect to its states.
pub fn jacobian(model: &Model) -> JacobianIr {
    JacobianAnalysis::new(model).jacobian()
}

/// The conservative pattern of the Jacobian of a model.
pub fn pattern(model: &Model) -> SparsityPattern {
    JacobianAnalysis::new(model).pattern()
}

/// The Jacobian of the right hand side of a model in its parameters, `d rate_i / d p_j`.
///
/// `model_jac_p` of the contract evaluates one column of it, the derivatives of the rates in
/// one parameter, which the forward sensitivities of the engine need as `df/dp`. A model whose
/// rate depends on a parameter through an operator without a derivative has none at all (the
/// engine falls back to a difference quotient of the right hand side), so this is a `Result`
/// of the whole matrix and not a fallback per column.
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterJacobianIr {
    /// The pattern of the matrix: one column per parameter of the model.
    pub pattern: ParameterPattern,
    /// One entry per column of the pattern, in its order.
    pub columns: Vec<ParameterColumn>,
}

/// The column of one parameter of a [`ParameterJacobianIr`].
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterColumn {
    /// The derivatives of the assignment rules the entries of this column read, in this order,
    /// the derivative of index `k` as [`Symbol::Derivative`]`(k)`; one may read those before
    /// it. The indices are the ones of this column alone, which is a function of its own.
    pub derivatives: Vec<Expr>,
    /// The entries of the column, in the order of the rows of the pattern.
    pub entries: Vec<Expr>,
}

/// The Jacobian of the right hand side of a model in its parameters, or why it has none.
pub fn parameter_jacobian(model: &Model) -> Result<ParameterJacobianIr, String> {
    JacobianAnalysis::new(model).parameter_jacobian()
}

fn parameter_jacobian_of(rules: &JacobianAnalysis<'_>) -> Result<ParameterJacobianIr, String> {
    let model = rules.model;
    let param_deps = rules.dependencies(params_read);
    let n_params = model.parameters.len();
    // the pattern: the rows of the column of a parameter are the rates which depend on it
    let mut columns: Vec<Vec<u32>> = vec![Vec::new(); n_params];
    for (i, rate) in model.rates.iter().enumerate() {
        for j in params_read(rate, &rules.position, &param_deps) {
            columns[j as usize].push(index(i));
        }
    }
    let mut col_ptr = Vec::with_capacity(n_params + 1);
    col_ptr.push(0u32);
    let mut row_idx = Vec::new();
    for rows in &columns {
        row_idx.extend(rows.iter().copied());
        col_ptr.push(index(row_idx.len()));
    }
    let pattern = ParameterPattern {
        rows: index(model.states.len()),
        col_ptr,
        row_idx,
    };

    // Per parameter, visit only its dependent rules in their original dependency order.
    let needed = rules.needed();
    let mut rule_columns = vec![Vec::new(); n_params];
    for (r, deps) in param_deps.into_iter().enumerate() {
        if needed[r] {
            for j in deps {
                if !columns[j as usize].is_empty() {
                    rule_columns[j as usize].push(r);
                }
            }
        }
    }

    let budget = DerivativeBudget {
        remaining: std::cell::Cell::new(MAX_DERIVATIVE_NODES),
        entry: std::cell::Cell::new(MAX_DERIVATIVE_ENTRY_NODES),
    };
    let mut out = Vec::with_capacity(n_params);
    for (j, rows) in columns.iter().enumerate() {
        let parameter = index(j);
        // the derivative of the target of every rule the rates read, in the order of the
        // rules, which is their order of dependency
        let mut known: HashMap<usize, Expr> = HashMap::new();
        let mut derivatives: Vec<Expr> = Vec::new();
        for &r in &rule_columns[j] {
            let a = &model.assignment_rules[r];
            let wrt = |s: Symbol| param_derivative(s, parameter, rules, &known);
            budget.entry.set(MAX_DERIVATIVE_ENTRY_NODES);
            let d = derivative_bounded(&a.expr, &wrt, Some(&budget)).map_err(|error| {
                error.reason(&format!(
                    "the assignment rule of {}",
                    model.entity(a.target).id
                ))
            })?;
            let Some(d) = d else { continue };
            let d = match d {
                Expr::Number(_) | Expr::Symbol(_) => d,
                _ => {
                    derivatives.push(d);
                    Expr::Symbol(Symbol::Derivative(index(derivatives.len() - 1)))
                }
            };
            known.insert(r, d);
        }
        let mut entries = Vec::with_capacity(rows.len());
        for &i in rows {
            let wrt = |s: Symbol| param_derivative(s, parameter, rules, &known);
            budget.entry.set(MAX_DERIVATIVE_ENTRY_NODES);
            let d = derivative_bounded(&model.rates[i as usize], &wrt, Some(&budget)).map_err(
                |error| error.reason(&format!("the rate of {}", model.states[i as usize].id)),
            )?;
            entries.push(d.unwrap_or(Expr::Number(0.0)));
        }
        out.push(ParameterColumn {
            derivatives,
            entries,
        });
    }
    Ok(ParameterJacobianIr {
        pattern,
        columns: out,
    })
}

/// The derivative of a symbol in the parameter `j`: the parameter itself, the chain of an
/// assignment rule, and nothing for a state (`df/dp` is the derivative at a fixed state, the
/// sensitivity vector carries `dy/dp`) or for the time.
fn param_derivative(
    s: Symbol,
    j: u32,
    rules: &JacobianAnalysis<'_>,
    known: &HashMap<usize, Expr>,
) -> Option<Expr> {
    match s {
        Symbol::Param(k) => match rules.position.get(&s) {
            Some(&r) => known.get(&r).cloned(),
            None if k == j => Some(Expr::Number(1.0)),
            None => None,
        },
        _ => None,
    }
}

/// Dependency information shared by the state and parameter Jacobians of one model.
pub struct JacobianAnalysis<'a> {
    model: &'a Model,
    position: HashMap<Symbol, usize>,
    needed: OnceCell<Vec<bool>>,
}

impl<'a> JacobianAnalysis<'a> {
    /// Index the assignment rules by their targets.
    pub fn new(model: &'a Model) -> Self {
        Self {
            model,
            position: model
                .assignment_rules
                .iter()
                .enumerate()
                .map(|(r, a)| (a.target, r))
                .collect(),
            needed: OnceCell::new(),
        }
    }

    /// The conservative pattern of the state Jacobian.
    pub fn pattern(&self) -> SparsityPattern {
        pattern_of(self.model, self, &self.dependencies(states_read))
    }

    /// The Jacobian with respect to the states.
    pub fn jacobian(&self) -> JacobianIr {
        let deps = self.dependencies(states_read);
        let pattern = pattern_of(self.model, self, &deps);
        match analytic(self.model, self, &deps, &pattern) {
            Ok((derivatives, entries)) => JacobianIr::Analytic {
                pattern,
                derivatives,
                entries,
            },
            Err(reason) => JacobianIr::ColoredDifference {
                colors: pattern.greedy_colors(),
                pattern,
                reason,
            },
        }
    }

    /// The Jacobian with respect to the parameters.
    pub fn parameter_jacobian(&self) -> Result<ParameterJacobianIr, String> {
        parameter_jacobian_of(self)
    }

    fn dependencies(
        &self,
        read: impl Fn(&Expr, &HashMap<Symbol, usize>, &[Vec<u32>]) -> Vec<u32>,
    ) -> Vec<Vec<u32>> {
        let mut deps = Vec::with_capacity(self.model.assignment_rules.len());
        for a in &self.model.assignment_rules {
            deps.push(read(&a.expr, &self.position, &deps));
        }
        deps
    }

    // A rate's direct and transitive reads in the topologically ordered assignment rules.
    fn needed(&self) -> &[bool] {
        self.needed.get_or_init(|| {
            let mut needed = vec![false; self.model.assignment_rules.len()];
            let mark = |e: &Expr, needed: &mut [bool]| {
                e.visit_symbols(&mut |s| {
                    if let Some(&r) = self.position.get(&s) {
                        needed[r] = true;
                    }
                })
            };
            for rate in &self.model.rates {
                mark(rate, &mut needed);
            }
            for r in (0..self.model.assignment_rules.len()).rev() {
                if needed[r] {
                    mark(&self.model.assignment_rules[r].expr, &mut needed);
                }
            }

            needed
        })
    }
}

/// The states an expression depends on, directly or through the rules before, ascending.
fn states_read(e: &Expr, position: &HashMap<Symbol, usize>, deps: &[Vec<u32>]) -> Vec<u32> {
    let mut out = BTreeSet::new();
    e.visit_symbols(&mut |s| match s {
        Symbol::State(j) => {
            out.insert(j);
        }
        Symbol::Param(_) => {
            if let Some(d) = position.get(&s).and_then(|&r| deps.get(r)) {
                out.extend(d.iter().copied());
            }
        }
        Symbol::Time | Symbol::Derivative(_) => {}
        Symbol::Common(_) | Symbol::Constant(_) => {
            unreachable!("the symbols of the optimizer are only in its programs")
        }
    });
    out.into_iter().collect()
}

/// The parameters an expression depends on, directly or through the rules before, ascending.
///
/// The target of an assignment rule is no parameter of the Jacobian: its value is recomputed at
/// every step, so what its rule reads is what the expression depends on.
fn params_read(e: &Expr, position: &HashMap<Symbol, usize>, deps: &[Vec<u32>]) -> Vec<u32> {
    let mut out = BTreeSet::new();
    e.visit_symbols(&mut |s| match s {
        Symbol::Param(j) => match position.get(&s) {
            Some(&r) => {
                if let Some(d) = deps.get(r) {
                    out.extend(d.iter().copied());
                }
            }
            None => {
                out.insert(j);
            }
        },
        Symbol::State(_) | Symbol::Time | Symbol::Derivative(_) => {}
        Symbol::Common(_) | Symbol::Constant(_) => {
            unreachable!("the symbols of the optimizer are only in its programs")
        }
    });
    out.into_iter().collect()
}

/// The conservative pattern: the rows of a column are the rates which depend on its state.
fn pattern_of(model: &Model, rules: &JacobianAnalysis<'_>, deps: &[Vec<u32>]) -> SparsityPattern {
    let n = model.states.len();
    let mut columns: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (i, rate) in model.rates.iter().enumerate() {
        for j in states_read(rate, &rules.position, deps) {
            // the rates in ascending order: every column gets its rows ascending
            columns[j as usize].push(index(i));
        }
    }
    let mut col_ptr = Vec::with_capacity(n + 1);
    col_ptr.push(0u32);
    let mut row_idx = Vec::new();
    for rows in columns {
        row_idx.extend(rows);
        col_ptr.push(index(row_idx.len()));
    }
    SparsityPattern {
        n: index(n),
        col_ptr,
        row_idx,
    }
}

/// Total visited, copied and generated expression nodes allowed for an analytic Jacobian.
const MAX_DERIVATIVE_NODES: usize = 10_000_000;
const MAX_DERIVATIVE_ENTRY_NODES: usize = 100_000;

struct DerivativeBudget {
    remaining: std::cell::Cell<usize>,
    entry: std::cell::Cell<usize>,
}
impl DerivativeBudget {
    fn charge(&self, nodes: usize) -> Result<(), DeriveError> {
        let remaining = self
            .remaining
            .get()
            .checked_sub(nodes)
            .ok_or(DeriveError::Limit)?;
        let entry = self
            .entry
            .get()
            .checked_sub(nodes)
            .ok_or(DeriveError::Limit)?;
        self.remaining.set(remaining);
        self.entry.set(entry);
        Ok(())
    }
}

#[derive(Debug)]
enum DeriveError {
    Operator(Op),
    Limit,
}
impl From<Op> for DeriveError {
    fn from(op: Op) -> Self {
        Self::Operator(op)
    }
}
impl DeriveError {
    fn reason(self, element: &str) -> String {
        match self {
            Self::Operator(op) => no_derivative(op, element),
            Self::Limit => format!(
                "analytic derivative construction exceeds its node/depth budget ({MAX_DERIVATIVE_ENTRY_NODES} nodes per entry, {MAX_DERIVATIVE_NODES} total, {element})"
            ),
        }
    }
}

fn charge_expression<'e>(
    e: &'e Expr,
    budget: Option<&DerivativeBudget>,
) -> Result<(), DeriveError> {
    let Some(budget) = budget else {
        return Ok(());
    };
    budget.charge(1)?;
    // Charge siblings in a batch. Only children with children of their own need a visit,
    // so leaves and flat expressions require no traversal stack allocation.
    let mut pending = Vec::new();
    let mut next = Some((e, 1));
    while let Some((e, depth)) = next {
        let children = |count: usize| {
            if count > 0 && depth >= crate::expr::MAX_EXPR_DEPTH {
                return Err(DeriveError::Limit);
            }
            budget.charge(count)
        };
        let mut descend = |child: &'e Expr| {
            if matches!(child, Expr::Apply { .. } | Expr::Piecewise { .. }) {
                pending.push((child, depth + 1));
            }
        };
        match e {
            Expr::Apply { args, .. } => {
                children(args.len())?;
                args.iter().for_each(&mut descend);
            }
            Expr::Piecewise { pieces, otherwise } => {
                children(2 * pieces.len() + usize::from(otherwise.is_some()))?;
                for (value, condition) in pieces {
                    descend(value);
                    descend(condition);
                }
                if let Some(otherwise) = otherwise {
                    descend(otherwise);
                }
            }
            _ => {}
        }
        next = pending.pop();
    }
    Ok(())
}

/// The derivatives of the rules and the entries of the analytic Jacobian, or why there is none.
fn analytic(
    model: &Model,
    rules: &JacobianAnalysis<'_>,
    deps: &[Vec<u32>],
    pattern: &SparsityPattern,
) -> Result<(Vec<Expr>, Vec<Expr>), String> {
    let budget = DerivativeBudget {
        remaining: std::cell::Cell::new(MAX_DERIVATIVE_NODES),
        entry: std::cell::Cell::new(MAX_DERIVATIVE_ENTRY_NODES),
    };
    let needed = rules.needed();

    // the derivative of the target of rule `r` with respect to `y_j`, where it is not zero
    let mut known: HashMap<(usize, u32), Expr> = HashMap::new();
    let mut derivatives: Vec<Expr> = Vec::new();
    for (r, a) in model.assignment_rules.iter().enumerate() {
        if !needed[r] {
            continue;
        }
        for &j in &deps[r] {
            let wrt = |s: Symbol| symbol_derivative(s, j, rules, &known);
            budget.entry.set(MAX_DERIVATIVE_ENTRY_NODES);
            let d = derivative_bounded(&a.expr, &wrt, Some(&budget)).map_err(|error| {
                error.reason(&format!(
                    "the assignment rule of {}",
                    model.entity(a.target).id
                ))
            })?;
            let Some(d) = d else { continue };
            let d = match d {
                Expr::Number(_) | Expr::Symbol(_) => d,
                _ => {
                    derivatives.push(d);
                    Expr::Symbol(Symbol::Derivative(index(derivatives.len() - 1)))
                }
            };
            known.insert((r, j), d);
        }
    }

    let n = model.states.len();
    let mut entries = Vec::with_capacity(pattern.nnz());
    for j in 0..n {
        let state = index(j);
        for &i in pattern.rows(j) {
            let wrt = |s: Symbol| symbol_derivative(s, state, rules, &known);
            budget.entry.set(MAX_DERIVATIVE_ENTRY_NODES);
            let d = derivative_bounded(&model.rates[i as usize], &wrt, Some(&budget)).map_err(
                |error| error.reason(&format!("the rate of {}", model.states[i as usize].id)),
            )?;
            entries.push(d.unwrap_or(Expr::Number(0.0)));
        }
    }
    Ok((derivatives, entries))
}

/// The derivative of a symbol with respect to `y_j`: 1 for `y_j`, the derivative of a rule for
/// its target, else none (zero).
fn symbol_derivative(
    s: Symbol,
    j: u32,
    rules: &JacobianAnalysis<'_>,
    known: &HashMap<(usize, u32), Expr>,
) -> Option<Expr> {
    match s {
        Symbol::State(k) if k == j => Some(Expr::Number(1.0)),
        Symbol::Param(_) => rules
            .position
            .get(&s)
            .and_then(|&r| known.get(&(r, j)))
            .cloned(),
        _ => None,
    }
}

/// The reason of a model without an analytic Jacobian.
fn no_derivative(op: Op, element: &str) -> String {
    format!(
        "{} has no derivative ({element})",
        format!("{op:?}").to_lowercase()
    )
}

/// `a * b`, without a factor which is the number 1.
fn times(a: Expr, b: Expr) -> Expr {
    match (a, b) {
        (Expr::Number(1.0), b) => b,
        (a, Expr::Number(1.0)) => a,
        (a, b) => Expr::apply(Op::Times, vec![a, b]),
    }
}

/// The density of the standard normal distribution at `x`, `exp(-x^2 / 2) / sqrt(2 pi)`.
fn normal_density(x: &Expr) -> Expr {
    times(
        num(0.398_942_280_401_432_7),
        call(Op::Exp, &times(num(-0.5), square(x))),
    )
}

/// `a * a`.
fn square(a: &Expr) -> Expr {
    Expr::apply(Op::Times, vec![a.clone(), a.clone()])
}

fn div(a: Expr, b: Expr) -> Expr {
    Expr::apply(Op::Divide, vec![a, b])
}

fn neg(a: Expr) -> Expr {
    Expr::apply(Op::Minus, vec![a])
}

fn minus(a: Expr, b: Expr) -> Expr {
    Expr::apply(Op::Minus, vec![a, b])
}

fn plus(a: Expr, b: Expr) -> Expr {
    Expr::apply(Op::Plus, vec![a, b])
}

fn call(op: Op, u: &Expr) -> Expr {
    Expr::apply(op, vec![u.clone()])
}

fn num(x: f64) -> Expr {
    Expr::Number(x)
}

/// `sqrt(x)` as the code of the value computes it, `root(x)`.
fn sqrt(x: Expr) -> Expr {
    Expr::apply(Op::Root, vec![x])
}

/// The derivatives of the right hand side of a model in the time, which a Rosenbrock method of
/// a model whose rates depend on the time adds to its stages ([`time_derivatives`]).
#[derive(Debug, Clone, PartialEq)]
pub struct TimeDerivatives {
    /// The derivatives of the assignment rules which depend on the time, by the index of the
    /// rule in their order, each reading the derivatives before it as `Symbol::Derivative`
    /// of the index of its rule (and the targets of the rules themselves).
    pub rules: Vec<(u32, Expr)>,
    /// The derivative of every rate, `None` where it is zero.
    pub rates: Vec<Option<Expr>>,
}

/// The derivatives of the rates of `model` in the time, through the assignment rules which
/// depend on it; `None` where every rate is independent of the time. The error is an operator
/// without a derivative.
pub fn time_derivatives(model: &Model) -> Result<Option<TimeDerivatives>, Op> {
    let derivative_of = |s: Symbol, known: &HashMap<Symbol, u32>| match s {
        Symbol::Time => Some(Expr::Number(1.0)),
        _ => known.get(&s).map(|j| Expr::Symbol(Symbol::Derivative(*j))),
    };
    let mut known: HashMap<Symbol, u32> = HashMap::new();
    let mut rules = Vec::new();
    for (j, a) in model.assignment_rules.iter().enumerate() {
        let wrt = |s: Symbol| derivative_of(s, &known);
        if let Some(d) = derivative(&a.expr, &wrt)? {
            rules.push((index(j), d));
            known.insert(a.target, index(j));
        }
    }
    let wrt = |s: Symbol| derivative_of(s, &known);
    let rates: Vec<Option<Expr>> = model
        .rates
        .iter()
        .map(|r| derivative(r, &wrt))
        .collect::<Result<_, _>>()?;
    if rates.iter().all(Option::is_none) {
        return Ok(None);
    }
    Ok(Some(TimeDerivatives { rules, rates }))
}

/// The derivative of `e`, `None` where it is structurally zero; `wrt` gives the derivative of a
/// symbol. The error is the operator without a derivative.
pub fn derivative(e: &Expr, wrt: &dyn Fn(Symbol) -> Option<Expr>) -> Result<Option<Expr>, Op> {
    derivative_bounded(e, wrt, None).map_err(|error| match error {
        DeriveError::Operator(op) => op,
        DeriveError::Limit => unreachable!("unbounded derivatives have no construction limits"),
    })
}

fn derivative_bounded(
    e: &Expr,
    wrt: &dyn Fn(Symbol) -> Option<Expr>,
    budget: Option<&DerivativeBudget>,
) -> Result<Option<Expr>, DeriveError> {
    if let Some(budget) = budget {
        budget.charge(1)?;
    }
    let d = |e: &Expr| derivative_bounded(e, wrt, budget);
    let result = match e {
        Expr::Number(_) | Expr::Bool(_) => None,
        Expr::Symbol(s) => wrt(*s),
        Expr::Piecewise { pieces, otherwise } => {
            let values: Vec<Option<Expr>> =
                pieces.iter().map(|(v, _)| d(v)).collect::<Result<_, _>>()?;
            let other = otherwise.as_deref().map(d).transpose()?;
            if values.iter().all(Option::is_none) && other.as_ref().is_none_or(Option::is_none) {
                None
            } else {
                Some(Expr::Piecewise {
                    pieces: values
                        .into_iter()
                        .zip(pieces)
                        .map(|(dv, (_, c))| (dv.unwrap_or(num(0.0)), c.clone()))
                        .collect(),
                    otherwise: other.map(|o| Box::new(o.unwrap_or(num(0.0)))),
                })
            }
        }
        Expr::Apply { op, args } => apply(*op, args, e, wrt, budget)?,
    };
    if let Some(e) = &result {
        charge_expression(e, budget)?;
    }
    Ok(result)
}

/// The derivative of an operator applied to its arguments, `e` the application.
fn apply(
    op: Op,
    args: &[Expr],
    e: &Expr,
    wrt: &dyn Fn(Symbol) -> Option<Expr>,
    budget: Option<&DerivativeBudget>,
) -> Result<Option<Expr>, DeriveError> {
    let d = |e: &Expr| derivative_bounded(e, wrt, budget);
    // a function of one argument: f'(u) * u', none where u' is none
    let chain = |f: &dyn Fn(&Expr, Expr) -> Expr| -> Result<Option<Expr>, DeriveError> {
        let u = &args[0];
        Ok(d(u)?.map(|du| f(u, du)))
    };
    Ok(match op {
        Op::Delay | Op::HistoryQuery => return Err(op.into()),
        Op::Plus => {
            let mut terms = Vec::new();
            for a in args {
                if let Some(term) = d(a)? {
                    terms.push(term);
                }
            }
            match terms.len() {
                0 => None,
                1 => terms.into_iter().next(),
                _ => Some(Expr::apply(Op::Plus, terms)),
            }
        }
        Op::Minus if args.len() == 1 => d(&args[0])?.map(neg),
        Op::Minus => match (d(&args[0])?, d(&args[1])?) {
            (None, None) => None,
            (Some(da), None) => Some(da),
            (None, Some(db)) => Some(neg(db)),
            (Some(da), Some(db)) => Some(minus(da, db)),
        },
        Op::Times => {
            let mut terms = Vec::new();
            for (k, a) in args.iter().enumerate() {
                let Some(da) = d(a)? else { continue };
                let mut factors: Vec<Expr> = Vec::with_capacity(args.len());
                for b in &args[..k] {
                    charge_expression(b, budget)?;
                    factors.push(b.clone());
                }
                if !matches!(da, Expr::Number(x) if x == 1.0) {
                    // Preserve the construction budget even though the derivative can be moved.
                    charge_expression(&da, budget)?;
                    factors.push(da);
                }
                for b in &args[k + 1..] {
                    charge_expression(b, budget)?;
                    factors.push(b.clone());
                }
                terms.push(match factors.len() {
                    0 => num(1.0),
                    1 => factors.pop().expect("one factor"),
                    _ => Expr::apply(Op::Times, factors),
                });
            }
            match terms.len() {
                0 => None,
                1 => terms.pop(),
                _ => Some(Expr::apply(Op::Plus, terms)),
            }
        }
        Op::Divide => {
            let (a, b) = (&args[0], &args[1]);
            let second = |db: Expr| div(times(a.clone(), db), square(b));
            match (d(a)?, d(b)?) {
                (None, None) => None,
                (Some(da), None) => Some(div(da, b.clone())),
                (None, Some(db)) => Some(neg(second(db))),
                (Some(da), Some(db)) => Some(minus(div(da, b.clone()), second(db))),
            }
        }
        Op::Power => {
            let (a, b) = (&args[0], &args[1]);
            let first = |da: Expr| {
                let exponent = match b {
                    Expr::Number(c) => num(c - 1.0),
                    _ => minus(b.clone(), num(1.0)),
                };
                times(
                    times(b.clone(), Expr::apply(Op::Power, vec![a.clone(), exponent])),
                    da,
                )
            };
            let second = |db: Expr| times(times(e.clone(), call(Op::Ln, a)), db);
            match (d(a)?, d(b)?) {
                (None, None) => None,
                (Some(da), None) => Some(first(da)),
                (None, Some(db)) => Some(second(db)),
                (Some(da), Some(db)) => Some(plus(first(da), second(db))),
            }
        }
        Op::Root => {
            let power = match args {
                [x] => Expr::apply(Op::Power, vec![x.clone(), num(0.5)]),
                [n, x] => Expr::apply(Op::Power, vec![x.clone(), div(num(1.0), n.clone())]),
                _ => unreachable!("root has one or two arguments"),
            };
            derivative_bounded(&power, wrt, budget)?
        }
        Op::Log => {
            let (base, x) = match args {
                [x] => (num(10.0), x),
                [b, x] => (b.clone(), x),
                _ => unreachable!("log has one or two arguments"),
            };
            let quotient = div(call(Op::Ln, x), call(Op::Ln, &base));
            derivative_bounded(&quotient, wrt, budget)?
        }
        Op::Abs => chain(&|u, du| Expr::Piecewise {
            pieces: vec![(
                neg(du.clone()),
                Expr::apply(Op::Lt, vec![u.clone(), num(0.0)]),
            )],
            otherwise: Some(Box::new(du)),
        })?,
        Op::Exp => chain(&|_, du| times(e.clone(), du))?,
        Op::Ln => chain(&|u, du| div(du, u.clone()))?,
        Op::Floor | Op::Ceiling | Op::Quotient => None,
        Op::Rem => {
            let (a, b) = (&args[0], &args[1]);
            let second = |db: Expr| {
                let truncated = div(minus(a.clone(), e.clone()), b.clone());
                times(truncated, db)
            };
            match (d(a)?, d(b)?) {
                (None, None) => None,
                (Some(da), None) => Some(da),
                (None, Some(db)) => Some(neg(second(db))),
                (Some(da), Some(db)) => Some(minus(da, second(db))),
            }
        }
        Op::Log1p => chain(&|u, du| div(du, plus(num(1.0), u.clone())))?,
        Op::Expm1 => chain(&|u, du| times(call(Op::Exp, u), du))?,
        // the density of the standard normal distribution, and its inverse for the quantile
        Op::NormalCdf => chain(&|u, du| times(normal_density(u), du))?,
        Op::NormalPpf => chain(&|_, du| div(du, normal_density(e)))?,
        // a function of the draws of distrib is differentiated in none of its arguments
        Op::Special(_) => {
            for a in args {
                if d(a)?.is_some() {
                    return Err(op.into());
                }
            }
            None
        }
        Op::Factorial => match d(&args[0])? {
            None => None,
            Some(_) => return Err(Op::Factorial.into()),
        },
        Op::Sin => chain(&|u, du| times(call(Op::Cos, u), du))?,
        Op::Cos => chain(&|u, du| neg(times(call(Op::Sin, u), du)))?,
        Op::Tan => chain(&|u, du| div(du, square(&call(Op::Cos, u))))?,
        Op::Sec => chain(&|u, du| div(times(call(Op::Sin, u), du), square(&call(Op::Cos, u))))?,
        Op::Csc => {
            chain(&|u, du| neg(div(times(call(Op::Cos, u), du), square(&call(Op::Sin, u)))))?
        }
        Op::Cot => chain(&|u, du| neg(div(du, square(&call(Op::Sin, u)))))?,
        Op::Sinh => chain(&|u, du| times(call(Op::Cosh, u), du))?,
        Op::Cosh => chain(&|u, du| times(call(Op::Sinh, u), du))?,
        Op::Tanh => chain(&|u, du| div(du, square(&call(Op::Cosh, u))))?,
        Op::Sech => chain(&|u, du| {
            neg(div(
                times(call(Op::Sinh, u), du),
                square(&call(Op::Cosh, u)),
            ))
        })?,
        Op::Csch => chain(&|u, du| {
            neg(div(
                times(call(Op::Cosh, u), du),
                square(&call(Op::Sinh, u)),
            ))
        })?,
        Op::Coth => chain(&|u, du| neg(div(du, square(&call(Op::Sinh, u)))))?,
        Op::Arcsin => chain(&|u, du| div(du, sqrt(minus(num(1.0), square(u)))))?,
        Op::Arccos => chain(&|u, du| neg(div(du, sqrt(minus(num(1.0), square(u))))))?,
        Op::Arctan => chain(&|u, du| div(du, plus(num(1.0), square(u))))?,
        Op::Arccot => chain(&|u, du| neg(div(du, plus(num(1.0), square(u)))))?,
        Op::Arcsec => chain(&|u, du| {
            div(
                du,
                times(call(Op::Abs, u), sqrt(minus(square(u), num(1.0)))),
            )
        })?,
        Op::Arccsc => chain(&|u, du| {
            neg(div(
                du,
                times(call(Op::Abs, u), sqrt(minus(square(u), num(1.0)))),
            ))
        })?,
        Op::Arcsinh => chain(&|u, du| div(du, sqrt(plus(square(u), num(1.0)))))?,
        Op::Arccosh => chain(&|u, du| {
            div(
                du,
                times(
                    sqrt(minus(u.clone(), num(1.0))),
                    sqrt(plus(u.clone(), num(1.0))),
                ),
            )
        })?,
        Op::Arctanh | Op::Arccoth => chain(&|u, du| div(du, minus(num(1.0), square(u))))?,
        Op::Arcsech => {
            chain(&|u, du| neg(div(du, times(u.clone(), sqrt(minus(num(1.0), square(u)))))))?
        }
        Op::Arccsch => chain(&|u, du| {
            neg(div(
                du,
                times(call(Op::Abs, u), sqrt(plus(num(1.0), square(u)))),
            ))
        })?,
        Op::Max | Op::Min => {
            if args.len() > crate::expr::MAX_EXPR_DEPTH && budget.is_some() {
                return Err(DeriveError::Limit);
            }
            let Some((first, rest)) = args.split_first() else {
                return Ok(None);
            };
            let relation = if op == Op::Max { Op::Gt } else { Op::Lt };
            let mut current = d(first)?;
            for (k, b) in rest.iter().enumerate() {
                let db = d(b)?;
                if current.is_none() && db.is_none() {
                    continue;
                }
                // the value of the fold so far, which the emitted code compares with `b`
                let so_far = if k == 0 {
                    first.clone()
                } else {
                    for a in &args[..=k] {
                        charge_expression(a, budget)?;
                    }
                    Expr::apply(op, args[..=k].to_vec())
                };
                current = Some(Expr::Piecewise {
                    pieces: vec![(
                        current.unwrap_or(num(0.0)),
                        Expr::apply(relation, vec![so_far, b.clone()]),
                    )],
                    otherwise: Some(Box::new(db.unwrap_or(num(0.0)))),
                });
            }
            current
        }
        Op::Eq
        | Op::Neq
        | Op::Gt
        | Op::Lt
        | Op::Geq
        | Op::Leq
        | Op::And
        | Op::Or
        | Op::Xor
        | Op::Not
        | Op::Implies
        | Op::XorSign => None,
    })
}

#[cfg(test)]
mod budget_tests {
    use super::*;

    fn budget(total: usize, entry: usize) -> DerivativeBudget {
        DerivativeBudget {
            remaining: total.into(),
            entry: entry.into(),
        }
    }

    #[test]
    fn copied_nodes_count_toward_both_limits() {
        let expr = Expr::Piecewise {
            pieces: vec![(
                Expr::apply(Op::Plus, vec![num(1.0), num(2.0)]),
                Expr::Bool(true),
            )],
            otherwise: Some(Box::new(Expr::apply(Op::Times, vec![]))),
        };
        let exact = budget(6, 6);
        charge_expression(&expr, Some(&exact)).unwrap();
        assert_eq!((exact.remaining.get(), exact.entry.get()), (0, 0));
        for limit in [budget(5, 6), budget(6, 5)] {
            assert!(matches!(
                charge_expression(&expr, Some(&limit)),
                Err(DeriveError::Limit)
            ));
        }
    }

    #[test]
    fn a_leaf_at_the_depth_limit_is_allowed() {
        let mut expr = num(1.0);
        let limit = crate::expr::MAX_EXPR_DEPTH;
        for _ in 1..limit {
            expr = Expr::apply(Op::Exp, vec![expr]);
        }
        charge_expression(&expr, Some(&budget(limit, limit))).unwrap();
        let beyond = Expr::apply(Op::Exp, vec![expr]);
        assert!(matches!(
            charge_expression(&beyond, Some(&budget(limit + 1, limit + 1))),
            Err(DeriveError::Limit)
        ));
    }
}
