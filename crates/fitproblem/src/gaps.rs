//! The gaps of a problem: what keeps it out of the fit of the engine, sbmlsim's
//! `fit_core.gaps_of`, by the codes and in the words of sbmlsim.
//!
//! A problem with gaps is refused; nothing is fitted with other residuals than the ones of
//! sbmlsim. The checks are the ones of sbmlsim 0.57 with the bindings of this release, in its
//! order: the objective (a log kind of a measurement which is not positive, the scale of a
//! noise which is no column, the priors the engine does not evaluate), the loss function and
//! the residuals of least squares, the parameters (an external target, the targets of the
//! groups, the bounds), the values which follow a parameter but are numbers of a request
//! (`parameter_value`), the formulas at a change which are folded into a number of the start
//! (`change_value`) and the data of every group (an observable which no curve reads, the
//! weights).

use sbmlsim_scan::{Assigned, Assignment, CompiledFormula, ModelInfo, Plan};
use sbmlsim_stats::python::{python_repr, python_str_list};

use crate::conditions::evaluated_plan;
use crate::document::{FitProblem, Kind, Loss, Objective, PlaceholderValue, Residual};
use crate::entities::{Entities, Symbols, add_observable};
use crate::error::Gap;
use crate::kept::kept_group;
use crate::linear::{TIME, linear_form};
use crate::noise::{noise_column, sends_likelihood};
use crate::parts::{parts_of, placeholder_rows};
use crate::plans::{GroupPlan, MappingPlan};

/// The kinds of the priors the engine evaluates, sorted, sbmlsim's `ENGINE_PRIORS`.
const ENGINE_PRIORS: [&str; 6] = [
    "laplace",
    "log-laplace",
    "log-normal",
    "log-uniform",
    "normal",
    "uniform",
];

/// What the gaps of a document read of it, resolved.
pub(crate) struct Inputs<'a> {
    pub document: &'a FitProblem,
    pub groups: &'a [GroupPlan],
    pub mappings: &'a [MappingPlan],
    pub infos: &'a [ModelInfo],
    pub sbml: &'a [sbmlsim_sbml::Document],
}

impl Inputs<'_> {
    fn model_of(&self, g: usize) -> usize {
        let id = &self.document.groups[g].model;
        self.document
            .models
            .iter()
            .position(|m| m == id)
            .expect("a model of the document")
    }

    fn training(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.document.mappings.len())
            .filter(|&k| self.document.mappings[k].kind == Kind::Training)
    }

    fn group_training(&self, g: usize) -> Vec<usize> {
        self.document.groups[g]
            .mappings
            .iter()
            .copied()
            .filter(|&k| self.document.mappings[k].kind == Kind::Training)
            .collect()
    }

    fn factors(&self) -> Vec<f64> {
        let document = self.document;
        let mut factors = vec![1.0; document.parameters.len()];
        for group in &document.groups {
            for target in &group.targets {
                if let Some(k) = document
                    .parameters
                    .iter()
                    .position(|p| p.id == target.parameter)
                {
                    factors[k] = target.factor;
                }
            }
        }
        factors
    }

    /// The entity of every parameter, a later parameter of a target winning.
    fn targets(&self) -> Vec<(String, usize)> {
        let mut targets: Vec<(String, usize)> = Vec::new();
        for (at, p) in self.document.parameters.iter().enumerate() {
            match targets.iter_mut().find(|(t, _)| *t == p.target) {
                Some(entry) => entry.1 = at,
                None => targets.push((p.target.clone(), at)),
            }
        }
        targets
    }

    /// The plan of a group at the start of the fit, of the first point of a scan.
    fn plan_at_start(&self, g: usize, factor: f64, offset: f64) -> Option<Plan> {
        let gp = &self.groups[g];
        let document = self.document;
        let starts = |pid: &str| {
            document
                .parameters
                .iter()
                .find(|p| p.id == pid)
                .map_or(f64::NAN, |p| factor * p.start + offset)
        };
        evaluated_plan(
            &gp.plan,
            &document.groups[g],
            &starts,
            gp.points.as_ref().map(|p| (p, 0)),
            gp.end,
            &self.infos[self.model_of(g)],
        )
        .ok()
    }
}

