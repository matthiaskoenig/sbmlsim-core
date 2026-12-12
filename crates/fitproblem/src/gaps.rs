//! The gaps of a problem: what keeps it out of the fit of the engine, sbmlsim's
//! `fit_core.gaps_of`, by the codes and in the words of sbmlsim.
//!
//! A problem with gaps is refused; nothing is fitted with other residuals than the ones of
//! sbmlsim. Of the checks of sbmlsim 0.57 the ones are left which the planner does not close,
//! in its order: the objective (a log kind of a measurement which is not positive, the scale of
//! a noise whose placeholders have no value per measurement or which is no entity of the model
//! of the fit), the parameters (an external target, the targets of the groups, bounds which are
//! not increasing or no number, a lower bound which is not positive on a logarithmic scale), a
//! formula before an initialization which reads a
//! parameter of the fit and is no linear form and no expression of them (`parameter_value`) and
//! the data of every group (an observable which no curve reads, a baseline of a mapping of
//! several curves, the weights). The derived values of the host of a group (`derived`) are
//! refused where they cannot be set before the initialization (the gap `derived`), and an
//! external parameter is a parameter of a document only where a group derives values of the
//! host, which read it.

use sbmlsim_abi::draws::{DRAW_U_PREFIX, DRAW_X_PREFIX};
use sbmlsim_scan::{Assigned, CompiledFormula, ModelInfo, Plan};
use sbmlsim_stats::python::{python_repr, python_str_list};

use crate::conditions::evaluated_plan;
use crate::document::{FitProblem, Kind, Objective, PlaceholderValue, Residual};
use crate::entities::{Entities, Symbols, add_observable};
use crate::error::Gap;
use crate::kept::kept_group;
use crate::linear::derived_form;
use crate::noise::{noise_column, sends_likelihood};
use crate::parts::placeholder_rows;
use crate::plans::{GroupPlan, MappingPlan};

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
        crate::build::factors_of(self.document)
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
    let mut gaps = Vec::new();
    // an external parameter is a parameter of the derived values of the host, which read it
    let derives = document
        .groups
        .iter()
        .any(|group| group.derived.as_ref().is_some_and(|d| !d.is_empty()));
    for parameter in &document.parameters {
        if parameter.target.starts_with(DRAW_U_PREFIX)
            || parameter.target.starts_with(DRAW_X_PREFIX)
        {
            gaps.push(Gap::new(
                "parameter",
                format!(
                    "the parameter '{}' writes '{}', a parameter of a draw of distrib, which the \
                     seed of a condition draws and a fit does not fit",
                    parameter.id, parameter.target
                ),
            ));
        }
        // an estimated noise parameter is a constant of the models of the fit of its own id
        if parameter.noise
            && let Some(at) = inputs
                .sbml
                .iter()
                .position(|sbml| crate::entities::is_element(sbml, &parameter.id))
        {
            gaps.push(Gap::new(
                "parameter",
                format!(
                    "the estimated noise parameter '{}' is an entity of the model '{}', and a \
                     noise parameter is none",
                    parameter.id, document.models[at]
                ),
            ));
        }
        if parameter.external && !derives {
            gaps.push(Gap::new(
                "parameter",
                format!(
                    "the parameter '{}' writes '{}', which is no entity of the model",
                    parameter.id, parameter.target
                ),
            ));
        }
    }
    gaps.extend(derived_gaps(inputs));
    gaps.extend(target_gaps(inputs));
    gaps.extend(bound_gaps(inputs));
    gaps.extend(value_gaps(inputs));
    for g in 0..document.groups.len() {
        let training = inputs.group_training(g);
        if training.is_empty() {
            continue;
        }
        gaps.extend(group_gaps(inputs, g, &training));
    }
    gaps
}

