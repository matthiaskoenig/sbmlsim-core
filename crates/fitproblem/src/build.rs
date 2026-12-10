//! The requests `fit/1` of a document, sbmlsim's `fit_core.fit_request` and
//! `_conditions_and_curves`, with the layout of their residuals (`_residual_rows`) and the
//! models of the fit (`fit_models`).
//!
//! One document gives two requests: the request of the cost, whose curves are the training
//! mappings, which is the request sbmlsim fits; and the request of the evaluation, whose
//! curves are every evaluated mapping (training, validation and outlier data), which a report
//! of a fit evaluates. Validation and outlier data never enter the cost.

use sbmlsim_abi::draws::child_seed;
use sbmlsim_abi::{ModelDescription, SimulationRequest};
use sbmlsim_fit::{
    ConditionRequest, CurveRequest, DerivedRequest, FIT_CONTRACT, FitRequest, ParameterRequest,
    PinnedRequest, TermRequest,
};
use sbmlsim_sbml::Document;
use sbmlsim_scan::ModelInfo;

use crate::conditions::{Constants, derived_of, evaluated_plan, held_changes, hold, request_of};
use crate::curves::{column_of, curve_of, dimension_curve, observable_column, reduced_curve};
use crate::document::{FitProblem, Kind};
use crate::entities::{Entities, Symbols, add_formula, add_observable, add_scaled_formula};
use crate::kept::{KeptGroup, kept_group};
use crate::names::{group_observable, log_observable};
use crate::noise::{
    is_log, likelihood, noise_column, noise_helper, noise_model, noise_rows, part_noise_column,
};
use crate::parts::{Part, observable_names, parts_of, placeholder_rows};
use crate::plans::{GroupPlan, MappingPlan, group_plan};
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
    /// Compiles the model of the fit, with the options of sbmlsim's models and the analytic
    /// parameter Jacobian, which the forward sensitivities of the request of the cost read.
    ///
    /// # Errors
    ///
    /// The refusal of the compiler.
    pub fn compile(&self) -> Result<sbmlsim_compiler::CompiledModel, FitProblemError> {
        self.compile_with(true)
    }

    /// Compiles the model of the fit, with the options of sbmlsim's models, and with the
    /// analytic parameter Jacobian (`model_jac_p`) only where `parameter_jacobian`: a model of
    /// a request whose forward sensitivities are never asked for, the evaluation, the
    /// predictions, the simulations and the subjects of a document, integrates its
    /// simulations as the model with it does, and deriving and planning it was up to two
    /// thirds of a compile.
    ///
    /// # Errors
    ///
    /// The refusal of the compiler.
    pub fn compile_with(
        &self,
        parameter_jacobian: bool,
    ) -> Result<sbmlsim_compiler::CompiledModel, FitProblemError> {
        sbmlsim_compiler::compile_document(
            &self.document,
            &sbmlsim_compiler::CompileOptions {
                parameter_jacobian,
                ..sbmlsim_compiler::CompileOptions::default()
            },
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
    /// The group of every condition of the request, its position in the groups of the
    /// document, in the order of the conditions.
    pub groups: Vec<usize>,
    /// The curve of a report of every condition, in the order of the conditions.
    pub curves: Vec<ConditionCurve>,
}

/// The simulation of a condition with the own output of the simulation of its group, the curve
/// of a report.
#[derive(Debug, Clone)]
pub struct ConditionCurve {
    /// How the own output of the condition is simulated.
    pub output: CurveOutput,
    /// What is added to the time of its rows, the time shift of its simulation, which the
    /// times of the data carry.
    pub time_shift: f64,
}

/// How the own output of the simulation of the group of a condition is simulated, the curve of
/// a report.
#[derive(Debug, Clone)]
pub enum CurveOutput {
    /// The request of the condition is the own output already: a group which keeps its
    /// output.
    Own,
    /// For a condition which outputs the times of its data: its request with the own output of
    /// the simulation of its group and without the end at its last output time, of the same
    /// varying targets.
    Request(Box<SimulationRequest>),
    /// The own output reaches what the model of the fit does not carry, e.g. a change after the
    /// last time of the data of a formula which is an expression of the model of the fit only
    /// where a condition reaches it: why the condition has no curve.
    Refused(String),
}

/// The two requests of a document, see the module.
#[derive(Debug, Clone)]
pub struct Built {
    /// The request of the cost, of the training mappings.
    pub cost: Planned,
    /// The request of the evaluation, of every evaluated mapping; an error where a validation
    /// or outlier mapping is no curve of a request (e.g. a `Custom` observable), whose
    /// residuals a host evaluates itself, as sbmlsim does in python. It is never a gap: the gaps
    /// of a problem are the ones of its training data, and the cost does not depend on it.
    pub evaluation: Result<Planned, FitProblemError>,
    /// The draws of distrib of the models of the document, the ids of the draws of every model
    /// which draws by the id of the model ([`sbmlsim_abi::ModelDescription::draws`]): what
    /// needs a seed of the draws ([`Options::seed`]).
    pub draws: std::collections::BTreeMap<String, Vec<String>>,
}

impl Built {
    /// Refuses the requests of a document whose models draw without a seed of the draws, which
    /// a host names `option` (`draw_seed` of the document problem of Rust and python), so a fit
    /// or an analysis of such a document is refused before it simulates and not by its first
    /// condition.
    ///
    /// # Errors
    ///
    /// A [`crate::ErrorKind::Model`] which names the draws and `option`.
    pub fn check_draw_seed(&self, seed: Option<u64>, option: &str) -> Result<(), FitProblemError> {
        if seed.is_some() || self.draws.is_empty() {
            return Ok(());
        }
        let draws: Vec<String> = self
            .draws
            .iter()
            .map(|(model, ids)| format!("model '{model}' draws {}", ids.join(", ")))
            .collect();
        Err(FitProblemError::model(format!(
            "The {} of distrib in its initial assignments: give {option}, the seed of the draws.",
            draws.join(" and the ")
        )))
    }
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
pub(crate) struct Resolved<'a> {
    pub document: &'a FitProblem,
    pub infos: Vec<ModelInfo>,
    pub sbml: Vec<Document>,
    pub groups: Vec<GroupPlan>,
    pub mappings: Vec<MappingPlan>,
}

impl Resolved<'_> {
    pub(crate) fn model_at(&self, id: &str) -> usize {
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

/// Per group whether its simulation (the plan of a point of a scan among them) sets each of
/// `targets`, and the model of every model of the document, which a variability of subjects
/// reads: a subject scales the values of a target its simulation sets and sets the value of the
/// model of one it does not set.
///
/// # Errors
///
/// A document which does not fit its models.
pub(crate) fn assigned_targets(
    document: &FitProblem,
    models: &[ModelInput],
    targets: &[String],
) -> Result<(Vec<Vec<bool>>, Vec<ModelInfo>), FitProblemError> {
    let resolved = resolve(document, models)?;
    let mut assigned = Vec::with_capacity(document.groups.len());
    for (g, group) in document.groups.iter().enumerate() {
        let model = &resolved.infos[resolved.model_at(&group.model)];
        let gp = &resolved.groups[g];
        let n = gp.points.as_ref().map_or(1, |p| p.flat.len());
        let mut of = vec![false; targets.len()];
        for k in 0..n {
            let plan = gp.point_plan(k, model)?;
            for (t, target) in targets.iter().enumerate() {
                of[t] |= plan.assigns_entity(target);
            }
        }
        assigned.push(of);
    }
    Ok((assigned, resolved.infos))
}

/// The entities the simulations of the groups of every model set (before the initialization,
/// in a steady state, at a change or by a point of a scan), sorted, without the targets of the
/// parameters of the fit: the targets a subject of a predictive check scales by its factor,
/// whose holders every model of the evaluation carries ([`crate::names::factor_holder`]), since
/// the request of the subjects sets the factor in every condition, of every model.
fn assigned_entities(resolved: &Resolved<'_>) -> Result<Vec<String>, FitProblemError> {
    let document = resolved.document;
    let targets = parameter_targets(document);
    let mut assigned: Vec<String> = Vec::new();
    for (g, group) in document.groups.iter().enumerate() {
        let model = &resolved.infos[resolved.model_at(&group.model)];
        let gp = &resolved.groups[g];
        let n = gp.points.as_ref().map_or(1, |p| p.flat.len());
        for k in 0..n {
            let plan = gp.point_plan(k, model)?;
            let steady = plan.steady_state.iter().flat_map(|s| s.preinit.iter());
            let events = plan.events.iter().flat_map(|e| e.assignments.iter());
            for a in plan.preinit.iter().chain(steady).chain(events) {
                // the entity, an amount and a concentration of a species alike
                let entity = ModelInfo::entity(&a.target).to_string();
                if !assigned.contains(&entity) && !targets.iter().any(|(t, _)| *t == entity) {
                    assigned.push(entity);
                }
            }
        }
    }
    assigned.sort();
    Ok(assigned)
}

/// Builds the two requests of a document against its models, see the module.
///
/// # Errors
///
/// A document which does not fit its models, a problem with gaps (every gap named) and a
/// request this planner does not build.
pub fn build(document: &FitProblem, models: &[ModelInput]) -> Result<Built, FitProblemError> {
    build_with(document, models, &Options::default())
}

/// What the planner of a document builds besides its requests, see [`build_with`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Options {
    /// The fit of the document: the request of the cost carries its optimizer and the start
    /// of every run ([`crate::fit_run`]); the defaults of [`sbmlsim_fit::Settings`] and the
    /// start of the parameters without.
    pub fit: Option<crate::FitOptions>,
    /// The seed of the draws of distrib of the models: every condition is a simulation of its
    /// own, the point `k` of the group `g` (the point 0 of a group which is no scan) drawing
    /// from `child_seed(seed, i)` (`sbmlsim_abi::draws`) of its index `i` among the points of
    /// every group in their order, the same in the request of the cost and of the evaluation
    /// and at every point of the search. None without it, which a model with draws refuses
    /// when it is simulated.
    pub seed: Option<u64>,
}

/// Builds the two requests of a document against its models with the fit of `options`, see
/// [`build`] and [`Options`].
///
/// # Errors
///
/// As [`build`].
pub fn build_with(
    document: &FitProblem,
    models: &[ModelInput],
    options: &Options,
) -> Result<Built, FitProblemError> {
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
    let mut cost = planned(&resolved, Of::Cost, options.seed)?;
    if let Some(fit) = &options.fit {
        if fit.indices.is_some() {
            // the runs of a request are numbered by its starts, which an evolution draws its
            // streams by, so a request cannot carry some of the runs of a fit
            return Err(FitProblemError::unsupported(
                "'indices' runs some of the runs of a fit, which the fit of a document \
                 problem does (DocumentProblem::fit); a request numbers its runs by its starts.",
            ));
        }
        let run = crate::fit_run(document, fit)?;
        cost.request.optimizer = run.optimizer;
        cost.request.starts = run.starts;
    }
    let draws = document
        .models
        .iter()
        .filter_map(|id| models.iter().find(|m| m.id == *id))
        .filter(|m| !m.description.draws.is_empty())
        .map(|m| (m.id.clone(), m.description.draws.clone()))
        .collect();
    Ok(Built {
        cost,
        evaluation: planned(&resolved, Of::Evaluation, options.seed)
            .map_err(|err| evaluation_error(&document.id, err)),
        draws,
    })
}

/// The error of a request of the evaluation: what keeps a mapping out of a request is no gap of
/// the problem, whose gaps are the ones of its training data, so it is `Unsupported`.
fn evaluation_error(id: &str, error: FitProblemError) -> FitProblemError {
    if error.kind != crate::ErrorKind::Gap {
        return error;
    }
    let reasons: Vec<String> = error.gaps.iter().map(|g| g.message.clone()).collect();
    FitProblemError::unsupported(format!(
        "'{id}': the evaluated data of the problem is no request of the engine: {}",
        reasons.join("; ")
    ))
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
/// parameter of a target wins): the entity a parameter of the request sets in every
/// condition, so the target of a version of a parameter ([`held`]) is none of them.
pub(crate) fn parameter_targets(document: &FitProblem) -> Vec<(String, usize)> {
    let versions = held(document);
    let mut targets: Vec<(String, usize)> = Vec::new();
    for (at, p) in document.parameters.iter().enumerate() {
        let target = parameter_entity(p, versions[at]);
        match targets.iter_mut().find(|(t, _)| *t == target) {
            Some(entry) => entry.1 = at,
            None => targets.push((target, at)),
        }
    }
    targets
}

/// Whether every parameter is a version, a parameter of a part of the data which writes its
/// target in the simulations of some groups with mappings and in none of the others (a
/// `FitParameter` of sbmlsim with `mappings`, sbmlsim's `ParameterMapping`).
///
/// A parameter of a request sets its entity in every condition, so a version holds its value
/// in a constant of the models of the fit ([`crate::names::external_holder`]), which no math
/// reads, and every condition of a group it writes sets its target to that value as a derived
/// value ([`group_targets`]), as sbmlsim applies the value of a parameter to the simulations
/// its selector resolved to and leaves the others at the value of the model.
pub(crate) fn held(document: &FitProblem) -> Vec<bool> {
    document
        .parameters
        .iter()
        .map(|p| {
            !p.external
                && !p.noise
                && document.groups.iter().any(|group| {
                    !group.mappings.is_empty() && !group.targets.iter().any(|t| t.parameter == p.id)
                })
        })
        .collect()
}

/// The targets a group reads from the search, by the position of their parameter: the targets
/// of the parameters of every condition ([`parameter_targets`]) without the ones the points of
/// a scan pin (`pinned`), and the targets of the versions which write the group ([`held`]),
/// which its conditions set as derived values. A target a later parameter writes in the group
/// wins, as in [`parameter_targets`].
pub(crate) fn group_targets(
    document: &FitProblem,
    g: usize,
    pinned: &[(String, f64)],
) -> Vec<(String, usize)> {
    let versions = held(document);
    let mut targets: Vec<(String, usize)> = parameter_targets(document)
        .into_iter()
        .filter(|(t, at)| !versions[*at] && !pinned.iter().any(|(p, _)| p == t))
        .collect();
    for target in &document.groups[g].targets {
        let Some(at) = document
            .parameters
            .iter()
            .position(|p| p.id == target.parameter)
        else {
            continue;
        };
        if !versions[at] || pinned.iter().any(|(p, _)| *p == target.target) {
            continue;
        }
        match targets.iter_mut().find(|(t, _)| *t == target.target) {
            Some(entry) => entry.1 = at,
            None => targets.push((target.target.clone(), at)),
        }
    }
    targets
}

/// The derived values of the versions which write a group, see [`held`]: the target of every
/// version of the group which no point pins set to the value of the version, which the request
/// holds in the unit of the target.
fn version_values(
    document: &FitProblem,
    g: usize,
    pinned: &[(String, f64)],
) -> Vec<DerivedRequest> {
    let versions = held(document);
    group_targets(document, g, pinned)
        .into_iter()
        .filter(|(target, at)| {
            versions[*at]
                && document.groups[g]
                    .targets
                    .iter()
                    .any(|t| t.target == *target && t.parameter == document.parameters[*at].id)
        })
        .map(|(target, parameter)| DerivedRequest {
            target,
            constant: 0.0,
            terms: vec![TermRequest {
                parameter,
                factor: 1.0,
            }],
            expression: None,
        })
        .collect()
}

/// The entity of the models of the fit a parameter sets: its target, and for a parameter whose
/// target is no entity of the model (`external`, which only the derived values of the host
/// read) or which is a version (`version`, see [`held`]) the constant of the models of the fit
/// which holds its value ([`crate::names::external_holder`]).
pub(crate) fn parameter_entity(parameter: &crate::document::Parameter, version: bool) -> String {
    if parameter.external || version {
        crate::names::external_holder(&parameter.id)
    } else {
        parameter.target.clone()
    }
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
    let versions = held(document);
    document
        .parameters
        .iter()
        .zip(&factors)
        .zip(&versions)
        .map(|((p, &factor), &version)| {
            let lower = p.lower * factor;
            let upper = p.upper * factor;
            ParameterRequest {
                id: parameter_entity(p, version),
                start: (p.start * factor).max(lower).min(upper),
                lower,
                upper,
                scale: p.scale,
            }
        })
        .collect()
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
        for (at, _) in parts[k].iter().enumerate() {
            if let Some(column) = part_noise_column(document, k, &parts[k], at)
                && !selections.contains(&column)
            {
                selections.push(column);
            }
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
        &gp.added,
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
        if noise_column(document, k).is_some() {
            let noise = &mapping.noise;
            let formula = noise_model(document, k);
            let Some(rows) = noise_rows(document, k) else {
                return Err(FitProblemError::document(format!(
                    "has the noise '{}' of the mapping '{}', whose placeholders have not one \
                     value for every measurement",
                    noise.formula, mapping.id
                )));
            };
            let mut written: Vec<String> = Vec::new();
            for (at, part) in parts[k].iter().enumerate() {
                let column = part_noise_column(document, k, &parts[k], at)
                    .expect("a scale which is a column");
                if written.contains(&column) {
                    continue;
                }
                let base = noise_column(document, k).expect("a scale which is a column");
                let suffix = column.strip_prefix(&base).unwrap_or("").to_string();
                let mut names: Vec<(String, String)> = Vec::new();
                if let Some(observable) = &noise.observable {
                    let read = part.column.clone().unwrap_or_else(|| {
                        observable_column(resolved, mapping.group, &mapping.y.id)
                    });
                    let helper = noise_helper(&mapping.mapping, &suffix);
                    add_formula(&helper, &read, &symbols, &mut entities, &[])?;
                    names.push((observable.clone(), helper));
                }
                add_observable(
                    &column,
                    &formula,
                    &rows[part.noise],
                    &symbols,
                    &mut entities,
                    &names,
                )?;
                written.push(column);
            }
        }
    }
    Ok(entities)
}

/// A request of the document, see the module.
fn planned(resolved: &Resolved<'_>, of: Of, seed: Option<u64>) -> Result<Planned, FitProblemError> {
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
    // per model, the formulas at a change the engine evaluates as expressions of the model of
    // the fit, and the constants which hold the value of a parameter a change sets
    let mut expressions: Vec<Vec<String>> = vec![Vec::new(); document.models.len()];
    let mut holders: Vec<Vec<String>> = vec![Vec::new(); document.models.len()];
    let mut reduced: Vec<(usize, usize, KeptGroup)> = Vec::new();
    // the group of every condition and its curve, in the order of the conditions
    let mut groups_of: Vec<usize> = Vec::new();
    let mut curves_of: Vec<ConditionCurve> = Vec::new();
    // the index of the first point of every group among the points of every group, which
    // numbers the seeds of the conditions alike in the cost and in the evaluation
    let first_points: Vec<usize> = resolved
        .groups
        .iter()
        .scan(0, |next, gp| {
            let first = *next;
            *next += gp.points.as_ref().map_or(1, |points| points.flat.len());
            Some(first)
        })
        .collect();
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
        let free = group_targets(document, g, &pinned_targets);
        let versions = version_values(document, g, &pinned_targets);
        for &point in &points {
            let with_point = gp.points.as_ref().map(|p| (p, point));
            let plan = evaluated_plan(&gp.plan, group, &starts, with_point, gp.end, model)?;
            let constants = Constants::of(&plan);
            let (plan, mut derived) = derived_of(&plan, &free, model)?;
            // the value of a version is set before the derived values which read it
            derived.splice(0..0, versions.iter().cloned());
            let timed = gp
                .points
                .as_ref()
                .map(|p| p.values(point).timed)
                .unwrap_or_default();
            let held = held_changes(&gp.plan, &free, &timed);
            let selections = match &gp.kept {
                None => selections_of(resolved, g, &selected, &parts),
                Some(_) => {
                    let kept = kept_of(resolved, g, &selected, point)?;
                    let mut columns = kept.columns();
                    // the noise columns of the timecourses of the group, read at their times,
                    // and the columns of the rows of placeholders of an observable model
                    for &k in &selected {
                        if document.mappings[k].observable_model.is_some() {
                            for part in &parts[k] {
                                if let Some(column) = &part.column
                                    && !columns.contains(column)
                                {
                                    columns.push(column.clone());
                                }
                            }
                        }
                        for (at, _) in parts[k].iter().enumerate() {
                            if let Some(column) = part_noise_column(document, k, &parts[k], at)
                                && !columns.contains(&column)
                            {
                                columns.push(column);
                            }
                        }
                    }
                    reduced.push((g, point, kept));
                    columns
                }
            };
            let id = condition_id(resolved, g, selected[0], gp.points.as_ref().map(|_| point));
            let mut request = request_of(
                &plan,
                model,
                &selections,
                &group.scan.settings,
                &constants,
                &free,
                &mut expressions[at],
            )?;
            // the condition draws from the child seed of the index of its point
            let seed = seed.map(|seed| child_seed(seed, (first_points[g] + point) as u64));
            request.seed = seed;
            let curve = match &gp.kept {
                Some(_) => CurveOutput::Own,
                None => {
                    let own = evaluated_plan(&gp.own, group, &starts, with_point, None, model)?;
                    let own_constants = Constants::of(&own);
                    let (own, _) = derived_of(&own, &free, model)?;
                    // the expressions of the model of the fit are the ones of the conditions:
                    // a curve which needs another one has none
                    let mut scratch = expressions[at].clone();
                    let mut own_request = request_of(
                        &own,
                        model,
                        &selections,
                        &group.scan.settings,
                        &own_constants,
                        &free,
                        &mut scratch,
                    )?;
                    own_request.seed = seed;
                    hold(&mut own_request, &held);
                    if scratch.len() == expressions[at].len() {
                        CurveOutput::Request(Box::new(own_request))
                    } else {
                        CurveOutput::Refused(format!(
                            "the own output of the simulation of the group {g} reaches a change \
                             of a formula the model of the fit carries no expression of, since \
                             no condition of the fit reaches it"
                        ))
                    }
                }
            };
            for holder in hold(&mut request, &held) {
                if !holders[at].contains(&holder.target) {
                    holders[at].push(holder.target.clone());
                }
                derived.push(holder);
            }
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
                derive: group.derived.clone().filter(|targets| !targets.is_empty()),
            });
            of_point.push((g, point, id));
            groups_of.push(g);
            curves_of.push(ConditionCurve {
                output: curve,
                time_shift: plan.time_shift,
            });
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
            let mut entities = entities_of(resolved, at, of, &parts)?;
            let symbols = Symbols::new(&resolved.sbml[at]);
            for (n, text) in expressions[at].iter().enumerate() {
                add_formula(
                    &crate::names::change_expression(n),
                    text,
                    &symbols,
                    &mut entities,
                    &[],
                )?;
            }
            for holder in &holders[at] {
                entities.constants.push((holder.clone(), 0.0));
            }
            // the models of the evaluation hold the factor of a subject of every target a
            // simulation of the model sets, which a predictive check scales
            if of == Of::Evaluation {
                for target in assigned_entities(resolved)? {
                    entities
                        .constants
                        .push((crate::names::factor_holder(&target), 1.0));
                }
            }
            // a parameter which no entity of the model is holds its value in a constant of
            // every model of the fit, the varying target of every condition, and so does a
            // version, which writes its target in some conditions only
            let versions = held(document);
            for (parameter, _) in document
                .parameters
                .iter()
                .zip(&versions)
                .filter(|(p, version)| p.external || **version)
            {
                entities.constants.push((
                    crate::names::external_holder(&parameter.id),
                    parameter.start,
                ));
            }
            // an estimated noise parameter is a constant of every model of the fit of its own
            // id, which the noise of the mappings which name it reads and every condition sets
            for parameter in document.parameters.iter().filter(|p| p.noise) {
                entities
                    .constants
                    .push((parameter.id.clone(), parameter.start));
            }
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
        loss: loss_of(document),
    };
    Ok(Planned {
        request,
        rows,
        mappings: layout,
        priors: prior_rows,
        models,
        groups: groups_of,
        curves: curves_of,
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

/// The loss function of least squares a request carries, `None` for the residuals as they
/// are (and for a likelihood, which has none), which the fit of the engine applies to the
/// residuals of the curves.
fn loss_of(document: &FitProblem) -> Option<String> {
    use crate::document::{Loss, Objective};
    if document.settings.objective != Objective::LeastSquares {
        return None;
    }
    match document.settings.loss_function {
        Loss::Linear => None,
        Loss::SoftL1 => Some("soft_l1".to_string()),
        Loss::Cauchy => Some("cauchy".to_string()),
        Loss::Arctan => Some("arctan".to_string()),
    }
}

/// A residual of least squares through the loss function of the settings, sbmlsim's
/// `apply_loss_function` ([`sbmlsim_fit::ResidualLoss::apply`]): the cost of a fit is
/// `0.5 * sum(rho(r^2))`, so a residual is `sign(r) * sqrt(rho(r^2))` with the `rho` of
/// `scipy.optimize.least_squares`. The loss is applied to every residual of the data, never to
/// the rows of a likelihood or of a prior, whose objective has none; the request carries it as
/// `loss`, and the fit of the engine applies it.
#[must_use]
pub fn loss(kind: crate::document::Loss, r: f64) -> f64 {
    use crate::document::Loss;
    use sbmlsim_fit::ResidualLoss;
    match kind {
        Loss::Linear => r,
        Loss::SoftL1 => ResidualLoss::SoftL1.apply(r),
        Loss::Cauchy => ResidualLoss::Cauchy.apply(r),
        Loss::Arctan => ResidualLoss::Arctan.apply(r),
    }
}
