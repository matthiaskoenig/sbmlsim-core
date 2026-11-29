//! The curves of a group which keeps the output of its simulation, sbmlsim's
//! `fit.reductions` (`kept_group`, `_reduced`, `_interpolated`, `pk_batch`).
//!
//! The condition of such a group simulates the plan of the experiment as it is (the steps of
//! the integrator or its output times), and every selected mapping of it is one curve of a
//! reduction of a column of the condition: a value per simulation of a `Formula` of one
//! reduction (`max`, `min`, `mean`, `at` of a number) times the factor of its declared unit, a
//! parameter of a `PK` observable (the batch of the analysis of pkpdutils, with the doses of
//! the plan, read from the simulation where the dose is a parameter of the fit), a timecourse
//! over the time interpolated at the times of its data, or a timecourse over another column
//! interpolated at the x of its data over the values of that column (a `formula` reduction
//! which interpolates over an argument). The column is a selection, or a formula the model of
//! the fit carries: a timecourse observable without a reduction
//! (`sbmlsim_observable__g<g>__<id>`) or the argument of a reduction which is no selection
//! (`..__<id>__reduced`). What no curve reads is the gap `observable`.

use sbmlsim_fit::{
    Expression, FormulaArgument, FormulaReduction, HostReduction, Interpolation, Op, PkReduction,
    Reduction,
};
use sbmlsim_scan::{
    Assigned, CompiledFormula, CompiledObservable, CompiledObservables, Observable, ObservableKind,
    OutputMode, Plan, reduced_parts, time_tolerance,
};

use crate::document::{FitProblem, Observation};
use crate::linear::TIME;
use crate::names::group_observable;
use crate::noise::{is_log, noise_column};
use crate::plans::MappingPlan;

/// A column the model of the fit carries for the curves of a group.
#[derive(Debug, Clone)]
pub(crate) struct KeptFormula {
    /// The id of the parameter of the assignment rule.
    pub target: String,
    /// The formula of the selections.
    pub formula: String,
    /// The factor of the declared unit of the observable.
    pub factor: f64,
    /// The parameters of the observables the formula reads, by their ids.
    pub names: Vec<(String, String)>,
}

/// The curve of a mapping of a group which keeps its output.
#[derive(Debug, Clone)]
pub(crate) struct KeptCurve {
    /// The mapping.
    pub mapping: usize,
    /// The column the curve reduces.
    pub column: String,
    /// The reduction.
    pub reduction: Reduction,
    /// The times of an interpolation, empty for a reduction to one value.
    pub times: Vec<f64>,
    /// The times of the simulation whose rows the reduction skips, the `skip` of the curve.
    pub skip: Vec<f64>,
}

/// The columns and the curves of a group which keeps its output.
#[derive(Debug, Clone)]
pub(crate) struct KeptGroup {
    /// The columns the model of the fit carries, in the order of what they read.
    pub formulas: Vec<KeptFormula>,
    /// The curve of every selected mapping.
    pub curves: Vec<KeptCurve>,
}

impl KeptGroup {
    /// The columns the condition selects, in the order of the curves, each once.
    pub fn columns(&self) -> Vec<String> {
        let mut columns: Vec<String> = Vec::new();
        for curve in &self.curves {
            let arguments: Vec<&String> = match &curve.reduction {
                Reduction::Formula(formula) => {
                    formula.arguments.iter().map(|a| &a.column).collect()
                }
                Reduction::Pk(pk) => pk.dose_column.iter().collect(),
                Reduction::Host(host) => host.columns.iter().collect(),
                _ => Vec::new(),
            };
            for column in std::iter::once(&curve.column).chain(arguments) {
                if !columns.contains(column) {
                    columns.push(column.clone());
                }
            }
        }
        columns
    }

    /// The curve of a mapping.
    pub fn curve(&self, k: usize) -> &KeptCurve {
        self.curves
            .iter()
            .find(|c| c.mapping == k)
            .expect("a curve of every selected mapping")
    }
}

