//! The conditions of a request `fit/1`: the request `simulation/1` of the plan of a group (of
//! a point of a scan) at the start of the fit, sbmlsim's `fit_core._conditions_and_curves`
//! with `OptimizationProblem.evaluated_plan` and `executor_core.request_of`.
//!
//! The values of the parameters are applied to the plan first (`start * factor` of their
//! targets), then the values of the point, so a dimension wins over a parameter, and then the
//! end of a group which outputs the times of its data. A pre-initialization whose formula is a
//! linear form over the targets of the parameters, or an expression of them and of numbers
//! (`ke * ke`), becomes a derived value of the condition, which the engine evaluates at the
//! values the optimizer is at, and so is one of the pre-initialization of a steady state, which
//! is applied at the same initialization; a change
//! whose formulas are all linear forms over the entities of the model is written as forms,
//! which the engine evaluates at the change. In a plan where one of them is not, a formula of
//! the time and of the constants of the simulation is folded into its number as sbmlsim folds
//! it, a linear form is a form, and any other formula is an expression of the model of the fit
//! (`names::change_expression`) which a form reads, so the engine evaluates it from its state
//! at the change. A change of the target of a parameter of the fit, which sbmlsim sets to the
//! value of the parameter, is a form of the constant of the model of the fit which holds that
//! value (`names::parameter_holder`), a derived value of the condition.

use sbmlsim_abi::{Change, Form, IntegratorSettings, SimulationRequest};
use sbmlsim_fit::{DerivedRequest, TermRequest};
use sbmlsim_scan::{
    Assigned, Assignment, CompiledFormula, ModelInfo, Plan, TargetKind, base_request,
};

use crate::FitProblemError;
use crate::document::Group;
use crate::linear::{TIME, derived_form, linear_form};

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
/// the condition reads from the search, or an expression of them ([`derived_form`]) (`targets`, the position of the parameter of every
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
        match derived_form(formula.node(), &target_of, &known) {
            None => kept.push(assignment.clone()),
            Some(form) => derived.push(derived_request(&assignment.target, form)),
        }
    }
    // the pre-initialization of a steady state is applied at the one initialization of the
    // simulation with the one of the simulation, so a linear form over the parameters there is
    // a derived value as well, and a target of a parameter there is the parameter itself,
    // which the engine sets at that initialization
    let mut steady_kept: Vec<Assignment> = Vec::new();
    let mut steady_changed = false;
    let plain = steady_numbers(plan);
    if let Some(steady) = &plan.steady_state {
        for assignment in &steady.preinit {
            if targets.iter().any(|(t, _)| *t == assignment.target) {
                steady_changed = true;
                continue;
            }
            let Assigned::Formula(text) = &assignment.value else {
                steady_kept.push(assignment.clone());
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
            let known = |s: &str| steady_known(&sbmlsim_scan::unescaped(s), targets, &plain, model);
            match derived_form(formula.node(), &target_of, &known) {
                None => steady_kept.push(assignment.clone()),
                Some(form) => {
                    steady_changed = true;
                    derived.push(derived_request(&assignment.target, form));
                }
            }
        }
    }
    if derived.is_empty() && !steady_changed {
        return Ok((plan.clone(), derived));
    }
    let mut plan = plan.clone();
    plan.preinit = kept;
    if steady_changed && let Some(steady) = &mut plan.steady_state {
        steady.preinit = steady_kept;
    }
    Ok((plan, derived))
}

/// The derived value of a target of the linear form or the expression of its formula
/// ([`derived_form`]).
fn derived_request(
    target: &str,
    (constant, terms, expression): crate::linear::DerivedForm,
) -> DerivedRequest {
    DerivedRequest {
        target: target.to_string(),
        constant,
        terms: terms
            .into_iter()
            .map(|(parameter, factor)| TermRequest { parameter, factor })
            .collect(),
        expression,
    }
}

/// The numbers both pre-initializations of a plan set (of the simulation and of its steady
/// state, the later of a target winning) with the kind of their target, which a formula of the
/// pre-initialization of a steady state reads, sbmlsim's `plain_values(preinit_targets(plan))`.
pub(crate) fn steady_numbers(plan: &Plan) -> Vec<(String, TargetKind, f64)> {
    let mut plain: Vec<(String, TargetKind, f64)> = Vec::new();
    let steady = plan.steady_state.iter().flat_map(|s| s.preinit.iter());
    for a in plan.preinit.iter().chain(steady) {
        let Some(value) = a.number() else {
            continue;
        };
        match plain.iter_mut().find(|(t, ..)| *t == a.target) {
            Some(entry) => *entry = (a.target.clone(), a.kind, value),
            None => plain.push((a.target.clone(), a.kind, value)),
        }
    }
    plain
}

