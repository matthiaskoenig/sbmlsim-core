//! The optimizer: smaller and faster functions of `model.wasm` with the bits of the code as
//! written.
//!
//! The emitted code of an expression is a sequence of IEEE 754 binary64 operations and calls of
//! mathlib (`sbmlsim-codegen`, the meanings of [`crate::eval`]). The optimizer changes only what
//! gives the same double for every input, NaN, the infinities and the signed zeros included (a
//! NaN as a NaN: wasm does not fix the payload of a NaN an operation gives), so a model compiled
//! with and without it gives bitwise equal results. Its passes:
//!
//! 1. **Constant folding and exact rewrites** ([`fold`]), on every expression of a function:
//!
//! | rewrite | why it is exact |
//! |---|---|
//! | an operator whose operands are all literals (numbers or booleans), e.g. `2 * 3`, `exp(1)`, `1 < 2` | it is evaluated with the operations of the emitted code ([`crate::eval`]): arithmetic in `f64`, the math functions through `sbmlsim_mathlib::f`, the libm of `mathlib.wasm`, the relations unordered, the booleans as the emitted code reads them; the double is the one the code computes |
//! | the leading literals of `+`, `*`, `max`, `min`: `1 + 2 + x` is `3 + x` | the code is a left fold, `(1 + 2) + x`, so the leading literals are the first operations of the fold, of literals; `x + 1 + 2` is `(x + 1) + 2` and stays |
//! | `x * 1`, `1 * x` (a factor of the bits of `1.0` of a product of more than one factor, anywhere in the fold) | `y * 1 = y` for every double `y` (`-0 * 1 = -0`, `inf * 1 = inf`, NaN stays NaN); a factor 1 inside the fold multiplies the partial product by 1 |
//! | `x / 1` | `y / 1 = y` for every double |
//! | `x - 0` (the bits of `+0.0`) | `y - (+0) = y` for every double, also `-0 - (+0) = -0`; `x - (-0)` is `x + 0`, `+0` for `x = -0`, and stays |
//! | `+(x)`, `*(x)`, `max(x)`, `min(x)` of one argument are `x` | the code of the operator of one argument is the code of the argument |
//! | `max(a, b, c, ...)`, `min(...)` are `max(max(a, b), c)` | the code is the left fold `a > b ? a : b`, then with `c`, which the nested form computes with the same comparisons in the same order; the prefix `max(a, b)` of the value is then the subtree the derivative of `max` reads ([`crate::derive`]) |
//! | a piece of a `piecewise` whose condition is a literal false is dropped; a literal true condition ends the pieces (its value is the `otherwise`, the value itself when it is the first piece); no piece left is the `otherwise`, NaN without | the code evaluates the conditions in their order and takes the first true one, a literal condition is the same in every evaluation, and every expression is pure |
//!
//! Nothing else: not `x + 0` (`-0 + 0 = +0`), `0 * x`, `x * 0` (NaN or the sign of 0), `x - x`,
//! `x / x` (NaN of `inf` and `0`), `-(-x)` (the negation is `0 - x`, and `0 - (0 - (-0))` is
//! `+0`), no reassociation, no distribution, and no folding across a symbol.
//!
//! 2. **Dead code elimination** ([`program`]): a function evaluates only the assignment rules
//!    (and the derivatives of a Jacobian) its outputs read, directly or through other rules
//!    (`model_rhs` the rules of the rates, `model_jac` those of the entries and their
//!    derivatives, `model_roots` those of the root functions, the functions of an event index
//!    those of any event). `model_selections` has every selection of the description as an
//!    output.
//!
//! 3. **Common subexpressions** ([`program`]): identical subtrees of the expressions of one
//!    function (equal as trees with the bits of their numbers: `0.0` and `-0.0` differ, and so
//!    do NaNs of other payloads) are computed once into a local ([`Symbol::Common`]), defined
//!    right before the first statement which needs it, its own common subexpressions first.
//!    A boolean (a relation or a boolean operator) is no common subexpression, since the locals
//!    are doubles. Every expression is pure and neither an `f64` operation nor a call of
//!    mathlib traps, so computing a subtree earlier gives its value. The `piecewise` of the code
//!    is lazy (only the conditions up to the first true one and its value are evaluated), so a
//!    subtree is shared only when one of its occurrences is evaluated in any case (in no value,
//!    `otherwise` or condition after the first of a `piecewise`): an occurrence in a lazy
//!    branch then reads the local, and no subtree is computed which the code as written does not
//!    compute. A subtree all of whose occurrences are lazy stays in its branches.
//!
//! A program of an assignment rule whose expression is a common subexpression of later
//! statements reuses the local of the rule.
//! Read-only callback programs also cache up to 32 immutable state, parameter, or constant
//! inputs with at least three remaining reads, ranked by frequency after arithmetic CSE.
//! Inputs read only in lazy branches stay in those branches. Initialization, assignment,
//! and constant-writing programs do not cache inputs across their stores.
//!
//! 4. **Constants** ([`Constants`]): a subtree which reads nothing but literals and the
//!    parameters which no assignment rule assigns (directly, or through the assignment rules
//!    whose values are such subtrees: `BSA = sqrt(BW * HEIGHT / 3600)` of the parameters `BW`
//!    and `HEIGHT`) is the same in every call between two changes of the parameters. The
//!    largest such subtrees of the functions which the integration calls (`model_rhs`,
//!    `model_jac`, `model_roots`, the functions of an event index and `model_selections`) are
//!    the constants of the model ([`Symbol::Constant`], equal trees with the bits of their
//!    numbers are one), which `model_init` and `model_assign` compute into `p` behind the
//!    parameters ([`Plan::constants`]) and the functions read from there. Of a left fold (`+`,
//!    `*`, `max`, `min`) the leading arguments which are such subtrees are one: `k * V * x` is
//!    `(k * V) * x`, whose `k * V` is a constant; `x * k * V` is `(x * k) * V` and stays. A
//!    boolean is no constant (the slots are doubles), its operands may be. The constant is the
//!    double the code as written computes from the same parameters, since every expression is
//!    pure and neither an `f64` operation nor a call of mathlib traps (a constant of a branch of
//!    a `piecewise` which the code does not take is computed and not read). `model_init`,
//!    `model_assign` and `model_event_apply` (which write the parameters) read no constants.
//!
//! The programs of the functions of a model are [`plan`]; codegen emits them (and the code as
//! written without the optimizer).
//!
//! The crate does no file system or OS access.

