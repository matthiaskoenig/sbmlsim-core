//! What a planner of the fit of sbmlsim reads of the planner of a scan: the points of a scan,
//! the observables of a run compiled against a model, the request of a plan without its
//! changes and the formulas of the math of PEtab, so the requests `fit/1` which
//! `sbmlsim-fitproblem` builds are planned by the rules of the scans, one implementation.

use crate::error::ScanError;
use crate::expand::{Expanded, check_scan};
use crate::model::ModelInfo;
use crate::observables::{self, Kind, Node};
use crate::plan::Plan;
use crate::request::ScanRequest;

/// The points of a scan of one model, its dimensions expanded against the model: the plan of
/// the simulation and the values of every point ([`Expanded::point_values`]).
///
/// # Errors
///
/// A scan which does not fit the model, see [`crate::Scan::open`].
pub fn scan_points(request: &ScanRequest, model: &ModelInfo) -> Result<Expanded, ScanError> {
    check_scan(&request.scan)?;
    Expanded::new(
        &request.scan,
        std::slice::from_ref(model),
        &[String::new()],
        std::slice::from_ref(&request.changes),
    )
}

/// What an observable of a run is per simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservableKind {
    /// A value per simulation.
    Scalar,
    /// A value per output point.
    Timecourse,
}

/// An observable of a run compiled against a model, in the order of what it reads.
#[derive(Debug, Clone, PartialEq)]
pub enum CompiledObservable {
    /// A formula: its text, whether it reads a reduction, its kind and the factor from its
    /// derived unit into its declared one, which its values are multiplied by.
    Formula {
        /// The id.
        id: String,
        /// The formula as it was given.
        formula: String,
        /// The number of reductions it reads (`max`, `min`, `mean`, `at`).
        reductions: usize,
        /// Its kind.
        kind: ObservableKind,
        /// The factor of its declared unit.
        factor: f64,
    },
    /// A function of the host.
    Custom {
        /// The id.
        id: String,
    },
    /// A non-compartmental analysis.
    Pk {
        /// The id.
        id: String,
        /// The timecourse it analyses.
        selection: String,
        /// The target of its dose, `None` for a fixed dose or without one.
        dose_target: Option<String>,
        /// The parameters it gives, every one the output `<id>.<parameter>`.
        parameters: Vec<String>,
    },
}

impl CompiledObservable {
    /// The id.
    pub fn id(&self) -> &str {
        match self {
            CompiledObservable::Formula { id, .. }
            | CompiledObservable::Custom { id }
            | CompiledObservable::Pk { id, .. } => id,
        }
    }
}

/// The observables of a run compiled against a model, sbmlsim's `ObservableGraph`.
#[derive(Debug, Clone)]
pub struct CompiledObservables {
    /// The observables the kept outputs need, in the order of what they read.
    pub nodes: Vec<CompiledObservable>,
    /// The selections the observables read and the kept selections, without `time`, in the
    /// order they are first read.
    pub selections: Vec<String>,
    graph: observables::Graph,
    /// The PK observables of the run which give no options of their analysis.
    default_options: Vec<String>,
}

impl CompiledObservables {
    /// The batch and the options of the analysis of the PK observable `id` which a curve of a
    /// fit reduces on a plan, sbmlsim's `fit.reductions.pk_batch`: one sample of a synthetic
    /// timecourse with the doses of the plan, see the crate `sbmlsim-fit`'s `Reduction::Pk`.
    ///
    /// # Errors
    ///
    /// An id of no PK observable of the run, or a dose the plan sets by a formula.
    pub fn pk_batch(
        &self,
        id: &str,
        plan: &Plan,
    ) -> Result<
        (
            pkpdutils_core::pkpdutils_abi::Batch,
            pkpdutils_core::pkpdutils_abi::NcaOptions,
        ),
        String,
    > {
        let node = self
            .graph
            .nodes
            .iter()
            .find_map(|node| match node {
                Node::Pk(pk) if pk.id == id => Some(pk),
                _ => None,
            })
            .ok_or_else(|| format!("'{id}' is no PK observable of the run"))?;
        // the options of an observable which gives none are pkpdutils' `NCAOptions()`, which
        // the planner of a scan runs without an uncertainty
        let options = if self.default_options.iter().any(|o| o == id) {
            pkpdutils_core::pkpdutils_abi::NcaOptions::default()
        } else {
            node.options.clone()
        };
        Ok((crate::pk::reduction_batch(node, plan)?, options))
    }
}

/// The parts of a formula of reductions: the formula outside of them, every reduction replaced
/// by its symbol, and every reduction with its symbol, the name of its function (`max`,
/// `min`, `mean`, `at`) and the texts of its arguments, an inner reduction first.
#[derive(Debug, Clone, PartialEq)]
pub struct ReducedParts {
    /// The formula outside of the reductions.
    pub outer: String,
    /// The reductions: the symbol, the function and the arguments.
    pub reductions: Vec<(String, String, Vec<String>)>,
}

/// The reductions of a formula, sbmlsim's `reduce_formula`.
///
/// # Errors
///
/// Unbalanced parentheses or a reduction without its number of arguments.
pub fn reduced_parts(formula: &str) -> Result<ReducedParts, String> {
    let reduced = crate::reduce::Reduced::new(formula)?;
    let mut texts = Vec::new();
    let chars: Vec<char> = formula.chars().collect();
    let outer = crate::reduce::replace(&chars, formula, &mut texts)?;
    let reductions = reduced
        .reductions
        .iter()
        .zip(texts)
        .map(|(r, (_, arguments))| (r.symbol.clone(), r.function.name().to_string(), arguments))
        .collect();
    Ok(ReducedParts { outer, reductions })
}

/// The observables of the run of a request `scan/1` compiled against a model and the plans of
/// its simulations, as the scan compiles them.
///
/// # Errors
///
/// An observable which does not fit the model, see [`crate::Scan::open`].
pub fn compile_observables(
    request: &ScanRequest,
    model: &ModelInfo,
    plans: &[Plan],
) -> Result<CompiledObservables, ScanError> {
    let graph = observables::compile(
        &request.observables,
        &request.selections,
        request.keep.as_deref(),
        model,
        plans,
    )?;
    let kind = |kind: Kind| match kind {
        Kind::Scalar => ObservableKind::Scalar,
        Kind::Timecourse => ObservableKind::Timecourse,
    };
    let nodes = graph
        .nodes
        .iter()
        .map(|node| match node {
            Node::Formula {
                id,
                reduced,
                kind: k,
                factor,
            } => CompiledObservable::Formula {
                id: id.clone(),
                formula: reduced.formula.clone(),
                reductions: reduced.reductions.len(),
                kind: kind(*k),
                factor: *factor,
            },
            Node::Custom { id, .. } => CompiledObservable::Custom { id: id.clone() },
            Node::Pk(pk) => CompiledObservable::Pk {
                id: pk.id.clone(),
                selection: pk.selection.clone(),
                dose_target: pk.dose.as_ref().and_then(|d| d.target.clone()),
                parameters: pk.parameters.clone(),
            },
        })
        .collect();
    Ok(CompiledObservables {
        nodes,
        selections: graph.selections.clone(),
        graph,
        default_options: request
            .observables
            .iter()
            .filter_map(|o| match o {
                crate::request::Observable::Pk {
                    id, options: None, ..
                } => Some(id.clone()),
                _ => None,
            })
            .collect(),
    })
}