/// The gaps of the derived values of the host of the groups: a target which is no entity of
/// the model, which a parameter of the fit writes in the group, which the simulation sets
/// before the initialization (sbmlsim refuses it: the derived change would replace that
/// change), or which a change of the simulation sets after the start. The host sets a derived
/// value before the initialization; a value at a change is no value before the initialization,
/// so it is refused instead of being overwritten.
fn derived_gaps(inputs: &Inputs<'_>) -> Vec<Gap> {
    let document = inputs.document;
    let mut gaps = Vec::new();
    for (g, group) in document.groups.iter().enumerate() {
        let Some(derived) = &group.derived else {
            continue;
        };
        let info = &inputs.infos[inputs.model_of(g)];
        for target in derived {
            if !info.has_selection(target) {
                gaps.push(Gap::new(
                    "derived",
                    format!(
                        "the derived changes of the group {g} set '{target}', which is no \
                         entity of the model '{}'",
                        group.model
                    ),
                ));
                continue;
            }
            if let Some(written) = group.targets.iter().find(|t| t.target == *target) {
                gaps.push(Gap::new(
                    "derived",
                    format!(
                        "the derived changes of the group {g} set '{target}', which the \
                         parameter '{}' writes as well",
                        written.parameter
                    ),
                ));
                continue;
            }
            let plan = &inputs.groups[g].plan;
            let before = |assignments: &[sbmlsim_scan::Assignment]| {
                assignments.iter().any(|a| a.target == *target)
            };
            if before(&plan.preinit)
                || plan
                    .steady_state
                    .as_ref()
                    .is_some_and(|steady| before(&steady.preinit))
            {
                gaps.push(Gap::new(
                    "derived",
                    format!(
                        "the derived changes of the group {g} set '{target}', which the \
                         simulation of the group sets before the initialization: the derived \
                         change would replace that change"
                    ),
                ));
                continue;
            }
            let changed = inputs.groups[g]
                .plan
                .events
                .iter()
                .find(|event| event.assignments.iter().any(|a| a.target == *target));
            if let Some(event) = changed {
                gaps.push(Gap::new(
                    "derived",
                    format!(
                        "the derived changes of the group {g} set '{target}', which a change of \
                         its simulation sets at the time {}, and a derived value of the host is \
                         set before the initialization",
                        python_repr(event.time)
                    ),
                ));
            }
        }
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
        let formula = crate::noise::noise_model(document, k);
        // a scale of a value per run of measurements is one column per run, and a scale which
        // reads the observable one per column of the observable: the curves of the mapping
        let Some(rows) = placeholder_rows(&formula, mapping.data.y.len()) else {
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
        };
        let symbols = Symbols::new(&inputs.sbml[inputs.model_of(mapping.group)]);
        for row in &rows {
            if let Err(err) = add_observable(
                "noise",
                &formula,
                row,
                &symbols,
                &mut Entities::default(),
                &[],
            ) {
                gaps.push(Gap::new(
                    "objective",
                    format!(
                        "the scale of the noise of '{key}', '{}', is no entity of the model of \
                         the fit: {}",
                        noise.formula, err.message
                    ),
                ));
                break;
            }
        }
    }
    if document.settings.objective == Objective::Posterior {
        gaps.extend(correlated_unit_gaps(inputs));
    }
    gaps
}