/// The value of a symbol which is no target of the search in a formula of the
/// pre-initialization of a steady state, sbmlsim's `_preinit_value`: the number a
/// pre-initialization sets for a parameter, else the value as loaded of a constant parameter;
/// `None` (no linear form) for a symbol a pre-initialization sets as anything but a parameter,
/// for a target of the search and for any other symbol.
pub(crate) fn steady_known(
    symbol: &str,
    targets: &[(String, usize)],
    plain: &[(String, TargetKind, f64)],
    model: &ModelInfo,
) -> Option<f64> {
    if targets.iter().any(|(t, _)| t == symbol) {
        return None;
    }
    if let Some((_, kind, value)) = plain.iter().find(|(t, ..)| t == symbol) {
        return (*kind == TargetKind::Parameter).then_some(*value);
    }
    if model.constant_parameter(symbol) {
        return model.loaded_value(symbol);
    }
    None
}

/// The changes of the base plan of a group which set the target of a parameter the condition
/// reads from the search (`targets`), as `(time, target)`: sbmlsim sets the value of the
/// parameter wherever the plan sets its target (`Plan.with_values`), so such a change follows
/// the parameter, while a change a dimension of the point sets at a time (`timed`) is the
/// value of the point.
pub(crate) fn held_changes(
    plan: &Plan,
    targets: &[(String, usize)],
    timed: &[(f64, Vec<(String, f64)>)],
) -> Vec<(f64, String, usize)> {
    let mut held = Vec::new();
    for event in &plan.events {
        for a in &event.assignments {
            let Some((_, parameter)) = targets.iter().find(|(t, _)| *t == a.target) else {
                continue;
            };
            let by_point = timed.iter().any(|(at, values)| {
                *at == event.time && values.iter().any(|(t, _)| *t == a.target)
            });
            if !by_point {
                held.push((event.time, a.target.clone(), *parameter));
            }
        }
    }
    held
}