/// A mapping of a group which keeps its output which no curve reads, the reason.
pub(crate) type KeptGap = String;

struct Builder<'a> {
    group: usize,
    observables: &'a CompiledObservables,
    formulas: Vec<KeptFormula>,
    /// The time shift of the plan, which a reduction reads its times with.
    time_shift: f64,
    /// The times of the changes the group outputs besides its explicit output times, whose
    /// rows a value per simulation skips ([`crate::plans::GroupPlan::added`]).
    skip: Vec<f64>,
}

impl Builder<'_> {
    fn node(&self, name: &str) -> Option<&CompiledObservable> {
        self.observables.nodes.iter().find(|n| n.id() == name)
    }

    /// The column of a name, a selection or a timecourse observable without a reduction.
    fn column_of(&mut self, name: &str) -> Result<String, KeptGap> {
        let Some(node) = self.node(name).cloned() else {
            return Ok(name.to_string());
        };
        let CompiledObservable::Formula {
            formula,
            reductions: 0,
            kind: ObservableKind::Timecourse,
            factor,
            ..
        } = node
        else {
            return Err(format!(
                "the observable '{name}' is no formula of the values at a time, which is a \
                 column of the model of the fit"
            ));
        };
        let compiled = CompiledFormula::new(&formula)?;
        let mut names = Vec::new();
        for symbol in compiled.symbols() {
            if self.node(symbol).is_some() {
                names.push((symbol.clone(), self.column_of(symbol)?));
            }
        }
        let target = group_observable(self.group, name);
        if !self.formulas.iter().any(|f| f.target == target) {
            self.formulas.push(KeptFormula {
                target: target.clone(),
                formula,
                factor,
                names,
            });
        }
        Ok(target)
    }

    /// The column of the argument of a reduction.
    fn argument_of(&mut self, owner: &str, argument: &str) -> Result<String, KeptGap> {
        let stripped = argument.trim();
        let compiled = CompiledFormula::new(argument)?;
        if compiled.symbols() == [stripped.to_string()] && !compiled.reads_time() {
            return self.column_of(stripped);
        }
        let mut names = Vec::new();
        for symbol in compiled.symbols() {
            if self.node(symbol).is_some() {
                names.push((symbol.clone(), self.column_of(symbol)?));
            }
        }
        let target = group_observable(self.group, &format!("{owner}__reduced"));
        if !self.formulas.iter().any(|f| f.target == target) {
            self.formulas.push(KeptFormula {
                target: target.clone(),
                formula: argument.to_string(),
                factor: 1.0,
                names,
            });
        }
        Ok(target)
    }
}