use std::collections::{HashMap, HashSet};

use crate::derive::{JacobianIr, ParameterJacobianIr};
use crate::eval::{eval, eval_bool, is_boolean};
use crate::{Assignment, Event, Expr, Model, Op, Symbol, index, is_boolean_valued};

/// A function as a list of statements.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Program {
    /// The statements in their order.
    pub statements: Vec<Statement>,
}

/// A statement of a program.
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    /// The value of the expression into a local, which later expressions read as the symbol
    /// (the target of an assignment rule, a derivative of a Jacobian or a common subexpression).
    Let(Symbol, Expr),
    /// The next output of the function.
    Output(Expr),
}

/// The programs of a function of an event index: the assignment rules before the branches,
/// and one program of outputs per event, `None` for an event without the part (a priority, a
/// delay).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Branches {
    /// The assignment rules any branch reads (only lets).
    pub prefix: Program,
    /// The outputs of every event.
    pub branches: Vec<Option<Program>>,
}

/// The programs of the functions of a model; the outputs are those of the code as written, in
/// its order.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// `model_init`: one program per initial evaluation, its output the value (the memory
    /// changes between them, so each is a function of its own).
    pub init: Vec<Program>,
    /// `model_rhs`: the rates.
    pub rhs: Program,
    /// `model_jac`: the entries of an analytic Jacobian.
    pub jac: Option<Program>,
    /// `model_jac_p`: the entries of the column of every parameter of the Jacobian of the
    /// right hand side in the parameters, `None` for a column without an entry and no branch
    /// at all for a model without that Jacobian.
    pub jac_p: Branches,
    /// `model_roots`: the root functions of the triggers, then those of the discontinuities
    /// ([`Model::discontinuity_roots`]).
    pub roots: Program,
    /// `model_trigger`: the trigger of every event.
    pub trigger: Branches,
    /// `model_priority`.
    pub priority: Branches,
    /// `model_delay`.
    pub delay: Branches,
    /// `model_event_values`: the values of the assignments of every event.
    pub event_values: Branches,
    /// `model_propensity`: the kinetic law of every reaction of a stochastic simulation
    /// ([`Model::propensity_laws`]), each with the assignment rules it reads as its lets, so a
    /// call evaluates no rule of another law. No branch for a model without the function.
    pub propensity: Branches,
    /// `model_selections`: every selection.
    pub selections: Program,
    /// `model_assign`: the value of every assignment rule in its order, which the code stores
    /// into the memory before the next one (so a later rule reads the memory).
    pub assign: Program,
    /// The constants ([`Constants`]): the value of every constant in its order, which
    /// `model_init` and `model_assign` store behind the parameters before the next one (a
    /// constant reads the parameters and the constants before it).
    pub constants: Program,
}

/// The programs of the functions of a model and of its Jacobian, with the common
/// subexpressions when `cse`.
///
/// The root functions are those of the triggers of `model` as written, folded each
/// ([`Event::root_functions`] of a folded trigger may be fewer), then `discontinuities`, the
/// root functions of the discontinuities of the model ([`Model::discontinuity_roots`], folded
/// already), which the caller computes once for the module and its description.
pub fn plan(
    model: &Model,
    jacobian: &JacobianIr,
    parameters: Option<&ParameterJacobianIr>,
    discontinuities: &[Expr],
    cse: bool,
) -> Plan {
    make_plan(model, jacobian, parameters, discontinuities, cse, false).0
}

/// Native C plan and an optional constant refresh that reuses freshly stored assignment
/// targets. Initialization still uses the ordinary plan because a target may be fixed.
pub fn native_plan(
    model: &Model,
    jacobian: &JacobianIr,
    parameters: Option<&ParameterJacobianIr>,
    discontinuities: &[Expr],
) -> (Plan, Option<Program>) {
    make_plan(model, jacobian, parameters, discontinuities, true, true)
}

