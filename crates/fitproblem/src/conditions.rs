//! The conditions of a request `fit/1`: the request `simulation/1` of the plan of a group (of
//! a point of a scan) at the start of the fit, sbmlsim's `fit_core._conditions_and_curves`
//! with `OptimizationProblem.evaluated_plan` and `executor_core.request_of`.
//!
//! The values of the parameters are applied to the plan first (`start * factor` of their
//! targets), then the values of the point, so a dimension wins over a parameter, and then the
//! end of a group which outputs the times of its data. A pre-initialization whose formula is a
//! linear form over the targets of the parameters becomes a derived value of the condition,
//! which the engine evaluates at the values the optimizer is at; a change whose formulas are
//! all linear forms over the entities of the model is written as forms, which the engine
//! evaluates at the change.

use sbmlsim_abi::{Change, Form, IntegratorSettings, SimulationRequest};
use sbmlsim_fit::{DerivedRequest, TermRequest};
use sbmlsim_scan::{Assigned, Assignment, CompiledFormula, ModelInfo, Plan, base_request};

use crate::FitProblemError;
use crate::document::Group;
use crate::linear::{TIME, linear_form};

/// The plan of a group at the values of the parameters, sbmlsim's `evaluated_plan`: the values
/// of the parameters (`start * factor` of their targets), then the values of the point, then
/// the end of a group which outputs the times of its data.
pub(crate) fn evaluated_plan(
    plan: &Plan,
    group: &Group,
    starts: &dyn Fn(&str) -> f64,
    point: Option<(&crate::plans::Points, usize)>,
    end: Option<f64>,
    model: &ModelInfo,
) -> Result<Plan, FitProblemError> {
    let values: Vec<(String, f64)> = group
        .targets
        .iter()
        .map(|t| (t.target.clone(), starts(&t.parameter) * t.factor))
        .collect();
    let mut plan = plan.with_values(&values, None, model)?;
    if let Some((points, k)) = point {
        plan = points.plan(&plan, k, model)?;
    }
    if let Some(end) = end {
        plan = crate::plans::until(&plan, end);
    }
    Ok(plan)
}

/// The derived values of a condition and its plan without them, sbmlsim's `_derived_of`: a
/// pre-initialization whose formula is a linear form over the targets of the parameters which
/// the condition reads from the search (`targets`, the position of the parameter of every
/// such target), with the numbers the pre-initialization sets and the constant parameters of
/// the model known.
pub(crate) fn derived_of(
    plan: &Plan,
    targets: &[(String, usize)],
    model: &ModelInfo,
) -> Result<(Plan, Vec<DerivedRequest>), FitProblemError> {
    let numbers: Vec<(&str, f64)> = plan
        .preinit
        .iter()
        .filter_map(|a| a.number().map(|v| (a.target.as_str(), v)))
        .collect();
    let mut kept: Vec<Assignment> = Vec::new();
    let mut derived: Vec<DerivedRequest> = Vec::new();
    for assignment in &plan.preinit {
        let Assigned::Formula(text) = &assignment.value else {
            kept.push(assignment.clone());
            continue;
        };
        let formula = CompiledFormula::new(text).map_err(FitProblemError::document)?;
        let target_of = |s: &str| {
            let symbol = sbmlsim_scan::unescaped(s);
            targets
                .iter()
                .find(|(t, _)| *t == symbol)
                .map(|(_, at)| *at)
        };
        let known = |s: &str| {
            let symbol = sbmlsim_scan::unescaped(s);
            if targets.iter().any(|(t, _)| *t == symbol) {
                return None;
            }
            if let Some((_, v)) = numbers.iter().rev().find(|(t, _)| *t == symbol) {
                return Some(*v);
            }
            if model.constant_parameter(&symbol) {
                return model.loaded_value(&symbol);
            }
            None
        };
        match linear_form(formula.node(), &target_of, &known) {
            None => kept.push(assignment.clone()),
            Some((constant, terms)) => derived.push(DerivedRequest {
                target: assignment.target.clone(),
                constant,
                terms: terms
                    .into_iter()
                    .map(|(parameter, factor)| TermRequest { parameter, factor })
                    .collect(),
            }),
        }
    }
    if derived.is_empty() {
        return Ok((plan.clone(), derived));
    }
    let mut plan = plan.clone();
    plan.preinit = kept;
    Ok((plan, derived))
}

/// The form of an assignment whose formula is a linear form over the entities of the model,
/// sbmlsim's `executor_core.form_of`: a term of the time is folded into the constant at the
/// time of the change; `None` for a number and for a formula which is no such form.
fn form_of(
    assignment: &Assignment,
    model: &ModelInfo,
    time: f64,
) -> Result<Option<Form>, FitProblemError> {
    let Assigned::Formula(text) = &assignment.value else {
        return Ok(None);
    };
    let formula = CompiledFormula::new(text).map_err(FitProblemError::document)?;
    if formula.symbols().is_empty() && !formula.reads_time() {
        return Ok(Some(Form {
            target: assignment.target.clone(),
            constant: formula.evaluate(&[], 0.0),
            terms: Vec::new(),
        }));
    }
    let entities: Vec<String> = formula
        .symbols()
        .iter()
        .filter(|s| *s != TIME && model.is_entity(s))
        .cloned()
        .collect();
    let at_time = entities.len();
    let target_of = |s: &str| {
        if s == TIME {
            return Some(at_time);
        }
        let symbol = sbmlsim_scan::unescaped(s);
        entities.iter().position(|e| *e == symbol)
    };
    let Some((constant, terms)) = linear_form(formula.node(), &target_of, &|_| None) else {
        return Ok(None);
    };
    let per_time = terms
        .iter()
        .find(|(i, _)| *i == at_time)
        .map_or(0.0, |(_, f)| *f);
    Ok(Some(Form {
        target: assignment.target.clone(),
        constant: constant + per_time * time,
        terms: terms
            .into_iter()
            .filter(|(i, _)| *i != at_time)
            .map(|(i, f)| (entities[i].clone(), f))
            .collect(),
    }))
}