/// The changes of a request which hold the target of a parameter (`held_changes`) written as
/// the forms of the constant of the model of the fit which holds the value of the parameter
/// (`names::parameter_holder`), which the condition sets as a derived value of that parameter:
/// the engine evaluates the form at the change, so the target takes the value the optimizer is
/// at, where a number would hold the value of the start. The holders are the derived values
/// the caller adds, and their targets.
pub(crate) fn hold(
    request: &mut SimulationRequest,
    held: &[(f64, String, usize)],
) -> Vec<DerivedRequest> {
    let mut holders: Vec<DerivedRequest> = Vec::new();
    for change in &mut request.changes {
        let mut kept: Vec<(String, f64)> = Vec::new();
        for (target, value) in std::mem::take(&mut change.values) {
            let Some((_, _, parameter)) = held
                .iter()
                .find(|(t, h, _)| *t == change.time && *h == target)
            else {
                kept.push((target, value));
                continue;
            };
            let holder = crate::names::parameter_holder(&target);
            change.forms.push(Form {
                target: target.clone(),
                constant: 0.0,
                terms: vec![(holder.clone(), 1.0)],
            });
            if !holders.iter().any(|d| d.target == holder) {
                holders.push(DerivedRequest {
                    target: holder,
                    constant: 0.0,
                    terms: vec![TermRequest {
                        parameter: *parameter,
                        factor: 1.0,
                    }],
                    expression: None,
                });
            }
        }
        change.values = kept;
    }
    holders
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
#[allow(clippy::too_many_arguments)]
pub(crate) fn request_of(
    plan: &Plan,
    model: &ModelInfo,
    selections: &[String],
    settings: &IntegratorSettings,
    constants: &Constants,
    targets: &[(String, usize)],
    expressions: &mut Vec<String>,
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
                    // a formula of the time and of the constants of the simulation folds into
                    // its number, the same at every point of the search
                    let folded: Option<Vec<f64>> = formula
                        .symbols()
                        .iter()
                        .map(|symbol| {
                            if targets.iter().any(|(t, _)| t == symbol) {
                                return None;
                            }
                            constants
                                .is(symbol, model)
                                .then(|| constants.value(symbol, model))
                                .flatten()
                        })
                        .collect();
                    if let Some(read) = folded {
                        values.push((a.target.clone(), formula.evaluate(&read, event.time)));
                        continue;
                    }
                    // a formula which reads the state or a parameter of the fit: a linear form
                    // over the entities is a form, any other formula the expression of the
                    // model of the fit, a parameter of its assignment rule, which the form of
                    // the change reads, so the engine evaluates it from its state at the change
                    if let Some(form) = form_of(a, model, event.time)? {
                        forms.push(form);
                        continue;
                    }
                    let n = match expressions.iter().position(|e| e == text) {
                        Some(n) => n,
                        None => {
                            expressions.push(text.clone());
                            expressions.len() - 1
                        }
                    };
                    forms.push(Form {
                        target: a.target.clone(),
                        constant: 0.0,
                        terms: vec![(crate::names::change_expression(n), 1.0)],
                    });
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

#[cfg(test)]
mod tests {
    use sbmlsim_scan::{OutputMode, SteadyStatePlan};

    use super::*;

    /// A model of the constant parameters `ka`, `ke` and `kx` and the species `S`.
    fn model() -> ModelInfo {
        let sbml = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="m">
    <listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
    <listOfSpecies>
      <species id="S" compartment="c" initialAmount="1" hasOnlySubstanceUnits="true"
               boundaryCondition="false" constant="false"/>
    </listOfSpecies>
    <listOfParameters>
      <parameter id="ka" value="1" constant="true"/>
      <parameter id="ke" value="0.2" constant="true"/>
      <parameter id="kx" value="3" constant="true"/>
    </listOfParameters>
  </model>
</sbml>"#;
        let compiled =
            sbmlsim_compiler::compile(sbml, &sbmlsim_compiler::CompileOptions::default()).unwrap();
        ModelInfo::new(&compiled.description).unwrap()
    }

    fn number(target: &str, kind: TargetKind, value: f64) -> Assignment {
        Assignment {
            target: target.to_string(),
            kind,
            value: Assigned::Number(value),
        }
    }

    fn plan(preinit: Vec<Assignment>, steady: Vec<Assignment>) -> Plan {
        Plan {
            start: 0.0,
            end: 1.0,
            preinit,
            events: Vec::new(),
            steady_state: Some(SteadyStatePlan {
                preinit: steady,
                absolute_tolerance: 1e-8,
                relative_tolerance: 1e-6,
                max_time: 1e8,
            }),
            output: OutputMode::Times,
            times: vec![0.0, 1.0],
            time_shift: 0.0,
            steady_state_output: None,
        }
    }

    #[test]
    fn a_pre_initialization_which_is_no_linear_form_is_a_derived_expression() {
        // `ka = ke * ke + kx` before the initialization of the simulation and of its steady
        // state: the expression of the operations as written over the parameter, the
        // constant parameter its value as loaded, so the engine evaluates it at the values
        // the optimizer is at
        let model = model();
        let targets = vec![("ke".to_string(), 0)];
        let formula = Assignment {
            target: "ka".to_string(),
            kind: TargetKind::Parameter,
            value: Assigned::Formula("ke * ke + kx".to_string()),
        };
        for (main, steady) in [
            (vec![formula.clone()], Vec::new()),
            (Vec::new(), vec![formula]),
        ] {
            let (planned, derived) = derived_of(&plan(main, steady), &targets, &model).unwrap();
            assert_eq!(derived.len(), 1);
            assert!(derived[0].terms.is_empty());
            assert_eq!(derived[0].constant, 0.0);
            let expression = derived[0].expression.as_ref().unwrap();
            let text = serde_json::to_string(expression).unwrap();
            assert_eq!(
                text,
                r#"{"apply":{"op":"plus","args":[{"apply":{"op":"times","args":[{"argument":0},{"argument":0}]}},{"number":3.0}]}}"#
            );
            assert!(planned.preinit.is_empty());
            assert!(planned.steady_state.unwrap().preinit.is_empty());
        }
    }

    #[test]
    fn a_derived_value_of_a_steady_state_reads_the_numbers_of_both_pre_initializations() {
        // sbmlsim folds a formula of the pre-initialization of a steady state with the numbers
        // both pre-initializations set (`_preinit_value`), the later winning, parameters only
        let model = model();
        let targets = vec![("ke".to_string(), 0)];
        let formula = Assignment {
            target: "ka".to_string(),
            kind: TargetKind::Parameter,
            value: Assigned::Formula("2 * ke + kx".to_string()),
        };
        let with = plan(
            vec![number("kx", TargetKind::Parameter, 5.0)],
            vec![formula.clone()],
        );
        let (planned, derived) = derived_of(&with, &targets, &model).unwrap();
        assert_eq!(derived.len(), 1);
        assert_eq!(derived[0].target, "ka");
        assert_eq!(
            derived[0].constant, 5.0,
            "the number of the pre-initialization"
        );
        assert_eq!(derived[0].terms.len(), 1);
        assert_eq!(derived[0].terms[0].factor, 2.0);
        assert!(planned.steady_state.unwrap().preinit.is_empty());
        // without it, the value as loaded of the constant parameter
        let (_, derived) =
            derived_of(&plan(Vec::new(), vec![formula.clone()]), &targets, &model).unwrap();
        assert_eq!(derived[0].constant, 3.0);
        // the number of the steady state itself wins over the one of the simulation
        let both = plan(
            vec![number("kx", TargetKind::Parameter, 5.0)],
            vec![number("kx", TargetKind::Parameter, 7.0), formula.clone()],
        );
        let (_, derived) = derived_of(&both, &targets, &model).unwrap();
        assert_eq!(derived[0].constant, 7.0);
        // a symbol a pre-initialization sets as a species is no number of the formula: no
        // derived value, the formula stays in the plan
        let species = Assignment {
            value: Assigned::Formula("2 * ke + S".to_string()),
            ..formula
        };
        let set = plan(
            vec![number("S", TargetKind::SpeciesAmount, 2.0)],
            vec![species],
        );
        let (planned, derived) = derived_of(&set, &targets, &model).unwrap();
        assert!(derived.is_empty());
        assert_eq!(planned.steady_state.unwrap().preinit.len(), 1);
    }
}