fn make_plan(
    model: &Model,
    jacobian: &JacobianIr,
    parameters: Option<&ParameterJacobianIr>,
    discontinuities: &[Expr],
    cse: bool,
    reuse_assignments: bool,
) -> (Plan, Option<Program>) {
    let rules = &model.assignment_rules;
    let mut constants = Constants::new(model);
    constants.stored = reuse_assignments.then(HashMap::new);
    let mut init_commons = 0;
    let init = model
        .initial
        .iter()
        .map(|a| program(&[], std::slice::from_ref(&a.expr), cse, &mut init_commons))
        .collect();
    let jac = match jacobian {
        JacobianIr::Analytic {
            derivatives,
            entries,
            ..
        } => {
            let lets: Vec<Assignment> = rules
                .iter()
                .cloned()
                .chain(derivatives.iter().enumerate().map(|(k, d)| Assignment {
                    target: Symbol::Derivative(index(k)),
                    expr: d.clone(),
                }))
                .collect();
            Some(hoisted(&lets, entries, cse, &mut constants))
        }
        JacobianIr::ColoredDifference { .. } => None,
    };
    let jac_p = parameters.map_or_else(Branches::default, |parameters| {
        columns(rules, parameters, cse, &mut constants)
    });
    let roots: Vec<Expr> = model
        .events
        .iter()
        .flat_map(Event::root_functions)
        .chain(discontinuities.iter().cloned())
        .collect();
    let mut part = |f: &dyn Fn(&Event) -> Option<Vec<Expr>>| -> Branches {
        let outputs: Vec<Option<Vec<Expr>>> = model.events.iter().map(f).collect();
        branches_with(rules, &outputs, cse, Some(&mut constants))
    };
    let trigger = part(&|e| Some(vec![e.trigger.clone()]));
    let priority = part(&|e| e.priority.clone().map(|x| vec![x]));
    let delay = part(&|e| e.delay.clone().map(|x| vec![x]));
    let event_values = part(&|e| Some(e.assignments.iter().map(|a| a.value.clone()).collect()));
    let selections: Vec<Expr> = model.selections.iter().map(|s| s.expr.clone()).collect();
    let values: Vec<Expr> = rules.iter().map(|a| a.expr.clone()).collect();
    let rhs = hoisted(rules, &model.rates, cse, &mut constants);
    let roots = hoisted(rules, &roots, cse, &mut constants);
    let selections = hoisted(rules, &selections, cse, &mut constants);
    // after the other functions, whose constants keep their slots
    let propensity = model
        .propensity_laws()
        .map_or_else(Branches::default, |laws| {
            let mut commons = 0;
            let mut symbols = HashMap::new();
            let branches = laws
                .into_iter()
                .map(|law| {
                    let law = fold(law);
                    let mut roots = live(rules, [&law]);
                    roots.push(Root::Output(law));
                    let roots = constants.hoist_roots(roots, &mut symbols);
                    Some(common_subexpressions(roots, cse, &mut commons, true))
                })
                .collect();
            Branches {
                prefix: Program::default(),
                branches,
            }
        });
    let mut assign_commons = 0;
    let assign = program(&[], &values, cse, &mut assign_commons);
    // the constants follow the statements of `model_init` and `model_assign` in their functions,
    // so their common subexpressions are numbered after those of both
    let mut commons = init_commons.max(assign_commons);
    let constants_after_assign = constants
        .stored
        .as_ref()
        .filter(|slots| !slots.is_empty())
        .map(|slots| {
            let expressions: Vec<_> = constants
                .exprs
                .iter()
                .enumerate()
                .map(|(i, e)| {
                    slots
                        .get(&index(i))
                        .map_or_else(|| e.clone(), |symbol| Expr::Symbol(*symbol))
                })
                .collect();
            program(&[], &expressions, cse, &mut assign_commons)
        });
    let constants = program(&[], &constants.exprs, cse, &mut commons);
    let plan = Plan {
        init,
        rhs,
        jac,
        jac_p,
        roots,
        trigger,
        priority,
        delay,
        event_values,
        propensity,
        selections,
        assign,
        constants,
    };
    (plan, constants_after_assign)
}

impl Plan {
    /// The number of constants of the model ([`Plan::constants`]).
    pub fn n_constants(&self) -> u32 {
        let outputs = self.constants.statements.iter();
        index(
            outputs
                .filter(|s| matches!(s, Statement::Output(_)))
                .count(),
        )
    }
}

/// [`program`] with the largest subtrees of the constants of the model read from `constants`
/// (which gets the new ones).
fn hoisted(lets: &[Assignment], outputs: &[Expr], cse: bool, constants: &mut Constants) -> Program {
    let outputs: Vec<Expr> = outputs.iter().map(fold).collect();
    let mut roots = live(lets, &outputs);
    roots.extend(outputs.into_iter().map(Root::Output));
    let roots = constants.hoist_roots(roots, &mut HashMap::new());
    common_subexpressions(roots, cse, &mut 0, true)
}

/// The program of a function which evaluates `lets` into locals in their order (each reads only
/// those before it) and then `outputs`: every expression folded ([`fold`]), only the lets the
/// outputs read (directly or through later lets), and with the common subexpressions when
/// `cse`, numbered from `commons`, which is advanced past them.
pub fn program(lets: &[Assignment], outputs: &[Expr], cse: bool, commons: &mut u32) -> Program {
    let outputs: Vec<Expr> = outputs.iter().map(fold).collect();
    let mut roots = live(lets, &outputs);
    roots.extend(outputs.into_iter().map(Root::Output));
    common_subexpressions(roots, cse, commons, false)
}

/// The assignment rules `e` reads, directly or through later rules, in their order: the lets of
/// a function which evaluates `e` alone.
pub fn rules_read<'a>(rules: &'a [Assignment], e: &Expr) -> Vec<&'a Assignment> {
    let mut read: HashSet<Symbol> = HashSet::new();
    e.visit_symbols(&mut |s| {
        read.insert(s);
    });
    let mut kept = Vec::new();
    for a in rules.iter().rev() {
        if read.contains(&a.target) {
            a.expr.visit_symbols(&mut |s| {
                read.insert(s);
            });
            kept.push(a);
        }
    }
    kept.reverse();
    kept
}