/// The gaps of a problem, empty for a problem the engine fits, see the module.
pub(crate) fn gaps_of(inputs: &Inputs<'_>) -> Vec<Gap> {
    let document = inputs.document;
    let objective = objective_gaps(inputs);
    if !objective.is_empty() {
        return objective;
    }
    if document.settings.objective == Objective::LeastSquares {
        let settings = &document.settings;
        if settings.loss_function != Loss::Linear {
            let name = match settings.loss_function {
                Loss::SoftL1 => "soft_l1",
                Loss::Cauchy => "cauchy",
                Loss::Arctan => "arctan",
                Loss::Linear => "linear",
            };
            return vec![Gap::new(
                "loss_function",
                format!(
                    "the residuals of the fit go through the loss function '{name}', which the \
                     engine does not apply"
                ),
            )];
        }
        if !matches!(settings.residual, Residual::Absolute | Residual::Normalized) {
            let name = match settings.residual {
                Residual::AbsoluteToBaseline => "absolute_to_baseline",
                _ => "normalized_to_baseline",
            };
            return vec![Gap::new(
                "residual",
                format!(
                    "the residuals of the fit are '{name}', which subtract a baseline of the \
                     simulation"
                ),
            )];
        }
    }
    let mut gaps = Vec::new();
    for parameter in &document.parameters {
        if parameter.external {
            gaps.push(Gap::new(
                "parameter",
                format!(
                    "the parameter '{}' writes '{}', which is no entity of the model",
                    parameter.id, parameter.target
                ),
            ));
        }
    }
    gaps.extend(bound_gaps(inputs));
    gaps.extend(value_gaps(inputs));
    gaps.extend(fold_gaps(inputs));
    for g in 0..document.groups.len() {
        let training = inputs.group_training(g);
        if training.is_empty() {
            continue;
        }
        gaps.extend(group_gaps(inputs, g, &training));
    }
    gaps
}

/// The gaps of the objective, sbmlsim's `_gaps_of_the_objective`.
fn objective_gaps(inputs: &Inputs<'_>) -> Vec<Gap> {
    let document = inputs.document;
    if document.settings.objective == Objective::LeastSquares {
        return Vec::new();
    }
    let mut gaps = Vec::new();
    for k in inputs.training() {
        let mapping = &document.mappings[k];
        let key = &mapping.id;
        if crate::noise::is_log(document, k)
            && let Some(at) = mapping.data.y.iter().position(|y| y.is_nan() || *y <= 0.0)
        {
            gaps.push(Gap::new(
                "objective",
                format!(
                    "the noise of '{key}' is '{}' and its measurement at the position {at} is \
                     {}, which is no value of a logarithmic density",
                    noise_name(mapping.noise.distribution),
                    python_repr(mapping.data.y[at])
                ),
            ));
            continue;
        }
        if !sends_likelihood(document, k) || noise_column(document, k).is_none() {
            continue;
        }
        let noise = &mapping.noise;
        let formula = crate::document::ObservableModel {
            formula: noise.formula.clone(),
            placeholders: noise.placeholders.clone(),
            placeholder_values: noise.placeholder_values.clone(),
            unit: None,
        };
        let rows = placeholder_rows(&formula, mapping.data.y.len());
        if rows.as_ref().is_none_or(|r| r.len() != 1) {
            gaps.push(Gap::new(
                "objective",
                format!(
                    "the scale of the noise of '{key}', '{}', has the placeholders {} without \
                     one value per measurement, and a column of the simulation is one value",
                    noise.formula,
                    python_str_list(&noise.placeholders)
                ),
            ));
            continue;
        }
        if let Some(observable) = &noise.observable
            && parts_of(document, k).len() > 1
        {
            gaps.push(Gap::new(
                "objective",
                format!(
                    "the scale of the noise of '{key}', '{}', reads the observable \
                     '{observable}', whose placeholders have a value per measurement, so it is \
                     no one column of the simulation",
                    noise.formula
                ),
            ));
            continue;
        }
        let symbols = Symbols::new(&inputs.sbml[inputs.model_of(mapping.group)]);
        let rows = rows.expect("one row");
        if let Err(err) = add_observable(
            "noise",
            &formula,
            &rows[0],
            &symbols,
            &mut Entities::default(),
            &[],
        ) {
            gaps.push(Gap::new(
                "objective",
                format!(
                    "the scale of the noise of '{key}', '{}', is no entity of the model of the \
                     fit: {}",
                    noise.formula, err.message
                ),
            ));
        }
    }
    if document.settings.objective == Objective::Posterior {
        let priors = prior_gaps(inputs);
        if !priors.is_empty() {
            gaps.extend(priors);
        }
    }
    gaps
}

