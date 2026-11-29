//! The curves of a group which keeps the output of its simulation, sbmlsim's
//! `fit.reductions` (`kept_group`, `_reduced`, `_interpolated`, `pk_batch`).
//!
//! The condition of such a group simulates the plan of the experiment as it is (the steps of
//! the integrator or its output times), and every selected mapping of it is one curve of a
//! reduction of a column of the condition: a value per simulation of a `Formula` of one
//! reduction (`max`, `min`, `mean`, `at` of a number) times the factor of its declared unit, a
//! parameter of a `PK` observable (the batch of the analysis of pkpdutils, with the doses of
//! the plan), or a timecourse over the time interpolated at the times of its data. The column
//! is a selection, or a formula the model of the fit carries: a timecourse observable without
//! a reduction (`sbmlsim_observable__g<g>__<id>`) or the argument of a reduction which is no
//! selection (`..__<id>__reduced`). What no curve reads is the gap `observable`.

use sbmlsim_fit::{PkReduction, Reduction};
use sbmlsim_scan::{
    CompiledFormula, CompiledObservable, CompiledObservables, ObservableKind, Plan, reduced_parts,
    time_tolerance,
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
            if !columns.contains(&curve.column) {
                columns.push(curve.column.clone());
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

/// The columns and the curves of a group which keeps its output on the plan of a point
/// (without the values of the parameters), sbmlsim's `kept_group`.
///
/// # Errors
///
/// A mapping which no curve reads, with the reason.
pub(crate) fn kept_group(
    document: &FitProblem,
    group: usize,
    selected: &[usize],
    observables: &CompiledObservables,
    plan: &Plan,
    mappings: &[MappingPlan],
) -> Result<KeptGroup, KeptGap> {
    let mut builder = Builder {
        group,
        observables,
        formulas: Vec::new(),
    };
    let time_shift = plan.time_shift;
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
        if mapping.observable_model.is_some() {
            return Err(format!(
                "the mapping '{key}' reads an observable model of a group which keeps its output"
            ));
        }
        if is_log(document, k) || noise_column(document, k).is_some() {
            return Err(format!(
                "the noise of the mapping '{key}' is logarithmic or a column of the \
                 simulation, which a reduction has no row of"
            ));
        }
        let y = &mapping.y.id;
        if mapping.observation == Observation::Timecourse {
            if mapping.x.as_ref().is_none_or(|x| x.id != TIME) {
                return Err(format!(
                    "the mapping '{key}' is over another x than the time"
                ));
            }
            let column = builder.column_of(y)?;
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
            curves.push(KeptCurve {
                mapping: k,
                column,
                reduction: Reduction::At {
                    factor: 1.0,
                    time_shift,
                    tolerance: time_tolerance(plan.start, plan.end),
                    changes: changes.clone(),
                    before,
                },
                times,
            });
            continue;
        }
        match builder.node(y).cloned() {
            Some(CompiledObservable::Formula {
                id,
                formula,
                factor,
                ..
            }) => {
                let parts = reduced_parts(&formula)?;
                if parts.reductions.len() != 1 || parts.outer.trim() != parts.reductions[0].0 {
                    return Err(format!(
                        "the mapping '{key}' reads '{formula}', which is no single reduction \
                         of a column"
                    ));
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
                if let Some(dose) = dose.filter(|d| targets.contains(&d.as_str())) {
                    return Err(format!(
                        "the dose '{dose}' of the PK observable '{id}' is a parameter of the \
                         fit, which the batch of a request holds at a value"
                    ));
                }
                let parameter = y[id.len() + 1..].to_string();
                if parameter == "flags" {
                    return Err(format!(
                        "the mapping '{key}' reads the flags of an analysis"
                    ));
                }
                let column = builder.column_of(&selection)?;
                let (batch, options) = observables.pk_batch(&id, plan)?;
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
                    })),
                    times: Vec::new(),
                });
            }
        }
    }
    Ok(KeptGroup {
        formulas: builder.formulas,
        curves,
    })
}