/// The programs of a function of an event index ([`Branches`]): the lets any branch reads, then
/// per event its outputs, each a scope of common subexpressions of its own.
pub fn branches(lets: &[Assignment], outputs: &[Option<Vec<Expr>>], cse: bool) -> Branches {
    branches_with(lets, outputs, cse, None)
}

/// The programs of `model_jac_p` ([`Branches`]): the assignment rules any column reads, then
/// per parameter the derivatives of the rules its entries read as lets and the entries as its
/// outputs, each a scope of common subexpressions of its own. A column without an entry is
/// `None`, which is no branch of the function.
fn columns(
    rules: &[Assignment],
    parameters: &ParameterJacobianIr,
    cse: bool,
    constants: &mut Constants,
) -> Branches {
    let mut commons = 0;
    let mut symbols = HashMap::new();
    let columns: Vec<Vec<Root>> = parameters
        .columns
        .iter()
        .map(|column| {
            column
                .derivatives
                .iter()
                .enumerate()
                .map(|(k, d)| Root::Let(Symbol::Derivative(index(k)), fold(d)))
                .chain(column.entries.iter().map(|e| Root::Output(fold(e))))
                .collect()
        })
        .collect();
    let prefix = live(rules, columns.iter().flatten().map(Root::expr));
    let prefix = constants.hoist_roots(prefix, &mut symbols);
    let prefix = common_subexpressions(prefix, cse, &mut commons, true);
    let branches = columns
        .into_iter()
        .zip(&parameters.columns)
        .map(|(roots, column)| {
            if column.entries.is_empty() {
                return None;
            }
            // Derivative lets belong to this column. The same index in the next column can
            // hold a different value, even when this column's let is a constant.
            let roots = constants.hoist_roots(roots, &mut symbols);
            for k in 0..column.derivatives.len() {
                symbols.remove(&Symbol::Derivative(index(k)));
            }
            Some(common_subexpressions(roots, cse, &mut commons, true))
        })
        .collect();
    Branches { prefix, branches }
}

/// [`branches`], with the constants of the model read from `constants` when given.
fn branches_with(
    lets: &[Assignment],
    outputs: &[Option<Vec<Expr>>],
    cse: bool,
    mut constants: Option<&mut Constants>,
) -> Branches {
    let outputs: Vec<Option<Vec<Expr>>> = outputs
        .iter()
        .map(|o| o.as_ref().map(|o| o.iter().map(fold).collect()))
        .collect();
    let mut commons = 0;
    // the lets the prefix keeps; the branches read the constants of the others
    let mut symbols = HashMap::new();
    let mut prefix = live(lets, outputs.iter().flatten().flatten());
    if let Some(c) = constants.as_deref_mut() {
        prefix = c.hoist_roots(prefix, &mut symbols);
    }
    let prefix = common_subexpressions(prefix, cse, &mut commons, true);
    let branches = outputs
        .into_iter()
        .map(|o| {
            o.map(|o| {
                let mut roots: Vec<Root> = o.into_iter().map(Root::Output).collect();
                if let Some(c) = constants.as_deref_mut() {
                    roots = c.hoist_roots(roots, &mut symbols);
                }
                common_subexpressions(roots, cse, &mut commons, true)
            })
        })
        .collect();
    Branches { prefix, branches }
}

/// The constants of a model (see the module documentation): the largest subtrees of the
/// functions which read nothing but literals, the parameters which no assignment rule assigns
/// and the assignment rules of such subtrees, each once (equal trees with the bits of their
/// numbers), in the order they were found, every one reading only the parameters and the
/// constants before it.
#[derive(Debug, Clone, Default)]
pub struct Constants {
    /// The expression of every constant.
    pub exprs: Vec<Expr>,
    /// The constant of each tree, keyed by its prefix traversal.
    index: HashMap<Vec<TreeToken>, u32>,
    scratch: Vec<TreeToken>,
    /// Whether each parameter is assigned by no assignment rule and is no uniform number of a
    /// draw of an event assignment, which the engine sets during a simulation.
    free: Vec<bool>,
    // For native C only, rule targets materialized into the exact same constant.
    stored: Option<HashMap<u32, Symbol>>,
}

impl Constants {
    /// No constants yet, of the parameters of `model`.
    pub fn new(model: &Model) -> Constants {
        let mut free = vec![true; model.parameters.len()];
        for a in &model.assignment_rules {
            if let Symbol::Param(i) = a.target {
                free[i as usize] = false;
            }
        }
        // a uniform number of a draw of an event assignment changes at every evaluation
        for i in model.event_draw_parameters() {
            free[i as usize] = false;
        }
        Constants {
            free,
            ..Constants::default()
        }
    }

