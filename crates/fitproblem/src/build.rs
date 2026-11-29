//! The requests `fit/1` of a document, sbmlsim's `fit_core.fit_request` and
//! `_conditions_and_curves`, with the layout of their residuals (`_residual_rows`) and the
//! models of the fit (`fit_models`).
//!
//! One document gives two requests: the request of the cost, whose curves are the training
//! mappings, which is the request sbmlsim fits; and the request of the evaluation, whose
//! curves are every evaluated mapping (training, validation and outlier data), which a report
//! of a fit evaluates. Validation and outlier data never enter the cost.

use sbmlsim_abi::ModelDescription;
use sbmlsim_fit::{
    ConditionRequest, CurveRequest, DimensionRequest, FIT_CONTRACT, FitRequest, ParameterRequest,
    PinnedRequest, Reduction,
};
use sbmlsim_sbml::Document;
use sbmlsim_scan::ModelInfo;

use crate::conditions::{derived_of, evaluated_plan, request_of};
use crate::document::{FitProblem, Kind};
use crate::entities::{Entities, Symbols, add_formula, add_observable, add_scaled_formula};
use crate::kept::{KeptCurve, KeptGroup, kept_group};
use crate::names::{group_observable, log_observable};
use crate::noise::{is_log, likelihood, likelihood_of, noise_column, noise_helper, noise_of};
use crate::parts::{Part, observable_names, parts_of, placeholder_rows};
use crate::plans::{GroupPlan, MappingPlan, at_change, group_plan};
use crate::{FitProblemError, gaps};

/// A model the host gives a document, by the id the document names it by.
#[derive(Debug, Clone)]
pub struct ModelInput {
    /// The id of the model in the document.
    pub id: String,
    /// The SBML the engine loads for the model, the one the description was compiled from.
    pub sbml: String,
    /// The description `model/2` of the compiled model.
    pub description: ModelDescription,
}

/// The model of a fit: the model of the document with the observables a request reads.
#[derive(Debug, Clone)]
pub struct FitModel {
    /// The id of the model in the document, which the conditions name it by.
    pub id: String,
    /// What the model of the fit adds to the SBML of the model.
    pub entities: Entities,
    /// The SBML of the model with the entities written in.
    pub document: Document,
}

impl FitModel {
    /// Compiles the model of the fit, with the options of sbmlsim's models.
    ///
    /// # Errors
    ///
    /// The refusal of the compiler.
    pub fn compile(&self) -> Result<sbmlsim_compiler::CompiledModel, FitProblemError> {
        sbmlsim_compiler::compile_document(
            &self.document,
            &sbmlsim_compiler::CompileOptions::default(),
        )
        .map_err(|err| {
            FitProblemError::model(format!(
                "The model of the fit of '{}' does not compile: {err}",
                self.id
            ))
        })
    }
}

/// The rows of a mapping in the residual vector of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappingRows {
    /// The mapping, its position in the document.
    pub mapping: usize,
    /// The first residual of the mapping in the residual vector.
    pub start: usize,
    /// The number of its measurements: its residuals are the ones of its data, and for a
    /// likelihood then the ones of the scales of its noise, one each per measurement.
    pub measurements: usize,
}

/// A request of a document and how its residuals are laid out.
#[derive(Debug, Clone)]
pub struct Planned {
    /// The request.
    pub request: FitRequest,
    /// The position in the residual vector of every row of the request, in the order of the
    /// rows of the request: per mapping the rows of each of its curves, the scale rows of a
    /// curve which carries a likelihood, and the prior rows last.
    pub rows: Vec<usize>,
    /// The mappings of the residual vector, in its order.
    pub mappings: Vec<MappingRows>,
    /// The number of rows of the priors, the last of the residual vector.
    pub priors: usize,
    /// The models of the fit, in the order of the models of the document.
    pub models: Vec<FitModel>,
}

/// The two requests of a document, see the module.
#[derive(Debug, Clone)]
pub struct Built {
    /// The request of the cost, of the training mappings.
    pub cost: Planned,
    /// The request of the evaluation, of every evaluated mapping.
    pub evaluation: Planned,
}

/// What a request is built of: the mappings which are its curves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Of {
    Cost,
    Evaluation,
}

impl Of {
    fn selects(self, kind: Kind) -> bool {
        match self {
            Of::Cost => kind == Kind::Training,
            Of::Evaluation => true,
        }
    }
}