/// Whether every formula at a change of a plan is a linear form, sbmlsim's `is_formed`.
pub(crate) fn is_formed(plan: &Plan, model: &ModelInfo) -> Result<bool, FitProblemError> {
    for event in &plan.events {
        for a in &event.assignments {
            if matches!(a.value, Assigned::Formula(_)) && form_of(a, model, event.time)?.is_none() {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// The symbols whose value at a change of a plan is a constant of the simulation, sbmlsim's
/// `_constant_at_the_changes`: the time, and a constant parameter of the model (of no rule and
/// no initial assignment) which no change of the plan sets and its pre-initialization sets by no
/// formula, with the number it has there: the one the pre-initialization (or the one of its
/// steady state) sets, else its value as loaded.
pub(crate) struct Constants {
    assigned: Vec<String>,
    by_formula: Vec<String>,
    numbers: Vec<(String, f64)>,
}

impl Constants {
    /// The constants of a plan, before its derived values are taken out of it.
    pub fn of(plan: &Plan) -> Constants {
        let steady = plan.steady_state.iter().flat_map(|s| s.preinit.iter());
        Constants {
            assigned: plan
                .events
                .iter()
                .flat_map(|e| e.assignments.iter().map(|a| a.target.clone()))
                .collect(),
            by_formula: plan
                .preinit
                .iter()
                .filter(|a| matches!(a.value, Assigned::Formula(_)))
                .map(|a| a.target.clone())
                .collect(),
            numbers: plan
                .preinit
                .iter()
                .chain(steady)
                .filter_map(|a| a.number().map(|v| (a.target.clone(), v)))
                .collect(),
        }
    }

    /// Whether a symbol is a constant at the changes.
    pub fn is(&self, symbol: &str, model: &ModelInfo) -> bool {
        symbol == TIME
            || (model.constant_parameter(symbol)
                && !self.assigned.iter().any(|t| t == symbol)
                && !self.by_formula.iter().any(|t| t == symbol))
    }

    /// The value of a constant at the changes.
    fn value(&self, symbol: &str, model: &ModelInfo) -> Option<f64> {
        match self.numbers.iter().rev().find(|(t, _)| t == symbol) {
            Some((_, v)) => Some(*v),
            None => model.loaded_value(symbol),
        }
    }
}

/// The request `simulation/1` of a plan, sbmlsim's `request_of` with forms: the formulas at a
/// change written as forms when every one of them is a linear form, else folded: a formula of
/// the time and of the constants of the simulation (`constants`, of the plan before its derived
/// values were taken out) is evaluated into the number the fold of sbmlsim gives, the same at
/// every point of the search.
///
/// # Errors
///
/// A plan the engine does not simulate (see [`base_request`]), and a formula at a change which
/// reads the state of the model and is no form, whose fold simulates the segment before it.
pub(crate) fn request_of(
    plan: &Plan,
    model: &ModelInfo,
    selections: &[String],
    settings: &IntegratorSettings,
    constants: &Constants,
) -> Result<SimulationRequest, FitProblemError> {
    let mut request = base_request(plan, model, selections, settings)?;
    let formed = is_formed(plan, model)?;
    for event in &plan.events {
        let mut values: Vec<(String, f64)> = Vec::new();
        let mut forms: Vec<Form> = Vec::new();
        for a in &event.assignments {
            match &a.value {
                Assigned::Number(x) => values.push((a.target.clone(), *x)),
                Assigned::Formula(text) => {
                    if formed {
                        forms.push(form_of(a, model, event.time)?.expect("a formed plan"));
                        continue;
                    }
                    let formula = CompiledFormula::new(text).map_err(FitProblemError::document)?;
                    let mut read = Vec::with_capacity(formula.symbols().len());
                    for symbol in formula.symbols() {
                        let value = constants
                            .is(symbol, model)
                            .then(|| constants.value(symbol, model))
                            .flatten();
                        let Some(value) = value else {
                            return Err(FitProblemError::unsupported(format!(
                                "the formula '{text}' of '{}' at the time {} reads the state of \
                                 the model and is no linear form, so its value is the fold of a \
                                 simulation of the segment before the change, which the planner \
                                 of a fit does not simulate",
                                a.target, event.time
                            )));
                        };
                        read.push(value);
                    }
                    values.push((a.target.clone(), formula.evaluate(&read, event.time)));
                }
            }
        }
        request.changes.push(Change {
            time: event.time,
            values,
            forms,
            ..Change::default()
        });
    }
    Ok(request)
}