    /// The statements with their largest constant subtrees read from the constants; a let whose
    /// value is a constant (or a literal or a symbol of one) is dropped, and the later
    /// statements read its value instead of its symbol (`symbols`, which the statements of one
    /// function share).
    fn hoist_roots(&mut self, roots: Vec<Root>, symbols: &mut HashMap<Symbol, Expr>) -> Vec<Root> {
        let mut out = Vec::with_capacity(roots.len());
        for root in roots {
            match root {
                Root::Let(symbol, e) => {
                    let (e, constant) = self.hoist(&e, symbols);
                    if constant && !is_boolean_valued(&e) {
                        let value = self.materialize(e);
                        if let Expr::Symbol(Symbol::Constant(slot)) = value
                            && matches!(symbol, Symbol::Param(_))
                            && let Some(stored) = &mut self.stored
                        {
                            stored.entry(slot).or_insert(symbol);
                        }
                        symbols.insert(symbol, value);
                    } else if constant {
                        out.push(Root::Let(symbol, self.materialize(e)));
                    } else {
                        out.push(Root::Let(symbol, e));
                    }
                }
                Root::Output(e) => {
                    let (e, constant) = self.hoist(&e, symbols);
                    out.push(Root::Output(if constant { self.materialize(e) } else { e }));
                }
            }
        }
        out
    }

    /// The expression with the largest constant subtrees below it read from the constants,
    /// and whether it is a constant itself (then it is returned as it is, for the caller to
    /// decide on the largest subtree).
    fn hoist(&mut self, e: &Expr, symbols: &HashMap<Symbol, Expr>) -> (Expr, bool) {
        match e {
            Expr::Number(_) | Expr::Bool(_) => (e.clone(), true),
            Expr::Symbol(s) => match (symbols.get(s), s) {
                (Some(value), _) => (value.clone(), true),
                (None, Symbol::Param(i)) => (e.clone(), self.free[*i as usize]),
                _ => (e.clone(), false),
            },
            Expr::Apply { op, args } => {
                let parts: Vec<(Expr, bool)> =
                    args.iter().map(|a| self.hoist(a, symbols)).collect();
                if parts.iter().all(|(_, c)| *c) {
                    return (
                        Expr::apply(*op, parts.into_iter().map(|(a, _)| a).collect()),
                        true,
                    );
                }
                let lead = parts.iter().take_while(|(_, c)| *c).count();
                let mut parts = parts.into_iter();
                let mut args = Vec::with_capacity(args.len());
                if matches!(op, Op::Plus | Op::Times | Op::Max | Op::Min) && lead >= 2 {
                    // the leading constants are the first operations of the left fold
                    let first: Vec<Expr> = parts.by_ref().take(lead).map(|(a, _)| a).collect();
                    args.push(self.materialize(Expr::apply(*op, first)));
                }
                for (a, constant) in parts {
                    args.push(if constant { self.materialize(a) } else { a });
                }
                (Expr::apply(*op, args), false)
            }
            Expr::Piecewise { pieces, otherwise } => {
                let pieces: Vec<((Expr, bool), (Expr, bool))> = pieces
                    .iter()
                    .map(|(v, c)| (self.hoist(v, symbols), self.hoist(c, symbols)))
                    .collect();
                let otherwise = otherwise.as_deref().map(|o| self.hoist(o, symbols));
                let constant = pieces.iter().all(|((_, a), (_, b))| *a && *b)
                    && otherwise.as_ref().is_none_or(|(_, c)| *c);
                if constant {
                    return (
                        Expr::Piecewise {
                            pieces: pieces.into_iter().map(|((v, _), (c, _))| (v, c)).collect(),
                            otherwise: otherwise.map(|(o, _)| Box::new(o)),
                        },
                        true,
                    );
                }
                let mut part = |(e, constant): (Expr, bool)| {
                    if constant { self.materialize(e) } else { e }
                };
                let pieces = pieces
                    .into_iter()
                    .map(|(v, c)| (part(v), part(c)))
                    .collect();
                let otherwise = otherwise.map(|o| Box::new(part(o)));
                (Expr::Piecewise { pieces, otherwise }, false)
            }
        }
    }

    /// The expression of a constant subtree as the code reads it: a literal or a symbol as it
    /// is, a boolean with its operands read from the constants, any other tree from its
    /// constant.
    fn materialize(&mut self, e: Expr) -> Expr {
        match e {
            Expr::Number(_) | Expr::Bool(_) | Expr::Symbol(_) => e,
            _ if is_boolean_valued(&e) => match e {
                Expr::Apply { op, args } => {
                    Expr::apply(op, args.into_iter().map(|a| self.materialize(a)).collect())
                }
                Expr::Piecewise { pieces, otherwise } => Expr::Piecewise {
                    pieces: pieces
                        .into_iter()
                        .map(|(v, c)| (self.materialize(v), self.materialize(c)))
                        .collect(),
                    otherwise: otherwise.map(|o| Box::new(self.materialize(*o))),
                },
                _ => unreachable!("a literal or a symbol is no boolean tree"),
            },
            _ => {
                self.scratch.clear();
                tree_tokens(&e, &mut self.scratch);
                let k = match self.index.get(&self.scratch) {
                    Some(&k) => k,
                    None => {
                        let k = index(self.exprs.len());
                        self.exprs.push(e);
                        self.index.insert(std::mem::take(&mut self.scratch), k);
                        k
                    }
                };
                Expr::Symbol(Symbol::Constant(k))
            }
        }
    }
}

/// A prefix key is unambiguous because every operator carries its arity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TreeToken {
    Number(u64),
    Bool(bool),
    Symbol(Symbol),
    Apply(Op, usize),
    Piecewise(usize, bool),
}