/// What a document resolves to against its models, shared by its two requests.
struct Resolved<'a> {
    document: &'a FitProblem,
    infos: Vec<ModelInfo>,
    sbml: Vec<Document>,
    groups: Vec<GroupPlan>,
    mappings: Vec<MappingPlan>,
}

impl Resolved<'_> {
    fn model_at(&self, id: &str) -> usize {
        self.document
            .models
            .iter()
            .position(|m| m == id)
            .expect("a model of the document")
    }
}

/// The plan a group simulates, before the values of the parameters and of a point.
#[derive(Debug, Clone, serde::Serialize)]
pub struct GroupPlanDocument {
    /// The plan, in the fields of `plan/1`.
    pub plan: sbmlsim_scan::PlanDocument,
    /// The time a group which outputs the times of its data ends at, `None` for a group which
    /// simulates to the end of its plan.
    pub end: Option<f64>,
}

/// The plan every group of a document simulates, sbmlsim's `OptimizationProblem.plans`, with
/// the end of a group which outputs the times of its data.
///
/// # Errors
///
/// A document which does not fit its models.
pub fn plans(
    document: &FitProblem,
    models: &[ModelInput],
) -> Result<Vec<GroupPlanDocument>, FitProblemError> {
    let resolved = resolve(document, models)?;
    Ok(resolved
        .groups
        .iter()
        .map(|g| GroupPlanDocument {
            plan: sbmlsim_scan::PlanDocument::from(&g.plan),
            end: g.end,
        })
        .collect())
}

/// Builds the two requests of a document against its models, see the module.
///
/// # Errors
///
/// A document which does not fit its models, a problem with gaps (every gap named) and a
/// request this planner does not build.
pub fn build(document: &FitProblem, models: &[ModelInput]) -> Result<Built, FitProblemError> {
    let resolved = resolve(document, models)?;
    let found = gaps::gaps_of(&gaps::Inputs {
        document,
        groups: &resolved.groups,
        mappings: &resolved.mappings,
        infos: &resolved.infos,
        sbml: &resolved.sbml,
    });
    if !found.is_empty() {
        return Err(FitProblemError::gaps(&document.id, found));
    }
    Ok(Built {
        cost: planned(&resolved, Of::Cost)?,
        evaluation: planned(&resolved, Of::Evaluation)?,
    })
}

/// A document resolved against its models: the plans of its groups and of its mappings.
fn resolve<'a>(
    document: &'a FitProblem,
    models: &[ModelInput],
) -> Result<Resolved<'a>, FitProblemError> {
    document.check()?;
    let mut infos = Vec::with_capacity(document.models.len());
    let mut sbml = Vec::with_capacity(document.models.len());
    for id in &document.models {
        let Some(input) = models.iter().find(|m| m.id == *id) else {
            return Err(FitProblemError::model(format!(
                "The document names the model '{id}', which the host did not give."
            )));
        };
        let mut info = ModelInfo::new(&input.description)?;
        if let Some(units) = &document.units {
            info.define_units(units)?;
        }
        infos.push(info);
        sbml.push(sbmlsim_sbml::read(&input.sbml).map_err(|err| {
            FitProblemError::model(format!(
                "The SBML of the model '{id}' cannot be read: {err}"
            ))
        })?);
    }
    let mut mappings = vec![MappingPlan::default(); document.mappings.len()];
    let mut groups = Vec::with_capacity(document.groups.len());
    let mut resolved = Resolved {
        document,
        infos,
        sbml,
        groups: Vec::new(),
        mappings: Vec::new(),
    };
    for (g, group) in document.groups.iter().enumerate() {
        let at = resolved.model_at(&group.model);
        groups.push(group_plan(document, g, &resolved.infos[at], &mut mappings)?);
    }
    resolved.groups = groups;
    resolved.mappings = mappings;
    Ok(resolved)
}

/// The selected mappings of a group.
fn selected_of(resolved: &Resolved<'_>, g: usize, of: Of) -> Vec<usize> {
    resolved.document.groups[g]
        .mappings
        .iter()
        .copied()
        .filter(|&k| of.selects(resolved.document.mappings[k].kind))
        .collect()
}