impl Builder<'_> {
    /// The reduction of a `Custom` observable of the group, sbmlsim's function of the host:
    /// its symbols the columns of the condition (selections, or timecourses of formulas the
    /// model of the fit carries), a value per simulation, or a timecourse interpolated at the
    /// times of the curve (`at`).
    fn host(
        &mut self,
        document: &FitProblem,
        id: &str,
        time_shift: f64,
        at: Option<Interpolation>,
    ) -> Result<Reduction, KeptGap> {
        let observable = document.groups[self.group]
            .scan
            .observables
            .iter()
            .find_map(|o| match o {
                Observable::Custom {
                    id: own,
                    symbols,
                    kind,
                    ..
                } if own == id => Some((symbols.clone(), kind.clone())),
                _ => None,
            });
        let Some((symbols, kind)) = observable else {
            return Err(format!("'{id}' is no Custom observable of the group"));
        };
        match (kind.as_str(), at.is_some()) {
            ("scalar", false) | ("timecourse", true) => {}
            ("scalar", true) => {
                return Err(format!(
                    "the Custom observable '{id}' is a value per simulation, which no timecourse \
                     of the data reads"
                ));
            }
            _ => {
                return Err(format!(
                    "the Custom observable '{id}' is a {kind}, which no value per simulation of \
                     the data reads"
                ));
            }
        }
        let mut columns = Vec::with_capacity(symbols.len());
        for symbol in &symbols {
            columns.push(self.column_of(symbol).map_err(|reason| {
                format!("the Custom observable '{id}' reads '{symbol}': {reason}")
            })?);
        }
        Ok(Reduction::Host(Box::new(HostReduction {
            observable: id.to_string(),
            symbols,
            columns,
            factor: 1.0,
            time_shift,
            at,
        })))
    }

    /// The curve of a timecourse of `y` over the column `x` of the mapping `k` at the x of its
    /// data: the formula of `y` (its column, or a formula of columns and of reductions) at every
    /// row interpolated over the values of the column of `x` at the rows, a
    /// [`Interpolation::over`] of an argument of the formula; the reductions of the formula
    /// read the time of the rows shifted by `time_shift`.
    fn over(
        &mut self,
        k: usize,
        x: &str,
        y: &str,
        times: Vec<f64>,
        time_shift: f64,
    ) -> Result<KeptCurve, KeptGap> {
        let over = Interpolation {
            time_shift: 0.0,
            tolerance: 0.0,
            changes: Vec::new(),
            before: None,
            over: None,
        };
        if let Some(CompiledObservable::Custom { id }) = self.node(y) {
            return Err(format!(
                "the Custom observable '{id}' is read over another x than the time, whose rows \
                 its timecourse has no value over"
            ));
        }
        let reduced = match self.node(y) {
            Some(CompiledObservable::Formula {
                formula,
                reductions,
                kind: ObservableKind::Timecourse,
                factor,
                ..
            }) if *reductions > 0 => Some((formula.clone(), *factor)),
            _ => None,
        };
        let (column, mut formula) = match reduced {
            Some((formula, factor)) => {
                match self.formula(y, &formula, factor, time_shift, Some(over))? {
                    (column, Reduction::Formula(formula)) => (column, formula),
                    _ => unreachable!("a formula of reductions is a formula reduction"),
                }
            }
            None => {
                let column = self.column_of(y)?;
                let formula = Box::new(FormulaReduction {
                    factor: 1.0,
                    expression: Expression::Argument(0),
                    arguments: vec![FormulaArgument {
                        column: column.clone(),
                        reduction: None,
                        time: None,
                        skip: Vec::new(),
                    }],
                    at: Some(over),
                });
                (column, formula)
            }
        };
        let x_column = self.column_of(x)?;
        formula.arguments.push(FormulaArgument {
            column: x_column,
            reduction: None,
            time: None,
            skip: Vec::new(),
        });
        let position = formula.arguments.len() - 1;
        if let Some(at) = &mut formula.at {
            at.over = Some(position);
        }
        Ok(KeptCurve {
            mapping: k,
            column,
            reduction: Reduction::Formula(formula),
            times,
            skip: Vec::new(),
        })
    }

    /// The reduction of a formula of reductions and of columns, a value per simulation
    /// without `at`, a timecourse interpolated with it, and the column of the curve (its
    /// first argument).
    fn formula(
        &mut self,
        id: &str,
        formula: &str,
        factor: f64,
        time_shift: f64,
        at: Option<Interpolation>,
    ) -> Result<(String, Reduction), KeptGap> {
        let parts = reduced_parts(formula)?;
        let mut arguments: Vec<FormulaArgument> = Vec::new();
        let mut symbols: Vec<String> = Vec::new();
        // a value per simulation of the plan is reduced without the rows of the changes the
        // timecourses of the group output besides its times, a reduction inside a timecourse
        // over every row of the output of that timecourse
        let skip = if at.is_none() {
            self.skip.clone()
        } else {
            Vec::new()
        };
        self.reductions_into(
            id,
            formula,
            &parts,
            time_shift,
            &skip,
            &mut symbols,
            &mut arguments,
        )?;
        let node = sbmlsim_petab::math::parse(&parts.outer).map_err(|e| e.message)?;
        let reduced = symbols.len();
        let expression = self.expression(&node, formula, &mut symbols, &mut arguments)?;
        if at.is_none() && symbols.len() > reduced {
            return Err(format!(
                "the formula '{formula}' is a value per simulation and reads '{}' outside of a \
                 reduction, a column at a row, which no value per simulation of a curve reads",
                symbols[reduced]
            ));
        }
        let column = arguments
            .first()
            .map(|a| a.column.clone())
            .ok_or_else(|| format!("the formula '{formula}' reads no column"))?;
        Ok((
            column,
            Reduction::Formula(Box::new(FormulaReduction {
                factor,
                expression,
                arguments,
                at,
            })),
        ))
    }

    /// The reductions of a formula (`reduced_parts`) as arguments of a formula reduction, each
    /// under its symbol in `symbols`, which skip the rows at the times `skip`.
    #[allow(clippy::too_many_arguments)]
    fn reductions_into(
        &mut self,
        id: &str,
        formula: &str,
        parts: &sbmlsim_scan::ReducedParts,
        time_shift: f64,
        skip: &[f64],
        symbols: &mut Vec<String>,
        arguments: &mut Vec<FormulaArgument>,
    ) -> Result<(), KeptGap> {
        let several = parts.reductions.len() > 1;
        for (n, (symbol, function, texts)) in parts.reductions.iter().enumerate() {
            let owner = if several {
                format!("{id}__{n}")
            } else {
                id.to_string()
            };
            let column = self.argument_of(&owner, &texts[0])?;
            let (reduction, time) = match function.as_str() {
                "max" => (Reduction::Max { factor: 1.0 }, None),
                "min" => (Reduction::Min { factor: 1.0 }, None),
                "mean" => (
                    Reduction::Mean {
                        factor: 1.0,
                        time_shift,
                    },
                    None,
                ),
                _ => {
                    let when = CompiledFormula::new(&texts[1])?;
                    if !when.symbols().is_empty() || when.reads_time() {
                        return Err(format!(
                            "the formula '{formula}' reads a time of `at` which is no number"
                        ));
                    }
                    (
                        Reduction::At {
                            factor: 1.0,
                            time_shift,
                            tolerance: 0.0,
                            changes: Vec::new(),
                            before: None,
                        },
                        Some(when.evaluate(&[], 0.0)),
                    )
                }
            };
            arguments.push(FormulaArgument {
                column,
                reduction: Some(reduction),
                time,
                skip: skip.to_vec(),
            });
            symbols.push(symbol.clone());
        }
        Ok(())
    }

    /// The expression of an observable which is a value per simulation of the plan (a formula
    /// of reductions of the kind `scalar`), which a timecourse formula of the group reads: its
    /// reductions as arguments of the formula, over the rows of the run without the changes
    /// the group adds (`skip`), its outer formula an expression of them of its own symbols,
    /// times the factor of its declared unit, as sbmlsim evaluates the observable on the run
    /// and the timecourse with its value.
    fn inlined(
        &mut self,
        name: &str,
        formula: &str,
        factor: f64,
        arguments: &mut Vec<FormulaArgument>,
    ) -> Result<Expression, KeptGap> {
        let parts = reduced_parts(formula)?;
        // the symbols of the inner formula, aligned with the arguments
        let mut symbols: Vec<String> = vec![String::new(); arguments.len()];
        let skip = self.skip.clone();
        let time_shift = self.time_shift;
        self.reductions_into(
            name,
            formula,
            &parts,
            time_shift,
            &skip,
            &mut symbols,
            arguments,
        )?;
        let reduced = symbols.len();
        let node = sbmlsim_petab::math::parse(&parts.outer).map_err(|e| e.message)?;
        let expression = self.expression(&node, formula, &mut symbols, arguments)?;
        if symbols.len() > reduced {
            return Err(format!(
                "the observable '{name}' is a value per simulation and reads '{}' outside of a \
                 reduction, a column at a row",
                symbols[reduced]
            ));
        }
        Ok(if factor == 1.0 {
            expression
        } else {
            Expression::Apply {
                op: Op::Times,
                args: vec![Expression::Number(factor), expression],
            }
        })
    }

    /// Whether a formula reads an observable of the group which is a value per simulation of
    /// the plan, which a timecourse formula reads as an inlined expression ([`Self::inlined`]).
    fn reads_scalar(&self, formula: &str) -> bool {
        CompiledFormula::new(formula).is_ok_and(|compiled| {
            compiled
                .symbols()
                .iter()
                .any(|symbol| self.scalar(symbol).is_some())
        })
    }

    /// The formula and the factor of an observable of the group which is a value per simulation
    /// of reductions, `None` for any other name.
    fn scalar(&self, name: &str) -> Option<(String, f64)> {
        match self.node(name) {
            Some(CompiledObservable::Formula {
                formula,
                reductions,
                kind: ObservableKind::Scalar,
                factor,
                ..
            }) if *reductions > 0 => Some((formula.clone(), *factor)),
            _ => None,
        }
    }

    /// The expression of the parse tree of the outer formula: a reduction is its argument, a
    /// symbol a column at a row, the operations the ones the engine evaluates.
    fn expression(
        &mut self,
        node: &sbmlsim_sbml::math::Node,
        formula: &str,
        symbols: &mut Vec<String>,
        arguments: &mut Vec<FormulaArgument>,
    ) -> Result<Expression, KeptGap> {
        use sbmlsim_sbml::math::{Node, Op as Sbml};
        let refused = || {
            format!(
                "the formula '{formula}' applies an operation the engine does not evaluate in a \
                 formula of reductions"
            )
        };
        Ok(match node {
            Node::Number { value, .. } => Expression::Number(*value),
            Node::Symbol(name) => match symbols.iter().position(|s| s == name) {
                Some(at) => Expression::Argument(at),
                None if self.scalar(name).is_some() => {
                    let (inner, factor) = self.scalar(name).expect("a value per simulation");
                    let expression = self.inlined(name, &inner, factor, arguments)?;
                    // the arguments of the inlined observable are no symbols of this formula
                    while symbols.len() < arguments.len() {
                        symbols.push(String::new());
                    }
                    expression
                }
                None => {
                    let column = self.column_of(name)?;
                    arguments.push(FormulaArgument {
                        column,
                        reduction: None,
                        time: None,
                        skip: Vec::new(),
                    });
                    symbols.push(name.clone());
                    Expression::Argument(arguments.len() - 1)
                }
            },
            Node::Apply { op, args } => {
                let op = match (op, args.len()) {
                    (Sbml::Plus, _) => Op::Plus,
                    (Sbml::Minus, _) => Op::Minus,
                    (Sbml::Times, _) => Op::Times,
                    (Sbml::Divide, _) => Op::Divide,
                    (Sbml::Power, _) => Op::Power,
                    (Sbml::Exp, _) => Op::Exp,
                    (Sbml::Ln, _) => Op::Ln,
                    (Sbml::Abs, _) => Op::Abs,
                    (Sbml::Root, 1) => Op::Sqrt,
                    (Sbml::Log, 2) if matches!(&args[0], Node::Number { value, .. } if *value == 10.0) =>
                    {
                        let inner = self.expression(&args[1], formula, symbols, arguments)?;
                        return Ok(Expression::Apply {
                            op: Op::Log10,
                            args: vec![inner],
                        });
                    }
                    _ => return Err(refused()),
                };
                let args = args
                    .iter()
                    .map(|a| self.expression(a, formula, symbols, arguments))
                    .collect::<Result<Vec<_>, _>>()?;
                Expression::Apply { op, args }
            }
            _ => return Err(refused()),
        })
    }
}