/// The name of a noise distribution.
fn noise_name(kind: sbmlsim_fit::NoiseKind) -> &'static str {
    match kind {
        sbmlsim_fit::NoiseKind::Normal => "normal",
        sbmlsim_fit::NoiseKind::LogNormal => "log-normal",
        sbmlsim_fit::NoiseKind::Laplace => "laplace",
        sbmlsim_fit::NoiseKind::LogLaplace => "log-laplace",
    }
}

/// The text python gives a double in a list or an f-string, `str` of a float.
fn number(x: f64) -> String {
    python_repr(x)
}

/// The gaps of the priors of a posterior, sbmlsim's `_gaps_of_the_priors`.
fn prior_gaps(inputs: &Inputs<'_>) -> Vec<Gap> {
    let factors = inputs.factors();
    let mut gaps = Vec::new();
    for (k, parameter) in inputs.document.parameters.iter().enumerate() {
        let Some(prior) = &parameter.prior else {
            continue;
        };
        let kind = prior.distribution.as_str();
        if !ENGINE_PRIORS.contains(&kind) {
            gaps.push(Gap::new(
                "objective",
                format!(
                    "the prior of '{}' is '{kind}', whose log density is no expression of the \
                     contract 'fit/1'; the engine evaluates the priors {}",
                    parameter.id,
                    python_str_list(&ENGINE_PRIORS)
                ),
            ));
            continue;
        }
        let (low, high) = match kind {
            "normal" | "laplace" => (f64::NEG_INFINITY, f64::INFINITY),
            "log-normal" | "log-laplace" => (f64::from_bits(1), f64::INFINITY),
            _ => (
                prior.parameters.first().copied().unwrap_or(f64::NAN),
                prior.parameters.get(1).copied().unwrap_or(f64::NAN),
            ),
        };
        let (lower, upper) = (parameter.lower, parameter.upper);
        if lower < low || upper > high {
            gaps.push(Gap::new(
                "objective",
                format!(
                    "the density of the prior of '{}' is zero between its bounds [{}, {}], which \
                     the support [{}, {}] of its '{kind}' prior does not cover: such a row is a \
                     penalty in python and no number of a request",
                    parameter.id,
                    number(lower),
                    number(upper),
                    number(low),
                    number(high)
                ),
            ));
        }
        if factors[k] != 1.0 {
            gaps.push(Gap::new(
                "objective",
                format!(
                    "the prior of '{}' is a distribution of the value of the parameter, and the \
                     factor {} of the unit of its target '{}' carries that value into the \
                     model, where the engine holds it",
                    parameter.id,
                    number(factors[k]),
                    parameter.target
                ),
            ));
        }
    }
    gaps
}

/// The gaps of the bounds, sbmlsim's `_gaps_of_the_bounds`.
fn bound_gaps(inputs: &Inputs<'_>) -> Vec<Gap> {
    let factors = inputs.factors();
    let mut gaps = Vec::new();
    for (k, parameter) in inputs.document.parameters.iter().enumerate() {
        let lower = parameter.lower * factors[k];
        let upper = parameter.upper * factors[k];
        let bounds = format!("[{}, {}]", number(lower), number(upper));
        if !lower.is_finite() || !upper.is_finite() {
            gaps.push(Gap::new(
                "parameter",
                format!(
                    "the parameter '{}' has the bounds {bounds}, and an optimizer of the engine \
                     searches between finite bounds",
                    parameter.id
                ),
            ));
        } else if lower >= upper {
            gaps.push(Gap::new(
                "parameter",
                format!(
                    "the parameter '{}' has the bounds {bounds}, which are not increasing",
                    parameter.id
                ),
            ));
        } else if parameter.scale != sbmlsim_fit::Scale::Lin && lower <= 0.0 {
            let scale = if parameter.scale == sbmlsim_fit::Scale::Log {
                "log"
            } else {
                "log10"
            };
            gaps.push(Gap::new(
                "parameter",
                format!(
                    "the parameter '{}' is searched on the scale '{scale}' and has the lower \
                     bound {}, which is not positive",
                    parameter.id,
                    number(lower)
                ),
            ));
        }
    }
    gaps
}