/// The parameter of every target, by its entity, sbmlsim's `_parameter_targets` (a later
/// parameter of a target wins).
pub(crate) fn parameter_targets(document: &FitProblem) -> Vec<(String, usize)> {
    let mut targets: Vec<(String, usize)> = Vec::new();
    for (at, p) in document.parameters.iter().enumerate() {
        match targets.iter_mut().find(|(t, _)| *t == p.target) {
            Some(entry) => entry.1 = at,
            None => targets.push((p.target.clone(), at)),
        }
    }
    targets
}

/// The factor of every parameter into the unit of its target, sbmlsim's `_factors_of`.
pub(crate) fn factors_of(document: &FitProblem) -> Vec<f64> {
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

/// The parameters of a request, sbmlsim's `_parameters`.
fn parameters_of(document: &FitProblem) -> Vec<ParameterRequest> {
    let factors = factors_of(document);
    document
        .parameters
        .iter()
        .zip(&factors)
        .map(|(p, &factor)| {
            let lower = p.lower * factor;
            let upper = p.upper * factor;
            ParameterRequest {
                id: p.target.clone(),
                start: (p.start * factor).max(lower).min(upper),
                lower,
                upper,
                scale: p.scale,
            }
        })
        .collect()
}

/// The column of a group a curve of an observable reads, sbmlsim's `_observable_column`.
fn observable_column(resolved: &Resolved<'_>, g: usize, column: &str) -> String {
    match &resolved.groups[g].pointwise {
        Some(observables) if observables.nodes.iter().any(|n| n.id() == column) => {
            group_observable(g, column)
        }
        _ => column.to_string(),
    }
}

/// The column a part of a mapping reads, its logarithm for a log kind of a likelihood.
fn column_of(resolved: &Resolved<'_>, k: usize, part: &Part) -> String {
    let mapping = &resolved.document.mappings[k];
    let column = part
        .column
        .clone()
        .unwrap_or_else(|| observable_column(resolved, mapping.group, &mapping.y.id));
    if is_log(resolved.document, k) {
        log_observable(&column)
    } else {
        column
    }
}

/// The columns the condition of a group which outputs the times of its data selects,
/// sbmlsim's `_selections_of_a_condition`.
fn selections_of(
    resolved: &Resolved<'_>,
    g: usize,
    selected: &[usize],
    parts: &[Vec<Part>],
) -> Vec<String> {
    let document = resolved.document;
    let mut selections: Vec<String> = match &resolved.groups[g].pointwise {
        Some(observables) => std::iter::once("time".to_string())
            .chain(observables.selections.iter().cloned())
            .collect(),
        None => {
            let mut all: Vec<String> = selected
                .iter()
                .flat_map(|&k| document.mappings[k].selections.iter().cloned())
                .collect();
            all.sort();
            all.dedup();
            all
        }
    };
    for &k in selected {
        for part in &parts[k] {
            let column = column_of(resolved, k, part);
            if !selections.contains(&column) {
                selections.push(column);
            }
        }
        if let Some(column) = noise_column(document, k)
            && !selections.contains(&column)
        {
            selections.push(column);
        }
    }
    selections
}

/// The id of the condition of a group, of a point of a scan, sbmlsim's `_condition_id`.
fn condition_id(resolved: &Resolved<'_>, g: usize, first: usize, point: Option<usize>) -> String {
    let id = format!(
        "{}|{}|{g}",
        resolved.document.mappings[first].experiment, resolved.document.groups[g].simulation
    );
    match point {
        None => id,
        Some(p) => format!("{id}|{p}"),
    }
}

/// Which points of a mapping read the state after a change, sbmlsim's `after_change_of`.
fn after_change_of(
    resolved: &Resolved<'_>,
    g: usize,
    k: usize,
) -> Result<Option<Vec<bool>>, FitProblemError> {
    let gp = &resolved.groups[g];
    let model = &resolved.infos[resolved.model_at(&resolved.document.groups[g].model)];
    let plan = match &gp.points {
        None => gp.plan.clone(),
        Some(points) => points.plan(&gp.plan, 0, model)?,
    };
    let times = resolved.document.mappings[k]
        .data
        .x
        .clone()
        .unwrap_or_default();
    if plan.change_times().is_empty() || times.is_empty() {
        return Ok(None);
    }
    let shifted: Vec<f64> = times.iter().map(|t| t - plan.time_shift).collect();
    let at = at_change(&plan, &shifted);
    let after: Vec<bool> = match &resolved.mappings[k].before_change {
        None => at.iter().map(|&c| c >= 0).collect(),
        Some(before) => at
            .iter()
            .zip(before)
            .map(|(&c, &b)| c >= 0 && b < 0)
            .collect(),
    };
    Ok(after.iter().any(|a| *a).then_some(after))
}

/// The curve of a mapping of a group which outputs the times of its data, sbmlsim's `_curve`.
fn curve_of(
    resolved: &Resolved<'_>,
    k: usize,
    condition: &str,
    part: &Part,
    numbered: bool,
) -> Result<CurveRequest, FitProblemError> {
    let document = resolved.document;
    let mapping = &document.mappings[k];
    let times = resolved.mappings[k]
        .x_plan
        .clone()
        .or_else(|| mapping.data.x.clone())
        .unwrap_or_default();
    let log = is_log(document, k);
    let values: Vec<f64> = part
        .at
        .iter()
        .map(|&i| {
            let y = mapping.data.y[i];
            if log { libm::log(y) } else { y }
        })
        .collect();
    let noise = match noise_column(document, k) {
        Some(_) => None,
        None => {
            let noise = noise_of(document, k)?;
            Some(part.at.iter().map(|&i| noise[i]).collect())
        }
    };
    let after = after_change_of(resolved, mapping.group, k)?
        .map(|after| part.at.iter().map(|&i| after[i]).collect());
    Ok(CurveRequest {
        id: Some(curve_id(&mapping.mapping, part, numbered)),
        condition: condition.to_string(),
        column: column_of(resolved, k, part),
        times: part.at.iter().map(|&i| times[i]).collect(),
        values,
        noise,
        weight: 1.0,
        after_change: after,
        likelihood: likelihood_of(document, k),
        reduction: None,
        dimension: None,
    })
}

/// The curves of a group which keeps its output on the plan of a point, the gap `observable`
/// where a mapping is no curve.
fn kept_of(
    resolved: &Resolved<'_>,
    g: usize,
    selected: &[usize],
    point: usize,
) -> Result<KeptGroup, FitProblemError> {
    let gp = &resolved.groups[g];
    let model = &resolved.infos[resolved.model_at(&resolved.document.groups[g].model)];
    let plan = gp.point_plan(point, model)?;
    let observables = gp.kept.as_ref().expect("a group which keeps its output");
    kept_group(
        resolved.document,
        g,
        selected,
        observables,
        &plan,
        &resolved.mappings,
    )
    .map_err(|reason| {
        FitProblemError::gaps(
            &resolved.document.id,
            vec![crate::Gap::new(
                "observable",
                format!(
                    "the data of the group {g} is read from observables of its experiment which \
                     need the output of its simulation: {reason}"
                ),
            )],
        )
    })
}

/// The curve of a mapping of a group which keeps its output, sbmlsim's `_reduced_curve`.
fn reduced_curve(
    resolved: &Resolved<'_>,
    k: usize,
    condition: &str,
    kept: &KeptGroup,
    part: &Part,
    numbered: bool,
) -> Result<CurveRequest, FitProblemError> {
    let document = resolved.document;
    let mapping = &document.mappings[k];
    let curve = kept.curve(k);
    let noise = noise_of(document, k)?;
    Ok(CurveRequest {
        id: Some(curve_id(&mapping.mapping, part, numbered)),
        condition: condition.to_string(),
        column: curve.column.clone(),
        times: if curve.times.is_empty() {
            Vec::new()
        } else {
            part.at.iter().map(|&i| curve.times[i]).collect()
        },
        values: part.at.iter().map(|&i| mapping.data.y[i]).collect(),
        noise: Some(part.at.iter().map(|&i| noise[i]).collect()),
        weight: 1.0,
        after_change: None,
        likelihood: likelihood_of(document, k),
        reduction: Some(curve.reduction.clone()),
        dimension: None,
    })
}

/// The curve over a dimension of a mapping whose data is between the points of its scan,
/// sbmlsim's `_dimension_curve`.
fn dimension_curve<'k>(
    resolved: &Resolved<'_>,
    k: usize,
    part: &Part,
    condition_of: &dyn Fn(usize, usize) -> String,
    kept_at: &dyn Fn(usize) -> Option<&'k KeptGroup>,
) -> Result<CurveRequest, FitProblemError> {
    let document = resolved.document;
    let mapping = &document.mappings[k];
    let g = mapping.group;
    let kept: Vec<&KeptCurve> = part
        .over
        .iter()
        .map(|&point| {
            kept_at(point).map(|kept| kept.curve(k)).ok_or_else(|| {
                FitProblemError::unsupported(format!(
                    "the mapping '{}' is a curve over a dimension of a group which outputs \
                         the times of its data",
                    mapping.id
                ))
            })
        })
        .collect::<Result<_, _>>()?;
    let first = kept[0];
    if kept
        .iter()
        .any(|c| c.column != first.column || c.times != first.times)
    {
        return Err(FitProblemError::gaps(
            &document.id,
            vec![crate::Gap::new(
                "observable",
                format!(
                    "the points of the scan of the mapping '{}' reduce other columns or at other \
                     times, which a curve over a dimension reads alike",
                    mapping.mapping
                ),
            )],
        ));
    }
    let as_json = |r: &Reduction| serde_json::to_value(r).ok();
    let same = kept
        .iter()
        .all(|c| as_json(&c.reduction) == as_json(&first.reduction));
    let values = mapping.dimension_values.clone().unwrap_or_default();
    let x = mapping.data.x.clone().unwrap_or_default();
    let noise = noise_of(document, k)?;
    Ok(CurveRequest {
        id: Some(mapping.mapping.clone()),
        condition: String::new(),
        column: first.column.clone(),
        times: if first.times.is_empty() {
            Vec::new()
        } else {
            part.at.iter().map(|&i| first.times[i]).collect()
        },
        values: part.at.iter().map(|&i| mapping.data.y[i]).collect(),
        noise: Some(part.at.iter().map(|&i| noise[i]).collect()),
        weight: 1.0,
        after_change: None,
        likelihood: likelihood_of(document, k),
        reduction: same.then(|| first.reduction.clone()),
        dimension: Some(DimensionRequest {
            conditions: part.over.iter().map(|&p| condition_of(g, p)).collect(),
            values: part.over.iter().map(|&p| values[p]).collect(),
            x: part.at.iter().map(|&i| x[i]).collect(),
            reductions: if same {
                Vec::new()
            } else {
                kept.iter().map(|c| c.reduction.clone()).collect()
            },
        }),
    })
}