fn tree_tokens(e: &Expr, out: &mut Vec<TreeToken>) {
    match e {
        Expr::Number(x) => out.push(TreeToken::Number(x.to_bits())),
        Expr::Bool(b) => out.push(TreeToken::Bool(*b)),
        Expr::Symbol(s) => out.push(TreeToken::Symbol(*s)),
        Expr::Apply { op, args } => {
            out.push(TreeToken::Apply(*op, args.len()));
            for a in args {
                tree_tokens(a, out);
            }
        }
        Expr::Piecewise { pieces, otherwise } => {
            out.push(TreeToken::Piecewise(pieces.len(), otherwise.is_some()));
            for (v, c) in pieces {
                tree_tokens(v, out);
                tree_tokens(c, out);
            }
            if let Some(o) = otherwise {
                tree_tokens(o, out);
            }
        }
    }
}

/// A key of a tree which tells apart the bits of its numbers (also NaNs of other payloads).
pub fn tree_key(e: &Expr) -> String {
    fn write(e: &Expr, out: &mut String) {
        use std::fmt::Write;
        match e {
            Expr::Number(x) => write!(out, "n{:x}", x.to_bits()),
            Expr::Bool(b) => write!(out, "b{b}"),
            Expr::Symbol(s) => write!(out, "{s:?}"),
            Expr::Apply { op, args } => {
                write!(out, "({op:?}").expect("a string");
                for a in args {
                    out.push(' ');
                    write(a, out);
                }
                write!(out, ")")
            }
            Expr::Piecewise { pieces, otherwise } => {
                out.push_str("(piecewise");
                for (v, c) in pieces {
                    out.push(' ');
                    write(v, out);
                    out.push(' ');
                    write(c, out);
                }
                if let Some(o) = otherwise {
                    out.push_str(" otherwise ");
                    write(o, out);
                }
                write!(out, ")")
            }
        }
        .expect("a string");
    }
    let mut out = String::new();
    write(e, &mut out);
    out
}

/// A statement before the common subexpressions.
enum Root {
    Let(Symbol, Expr),
    Output(Expr),
}

impl Root {
    fn expr(&self) -> &Expr {
        match self {
            Root::Let(_, e) | Root::Output(e) => e,
        }
    }
}

/// The folded lets the outputs read, directly or through later lets, in their order.
fn live<'a>(lets: &[Assignment], outputs: impl IntoIterator<Item = &'a Expr>) -> Vec<Root> {
    let mut read: HashSet<Symbol> = HashSet::new();
    for o in outputs {
        o.visit_symbols(&mut |s| {
            read.insert(s);
        });
    }
    let mut kept = Vec::new();
    for a in lets.iter().rev() {
        if read.contains(&a.target) {
            let e = fold(&a.expr);
            e.visit_symbols(&mut |s| {
                read.insert(s);
            });
            kept.push(Root::Let(a.target, e));
        }
    }
    kept.reverse();
    kept
}

/// Whether an expression is a literal number or boolean.
fn is_literal(e: &Expr) -> bool {
    matches!(e, Expr::Number(_) | Expr::Bool(_))
}

/// Whether an expression is the number of the bits of `x`.
fn is_number(e: &Expr, x: f64) -> bool {
    matches!(e, Expr::Number(v) if v.to_bits() == x.to_bits())
}

/// The value of an operator of literal operands as the emitted code computes it.
fn literal(op: Op, args: Vec<Expr>) -> Expr {
    let e = Expr::Apply { op, args };
    let read = |s: Symbol| unreachable!("{s:?} in literal operands");
    if is_boolean(op) {
        Expr::Bool(eval_bool(&e, &read))
    } else {
        Expr::Number(eval(&e, &read))
    }
}

/// The expression with its constants folded and the rewrites which are exact in binary64 (see
/// the module documentation), bottom up.
pub fn fold(e: &Expr) -> Expr {
    match e {
        Expr::Number(_) | Expr::Bool(_) | Expr::Symbol(_) => e.clone(),
        Expr::Apply { op, args } => fold_apply(*op, args.iter().map(fold).collect()),
        Expr::Piecewise { pieces, otherwise } => {
            let mut kept: Vec<(Expr, Expr)> = Vec::new();
            for (value, condition) in pieces {
                let condition = fold(condition);
                if !is_literal(&condition) {
                    kept.push((fold(value), condition));
                    continue;
                }
                if eval_bool(&condition, &|s| unreachable!("{s:?} in a literal")) {
                    let value = fold(value);
                    return if kept.is_empty() {
                        value
                    } else {
                        Expr::Piecewise {
                            pieces: kept,
                            otherwise: Some(Box::new(value)),
                        }
                    };
                }
                // a literal false: never taken
            }
            let otherwise = otherwise.as_deref().map(fold);
            if kept.is_empty() {
                otherwise.unwrap_or(Expr::Number(f64::NAN))
            } else {
                Expr::Piecewise {
                    pieces: kept,
                    otherwise: otherwise.map(Box::new),
                }
            }
        }
    }
}

