//! The derived values of the host of a document: the targets a function of the host derives
//! from the parameters for the simulation of a group (sbmlsim's hybridizations, e.g. the
//! outputs of a neural network), asked in the words of the document.
//!
//! A group of a document names the entities its derived changes set (`derived`); every
//! condition of the group carries them as the targets of the host of its request
//! ([`sbmlsim_fit::ConditionRequest::derive`]). The fit asks its host for their values before
//! every simulation ([`sbmlsim_abi::HostDerive`]); [`derive_of`] answers that question with a
//! function of the host which reads the question of the document ([`DeriveQuestion`]): the
//! group and the id of the condition of every point, and what the condition sets before the
//! initialization by the entity of the model, the value of a parameter which no entity of the
//! model is, and of a version of a parameter of a part of the data ([`crate::names::external_holder`]),
//! under the id of the parameter, which is what a hybridization of sbmlsim reads.

use std::collections::BTreeMap;
use std::sync::Arc;

use sbmlsim_abi::{HostDerive, HostDerived};
use sbmlsim_fit::FitRequest;
use serde::{Deserialize, Serialize};

use crate::document::FitProblem;

/// The question of the derived values of the host of evaluations of a document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeriveQuestion {
    /// The points, one per condition of an evaluation whose group derives values of the host.
    pub points: Vec<DerivePoint>,
}

/// One condition of an evaluation whose group derives values of the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DerivePoint {
    /// The index of the point in the question of the fit, which an error of the answer names.
    pub index: usize,
    /// The group of the condition, its position in the groups of the document.
    pub group: usize,
    /// The id of the condition in its request.
    pub condition: String,
    /// The targets whose values the host answers, in this order: the `derived` of the group.
    pub targets: Vec<String>,
    /// What the condition sets before the initialization at this point: the values of the
    /// pre-initialization of its simulation and the values of the targets of the parameters of
    /// the fit (in the units of the model), by the entity; the value of a parameter which is no
    /// entity of the model under the id of the parameter.
    pub values: BTreeMap<String, f64>,
}

/// The function of a host which derives the values of the targets of the groups of a document,
/// one value per target of every point in the order of [`DeriveQuestion::points`], with the
/// points whose function failed among the errors.
pub type DocumentDerive = dyn Fn(&DeriveQuestion) -> Result<HostDerived, String> + Send + Sync;

/// The group of every condition of the requests of a document, by the id of the condition.
pub type ConditionGroups = Vec<(String, usize)>;

/// The groups of the conditions of a request, see [`crate::Planned::groups`].
#[must_use]
pub fn condition_groups(planned: &crate::Planned) -> ConditionGroups {
    planned
        .request
        .conditions
        .iter()
        .zip(&planned.groups)
        .map(|(condition, group)| (condition.id.clone(), *group))
        .collect()
}

/// The function of the fit of a request of a document which answers its question of the
/// derived values of the host with `derive`, which reads the question of the document.
///
/// `groups` holds the group of every condition the request may name, by its id (the
/// conditions of the request of the cost and of the evaluation, of which every other request
/// of the analyses simulates some).
#[must_use]
pub fn derive_of(
    document: &FitProblem,
    request: &FitRequest,
    groups: &ConditionGroups,
    derive: Arc<DocumentDerive>,
) -> Arc<sbmlsim_fit::Derive> {
    let ids: Vec<String> = request.conditions.iter().map(|c| c.id.clone()).collect();
    let group_of: Vec<Option<usize>> = ids
        .iter()
        .map(|id| groups.iter().find(|(c, _)| c == id).map(|(_, g)| *g))
        .collect();
    let versions = crate::build::held(document);
    let external: Vec<(String, String)> = document
        .parameters
        .iter()
        .zip(&versions)
        .filter(|(p, version)| p.external || **version)
        .map(|(p, _)| (crate::names::external_holder(&p.id), p.id.clone()))
        .collect();
    Arc::new(
        move |question: &HostDerive| -> Result<HostDerived, String> {
            let mut points = Vec::with_capacity(question.points.len());
            for point in &question.points {
                let group = group_of
                    .get(point.condition)
                    .copied()
                    .flatten()
                    .ok_or_else(|| {
                        format!(
                            "the condition {} of the request is no condition of a group of the \
                         document",
                            point.condition
                        )
                    })?;
                let values = point
                    .values
                    .iter()
                    .map(|(id, value)| {
                        let id = external
                            .iter()
                            .find(|(holder, _)| holder == id)
                            .map_or(id.clone(), |(_, pid)| pid.clone());
                        (id, *value)
                    })
                    .collect();
                points.push(DerivePoint {
                    index: point.index,
                    group,
                    condition: ids[point.condition].clone(),
                    targets: point.targets.clone(),
                    values,
                });
            }
            derive(&DeriveQuestion { points })
        },
    )
}