/// The column of the curve of a reduction of the host: its first column, or the time of a
/// function which reads none, every condition's first column.
fn host_column(reduction: &Reduction) -> String {
    match reduction {
        Reduction::Host(host) => host
            .columns
            .first()
            .cloned()
            .unwrap_or_else(|| crate::linear::TIME.to_string()),
        _ => unreachable!("a reduction of the host"),
    }
}

/// Checks a dose of a PK observable which is a parameter of the fit, which the analysis reads
/// from the column of its target at every evaluation: sbmlsim sets the parameter wherever the
/// plan sets the target and doses the positive values, so a lower bound which is not positive
/// would change the doses of the analysis in the search, and a plan of output times reads a
/// dose only at a time which is one of them.
fn fitted_dose(document: &FitProblem, plan: &Plan, id: &str, dose: &str) -> Result<(), KeptGap> {
    let factors = crate::build::factors_of(document);
    for (k, parameter) in document.parameters.iter().enumerate() {
        let lower = parameter.lower * factors[k];
        if parameter.target == dose && (lower.is_nan() || lower <= 0.0) {
            return Err(format!(
                "the dose '{dose}' of the PK observable '{id}' is the parameter '{}' of the fit, \
                 whose lower bound {} is not positive: a dose of zero is no dose of the \
                 analysis, whose doses would change in the search",
                parameter.id,
                sbmlsim_stats::python::python_repr(lower)
            ));
        }
    }
    if plan.output == OutputMode::Times {
        let preinit = plan.preinit.iter().map(|a| (plan.start, a));
        let changes = plan
            .events
            .iter()
            .flat_map(|e| e.assignments.iter().map(move |a| (e.time, a)));
        for (time, assignment) in preinit.chain(changes) {
            if assignment.target == dose && !plan.times.contains(&time) {
                return Err(format!(
                    "the dose '{dose}' of the PK observable '{id}' is a parameter of the fit, \
                     which the analysis reads from the simulation at the time {} of the dose, \
                     which is no output time of the simulation",
                    sbmlsim_stats::python::python_repr(time)
                ));
            }
        }
    }
    Ok(())
}