/// The assignments of a plan which a parameter of the condition cannot override, by where they
/// are: the pre-initialization of a steady state and every change (`_held_values`).
fn held(plan: &Plan) -> Vec<(Assignment, String)> {
    let mut held = Vec::new();
    if let Some(steady) = &plan.steady_state {
        for a in &steady.preinit {
            held.push((
                a.clone(),
                "before the initialization of its steady state".to_string(),
            ));
        }
    }
    for event in &plan.events {
        for a in &event.assignments {
            held.push((a.clone(), format!("at the time {}", number(event.time))));
        }
    }
    held
}

/// The place of an assignment of a plan, `PlaceKind` of sbmlsim.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Preinit,
    Change,
    Other,
}

/// Every assignment of a plan, where it is and its kind of place (`_plan_formulas`).
fn places(plan: &Plan) -> Vec<(Assignment, String, Place)> {
    let mut out: Vec<(Assignment, String, Place)> = plan
        .preinit
        .iter()
        .map(|a| {
            (
                a.clone(),
                "before the initialization".to_string(),
                Place::Preinit,
            )
        })
        .collect();
    if let Some(steady) = &plan.steady_state {
        for a in &steady.preinit {
            out.push((
                a.clone(),
                "before the initialization of its steady state".to_string(),
                Place::Other,
            ));
        }
    }
    for event in &plan.events {
        for a in &event.assignments {
            out.push((
                a.clone(),
                format!("at the time {}", number(event.time)),
                Place::Change,
            ));
        }
    }
    out
}

/// Whether every formula at a change of a plan is a linear form over the entities.
fn is_formed(plan: &Plan, model: &ModelInfo) -> bool {
    plan.events.iter().all(|event| {
        event.assignments.iter().all(|a| match &a.value {
            Assigned::Number(_) => true,
            Assigned::Formula(text) => CompiledFormula::new(text).is_ok_and(|f| {
                if f.symbols().is_empty() && !f.reads_time() {
                    return true;
                }
                let entities: Vec<&String> = f
                    .symbols()
                    .iter()
                    .filter(|s| *s != TIME && model.is_entity(s))
                    .collect();
                let at = |s: &str| {
                    if s == TIME {
                        return Some(entities.len());
                    }
                    let s = sbmlsim_scan::unescaped(s);
                    entities.iter().position(|e| **e == s)
                };
                linear_form(f.node(), &at, &|_| None).is_some()
            }),
        })
    })
}

/// The targets a group reads from the search, sbmlsim's `_free_targets`.
fn free_targets(inputs: &Inputs<'_>, g: usize) -> Vec<(String, usize)> {
    let targets = inputs.targets();
    match &inputs.groups[g].points {
        None => targets,
        Some(points) => {
            let pinned = points.values(0).values;
            targets
                .into_iter()
                .filter(|(t, _)| !pinned.iter().any(|(p, _)| p == t))
                .collect()
        }
    }
}