/// An operator of folded arguments, folded.
fn fold_apply(op: Op, mut args: Vec<Expr>) -> Expr {
    if matches!(op, Op::Delay | Op::HistoryQuery) {
        return Expr::apply(op, args);
    }
    if args.iter().all(is_literal) {
        return literal(op, args);
    }
    match op {
        Op::Plus | Op::Times | Op::Max | Op::Min => {
            // the leading literal numbers are the first operations of the left fold
            let lead = args
                .iter()
                .take_while(|a| matches!(a, Expr::Number(_)))
                .count();
            if lead >= 2 {
                let first = literal(op, args.drain(..lead).collect());
                args.insert(0, first);
            }
            if op == Op::Times {
                // a factor 1 (a symbol or an operator remains, which is no literal)
                args.retain(|a| !is_number(a, 1.0));
            }
            if args.len() == 1 {
                return args.pop().expect("one argument");
            }
            if matches!(op, Op::Max | Op::Min) {
                let mut rest = args.into_iter();
                let first = rest.next().expect("more than one argument");
                return rest.fold(first, |acc, b| Expr::apply(op, vec![acc, b]));
            }
            Expr::apply(op, args)
        }
        Op::Minus if args.len() == 2 && is_number(&args[1], 0.0) => args.swap_remove(0),
        Op::Divide if args.len() == 2 && is_number(&args[1], 1.0) => args.swap_remove(0),
        _ => Expr::apply(op, args),
    }
}

/// A node of the expressions of a function: equal subtrees (with the bits of their numbers) are
/// one node.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Node {
    Number(u64),
    Bool(bool),
    Symbol(Symbol),
    Apply(Op, Vec<u32>),
    /// The children `value, condition` of every piece, then the `otherwise` when the flag is set.
    Piecewise(Vec<u32>, bool),
}

impl Node {
    fn children(&self) -> &[u32] {
        match self {
            Node::Apply(_, c) | Node::Piecewise(c, _) => c,
            _ => &[],
        }
    }

    /// Whether the child at this position is evaluated whenever the node is: every argument of
    /// an operator, of a `piecewise` only the first condition.
    fn eager(&self, position: usize) -> bool {
        match self {
            Node::Piecewise(..) => position == 1,
            _ => true,
        }
    }

    /// Whether the node may be computed into a local: an operator of a double or a `piecewise`.
    fn shareable(&self) -> bool {
        match self {
            Node::Apply(op, _) => !is_boolean(*op),
            Node::Piecewise(..) => true,
            _ => false,
        }
    }
}

/// The nodes of the expressions of a function; a child has a smaller index than its parent.
#[derive(Default)]
struct Dag {
    nodes: Vec<Node>,
    index: HashMap<Node, u32>,
}

impl Dag {
    fn intern(&mut self, e: &Expr) -> u32 {
        let node = match e {
            Expr::Number(x) => Node::Number(x.to_bits()),
            Expr::Bool(b) => Node::Bool(*b),
            Expr::Symbol(s) => Node::Symbol(*s),
            Expr::Apply { op, args } => {
                Node::Apply(*op, args.iter().map(|a| self.intern(a)).collect())
            }
            Expr::Piecewise { pieces, otherwise } => {
                let mut children = Vec::with_capacity(2 * pieces.len() + 1);
                for (value, condition) in pieces {
                    children.push(self.intern(value));
                    children.push(self.intern(condition));
                }
                if let Some(o) = otherwise {
                    children.push(self.intern(o));
                }
                Node::Piecewise(children, otherwise.is_some())
            }
        };
        if let Some(&id) = self.index.get(&node) {
            return id;
        }
        let id = index(self.nodes.len());
        self.nodes.push(node.clone());
        self.index.insert(node, id);
        id
    }
}

/// The program of the roots with the subtrees which the code would evaluate more than once
/// (one of their evaluations eager) computed once into locals, when `enabled`.
fn common_subexpressions(
    roots: Vec<Root>,
    enabled: bool,
    commons: &mut u32,
    cache_inputs: bool,
) -> Program {
    let as_statement = |r: Root| match r {
        Root::Let(s, e) => Statement::Let(s, e),
        Root::Output(e) => Statement::Output(e),
    };
    if !enabled {
        return Program {
            statements: roots.into_iter().map(as_statement).collect(),
        };
    }
    let mut dag = Dag::default();
    let ids: Vec<u32> = roots.iter().map(|r| dag.intern(r.expr())).collect();
    let n = dag.nodes.len();
    // how often the code evaluates a node, whether one evaluation is eager, and the shared ones;
    // parents before their children
    let mut evaluations = vec![0u64; n];
    let mut eager = vec![false; n];
    let mut shared = vec![false; n];
    for &id in &ids {
        evaluations[id as usize] += 1;
        eager[id as usize] = true;
    }
    for id in (0..n).rev() {
        if evaluations[id] == 0 {
            continue;
        }
        let node = &dag.nodes[id];
        shared[id] = evaluations[id] >= 2 && eager[id] && node.shareable();
        let times = if shared[id] { 1 } else { evaluations[id] };
        for (position, &c) in node.children().iter().enumerate() {
            let c = c as usize;
            evaluations[c] = evaluations[c].saturating_add(times);
            if eager[id] && node.eager(position) {
                eager[c] = true;
            }
        }
    }

    if cache_inputs {
        // Read-only callbacks may load an immutable input many times, especially across
        // math calls that the machine-code compiler cannot prove preserve linear memory.
        // Cache only the most frequently read inputs, after arithmetic CSE determines the
        // remaining uses. Three uses amortize the definition; the fixed budget bounds extra
        // locals and register pressure. Assignment-rule targets already have locals.
        const MAX_CACHED_INPUTS: usize = 32;
        let locals: HashSet<Symbol> = roots
            .iter()
            .filter_map(|root| match root {
                Root::Let(symbol, _) => Some(*symbol),
                Root::Output(_) => None,
            })
            .collect();
        let mut inputs: Vec<usize> = (0..n)
            .filter(|&id| {
                evaluations[id] >= 3
                    && eager[id]
                    && matches!(dag.nodes[id], Node::Symbol(symbol @ (Symbol::State(_) | Symbol::Param(_) | Symbol::Constant(_))) if !locals.contains(&symbol))
            })
            .collect();
        inputs.sort_unstable_by_key(|&id| (std::cmp::Reverse(evaluations[id]), id));
        for id in inputs.into_iter().take(MAX_CACHED_INPUTS) {
            shared[id] = true;
        }
    }

    let mut emitter = Emitter {
        dag: &dag,
        shared: &shared,
        local: vec![None; n],
        queued: vec![false; n],
        scanned: vec![false; n],
        order: Vec::new(),
    };
    let mut statements = Vec::new();
    for (root, &id) in roots.iter().zip(&ids) {
        let i = id as usize;
        match root {
            // a rule whose value is shared is the local of the shared subtree
            Root::Let(symbol, _) if shared[i] && !emitter.queued[i] => {
                emitter.queued[i] = true;
                emitter.scan(id);
                emitter.flush(&mut statements, commons);
                statements.push(Statement::Let(*symbol, emitter.build(id, true)));
                emitter.local[i] = Some(*symbol);
            }
            _ => {
                emitter.visit(id);
                emitter.flush(&mut statements, commons);
                let e = emitter.build(id, false);
                statements.push(match root {
                    Root::Let(symbol, _) => Statement::Let(*symbol, e),
                    Root::Output(_) => Statement::Output(e),
                });
            }
        }
    }
    Program { statements }
}