/// The id of a curve: the key of its mapping, with the positions of its measurements for a
/// mapping of several curves.
fn curve_id(key: &str, part: &Part, numbered: bool) -> String {
    if numbered {
        format!("{key}[{}:{}]", part.at[0], part.at[part.at.len() - 1] + 1)
    } else {
        key.to_string()
    }
}

/// The entities of the model of the fit of a model, sbmlsim's `_observable_entities`.
fn entities_of(
    resolved: &Resolved<'_>,
    at: usize,
    of: Of,
    parts: &[Vec<Part>],
) -> Result<Entities, FitProblemError> {
    let document = resolved.document;
    let symbols = Symbols::new(&resolved.sbml[at]);
    let mut entities = Entities::default();
    let of_model =
        |k: usize| resolved.model_at(&document.groups[document.mappings[k].group].model) == at;
    let selected: Vec<usize> = (0..document.mappings.len())
        .filter(|&k| of.selects(document.mappings[k].kind))
        .collect();
    for &k in &selected {
        let mapping = &document.mappings[k];
        let Some(observable) = &mapping.observable_model else {
            continue;
        };
        if !of_model(k) {
            continue;
        }
        let Some(rows) = placeholder_rows(observable, mapping.data.y.len()) else {
            continue;
        };
        let names = observable_names(&mapping.mapping, rows.len());
        for (row, name) in rows.iter().zip(&names) {
            add_observable(name, observable, row, &symbols, &mut entities, &[])?;
        }
    }
    for (g, gp) in resolved.groups.iter().enumerate() {
        let Some(observables) = &gp.pointwise else {
            continue;
        };
        if resolved.model_at(&document.groups[g].model) != at {
            continue;
        }
        let mut names: Vec<(String, String)> = Vec::new();
        for node in &observables.nodes {
            let sbmlsim_scan::CompiledObservable::Formula {
                id,
                formula,
                factor,
                ..
            } = node
            else {
                continue;
            };
            let target = group_observable(g, id);
            add_scaled_formula(&target, formula, *factor, &symbols, &mut entities, &names)?;
            names.push((id.clone(), target));
        }
    }
    for (g, gp) in resolved.groups.iter().enumerate() {
        if gp.kept.is_none() || resolved.model_at(&document.groups[g].model) != at {
            continue;
        }
        let group_selected = selected_of(resolved, g, of);
        if group_selected.is_empty() {
            continue;
        }
        let kept = kept_of(resolved, g, &group_selected, 0)?;
        for formula in &kept.formulas {
            add_scaled_formula(
                &formula.target,
                &formula.formula,
                formula.factor,
                &symbols,
                &mut entities,
                &formula.names,
            )?;
        }
    }
    for &k in &selected {
        if !of_model(k) {
            continue;
        }
        let mapping = &document.mappings[k];
        if is_log(document, k) {
            for part in &parts[k] {
                let column = part.column.clone().unwrap_or_else(|| mapping.y.id.clone());
                add_formula(
                    &log_observable(&column),
                    &format!("log({column})"),
                    &symbols,
                    &mut entities,
                    &[],
                )?;
            }
        }
        if let Some(column) = noise_column(document, k) {
            let noise = &mapping.noise;
            let formula = crate::document::ObservableModel {
                formula: noise.formula.clone(),
                placeholders: noise.placeholders.clone(),
                placeholder_values: noise.placeholder_values.clone(),
                unit: None,
            };
            let rows = placeholder_rows(&formula, mapping.data.y.len());
            let Some(rows) = rows.filter(|r| r.len() == 1) else {
                return Err(FitProblemError::document(format!(
                    "has the noise '{}' of the mapping '{}', whose placeholders have not one \
                     value for every measurement",
                    noise.formula, mapping.id
                )));
            };
            let mut names: Vec<(String, String)> = Vec::new();
            if let Some(observable) = &noise.observable {
                let part = &parts[k][0];
                let read = part
                    .column
                    .clone()
                    .unwrap_or_else(|| observable_column(resolved, mapping.group, &mapping.y.id));
                let helper = noise_helper(&mapping.mapping);
                add_formula(&helper, &read, &symbols, &mut entities, &[])?;
                names.push((observable.clone(), helper));
            }
            add_observable(&column, &formula, &rows[0], &symbols, &mut entities, &names)?;
        }
    }
    Ok(entities)
}