/// The plan with every value of a dose a positive number, sbmlsim's plan with the value of the
/// parameter of the dose: the batch doses at every time the plan sets the dose, whose amounts
/// the engine reads from the simulation.
fn with_doses_set(plan: &Plan, dose: &str) -> Plan {
    let mut plan = plan.clone();
    let preinit = plan.preinit.iter_mut();
    let changes = plan
        .events
        .iter_mut()
        .flat_map(|e| e.assignments.iter_mut());
    for assignment in preinit.chain(changes) {
        if assignment.target == dose {
            assignment.value = Assigned::Number(1.0);
        }
    }
    plan
}

/// The columns and the curves of a group which keeps its output on the plan of a point
/// (without the values of the parameters), sbmlsim's `kept_group`.
///
/// # Errors
///
/// A mapping which no curve reads, with the reason.
#[allow(clippy::too_many_lines)]
pub(crate) fn kept_group(
    document: &FitProblem,
    group: usize,
    selected: &[usize],
    observables: &CompiledObservables,
    plan: &Plan,
    mappings: &[MappingPlan],
    added: &[f64],
) -> Result<KeptGroup, KeptGap> {
    let time_shift = plan.time_shift;
    let mut builder = Builder {
        group,
        observables,
        formulas: Vec::new(),
        time_shift,
        skip: added.to_vec(),
    };
    let changes: Vec<f64> = plan.change_times().iter().map(|t| t + time_shift).collect();
    let targets: Vec<&str> = document
        .parameters
        .iter()
        .map(|p| p.target.as_str())
        .collect();
    let mut curves = Vec::new();
    for &k in selected {
        let mapping = &document.mappings[k];
        let key = &mapping.mapping;
        let over_the_time = mapping.observation == Observation::Timecourse
            && mapping.x.as_ref().is_some_and(|x| x.id == TIME);
        if is_log(document, k) {
            return Err(format!(
                "the noise of the mapping '{key}' is logarithmic, whose logarithm of the \
                 observable a reduction has no row of"
            ));
        }
        if noise_column(document, k).is_some() && !over_the_time {
            return Err(format!(
                "the noise of the mapping '{key}' is a column of the simulation, which a \
                 reduction to one value has no time of"
            ));
        }
        // the column of an observable model, a parameter of the model of the fit of the one row
        // of its placeholders, which the curve interpolates at the times of its data as the
        // column of a selection
        let observable_column = match &mapping.observable_model {
            None => None,
            Some(observable) => {
                if !over_the_time {
                    return Err(format!(
                        "the mapping '{key}' reads an observable model of a group which keeps \
                         its output, which is no timecourse over the time"
                    ));
                }
                let rows = crate::parts::placeholder_rows(observable, mapping.data.y.len())
                    .ok_or_else(|| {
                        format!(
                            "the observable model of the mapping '{key}' has placeholders \
                             without a value per measurement"
                        )
                    })?;
                if rows.len() != 1 {
                    return Err(format!(
                        "the observable model of the mapping '{key}' of a group which keeps its \
                         output has placeholders of {} rows of values, which are {} curves of \
                         a request",
                        rows.len(),
                        rows.len()
                    ));
                }
                Some(crate::parts::observable_names(key, 1).remove(0))
            }
        };
        let y = &mapping.y.id;
        if mapping.observation == Observation::Timecourse {
            let Some(x) = mapping.x.as_ref() else {
                return Err(format!("the mapping '{key}' is a timecourse without an x"));
            };
            if x.id != TIME {
                // a timecourse over another column, interpolated at the x of its data over the
                // values of that column at the rows (`interp1d` of sbmlsim)
                let times = mapping.data.x.clone().unwrap_or_default();
                curves.push(builder.over(k, &x.id, y, times, time_shift)?);
                continue;
            }
            // a timecourse of reductions, or of an observable which is a value per simulation
            let reduced = match builder.node(y).filter(|_| observable_column.is_none()) {
                Some(CompiledObservable::Formula {
                    formula,
                    reductions,
                    kind: ObservableKind::Timecourse,
                    factor,
                    ..
                }) if *reductions > 0 || builder.reads_scalar(formula) => {
                    Some((formula.clone(), *factor))
                }
                _ => None,
            };
            let times = mappings[k]
                .x_at_data
                .clone()
                .or_else(|| mapping.data.x.clone())
                .unwrap_or_default();
            let before = mappings[k]
                .before_change
                .as_ref()
                .filter(|b| b.iter().any(|c| *c >= 0))
                .map(|b| b.iter().map(|c| *c >= 0).collect());
            let tolerance = time_tolerance(plan.start, plan.end);
            if let Some(CompiledObservable::Custom { id }) = builder
                .node(y)
                .filter(|_| observable_column.is_none())
                .cloned()
            {
                // a timecourse of the host, interpolated at the times of its data
                let at = Interpolation {
                    time_shift,
                    tolerance,
                    changes: changes.clone(),
                    before,
                    over: None,
                };
                let reduction = builder.host(document, &id, time_shift, Some(at))?;
                let column = host_column(&reduction);
                curves.push(KeptCurve {
                    mapping: k,
                    column,
                    reduction,
                    times,
                    skip: Vec::new(),
                });
                continue;
            }
            if let Some((formula, factor)) = reduced {
                // a timecourse of the formula at every row of reductions of the whole column,
                // interpolated at the times of its data
                let at = Interpolation {
                    time_shift,
                    tolerance,
                    changes: changes.clone(),
                    before,
                    over: None,
                };
                let (column, reduction) =
                    builder.formula(y, &formula, factor, time_shift, Some(at))?;
                curves.push(KeptCurve {
                    mapping: k,
                    column,
                    reduction,
                    times,
                    skip: Vec::new(),
                });
                continue;
            }
            let column = match &observable_column {
                Some(column) => column.clone(),
                None => builder.column_of(y)?,
            };
            curves.push(KeptCurve {
                mapping: k,
                column,
                reduction: Reduction::At {
                    factor: 1.0,
                    time_shift,
                    tolerance,
                    changes: changes.clone(),
                    before,
                },
                times,
                skip: Vec::new(),
            });
            continue;
        }
        match builder.node(y).cloned() {
            Some(CompiledObservable::Custom { id }) => {
                if !added.is_empty() {
                    return Err(format!(
                        "the mapping '{key}' reads the Custom observable '{id}', a value per \
                         simulation of a group which outputs the times of its changes besides \
                         its output times, which the function of the host would read"
                    ));
                }
                let reduction = builder.host(document, &id, time_shift, None)?;
                curves.push(KeptCurve {
                    mapping: k,
                    column: host_column(&reduction),
                    reduction,
                    times: Vec::new(),
                    skip: Vec::new(),
                });
            }
            Some(CompiledObservable::Formula {
                id,
                formula,
                factor,
                ..
            }) => {
                let parts = reduced_parts(&formula)?;
                if parts.reductions.len() != 1 || parts.outer.trim() != parts.reductions[0].0 {
                    // a formula of several reductions, a value per simulation
                    let (column, reduction) =
                        builder.formula(&id, &formula, factor, time_shift, None)?;
                    curves.push(KeptCurve {
                        mapping: k,
                        column,
                        reduction,
                        times: Vec::new(),
                        skip: Vec::new(),
                    });
                    continue;
                }
                let (_, function, arguments) = &parts.reductions[0];
                let column = builder.argument_of(&id, &arguments[0])?;
                let mut times = Vec::new();
                let reduction = match function.as_str() {
                    "max" => Reduction::Max { factor },
                    "min" => Reduction::Min { factor },
                    "mean" => Reduction::Mean { factor, time_shift },
                    _ => {
                        let when = CompiledFormula::new(&arguments[1])?;
                        if !when.symbols().is_empty() || when.reads_time() {
                            return Err(format!(
                                "the mapping '{key}' reads '{formula}', whose time reads {:?} \
                                 and is no number",
                                when.symbols()
                            ));
                        }
                        times = vec![when.evaluate(&[], 0.0); mapping.data.y.len()];
                        Reduction::At {
                            factor,
                            time_shift,
                            tolerance: 0.0,
                            changes: Vec::new(),
                            before: None,
                        }
                    }
                };
                curves.push(KeptCurve {
                    mapping: k,
                    column,
                    reduction,
                    times,
                    skip: builder.skip.clone(),
                });
            }
            _ => {
                let pk = observables.nodes.iter().find_map(|n| match n {
                    CompiledObservable::Pk {
                        id,
                        selection,
                        dose_target,
                        parameters,
                    } if parameters.iter().any(|p| format!("{id}.{p}") == *y) => {
                        Some((id.clone(), selection.clone(), dose_target.clone()))
                    }
                    _ => None,
                });
                let Some((id, selection, dose)) = pk else {
                    return Err(format!(
                        "the mapping '{key}' reads '{y}', which is no formula of one reduction \
                         and no parameter of a PK observable"
                    ));
                };
                let parameter = y[id.len() + 1..].to_string();
                if parameter == "flags" {
                    return Err(format!(
                        "the mapping '{key}' reads the flags of an analysis"
                    ));
                }
                let column = builder.column_of(&selection)?;
                // a dose which is a parameter of the fit is read from the column of its target
                // at every evaluation, the doses of the batch at the times the plan sets it
                let dose_column = dose.filter(|d| targets.contains(&d.as_str()));
                if dose_column.is_some() && !added.is_empty() {
                    return Err(format!(
                        "the mapping '{key}' reads the PK observable '{id}' of a dose of the \
                         fit in a group which outputs the times of its changes besides its \
                         output times"
                    ));
                }
                let (batch, options) = match &dose_column {
                    None => observables.pk_batch(&id, plan)?,
                    Some(dose) => {
                        fitted_dose(document, plan, &id, dose)?;
                        observables.pk_batch(&id, &with_doses_set(plan, dose))?
                    }
                };
                curves.push(KeptCurve {
                    mapping: k,
                    column,
                    reduction: Reduction::Pk(Box::new(PkReduction {
                        factor: 1.0,
                        time_shift,
                        changes: changes.clone(),
                        parameter,
                        batch,
                        options,
                        dose_column,
                    })),
                    times: Vec::new(),
                    skip: builder.skip.clone(),
                });
            }
        }
    }
    Ok(KeptGroup {
        formulas: builder.formulas,
        curves,
    })
}