/// The definitions of the shared nodes in the order of their first use.
struct Emitter<'d> {
    dag: &'d Dag,
    shared: &'d [bool],
    /// The symbol of the local of a defined shared node.
    local: Vec<Option<Symbol>>,
    /// Whether a shared node is defined or about to be.
    queued: Vec<bool>,
    /// Whether the shared nodes below a node which is not shared are queued.
    scanned: Vec<bool>,
    /// The shared nodes to define before the next statement, children first.
    order: Vec<u32>,
}

impl Emitter<'_> {
    /// Queues the shared nodes an evaluation of the node needs, the node itself when shared.
    fn visit(&mut self, id: u32) {
        let i = id as usize;
        if self.shared[i] {
            if !self.queued[i] {
                self.queued[i] = true;
                self.scan(id);
                self.order.push(id);
            }
        } else if !self.scanned[i] {
            self.scanned[i] = true;
            self.scan(id);
        }
    }

    /// Queues the shared nodes the children of the node need.
    fn scan(&mut self, id: u32) {
        for &c in self.dag.nodes[id as usize].children() {
            self.visit(c);
        }
    }

    /// The definitions of the queued nodes.
    fn flush(&mut self, statements: &mut Vec<Statement>, commons: &mut u32) {
        for id in std::mem::take(&mut self.order) {
            let symbol = Symbol::Common(*commons);
            *commons += 1;
            statements.push(Statement::Let(symbol, self.build(id, true)));
            self.local[id as usize] = Some(symbol);
        }
    }

    /// The expression of a node, which reads the locals of the shared nodes below it (and of
    /// itself unless `definition`).
    fn build(&self, id: u32, definition: bool) -> Expr {
        let i = id as usize;
        if !definition && let Some(symbol) = self.local[i] {
            return Expr::Symbol(symbol);
        }
        let child = |c: u32| self.build(c, false);
        match &self.dag.nodes[i] {
            Node::Number(bits) => Expr::Number(f64::from_bits(*bits)),
            Node::Bool(b) => Expr::Bool(*b),
            Node::Symbol(s) => Expr::Symbol(*s),
            Node::Apply(op, args) => Expr::apply(*op, args.iter().map(|&c| child(c)).collect()),
            Node::Piecewise(children, has_otherwise) => {
                let (pairs, otherwise) = if *has_otherwise {
                    let (o, rest) = children.split_last().expect("an otherwise");
                    (rest, Some(*o))
                } else {
                    (children.as_slice(), None)
                };
                Expr::Piecewise {
                    pieces: pairs
                        .chunks(2)
                        .map(|p| (child(p[0]), child(p[1])))
                        .collect(),
                    otherwise: otherwise.map(|o| Box::new(child(o))),
                }
            }
        }
    }
}

#[cfg(test)]
mod constant_tests {
    use super::*;

    #[test]
    fn constant_slots_preserve_binary64_bits_and_operand_order() {
        let mut constants = Constants::default();
        let term = |x| {
            Expr::apply(
                Op::Times,
                vec![Expr::Number(x), Expr::Symbol(Symbol::Param(0))],
            )
        };
        let cases = [
            0.0,
            -0.0,
            f64::from_bits(0x7ff8_0000_0000_0001),
            f64::from_bits(0x7ff8_0000_0000_0002),
        ];
        for _ in 0..2 {
            for (i, x) in cases.into_iter().enumerate() {
                assert_eq!(
                    constants.materialize(term(x)),
                    Expr::Symbol(Symbol::Constant(index(i)))
                );
            }
        }
        let reversed = Expr::apply(
            Op::Times,
            vec![Expr::Symbol(Symbol::Param(0)), Expr::Number(0.0)],
        );
        assert_eq!(
            constants.materialize(reversed),
            Expr::Symbol(Symbol::Constant(4))
        );
        assert_eq!(constants.exprs.len(), 5);
    }
}