/// The gaps of the values which follow a parameter, sbmlsim's `_gaps_of_the_values`.
fn value_gaps(inputs: &Inputs<'_>) -> Vec<Gap> {
    let document = inputs.document;
    let targets = inputs.targets();
    let mut gaps = Vec::new();
    let mut found: Vec<(String, usize, String, usize)> = Vec::new();
    for g in 0..document.groups.len() {
        if inputs.group_training(g).is_empty() {
            continue;
        }
        let Some(plan) = inputs.plan_at_start(g, 1.0, 0.0) else {
            continue;
        };
        let model = &inputs.infos[inputs.model_of(g)];
        let formed = is_formed(&plan, model);
        let mut held_values = held(&plan);
        if inputs.groups[g].points.is_some()
            && let Some(other) = inputs.plan_at_start(g, 2.0, 1.0)
        {
            let moved = held(&other);
            held_values = held_values
                .into_iter()
                .zip(moved)
                .filter(|((a, _), (b, _))| a.value != b.value)
                .map(|(a, _)| a)
                .collect();
        }
        for (assignment, at) in held_values {
            if !targets.iter().any(|(t, _)| *t == assignment.target) {
                continue;
            }
            match found.iter_mut().find(|(t, ..)| *t == assignment.target) {
                Some(entry) => entry.3 += 1,
                None => found.push((assignment.target.clone(), g, at, 1)),
            }
        }
        let free = free_targets(inputs, g);
        let numbers: Vec<(&str, f64)> = plan
            .preinit
            .iter()
            .filter_map(|a| a.number().map(|v| (a.target.as_str(), v)))
            .collect();
        for (assignment, at, place) in places(&plan) {
            let Assigned::Formula(text) = &assignment.value else {
                continue;
            };
            let Ok(formula) = CompiledFormula::new(text) else {
                continue;
            };
            let mut read: Vec<&String> = formula
                .symbols()
                .iter()
                .filter(|s| free.iter().any(|(t, _)| t == *s))
                .collect();
            read.sort();
            if read.is_empty() {
                continue;
            }
            if place == Place::Change && formed {
                continue;
            }
            if place == Place::Preinit {
                let target_of = |s: &str| {
                    let s = sbmlsim_scan::unescaped(s);
                    free.iter().find(|(t, _)| *t == s).map(|(_, i)| *i)
                };
                let known = |s: &str| {
                    let s = sbmlsim_scan::unescaped(s);
                    if free.iter().any(|(t, _)| *t == s) {
                        return None;
                    }
                    if let Some((_, v)) = numbers.iter().rev().find(|(t, _)| *t == s) {
                        return Some(*v);
                    }
                    model
                        .constant_parameter(&s)
                        .then(|| model.loaded_value(&s))
                        .flatten()
                };
                if linear_form(formula.node(), &target_of, &known).is_some() {
                    continue;
                }
            }
            let names: Vec<String> = read.iter().map(|s| format!("'{s}'")).collect();
            gaps.push(Gap::new(
                "parameter_value",
                format!(
                    "the simulation of the group {g} sets '{}' {at} to '{text}', which reads the \
                     parameter{} {} of the fit: a value of a request of the engine is a number, \
                     which would hold it where the fit started",
                    assignment.target,
                    if read.len() > 1 { "s" } else { "" },
                    names.join(", ")
                ),
            ));
        }
    }
    for (target, g, at, n) in found {
        let place = if n == 1 {
            at
        } else {
            format!("at {n} values, the first of them {at},")
        };
        let pid = &document.parameters[targets.iter().find(|(t, _)| *t == target).unwrap().1].id;
        gaps.push(Gap::new(
            "parameter_value",
            format!(
                "the parameter '{pid}' writes '{target}', which the simulation of the group {g} \
                 sets {place} as well: a value of a request of the engine is a number, and the \
                 parameter of the condition overrides the pre-initialization of the request \
                 alone, so the value would hold the target where the fit started"
            ),
        ));
    }
    gaps
}

/// The gaps of the formulas at a change which are folded, sbmlsim's `_gaps_at_the_folds`.
fn fold_gaps(inputs: &Inputs<'_>) -> Vec<Gap> {
    let document = inputs.document;
    let targets = inputs.targets();
    let mut found: Vec<(String, String, usize, f64, Vec<String>, usize)> = Vec::new();
    for g in 0..document.groups.len() {
        if inputs.group_training(g).is_empty() {
            continue;
        }
        let Some(plan) = inputs.plan_at_start(g, 1.0, 0.0) else {
            continue;
        };
        let model = &inputs.infos[inputs.model_of(g)];
        let assigned: Vec<&str> = plan
            .events
            .iter()
            .flat_map(|e| e.assignments.iter().map(|a| a.target.as_str()))
            .collect();
        let by_formula: Vec<&str> = plan
            .preinit
            .iter()
            .filter(|a| matches!(a.value, Assigned::Formula(_)))
            .map(|a| a.target.as_str())
            .collect();
        let constant = |s: &str| {
            s == TIME
                || (model.constant_parameter(s)
                    && !assigned.contains(&s)
                    && !by_formula.contains(&s))
        };
        let formed = is_formed(&plan, model);
        for event in &plan.events {
            for a in &event.assignments {
                let Assigned::Formula(text) = &a.value else {
                    continue;
                };
                let Ok(formula) = CompiledFormula::new(text) else {
                    continue;
                };
                let mut read: Vec<String> = formula
                    .symbols()
                    .iter()
                    .filter(|s| !constant(s) && !targets.iter().any(|(t, _)| t == *s))
                    .cloned()
                    .collect();
                read.sort();
                if read.is_empty() || formed {
                    continue;
                }
                match found
                    .iter_mut()
                    .find(|(t, f, ..)| *t == a.target && f == text)
                {
                    Some(entry) => entry.5 += 1,
                    None => found.push((a.target.clone(), text.clone(), g, event.time, read, 1)),
                }
            }
        }
    }
    found
        .into_iter()
        .map(|(target, formula, g, time, read, n)| {
            let at = if n == 1 {
                format!("at the time {}", number(time))
            } else {
                format!(
                    "at {n} changes, the first of the group {g} at the time {},",
                    number(time)
                )
            };
            let names: Vec<String> = read.iter().map(|s| format!("'{s}'")).collect();
            Gap::new(
                "change_value",
                format!(
                    "the simulation of the group {g} sets '{target}' {at} to '{formula}', which \
                     reads {} of its simulation: the executor folds such a formula into the \
                     number it has where the request was built, which would hold the change \
                     there",
                    names.join(", ")
                ),
            )
        })
        .collect()
}