/// A request of the document, see the module.
fn planned(resolved: &Resolved<'_>, of: Of) -> Result<Planned, FitProblemError> {
    let document = resolved.document;
    let parts: Vec<Vec<Part>> = (0..document.mappings.len())
        .map(|k| {
            if of.selects(document.mappings[k].kind) {
                parts_of(document, k)
            } else {
                Vec::new()
            }
        })
        .collect();
    let starts = |pid: &str| {
        document
            .parameters
            .iter()
            .find(|p| p.id == pid)
            .map_or(f64::NAN, |p| p.start)
    };
    let targets = parameter_targets(document);
    let mut conditions: Vec<ConditionRequest> = Vec::new();
    // the condition of every group and point, and the curves of a group which keeps its
    // output on the plan of every point
    let mut of_point: Vec<(usize, usize, String)> = Vec::new();
    let mut reduced: Vec<(usize, usize, KeptGroup)> = Vec::new();
    for (g, group) in document.groups.iter().enumerate() {
        let selected = selected_of(resolved, g, of);
        if selected.is_empty() {
            continue;
        }
        let at = resolved.model_at(&group.model);
        let model = &resolved.infos[at];
        let gp = &resolved.groups[g];
        let mut points: Vec<usize> = selected
            .iter()
            .flat_map(|&k| {
                parts[k].iter().flat_map(|part| {
                    if part.over.is_empty() {
                        vec![part.point]
                    } else {
                        part.over.clone()
                    }
                })
            })
            .collect();
        points.sort_unstable();
        points.dedup();
        // the targets the points of a scan pin, and the ones the condition reads from the search
        let pinned_targets: Vec<(String, f64)> = match &gp.points {
            Some(p) => p.values(0).values,
            None => Vec::new(),
        };
        let free: Vec<(String, usize)> = targets
            .iter()
            .filter(|(t, _)| !pinned_targets.iter().any(|(p, _)| p == t))
            .cloned()
            .collect();
        for &point in &points {
            let with_point = gp.points.as_ref().map(|p| (p, point));
            let plan = evaluated_plan(&gp.plan, group, &starts, with_point, gp.end, model)?;
            let (plan, derived) = derived_of(&plan, &free, model)?;
            let selections = match &gp.kept {
                None => selections_of(resolved, g, &selected, &parts),
                Some(_) => {
                    let kept = kept_of(resolved, g, &selected, point)?;
                    let columns = kept.columns();
                    reduced.push((g, point, kept));
                    columns
                }
            };
            let id = condition_id(resolved, g, selected[0], gp.points.as_ref().map(|_| point));
            let request = request_of(&plan, model, &selections, &group.scan.settings)?;
            let pinned: Vec<PinnedRequest> = match &gp.points {
                None => Vec::new(),
                Some(p) => {
                    let values = p.values(point).values;
                    pinned_targets
                        .iter()
                        .filter_map(|(t, _)| {
                            let parameter = targets.iter().find(|(x, _)| x == t)?.1;
                            let value = values.iter().find(|(x, _)| x == t)?.1;
                            Some(PinnedRequest { parameter, value })
                        })
                        .collect()
                }
            };
            conditions.push(ConditionRequest {
                id: id.clone(),
                request,
                model: (document.models.len() > 1).then(|| group.model.clone()),
                derived: (!derived.is_empty()).then_some(derived),
                pinned: (!pinned.is_empty()).then_some(pinned),
            });
            of_point.push((g, point, id));
        }
    }
    let condition_of = |g: usize, point: usize| {
        of_point
            .iter()
            .find(|(a, b, _)| *a == g && *b == point)
            .map(|(_, _, id)| id.clone())
            .expect("a condition of every point a curve reads")
    };
    let mut curves: Vec<CurveRequest> = Vec::new();
    for k in 0..document.mappings.len() {
        if !of.selects(document.mappings[k].kind) {
            continue;
        }
        let g = document.mappings[k].group;
        let kept_at = |point: usize| {
            reduced
                .iter()
                .find(|(a, b, _)| *a == g && *b == point)
                .map(|(_, _, kept)| kept)
        };
        for part in &parts[k] {
            if !part.over.is_empty() {
                curves.push(dimension_curve(resolved, k, part, &condition_of, &kept_at)?);
                continue;
            }
            let condition = condition_of(g, part.point);
            curves.push(match kept_at(part.point) {
                Some(kept) => {
                    reduced_curve(resolved, k, &condition, kept, part, parts[k].len() > 1)?
                }
                None => curve_of(resolved, k, &condition, part, parts[k].len() > 1)?,
            });
        }
    }
    let models = document
        .models
        .iter()
        .enumerate()
        .map(|(at, id)| {
            let entities = entities_of(resolved, at, of, &parts)?;
            let written = crate::entities::with_entities(&resolved.sbml[at], &entities)?;
            Ok(FitModel {
                id: id.clone(),
                entities,
                document: written,
            })
        })
        .collect::<Result<Vec<_>, FitProblemError>>()?;
    let (priors, correlation) = crate::priors::priors_of(document)?;
    let prior_rows = crate::priors::prior_rows(&priors, correlation.as_ref());
    let (rows, layout) = residual_rows(document, of, &parts, prior_rows);
    let request = FitRequest {
        contract: FIT_CONTRACT.to_string(),
        parameters: parameters_of(document),
        conditions,
        curves,
        optimizer: sbmlsim_fit::Settings::default(),
        starts: Vec::new(),
        threads: None,
        jacobian: Default::default(),
        identifiability: None,
        priors,
        prior_correlation: correlation,
    };
    Ok(Planned {
        request,
        rows,
        mappings: layout,
        priors: prior_rows,
        models,
    })
}

/// The position in the residual vector of every row of a request, sbmlsim's
/// `_residual_rows`, and the mappings of the vector.
fn residual_rows(
    document: &FitProblem,
    of: Of,
    parts: &[Vec<Part>],
    priors: usize,
) -> (Vec<usize>, Vec<MappingRows>) {
    let likelihood = likelihood(document);
    let mut rows: Vec<usize> = Vec::new();
    let mut layout: Vec<MappingRows> = Vec::new();
    let mut base = 0;
    for k in 0..document.mappings.len() {
        if !of.selects(document.mappings[k].kind) {
            continue;
        }
        let size = document.mappings[k].data.y.len();
        let sends = likelihood && crate::noise::sends_likelihood(document, k);
        for part in &parts[k] {
            rows.extend(part.at.iter().map(|i| base + i));
            if sends {
                rows.extend(part.at.iter().map(|i| base + size + i));
            }
        }
        layout.push(MappingRows {
            mapping: k,
            start: base,
            measurements: size,
        });
        base += if likelihood { 2 } else { 1 } * size;
    }
    rows.extend(base..base + priors);
    (rows, layout)
}