/// The correlated priors of parameters whose unit factor into their target is not one,
/// sbmlsim's `_gaps_of_the_priors` for them: the block of the correlated priors carries the
/// location and the scale of the value of the parameter, where the engine holds the target, and
/// it is no prior of a kind the planner scales (an independent prior of such a parameter is).
fn correlated_unit_gaps(inputs: &Inputs<'_>) -> Vec<Gap> {
    let document = inputs.document;
    let Some(correlation) = &document.prior_correlation else {
        return Vec::new();
    };
    let factors = inputs.factors();
    document
        .parameters
        .iter()
        .enumerate()
        .filter(|(k, p)| factors[*k] != 1.0 && correlation.targets.contains(&p.id))
        .map(|(k, parameter)| {
            Gap::new(
                "objective",
                format!(
                    "the prior of '{}' is a distribution of the value of the parameter, and the \
                     factor {} of the unit of its target '{}' carries that value into the \
                     model, where the engine holds it",
                    parameter.id,
                    number(factors[k]),
                    parameter.target
                ),
            )
        })
        .collect()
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

/// The gaps of the targets the parameters write, sbmlsim's `_gaps_of_the_targets`: the engine
/// sets one entity of the model per parameter, the same one with the same factor in every
/// condition of the fit, so a parameter which writes two entities in one simulation, other
/// entities or factors in two simulations, or an entity in one simulation and none in another
/// (a parameter of a part of the data, `versioned`) is no parameter of a request.
fn target_gaps(inputs: &Inputs<'_>) -> Vec<Gap> {
    let document = inputs.document;
    let index_of = |pid: &str| document.parameters.iter().position(|p| p.id == pid);
    let mut gaps = Vec::new();
    let mut expected: Vec<(usize, String, f64)> = Vec::new();
    for group in &document.groups {
        if group.mappings.is_empty() {
            continue;
        }
        let mut seen: Vec<(usize, String, f64)> = Vec::new();
        for target in &group.targets {
            let Some(index) = index_of(&target.parameter) else {
                continue;
            };
            if let Some(entry) = seen.iter_mut().find(|(i, ..)| *i == index) {
                gaps.push(Gap::new(
                    "parameter",
                    format!(
                        "the parameter '{}' writes '{}' and '{}' in the same simulation, and a \
                         parameter of a request writes one entity of the model",
                        document.parameters[index].id, entry.1, target.target
                    ),
                ));
                entry.1 = target.target.clone();
                entry.2 = target.factor;
                continue;
            }
            seen.push((index, target.target.clone(), target.factor));
        }
        if expected.is_empty() {
            expected = seen;
            continue;
        }
        for (index, target, factor) in &seen {
            // a version writes the groups of a part of the data, compared with the first group
            // it writes
            let Some((_, want, want_factor)) = expected.iter().find(|(i, ..)| i == index) else {
                expected.push((*index, target.clone(), *factor));
                continue;
            };
            if want != target || want_factor != factor {
                gaps.push(Gap::new(
                    "parameter",
                    format!(
                        "the parameter '{}' writes '{want}' in one simulation of the fit and \
                         '{target}' in another one",
                        document.parameters[*index].id
                    ),
                ));
            }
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
        // a bound which is not finite is a bound of the request, which a trust region searches
        // and a differential evolution refuses
        // equal finite bounds hold the parameter at its value, which the evaluation of stored
        // parameters reads and the fit refuses
        if lower.is_nan()
            || upper.is_nan()
            || lower > upper
            || (lower == upper && !lower.is_finite())
        {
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

/// The targets a group reads from the search, sbmlsim's `_free_targets`: the ones the points
/// of a scan do not pin, with the versions which write the group, see
/// [`crate::build::group_targets`].
fn free_targets(inputs: &Inputs<'_>, g: usize) -> Vec<(String, usize)> {
    let pinned = match &inputs.groups[g].points {
        None => Vec::new(),
        Some(points) => points.values(0).values,
    };
    crate::build::group_targets(inputs.document, g, &pinned)
}

/// The gaps of the values which follow a parameter, what is left of sbmlsim's
/// `_gaps_of_the_values`: a formula before the initialization (of the simulation or of its
/// steady state) which reads a parameter of the fit and is no linear form of them and no
/// expression the engine evaluates (it reads a symbol which is neither a parameter nor a number
/// there, or an operation the engine has not), whose value a request holds at a number. A
/// linear form or an expression is a derived value of the condition, a change of
/// the target of a parameter reads the value of the parameter from the model of the fit, and a
/// formula at a change is a form or an expression of the model of the fit, which the engine
/// evaluates at the change, so none of them is a gap.
fn value_gaps(inputs: &Inputs<'_>) -> Vec<Gap> {
    let document = inputs.document;
    let mut gaps = Vec::new();
    for g in 0..document.groups.len() {
        if inputs.group_training(g).is_empty() {
            continue;
        }
        let Some(plan) = inputs.plan_at_start(g, 1.0, 0.0) else {
            continue;
        };
        let model = &inputs.infos[inputs.model_of(g)];
        let free = free_targets(inputs, g);
        let numbers: Vec<(&str, f64)> = plan
            .preinit
            .iter()
            .filter_map(|a| a.number().map(|v| (a.target.as_str(), v)))
            .collect();
        let plain = crate::conditions::steady_numbers(&plan);
        let steady = plan.steady_state.iter().flat_map(|s| {
            s.preinit
                .iter()
                .map(|a| (a, "before the initialization of its steady state", false))
        });
        let places = plan
            .preinit
            .iter()
            .map(|a| (a, "before the initialization", true))
            .chain(steady);
        for (assignment, at, main) in places {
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
            let target_of = |s: &str| {
                let s = sbmlsim_scan::unescaped(s);
                free.iter().find(|(t, _)| *t == s).map(|(_, i)| *i)
            };
            let known = |s: &str| {
                let s = sbmlsim_scan::unescaped(s);
                if !main {
                    return crate::conditions::steady_known(&s, &free, &plain, model);
                }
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
            if derived_form(formula.node(), &target_of, &known).is_some() {
                continue;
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
    gaps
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
            .and_then(|plan| {
                kept_group(
                    document,
                    g,
                    training,
                    observables,
                    &plan,
                    inputs.mappings,
                    &gp.added,
                )
            })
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
        if let Some(gap) = observable_gap(inputs, k) {
            gaps.push(gap);
            continue;
        }
        if crate::noise::baseline(document) {
            let curves = crate::parts::parts_of(document, k);
            let key = &document.mappings[k].mapping;
            if curves.iter().any(|part| !part.over.is_empty()) {
                gaps.push(Gap::new(
                    "residual",
                    format!(
                        "the residuals to the baseline of the mapping '{key}' subtract its first \
                         prediction, and its measurements are a curve over the points of a \
                         dimension of a scan, which has its first prediction in no one condition"
                    ),
                ));
                continue;
            }
            if curves.len() > 1 {
                gaps.push(Gap::new(
                    "residual",
                    format!(
                        "the residuals to the baseline of the mapping '{key}' subtract its first \
                         prediction, and its measurements are {} curves of a request, which \
                         carry the baseline of their own first measurement",
                        curves.len()
                    ),
                ));
                continue;
            }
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
            &crate::names::observable_id(&crate::names::column_key(inputs.document, k)),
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
    if matches!(
        inputs.document.settings.residual,
        Residual::Normalized | Residual::NormalizedToBaseline
    ) {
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