/// The gaps of a group and of its training data, sbmlsim's `_gaps_of_a_group`.
fn group_gaps(inputs: &Inputs<'_>, g: usize, training: &[usize]) -> Vec<Gap> {
    let document = inputs.document;
    let gp = &inputs.groups[g];
    let mut gaps = Vec::new();
    if let Some(observables) = &gp.kept {
        let model = &inputs.infos[inputs.model_of(g)];
        let reason = gp
            .point_plan(0, model)
            .map_err(|e| e.message)
            .and_then(|plan| kept_group(document, g, training, observables, &plan, inputs.mappings))
            .err();
        if let Some(reason) = reason {
            gaps.push(Gap::new(
                "observable",
                format!(
                    "the data of the group {g} is read from observables of its experiment which \
                     need the output of its simulation: {reason}"
                ),
            ));
        }
    }
    for &k in training {
        if gp.kept.is_none()
            && let Some(gap) = observable_gap(inputs, k)
        {
            gaps.push(gap);
            continue;
        }
        gaps.extend(weight_gaps(inputs, k));
    }
    gaps
}

/// The gap of the observable model of a mapping, sbmlsim's `_gap_of_an_observable`.
fn observable_gap(inputs: &Inputs<'_>, k: usize) -> Option<Gap> {
    let mapping = &inputs.document.mappings[k];
    let observable = mapping.observable_model.as_ref()?;
    let key = &mapping.mapping;
    let Some(rows) = placeholder_rows(observable, mapping.data.y.len()) else {
        return Some(Gap::new(
            "observable",
            format!(
                "the observable of the mapping '{key}' has the placeholders {} without a value \
                 per measurement",
                python_str_list(&observable.placeholders)
            ),
        ));
    };
    let symbols = Symbols::new(&inputs.sbml[inputs.model_of(mapping.group)]);
    for row in &rows {
        let values: Vec<PlaceholderValue> = row.clone();
        if let Err(err) = add_observable(
            &crate::names::observable_id(key),
            observable,
            &values,
            &symbols,
            &mut Entities::default(),
            &[],
        ) {
            return Some(Gap::new(
                "observable",
                format!(
                    "the observable '{}' of the mapping '{key}' is no entity of the model of the \
                     fit: {}",
                    observable.formula, err.message
                ),
            ));
        }
    }
    None
}

/// The gaps of the weights of a mapping, sbmlsim's `_gaps_of_the_weights`.
fn weight_gaps(inputs: &Inputs<'_>, k: usize) -> Vec<Gap> {
    let mapping = &inputs.document.mappings[k];
    let key = &mapping.mapping;
    let mut gaps = Vec::new();
    let weights: Vec<f64> = mapping
        .weights
        .points
        .iter()
        .map(|w| mapping.weights.curve * w)
        .collect();
    if let Some(w) = weights
        .iter()
        .find(|w| w.is_nan() || w.is_infinite() || **w < 0.0)
    {
        gaps.push(Gap::new(
            "weights",
            format!(
                "a point of the mapping '{key}' has the weight '{}', which is no standard \
                 deviation of a curve",
                number(*w)
            ),
        ));
    }
    if inputs.document.settings.residual == Residual::Normalized {
        let y = &mapping.data.y;
        let mean = sbmlsim_stats::numpy::numpy_mean(y.len(), |i| y[i]);
        if mean == 0.0 || !mean.is_finite() {
            gaps.push(Gap::new(
                "weights",
                format!(
                    "the data of the mapping '{key}' has the mean '{}', which its normalized \
                     residuals divide by",
                    number(mean)
                ),
            ));
        }
    }
    gaps
}
