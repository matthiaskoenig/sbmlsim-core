//! The selection of a model of a problem among candidates which differ in the parameters they
//! estimate: the contract `select/1`, the model selection of petab-select and pyPESTO.
//!
//! A candidate is the problem with some of its parameters estimated and the others fixed at a
//! value, usually 0 for a term of the model which is then absent. A [`ModelSpace`] gives the
//! candidates: subspaces of the table `model_space.tsv` of petab-select, every parameter of a
//! subspace with its values, numbers it is fixed at or `estimate`, and every combination of
//! them a model. A parameter of the problem which no subspace names keeps its row of the
//! parameter table.
//!
//! Every candidate is fitted by a multistart: its plan is the plan of the problem with the
//! estimate flags and the nominal values of the candidate ([`Plan::with_choices`]), so its
//! models are the ones of the problem and nothing is compiled again; the starts are its
//! nominal values (inside the bounds) and points drawn uniformly in the space the fit searches
//! (`log10` of a parameter of positive bounds) from a seed, the draws of a parameter the same
//! in every candidate. A candidate which estimates no parameter is evaluated once.
//!
//! The candidates are compared by an information criterion of their best fit, as petab-select
//! computes it ([`sbmlsim_stats::metrics`]): `AIC = 2 k + 2 nllh`, `AICc = AIC + 2 k (k + 1) /
//! (n - k - 1)` and `BIC = k ln(n) + 2 nllh`, where `nllh` is the objective of PEtab (the
//! negative log-likelihood, the negative log posterior of a candidate with priors), `k` the
//! number of parameters the candidate estimates, the parameters of the noise and of the
//! observables included, as petab-select counts the free parameters of its PEtab problem, and
//! `n` the number of measurements which enter the likelihood plus the number of the priors of
//! the estimated parameters.
//!
//! The search ([`Method`]) is the one of petab-select: `brute_force` fits every model of the
//! space; `forward` starts at the models of the fewest estimated parameters (or at a model
//! given), and every step fits the models which estimate the parameters of the current model
//! and the fewest more of the space, and moves to the best of them while it improves the
//! criterion by more than the threshold; `backward` steps from the most estimated parameters
//! down. A model is fitted once.
//!
//! [`Selection`] is the search, pure: it asks for the fits of the candidates of a step and is
//! told their outcomes. Natively [`Executor::select`] fits the candidates of a step side by
//! side on the threads of one pool of the batch, every start of every candidate next to each
//! other; a page drives [`SelectAsking`], which asks for the simulations of every fit of a step
//! at once and tells their results, so it fits the candidates of the batch, to the bit when its
//! simulations are the ones of the batch.

use std::collections::{BTreeSet, HashSet};
use std::fmt;

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use sbmlsim_abi::{EngineError, SimulationResult};
use sbmlsim_fit::{Ask, Asking, Fit, Opening, Settings, Simulation};
use sbmlsim_sensitivity::random::Stream;
use sbmlsim_stats::metrics;

#[cfg(feature = "native")]
use crate::Executor;
use crate::PetabError;
use crate::plan::{Evaluation, Plan};

/// The contract of a request and an answer of a model selection.
pub const SELECT_CONTRACT: &str = "select/1";

/// The number of models a space may have unless a request allows more, see
/// [`SelectRequest::max_models`].
pub const MAX_MODELS: usize = 1024;

// ---------------------------------------------------------------------------------------------
// the model space

/// What a parameter of a model is: estimated, or fixed at a value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    /// Estimated, between the bounds of its row of the parameter table.
    Estimate,
    /// Fixed at a value.
    Fixed(f64),
}

impl Choice {
    /// A value of a cell of `model_space.tsv`: `estimate` or a number.
    fn parse(text: &str) -> Option<Choice> {
        let text = text.trim();
        if text == "estimate" {
            return Some(Choice::Estimate);
        }
        text.parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map(Choice::Fixed)
    }
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Choice::Estimate => f.write_str("estimate"),
            Choice::Fixed(value) => write!(f, "{value}"),
        }
    }
}

impl Serialize for Choice {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Choice::Estimate => serializer.serialize_str("estimate"),
            Choice::Fixed(value) => serializer.serialize_f64(*value),
        }
    }
}

impl<'de> Deserialize<'de> for Choice {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Choice, D::Error> {
        deserializer.deserialize_any(ChoiceVisitor)
    }
}

struct ChoiceVisitor;

impl Visitor<'_> for ChoiceVisitor {
    type Value = Choice;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("\"estimate\" or a finite number")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Choice, E> {
        Choice::parse(text).ok_or_else(|| {
            E::custom(format!(
                "the value '{text}' is neither \"estimate\" nor a number"
            ))
        })
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Choice, E> {
        if value.is_finite() {
            Ok(Choice::Fixed(value))
        } else {
            Err(E::custom("a fixed value is a finite number"))
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Choice, E> {
        Ok(Choice::Fixed(value as f64))
    }

    #[allow(clippy::cast_precision_loss)]
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Choice, E> {
        Ok(Choice::Fixed(value as f64))
    }
}

/// The values of a parameter of a subspace: one value or a list of them.
struct Values(Vec<Choice>);

impl<'de> Deserialize<'de> for Values {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Values, D::Error> {
        struct ValuesVisitor;
        impl<'de> Visitor<'de> for ValuesVisitor {
            type Value = Values;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("\"estimate\", a number or a list of them")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Values, A::Error> {
                let mut values = Vec::new();
                while let Some(value) = seq.next_element::<Choice>()? {
                    values.push(value);
                }
                Ok(Values(values))
            }
            fn visit_str<E: de::Error>(self, text: &str) -> Result<Values, E> {
                ChoiceVisitor
                    .visit_str(text)
                    .map(|value| Values(vec![value]))
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Values, E> {
                ChoiceVisitor
                    .visit_f64(value)
                    .map(|value| Values(vec![value]))
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Values, E> {
                ChoiceVisitor
                    .visit_i64(value)
                    .map(|value| Values(vec![value]))
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Values, E> {
                ChoiceVisitor
                    .visit_u64(value)
                    .map(|value| Values(vec![value]))
            }
        }
        deserializer.deserialize_any(ValuesVisitor)
    }
}

/// A map of JSON whose entries keep their order, as pairs.
mod ordered {
    use super::{Deserializer, MapAccess, SerializeMap, Serializer, Visitor, de, fmt};
    use std::marker::PhantomData;

    pub fn serialize<S: Serializer, V: serde::Serialize>(
        entries: &[(String, V)],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(entries.len()))?;
        for (key, value) in entries {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }

    pub fn entries<'de, D: Deserializer<'de>, V: serde::Deserialize<'de>>(
        deserializer: D,
    ) -> Result<Vec<(String, V)>, D::Error> {
        struct Entries<V>(PhantomData<V>);
        impl<'de, V: serde::Deserialize<'de>> Visitor<'de> for Entries<V> {
            type Value = Vec<(String, V)>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object of the parameters by their ids")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries: Vec<(String, V)> = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, V>()? {
                    if entries.iter().any(|(known, _)| *known == key) {
                        return Err(de::Error::custom(format!("the parameter {key} is twice")));
                    }
                    entries.push((key, value));
                }
                Ok(entries)
            }
        }
        deserializer.deserialize_map(Entries(PhantomData))
    }
}

/// A subspace of a model space: every parameter with its values, every combination of them a
/// model, a row of `model_space.tsv`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Subspace {
    /// The id of the subspace, the prefix of the ids of its models.
    pub id: String,
    /// The parameters, each with its values, in their order: the order of the digits of the id
    /// of a model.
    #[serde(serialize_with = "ordered::serialize")]
    pub parameters: Vec<(String, Vec<Choice>)>,
}

impl<'de> Deserialize<'de> for Subspace {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Subspace, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            id: String,
            #[serde(deserialize_with = "ordered::entries")]
            parameters: Vec<(String, Values)>,
        }
        let raw = Raw::deserialize(deserializer)?;
        Ok(Subspace {
            id: raw.id,
            parameters: raw
                .parameters
                .into_iter()
                .map(|(id, values)| (id, values.0))
                .collect(),
        })
    }
}

impl Subspace {
    /// The number of its models, saturated.
    #[must_use]
    pub fn size(&self) -> usize {
        self.parameters.iter().fold(1usize, |size, (_, values)| {
            size.saturating_mul(values.len())
        })
    }
}

/// A model of a space: a choice for every parameter of its subspace.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// The id, the subspace and the index of the value of every parameter, `M1-011`, the hash
    /// of petab-select.
    pub id: String,
    /// The id of its subspace.
    pub subspace: String,
    /// The parameters of the subspace and their values in the model.
    pub parameters: Vec<(String, Choice)>,
}

impl Model {
    /// The ids of the parameters of the space the model estimates.
    fn estimated(&self) -> BTreeSet<&str> {
        self.parameters
            .iter()
            .filter(|(_, choice)| *choice == Choice::Estimate)
            .map(|(id, _)| id.as_str())
            .collect()
    }
}

/// The candidates of a selection: subspaces, see the module.
///
/// It reads from JSON as a list of subspaces (`[{"id": "M1", "parameters": {"k1": [0,
/// "estimate"], "k2": 0.1}}]`) or as the text of a table `model_space.tsv` of petab-select, and
/// writes the list.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ModelSpace {
    /// The subspaces.
    pub subspaces: Vec<Subspace>,
}

impl<'de> Deserialize<'de> for ModelSpace {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<ModelSpace, D::Error> {
        struct SpaceVisitor;
        impl<'de> Visitor<'de> for SpaceVisitor {
            type Value = ModelSpace;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a list of subspaces or the text of a table model_space.tsv")
            }
            fn visit_str<E: de::Error>(self, text: &str) -> Result<ModelSpace, E> {
                ModelSpace::from_tsv(text).map_err(E::custom)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<ModelSpace, A::Error> {
                let mut subspaces = Vec::new();
                while let Some(subspace) = seq.next_element::<Subspace>()? {
                    subspaces.push(subspace);
                }
                Ok(ModelSpace { subspaces })
            }
        }
        deserializer.deserialize_any(SpaceVisitor)
    }
}

impl ModelSpace {
    /// The space of the text of a table `model_space.tsv` of petab-select: a column
    /// `model_subspace_id`, optionally `model_subspace_petab_yaml` (which is not read: the
    /// space is one of the problem it selects in), and a column per parameter, whose cells are
    /// its values separated by `;`, numbers or `estimate`.
    ///
    /// # Errors
    ///
    /// A table without the column `model_subspace_id` or with a cell which is no list of values.
    pub fn from_tsv(text: &str) -> Result<ModelSpace, PetabError> {
        let mut lines = text
            .lines()
            .map(|line| line.trim_end_matches('\r'))
            .filter(|line| !line.trim().is_empty());
        let header: Vec<&str> = lines
            .next()
            .ok_or_else(|| PetabError::Table("the model space has no header".to_string()))?
            .split('\t')
            .map(str::trim)
            .collect();
        let id = header
            .iter()
            .position(|column| *column == "model_subspace_id")
            .ok_or_else(|| {
                PetabError::Table("the model space has no column model_subspace_id".to_string())
            })?;
        let skipped = |k: usize| k == id || header[k] == "model_subspace_petab_yaml";
        let mut subspaces = Vec::new();
        for (row, line) in lines.enumerate() {
            let cells: Vec<&str> = line.split('\t').collect();
            if cells.len() != header.len() {
                return Err(PetabError::Table(format!(
                    "the row {} of the model space has {} cells and the header {} columns",
                    row + 1,
                    cells.len(),
                    header.len()
                )));
            }
            let mut parameters = Vec::new();
            for (k, cell) in cells.iter().enumerate() {
                if skipped(k) {
                    continue;
                }
                let values = cell
                    .split(';')
                    .map(|text| {
                        Choice::parse(text).ok_or_else(|| {
                            PetabError::Table(format!(
                                "the row {} of the model space gives {} the value '{}', which \
                                 is neither estimate nor a number",
                                row + 1,
                                header[k],
                                text.trim()
                            ))
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                parameters.push((header[k].to_string(), values));
            }
            subspaces.push(Subspace {
                id: cells[id].trim().to_string(),
                parameters,
            });
        }
        Ok(ModelSpace { subspaces })
    }

    /// The number of its models, saturated.
    #[must_use]
    pub fn size(&self) -> usize {
        self.subspaces.iter().fold(0usize, |size, subspace| {
            size.saturating_add(subspace.size())
        })
    }

    /// Its models, subspace after subspace, the last parameter of a subspace the fastest, as
    /// petab-select orders them.
    #[must_use]
    pub fn models(&self) -> Vec<Model> {
        let mut models = Vec::with_capacity(self.size());
        for subspace in &self.subspaces {
            let wide = subspace
                .parameters
                .iter()
                .any(|(_, values)| values.len() > 10);
            if subspace
                .parameters
                .iter()
                .any(|(_, values)| values.is_empty())
            {
                continue;
            }
            let mut at = vec![0usize; subspace.parameters.len()];
            'models: loop {
                let digits: Vec<String> = at.iter().map(ToString::to_string).collect();
                models.push(Model {
                    id: format!(
                        "{}-{}",
                        subspace.id,
                        digits.join(if wide { "." } else { "" })
                    ),
                    subspace: subspace.id.clone(),
                    parameters: subspace
                        .parameters
                        .iter()
                        .zip(&at)
                        .map(|((id, values), &k)| (id.clone(), values[k]))
                        .collect(),
                });
                // the odometer of the indices, the last the fastest
                for k in (0..at.len()).rev() {
                    at[k] += 1;
                    if at[k] < subspace.parameters[k].1.len() {
                        continue 'models;
                    }
                    at[k] = 0;
                }
                break;
            }
        }
        models
    }
}

// ---------------------------------------------------------------------------------------------
// the request

/// How the candidates are searched, petab-select's methods.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Steps up from the fewest estimated parameters, see the module.
    #[default]
    Forward,
    /// Steps down from the most estimated parameters.
    Backward,
    /// Fits every model of the space.
    #[serde(alias = "exhaustive")]
    BruteForce,
}

/// The information criterion the candidates are compared by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Criterion {
    /// `2 k + 2 nllh`.
    #[default]
    #[serde(rename = "AIC", alias = "aic")]
    Aic,
    /// `AIC + 2 k (k + 1) / (n - k - 1)`.
    #[serde(rename = "AICc", alias = "aicc")]
    Aicc,
    /// `k ln(n) + 2 nllh`.
    #[serde(rename = "BIC", alias = "bic")]
    Bic,
}

/// The fit of every candidate: a multistart of an optimizer of `sbmlsim-fit`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SelectFit {
    /// The starts of a candidate: its nominal values and `starts - 1` points drawn uniformly in
    /// the space of the fit; at least 1, 5 by default.
    pub starts: usize,
    /// The seed of the drawn starts.
    pub seed: u64,
    /// The optimizer, the settings of [`Executor::fit`], whose tolerances are the ones of
    /// [`Plan::fit_settings`] where they give none.
    pub optimizer: Settings,
}

impl Default for SelectFit {
    fn default() -> SelectFit {
        SelectFit {
            starts: 5,
            seed: 0,
            optimizer: Settings::default(),
        }
    }
}

/// A request of the contract `select/1`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SelectRequest {
    /// The contract, `select/1` when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contract: Option<String>,
    /// The candidates.
    pub space: ModelSpace,
    /// How they are searched, `forward` by default.
    pub method: Method,
    /// The criterion they are compared by, `AIC` by default.
    pub criterion: Criterion,
    /// The id of the model of the space a stepwise search starts at (`M1-000`); without, the
    /// first step fits the models of the fewest (`forward`) or the most (`backward`) estimated
    /// parameters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// How much a step must lower the criterion to be taken, petab-select's
    /// `criterion_threshold`; 0 by default, not negative.
    pub threshold: f64,
    /// The most models the space may have, [`MAX_MODELS`] without; a larger space is refused
    /// before anything is fitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_models: Option<usize>,
    /// The most steps of a stepwise search, its first step included; no limit without.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<usize>,
    /// The fit of every candidate.
    pub fit: SelectFit,
}

impl SelectRequest {
    /// Checks the contract and the settings.
    ///
    /// # Errors
    ///
    /// A contract which is not `select/1`, a space larger than its limit or without models, a
    /// threshold which is negative or not finite, a start of a brute force search, no starts
    /// and no steps.
    pub fn check(&self) -> Result<(), PetabError> {
        if let Some(contract) = &self.contract
            && contract != SELECT_CONTRACT
        {
            return Err(PetabError::Invalid(format!(
                "the contract {contract} is not {SELECT_CONTRACT}"
            )));
        }
        let limit = self.max_models.unwrap_or(MAX_MODELS);
        let size = self.space.size();
        if size == 0 {
            return Err(PetabError::Invalid(
                "the model space has no model".to_string(),
            ));
        }
        if size > limit {
            return Err(PetabError::Invalid(format!(
                "the model space has {size} models, more than the {limit} of max_models"
            )));
        }
        let mut ids = HashSet::new();
        for subspace in &self.space.subspaces {
            if !ids.insert(subspace.id.as_str()) {
                return Err(PetabError::Invalid(format!(
                    "the model space has the subspace {} twice",
                    subspace.id
                )));
            }
        }
        if !(self.threshold.is_finite() && self.threshold >= 0.0) {
            return Err(PetabError::Invalid(format!(
                "the threshold {} is not a number of at least 0",
                self.threshold
            )));
        }
        if self.method == Method::BruteForce && self.start.is_some() {
            return Err(PetabError::Invalid(
                "a brute force search has no start model".to_string(),
            ));
        }
        if self.fit.starts == 0 {
            return Err(PetabError::Invalid(
                "a candidate is fitted from at least one start".to_string(),
            ));
        }
        if self.max_steps == Some(0) {
            return Err(PetabError::Invalid(
                "a search takes at least one step".to_string(),
            ));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// the answer

/// The information criteria of a candidate.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Criteria {
    /// The AIC.
    #[serde(rename = "AIC")]
    pub aic: f64,
    /// The AICc.
    #[serde(rename = "AICc")]
    pub aicc: f64,
    /// The BIC.
    #[serde(rename = "BIC")]
    pub bic: f64,
}

impl Criteria {
    /// The criteria of an objective of `k` estimated parameters and `n` data points.
    #[must_use]
    pub fn of(objective: f64, k: usize, n: usize) -> Criteria {
        Criteria {
            aic: metrics::aic(objective, k),
            aicc: metrics::aicc(objective, k, n),
            bic: metrics::bic(objective, k, n),
        }
    }

    /// The value of a criterion.
    #[must_use]
    pub fn get(&self, criterion: Criterion) -> f64 {
        match criterion {
            Criterion::Aic => self.aic,
            Criterion::Aicc => self.aicc,
            Criterion::Bic => self.bic,
        }
    }
}

/// A start of the fit of a candidate.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CandidateRun {
    /// The number of the start, 0 the nominal values.
    pub start: usize,
    /// The objective of PEtab at its optimum, `inf` for a run which failed.
    pub objective: f64,
    /// Why its optimizer stopped, `Failed` for a run which failed.
    pub status: String,
    /// The iterations and the evaluations it took.
    pub iterations: u64,
    pub evaluations: u64,
    /// The values of the estimated parameters at its optimum (at its start for a run which
    /// failed), in the order of [`Candidate::estimated`].
    pub x: Vec<f64>,
    /// Why it failed.
    pub error: Option<String>,
}

impl CandidateRun {
    /// The run of a fit of `sbmlsim-fit`, whose cost carries `offset` on top of the objective.
    fn of_fit(start: usize, fit: &Fit, offset: f64, message: Option<String>) -> CandidateRun {
        let failed = fit.status == sbmlsim_fit::FAILED_RUN;
        CandidateRun {
            start,
            objective: if failed {
                f64::INFINITY
            } else {
                fit.cost - offset
            },
            status: fit.status.clone(),
            iterations: fit.iterations,
            evaluations: fit.evaluations,
            x: fit.values.clone(),
            error: failed.then(|| message.unwrap_or_else(|| sbmlsim_fit::FAILED_RUN.to_string())),
        }
    }

    /// A run which failed at its start.
    fn failed(start: usize, x: &[f64], message: String) -> CandidateRun {
        CandidateRun {
            start,
            objective: f64::INFINITY,
            status: sbmlsim_fit::FAILED_RUN.to_string(),
            iterations: 0,
            evaluations: 0,
            x: x.to_vec(),
            error: Some(message),
        }
    }
}

/// The outcome of the fit of a candidate a host tells a selection.
#[derive(Clone, Debug, PartialEq)]
pub struct Calibration {
    /// The values of the estimated parameters at the best optimum.
    pub x: Vec<f64>,
    /// The objective of PEtab there, `inf` when every run failed.
    pub objective: f64,
    /// Every start, in their order; none for a candidate which estimates nothing.
    pub runs: Vec<CandidateRun>,
    /// Why the candidate has no fit.
    pub error: Option<String>,
}

impl Calibration {
    /// The best of the runs of a multistart: the first of the lowest objective.
    #[must_use]
    pub fn of_runs(runs: Vec<CandidateRun>) -> Calibration {
        let mut best: Option<usize> = None;
        for (k, run) in runs.iter().enumerate() {
            if run.error.is_none()
                && run.objective.is_finite()
                && best.is_none_or(|b| run.objective < runs[b].objective)
            {
                best = Some(k);
            }
        }
        match best {
            Some(k) => Calibration {
                x: runs[k].x.clone(),
                objective: runs[k].objective,
                runs,
                error: None,
            },
            None => Calibration {
                x: runs.first().map(|run| run.x.clone()).unwrap_or_default(),
                objective: f64::INFINITY,
                error: Some(match runs.iter().find_map(|run| run.error.clone()) {
                    Some(error) => format!("every start failed: {error}"),
                    None => "no start reached a finite objective".to_string(),
                }),
                runs,
            },
        }
    }

    /// The evaluation of a candidate which estimates no parameter.
    #[must_use]
    pub fn of_evaluation(evaluation: &Evaluation) -> Calibration {
        let error = match evaluation.failures.first() {
            Some((simulation, message)) => {
                Some(format!("the simulation {simulation} failed: {message}"))
            }
            None if !evaluation.llh.is_finite() => {
                Some(format!("the log-likelihood is {}", evaluation.llh))
            }
            None => None,
        };
        Calibration {
            x: Vec::new(),
            objective: if error.is_none() {
                -evaluation.llh
            } else {
                f64::INFINITY
            },
            runs: Vec::new(),
            error,
        }
    }

    /// A candidate whose fit failed before it started.
    fn failed(starts: &[Vec<f64>], message: &str) -> Calibration {
        Calibration::of_runs(
            starts
                .iter()
                .enumerate()
                .map(|(k, start)| CandidateRun::failed(k, start, message.to_string()))
                .collect(),
        )
    }
}

/// A candidate fitted, a row of the answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    /// The id of its model.
    pub id: String,
    /// The id of its subspace.
    pub subspace: String,
    /// The step of the search which fitted it, from 1.
    pub step: usize,
    /// The model the step started from, `None` in the first step and in a brute force search.
    pub predecessor: Option<String>,
    /// The parameters of the space and their values, `estimate` or a number.
    #[serde(
        serialize_with = "ordered::serialize",
        deserialize_with = "ordered::entries"
    )]
    pub parameters: Vec<(String, Choice)>,
    /// The ids of every parameter of the problem it estimates, in the order of the parameter
    /// table.
    pub estimated: Vec<String>,
    /// Their values at the best optimum.
    pub x: Vec<f64>,
    /// The objective of PEtab at the best optimum, the `nllh` of the criteria: the negative
    /// log-likelihood, the negative log posterior of a candidate with priors; `inf` when the
    /// candidate has no fit.
    pub objective: f64,
    /// The number of parameters it estimates, `k` of the criteria.
    pub n_estimated: usize,
    /// The number of the measurements which enter the likelihood.
    pub n_measurements: usize,
    /// The number of the priors of its estimated parameters, which add to the data points `n`
    /// of the AICc and the BIC, as petab-select counts them.
    pub n_priors: usize,
    /// The information criteria.
    pub criteria: Criteria,
    /// Every start of its fit, in their order.
    pub runs: Vec<CandidateRun>,
    /// Why it has no fit: every start failed, or the simulation of a candidate which estimates
    /// nothing failed. A candidate without a fit is never selected.
    pub error: Option<String>,
}

/// A step of the search.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Its number, from 1.
    pub step: usize,
    /// The model it started from, `None` for the first step.
    pub predecessor: Option<String>,
    /// The models it fitted, in their order.
    pub candidates: Vec<String>,
    /// The best of them by the criterion, `None` when none has a fit.
    pub best: Option<String>,
    /// Whether the search moved to the best: the first step of a stepwise search always does,
    /// a later one when the best lowers the criterion of its predecessor by more than the
    /// threshold.
    pub accepted: bool,
}

/// A row of the ranking of the candidates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ranked {
    /// The id of the model.
    pub id: String,
    /// Its criterion, the one of the request.
    pub criterion: f64,
    /// The difference of its criterion to the smallest.
    pub delta: f64,
    /// Its Akaike weight among the ranked candidates, `exp(-delta / 2)` normalized.
    pub weight: f64,
}

/// Why the search ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    /// A brute force search fitted every model of the space.
    Exhausted,
    /// No candidate of the last step lowered the criterion of the current model by more than
    /// the threshold.
    NoImprovement,
    /// The space has no model left to step to.
    NoCandidates,
    /// The search took `max_steps` steps.
    MaxSteps,
    /// No candidate of the first step has a fit.
    Failed,
}

/// The answer of the contract `select/1`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SelectAnswer {
    /// `select/1`.
    pub contract: String,
    /// The method of the search.
    pub method: Method,
    /// The criterion of the comparison.
    pub criterion: Criterion,
    /// The threshold of a step.
    pub threshold: f64,
    /// Every candidate fitted, in the order the search fitted them.
    pub candidates: Vec<Candidate>,
    /// The steps of the search, in their order.
    pub steps: Vec<Step>,
    /// The candidates with a fit by their criterion, the lowest first, with their Akaike
    /// weights.
    pub ranking: Vec<Ranked>,
    /// The id of the model selected: the model a stepwise search ended at, the best model of a
    /// brute force search; `None` when no candidate has a fit.
    pub selected: Option<String>,
    /// Why the search ended.
    pub stop: Stop,
    /// The fit of the candidates, with the tolerances the plan gives its optimizer.
    pub fit: SelectFit,
    /// The time the selection took, as its host measured it.
    pub seconds: f64,
}

impl SelectAnswer {
    /// The candidate selected.
    #[must_use]
    pub fn selected_candidate(&self) -> Option<&Candidate> {
        let id = self.selected.as_ref()?;
        self.candidates.iter().find(|candidate| candidate.id == *id)
    }
}

// ---------------------------------------------------------------------------------------------
// the plan of a candidate

impl Plan {
    /// The plan of a candidate: this plan with the parameters of `choices` estimated or fixed
    /// at their values. Its models and simulations are the ones of this plan, which sets every
    /// parameter of the table in the pre-initialization of a request, so nothing is compiled
    /// again.
    ///
    /// # Errors
    ///
    /// An id which is no parameter of the table, and a parameter to estimate whose bounds are
    /// no interval.
    pub fn with_choices(&self, choices: &[(String, Choice)]) -> Result<Plan, PetabError> {
        let estimates = estimates(self, choices)?;
        let mut plan = self.clone();
        for (parameter, estimate) in plan.parameters.iter_mut().zip(estimates) {
            parameter.estimate = estimate;
        }
        for (id, choice) in choices {
            if let Choice::Fixed(value) = *choice
                && let Some(parameter) = plan.parameters.iter_mut().find(|p| p.id == *id)
            {
                parameter.nominal = value;
            }
        }
        Ok(plan)
    }
}

/// Whether every parameter of the table of a plan is estimated in the candidate of `choices`.
///
/// # Errors
///
/// As [`Plan::with_choices`].
fn estimates(plan: &Plan, choices: &[(String, Choice)]) -> Result<Vec<bool>, PetabError> {
    let mut estimates: Vec<bool> = plan.parameters.iter().map(|p| p.estimate).collect();
    for (id, choice) in choices {
        let k = plan
            .parameters
            .iter()
            .position(|parameter| parameter.id == *id)
            .ok_or_else(|| {
                PetabError::Invalid(format!(
                    "the model space names {id}, which is no parameter of the parameter table"
                ))
            })?;
        let parameter = &plan.parameters[k];
        estimates[k] = *choice == Choice::Estimate;
        if estimates[k]
            && (parameter.lower.is_nan()
                || parameter.upper.is_nan()
                || parameter.lower > parameter.upper)
        {
            return Err(PetabError::Invalid(format!(
                "the model space estimates {id}, whose bounds {} and {} are no interval",
                parameter.lower, parameter.upper
            )));
        }
    }
    Ok(estimates)
}

// ---------------------------------------------------------------------------------------------
// the search

/// The fit of a candidate a selection asks of its host.
#[derive(Clone, Debug)]
pub struct Task {
    /// The id of its model.
    pub id: String,
    /// Its plan, [`Plan::with_choices`].
    pub plan: Plan,
    /// The starts of its fit, the values of its estimated parameters inside their bounds; the
    /// first its nominal values. Empty for a candidate which estimates nothing, which is
    /// evaluated at its nominal values.
    pub starts: Vec<Vec<f64>>,
    /// The settings of its optimizer, with the tolerances of [`Plan::fit_settings`].
    pub settings: Settings,
}

/// The search of a selection, see the module: it asks for the fits of the candidates of a step
/// ([`Selection::ask`]) and takes their outcomes ([`Selection::tell`]).
#[derive(Clone, Debug)]
pub struct Selection {
    plan: Plan,
    request: SelectRequest,
    models: Vec<Model>,
    /// The uniform draws of the starts after the first, a row per start, a column per
    /// parameter of the parameter table.
    draws: Vec<Vec<f64>>,
    n_measurements: usize,
    /// The candidate of every model fitted, by the index of the model.
    fitted: Vec<Option<usize>>,
    candidates: Vec<Candidate>,
    steps: Vec<Step>,
    /// The model the search is at, by its index.
    current: Option<usize>,
    /// The models of the step asked for and not told yet.
    asked: Option<Vec<usize>>,
    stop: Option<Stop>,
}

impl Selection {
    /// The selection of a request among the candidates of a plan.
    ///
    /// # Errors
    ///
    /// As [`SelectRequest::check`]; a space which names a parameter the table has not or
    /// estimates one whose bounds are no interval (not finite, for more than one start); a
    /// start which is no model of the space.
    pub fn new(plan: &Plan, request: &SelectRequest) -> Result<Selection, PetabError> {
        request.check()?;
        let models = request.space.models();
        for model in &models {
            let estimates = estimates(plan, &model.parameters)?;
            if request.fit.starts > 1 {
                for (parameter, _) in plan.parameters.iter().zip(estimates).filter(|(_, e)| *e) {
                    if !(parameter.lower.is_finite() && parameter.upper.is_finite()) {
                        return Err(PetabError::Invalid(format!(
                            "the model {} estimates {}, whose bounds are not finite: the \
                             starts of its fit cannot be drawn",
                            model.id, parameter.id
                        )));
                    }
                }
            }
        }
        if let Some(start) = &request.start
            && !models.iter().any(|model| model.id == *start)
        {
            return Err(PetabError::Invalid(format!(
                "the start {start} is no model of the space"
            )));
        }
        let mut stream = Stream::new(request.fit.seed);
        let draws = (1..request.fit.starts)
            .map(|_| plan.parameters.iter().map(|_| stream.uniform()).collect())
            .collect();
        let mut request = request.clone();
        request.fit.optimizer = plan.fit_settings(&request.fit.optimizer);
        Ok(Selection {
            plan: plan.clone(),
            n_measurements: plan.measurements.iter().filter(|m| m.enters).count(),
            fitted: vec![None; models.len()],
            models,
            draws,
            request,
            candidates: Vec::new(),
            steps: Vec::new(),
            current: None,
            asked: None,
            stop: None,
        })
    }

    /// The request, with the tolerances of the optimizer of the plan.
    #[must_use]
    pub fn request(&self) -> &SelectRequest {
        &self.request
    }

    /// The candidates fitted so far.
    #[must_use]
    pub fn candidates(&self) -> &[Candidate] {
        &self.candidates
    }

    /// The steps taken so far, the one asked for last included.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The fits of the candidates of the next step, `None` once the search ended.
    ///
    /// # Errors
    ///
    /// An ask before the step asked for last was told, and a candidate whose plan cannot be
    /// derived.
    pub fn ask(&mut self) -> Result<Option<Vec<Task>>, PetabError> {
        if self.asked.is_some() {
            return Err(PetabError::Invalid(
                "the selection asked for the fits of a step which were not told".to_string(),
            ));
        }
        if self.stop.is_some() {
            return Ok(None);
        }
        if let Some(max) = self.request.max_steps
            && self.steps.len() >= max
        {
            self.stop = Some(Stop::MaxSteps);
            return Ok(None);
        }
        let step = self.next_models();
        if step.is_empty() {
            self.stop = Some(if self.request.method == Method::BruteForce {
                Stop::Exhausted
            } else {
                Stop::NoCandidates
            });
            return Ok(None);
        }
        let tasks = step
            .iter()
            .map(|&m| self.task(&self.models[m]))
            .collect::<Result<Vec<_>, _>>()?;
        self.steps.push(Step {
            step: self.steps.len() + 1,
            predecessor: self.current.map(|m| self.models[m].id.clone()),
            candidates: step.iter().map(|&m| self.models[m].id.clone()).collect(),
            best: None,
            accepted: false,
        });
        self.asked = Some(step);
        Ok(Some(tasks))
    }

    /// The models of the next step, by their indices.
    fn next_models(&self) -> Vec<usize> {
        let open = |m: &usize| self.fitted[*m].is_none();
        let all = 0..self.models.len();
        if self.steps.is_empty() {
            return match (self.request.method, &self.request.start) {
                (Method::BruteForce, _) => all.collect(),
                (_, Some(start)) => all.filter(|&m| self.models[m].id == *start).collect(),
                (method, None) => {
                    let sizes: Vec<usize> =
                        self.models.iter().map(|m| m.estimated().len()).collect();
                    let target = if method == Method::Forward {
                        sizes.iter().copied().min()
                    } else {
                        sizes.iter().copied().max()
                    };
                    all.filter(|&m| Some(sizes[m]) == target).collect()
                }
            };
        }
        let Some(current) = self.current else {
            return Vec::new();
        };
        if self.request.method == Method::BruteForce {
            return Vec::new();
        }
        let from = self.models[current].estimated();
        // the models which estimate a strict superset (forward) or subset (backward) of the
        // parameters of the current one, of the fewest parameters more or less
        let forward = self.request.method == Method::Forward;
        let distances: Vec<Option<usize>> = self
            .models
            .iter()
            .enumerate()
            .map(|(m, model)| {
                if !open(&m) {
                    return None;
                }
                let to = model.estimated();
                let (larger, smaller) = if forward { (&to, &from) } else { (&from, &to) };
                (larger.len() > smaller.len() && smaller.is_subset(larger))
                    .then(|| larger.len() - smaller.len())
            })
            .collect();
        let nearest = distances.iter().flatten().copied().min();
        all.filter(|&m| distances[m].is_some() && distances[m] == nearest)
            .collect()
    }

    /// The fit of a model.
    fn task(&self, model: &Model) -> Result<Task, PetabError> {
        let plan = self.plan.with_choices(&model.parameters)?;
        let estimated = plan.estimated();
        let starts = if estimated.is_empty() {
            Vec::new()
        } else {
            let space = plan.search_space();
            let clamp = |value: f64, j: usize| value.max(space.lower[j]).min(space.upper[j]);
            let nominal: Vec<f64> = plan
                .nominal()
                .iter()
                .enumerate()
                .map(|(j, &value)| clamp(value, j))
                .collect();
            let low = space.to_search(&space.lower);
            let high = space.to_search(&space.upper);
            let mut starts = vec![nominal];
            for draws in &self.draws {
                let x: Vec<f64> = estimated
                    .iter()
                    .enumerate()
                    .map(|(j, &k)| low[j] + draws[k] * (high[j] - low[j]))
                    .collect();
                starts.push(
                    space
                        .to_model(&x)
                        .into_iter()
                        .enumerate()
                        .map(|(j, value)| clamp(value, j))
                        .collect(),
                );
            }
            starts
        };
        Ok(Task {
            id: model.id.clone(),
            plan,
            starts,
            settings: self.request.fit.optimizer.clone(),
        })
    }

    /// Takes the outcomes of the fits of the step asked for last, in its order.
    ///
    /// # Errors
    ///
    /// A tell without an ask, and outcomes which are not one per candidate of the step.
    pub fn tell(&mut self, calibrations: Vec<Calibration>) -> Result<(), PetabError> {
        let Some(step) = self.asked.take() else {
            return Err(PetabError::Invalid(
                "the selection was told the fits of no step it asked for".to_string(),
            ));
        };
        if calibrations.len() != step.len() {
            let n = step.len();
            self.asked = Some(step);
            return Err(PetabError::Invalid(format!(
                "the selection asked for {n} fits and was told {}",
                calibrations.len()
            )));
        }
        let criterion = self.request.criterion;
        let number = self.steps.len();
        let predecessor = self.current.map(|m| self.models[m].id.clone());
        // the best candidate of the step and its model
        let mut best: Option<(usize, usize)> = None;
        for (&m, calibration) in step.iter().zip(calibrations) {
            let model = &self.models[m];
            let estimated: Vec<usize> = estimates(&self.plan, &model.parameters)?
                .into_iter()
                .enumerate()
                .filter_map(|(k, estimate)| estimate.then_some(k))
                .collect();
            let plan = &self.plan;
            let n_priors = estimated
                .iter()
                .filter(|&&k| plan.parameters[k].prior.is_some())
                .count();
            let k = estimated.len();
            let criteria = if calibration.error.is_none() {
                Criteria::of(calibration.objective, k, self.n_measurements + n_priors)
            } else {
                Criteria {
                    aic: f64::INFINITY,
                    aicc: f64::INFINITY,
                    bic: f64::INFINITY,
                }
            };
            let index = self.candidates.len();
            self.candidates.push(Candidate {
                id: model.id.clone(),
                subspace: model.subspace.clone(),
                step: number,
                predecessor: predecessor.clone(),
                parameters: model.parameters.clone(),
                estimated: estimated
                    .iter()
                    .map(|&k| plan.parameters[k].id.clone())
                    .collect(),
                x: calibration.x,
                objective: calibration.objective,
                n_estimated: k,
                n_measurements: self.n_measurements,
                n_priors,
                criteria,
                runs: calibration.runs,
                error: calibration.error,
            });
            self.fitted[m] = Some(index);
            let value = criteria.get(criterion);
            if value.is_finite()
                && best.is_none_or(|(b, _)| value < self.candidates[b].criteria.get(criterion))
            {
                best = Some((index, m));
            }
        }
        let accepted = match (self.request.method, self.current, best) {
            (_, _, None) => false,
            (Method::BruteForce, _, Some(_)) | (_, None, Some(_)) => true,
            (_, Some(current), Some((b, _))) => {
                let now = self.candidates[self.fitted[current].unwrap_or_default()]
                    .criteria
                    .get(criterion);
                self.candidates[b].criteria.get(criterion) < now - self.request.threshold
            }
        };
        if let Some(last) = self.steps.last_mut() {
            last.best = best.map(|(b, _)| self.candidates[b].id.clone());
            last.accepted = accepted;
        }
        if accepted {
            self.current = best.map(|(_, m)| m);
        }
        if self.request.method == Method::BruteForce {
            self.stop = Some(if self.current.is_some() {
                Stop::Exhausted
            } else {
                Stop::Failed
            });
        } else if self.current.is_none() {
            self.stop = Some(Stop::Failed);
        } else if !accepted {
            self.stop = Some(Stop::NoImprovement);
        }
        Ok(())
    }

    /// The answer of the search so far, the time of the host aside: the ranking of every
    /// candidate fitted and the model selected.
    #[must_use]
    pub fn answer(&self, seconds: f64) -> SelectAnswer {
        let criterion = self.request.criterion;
        let mut ranked: Vec<&Candidate> = self
            .candidates
            .iter()
            .filter(|candidate| candidate.criteria.get(criterion).is_finite())
            .collect();
        // stable: candidates of the same criterion keep the order they were fitted in
        ranked.sort_by(|a, b| {
            a.criteria
                .get(criterion)
                .total_cmp(&b.criteria.get(criterion))
        });
        let values: Vec<f64> = ranked.iter().map(|c| c.criteria.get(criterion)).collect();
        let weights = metrics::akaike_weights(&values);
        let lowest = values.first().copied().unwrap_or(f64::NAN);
        SelectAnswer {
            contract: SELECT_CONTRACT.to_string(),
            method: self.request.method,
            criterion,
            threshold: self.request.threshold,
            candidates: self.candidates.clone(),
            steps: self.steps.clone(),
            ranking: ranked
                .iter()
                .zip(values.iter().zip(&weights))
                .map(|(candidate, (&value, &weight))| Ranked {
                    id: candidate.id.clone(),
                    criterion: value,
                    delta: value - lowest,
                    weight,
                })
                .collect(),
            selected: self.current.map(|m| self.models[m].id.clone()),
            stop: self.stop.unwrap_or(Stop::MaxSteps),
            fit: self.request.fit.clone(),
            seconds,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// natively

#[cfg(feature = "native")]
impl Executor {
    /// Selects a model of the problem, see the module: every step fits its candidates side by
    /// side on one pool of the batch of `threads` threads, every start of every candidate next
    /// to each other, and the answer is the same on any number of threads.
    ///
    /// # Errors
    ///
    /// As [`Selection::new`], and a pool of the batch which cannot be started.
    pub fn select(
        &self,
        request: &SelectRequest,
        threads: usize,
    ) -> Result<SelectAnswer, PetabError> {
        use rayon::prelude::*;
        use std::sync::Arc;

        let began = std::time::Instant::now();
        let mut selection = Selection::new(self.plan(), request)?;
        let workers = Arc::new(
            sbmlsim_batch::Workers::of_models(self.model_arcs(), threads.max(1))
                .map_err(|error| PetabError::Engine(error.to_string()))?,
        );
        let ids: Vec<String> = self
            .plan()
            .models
            .iter()
            .map(|model| model.id.clone())
            .collect();
        while let Some(tasks) = selection.ask()? {
            let calibrations = workers.install(|| {
                tasks
                    .par_iter()
                    .map(|task| calibrate(task, &ids, &workers))
                    .collect::<Vec<_>>()
            });
            selection.tell(calibrations)?;
        }
        Ok(selection.answer(began.elapsed().as_secs_f64()))
    }
}

/// The fit of a candidate on a pool of the batch: its multistart, or the evaluation of a
/// candidate which estimates nothing.
#[cfg(feature = "native")]
fn calibrate(
    task: &Task,
    ids: &[String],
    workers: &std::sync::Arc<sbmlsim_batch::Workers>,
) -> Calibration {
    let plan = &task.plan;
    if task.starts.is_empty() {
        let requests = plan.requests(&[]);
        let items: Vec<_> = requests.iter().zip(&plan.simulations).collect();
        let results: Vec<Result<SimulationResult, String>> = workers
            .map_at(
                &items,
                |(_, simulation)| simulation.model,
                |instance, (request, _)| instance.simulate(request),
            )
            .into_iter()
            .map(|result| result.map_err(|error| error.to_string()))
            .collect();
        return Calibration::of_evaluation(&plan.evaluate(&[], &results));
    }
    let opened = (|| {
        let definition = plan.definition(&task.starts[0])?;
        let offset = plan.cost_offset()?;
        let problem =
            sbmlsim_fit::Problem::of_workers(definition, ids, std::sync::Arc::clone(workers))
                .map_err(|error| PetabError::Engine(error.to_string()))?;
        let points = problem
            .start_points(&task.starts)
            .map_err(|error| PetabError::Engine(error.to_string()))?;
        Ok::<_, PetabError>((problem, offset, points))
    })();
    let (problem, offset, points) = match opened {
        Ok(opened) => opened,
        Err(error) => return Calibration::failed(&task.starts, &error.to_string()),
    };
    let runs = problem
        .optimize_starts(&task.settings, &points)
        .into_iter()
        .enumerate()
        .map(|(k, result)| match result {
            Ok((_, fit)) => CandidateRun::of_fit(k, &fit, offset, None),
            Err(error) => CandidateRun::failed(k, &task.starts[k], error.to_string()),
        })
        .collect();
    Calibration::of_runs(runs)
}

// ---------------------------------------------------------------------------------------------
// ask/tell

/// What the selection of a page asks of its host.
#[derive(Debug)]
pub enum SelectAsk {
    /// Simulate these and tell their results, in this order: the simulations of every fit of
    /// the candidates of a step.
    Simulate(Vec<Simulation>),
    /// The selection is done; its `seconds` are the host's to set.
    Done(Box<SelectAnswer>),
}

/// The fit of a candidate a page runs.
#[derive(Debug)]
enum Fitting {
    /// The evaluation of a candidate which estimates nothing, once told.
    Evaluate {
        plan: Box<Plan>,
        evaluation: Option<Evaluation>,
    },
    /// The multistart, a fit of every start.
    Fit { offset: f64, runs: Vec<Running> },
    /// A candidate whose fit cannot start.
    Failed(Calibration),
}

/// The fit of a start: its asking, its start and its run once it is done.
#[derive(Debug)]
struct Running {
    asking: Asking,
    start: Vec<f64>,
    done: Option<CandidateRun>,
}

/// The simulations of an ask of one fit: of the evaluation of the candidate `candidate` or of
/// its start `run`.
#[derive(Debug)]
struct Slot {
    candidate: usize,
    run: Option<usize>,
    count: usize,
}

/// The selection of a problem whose simulations a host runs, ask/tell: the selection of
/// [`Executor::select`] of the same request, see the module. The fit of every start of a
/// candidate is an [`Asking`] of its own, numbered by its start, as the multistart of the batch
/// numbers its runs.
#[derive(Debug)]
pub struct SelectAsking {
    selection: Selection,
    step: Option<Vec<Fitting>>,
    slots: Vec<Slot>,
}

impl SelectAsking {
    /// The selection of a request among the candidates of a plan.
    ///
    /// # Errors
    ///
    /// As [`Selection::new`].
    pub fn new(plan: &Plan, request: &SelectRequest) -> Result<SelectAsking, PetabError> {
        Ok(SelectAsking {
            selection: Selection::new(plan, request)?,
            step: None,
            slots: Vec::new(),
        })
    }

    /// The search.
    #[must_use]
    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    fn open(task: Task) -> Fitting {
        let plan = task.plan;
        if task.starts.is_empty() {
            let evaluation = plan.simulations.is_empty().then(|| plan.evaluate(&[], &[]));
            return Fitting::Evaluate {
                plan: Box::new(plan),
                evaluation,
            };
        }
        let opened = (|| {
            let definition = plan.definition(&task.starts[0])?;
            let offset = plan.cost_offset()?;
            let models: Vec<String> = plan.models.iter().map(|model| model.id.clone()).collect();
            let runs = task
                .starts
                .iter()
                .enumerate()
                .map(|(k, start)| {
                    let opening = Opening::new(definition.clone(), &models)
                        .map_err(|error| PetabError::Engine(error.to_string()))?;
                    Ok(Running {
                        asking: Asking::open(opening, task.settings.clone(), vec![start.clone()])
                            .numbered_from(k as u64),
                        start: start.clone(),
                        done: None,
                    })
                })
                .collect::<Result<Vec<_>, PetabError>>()?;
            Ok::<_, PetabError>(Fitting::Fit { offset, runs })
        })();
        opened.unwrap_or_else(|error| {
            Fitting::Failed(Calibration::failed(&task.starts, &error.to_string()))
        })
    }

    /// The simulations the selection needs next, or its answer.
    ///
    /// # Errors
    ///
    /// An ask before the simulations of the last ask were told, and a candidate whose plan
    /// cannot be derived.
    pub fn ask(&mut self) -> Result<SelectAsk, PetabError> {
        if !self.slots.is_empty() {
            return Err(PetabError::Invalid(
                "the selection asked for simulations which were not told".to_string(),
            ));
        }
        loop {
            if self.step.is_none() {
                match self.selection.ask()? {
                    Some(tasks) => {
                        self.step = Some(tasks.into_iter().map(SelectAsking::open).collect());
                    }
                    None => return Ok(SelectAsk::Done(Box::new(self.selection.answer(0.0)))),
                }
            }
            let Some(step) = self.step.as_mut() else {
                continue;
            };
            let mut simulations = Vec::new();
            for (c, fitting) in step.iter_mut().enumerate() {
                match fitting {
                    Fitting::Evaluate {
                        plan,
                        evaluation: None,
                    } => {
                        let n = plan.simulations.len();
                        simulations.extend((0..n).map(|k| Simulation {
                            condition: k,
                            model: plan.simulations[k].model,
                            request: plan.request(k, &[]),
                        }));
                        self.slots.push(Slot {
                            candidate: c,
                            run: None,
                            count: n,
                        });
                    }
                    Fitting::Fit { offset, runs } => {
                        for (r, running) in runs.iter_mut().enumerate() {
                            let Running {
                                asking,
                                start,
                                done,
                            } = running;
                            if done.is_some() {
                                continue;
                            }
                            match asking.ask() {
                                Ok(Ask::Simulate(asked)) => {
                                    self.slots.push(Slot {
                                        candidate: c,
                                        run: Some(r),
                                        count: asked.len(),
                                    });
                                    simulations.extend(asked);
                                }
                                Ok(Ask::Done(fit)) => {
                                    let message = asking.messages().first().cloned().flatten();
                                    *done = Some(CandidateRun::of_fit(r, &fit, *offset, message));
                                }
                                Ok(_) => {
                                    *done = Some(CandidateRun::failed(
                                        r,
                                        start,
                                        "the fit of a PEtab problem asks for simulations only"
                                            .to_string(),
                                    ));
                                }
                                Err(error) => {
                                    *done = Some(CandidateRun::failed(r, start, error.to_string()));
                                }
                            }
                        }
                    }
                    Fitting::Evaluate { .. } | Fitting::Failed(_) => {}
                }
            }
            if !simulations.is_empty() {
                return Ok(SelectAsk::Simulate(simulations));
            }
            let calibrations = self
                .step
                .take()
                .unwrap_or_default()
                .into_iter()
                .map(|fitting| match fitting {
                    Fitting::Evaluate { evaluation, .. } => Calibration::of_evaluation(
                        &evaluation.expect("an evaluation which was told"),
                    ),
                    Fitting::Fit { runs, .. } => Calibration::of_runs(
                        runs.into_iter()
                            .map(|running| running.done.expect("a run which is done"))
                            .collect(),
                    ),
                    Fitting::Failed(calibration) => calibration,
                })
                .collect();
            self.selection.tell(calibrations)?;
        }
    }

    /// Takes the results of the simulations of the last ask, in its order: a failed
    /// integration is a point a fit may not take, and any other failure fails the start whose
    /// simulation it is.
    ///
    /// # Errors
    ///
    /// Results which are not one per simulation asked for.
    pub fn tell(
        &mut self,
        results: Vec<Result<SimulationResult, EngineError>>,
    ) -> Result<(), PetabError> {
        let asked: usize = self.slots.iter().map(|slot| slot.count).sum();
        if results.len() != asked {
            return Err(PetabError::Invalid(format!(
                "the selection asked for {asked} simulations and was told {}",
                results.len()
            )));
        }
        let slots = std::mem::take(&mut self.slots);
        let Some(step) = self.step.as_mut() else {
            return Err(PetabError::Invalid(
                "the selection was told simulations it did not ask for".to_string(),
            ));
        };
        let mut results = results.into_iter();
        for slot in slots {
            let told: Vec<_> = results.by_ref().take(slot.count).collect();
            match (&mut step[slot.candidate], slot.run) {
                (Fitting::Evaluate { plan, evaluation }, None) => {
                    let told: Vec<Result<SimulationResult, String>> = told
                        .into_iter()
                        .map(|result| result.map_err(|error| error.to_string()))
                        .collect();
                    *evaluation = Some(plan.evaluate(&[], &told));
                }
                (Fitting::Fit { runs, .. }, Some(r)) => {
                    let running = &mut runs[r];
                    if let Err(error) = running.asking.tell(told) {
                        running.done =
                            Some(CandidateRun::failed(r, &running.start, error.to_string()));
                    }
                }
                _ => {
                    return Err(PetabError::Invalid(
                        "the selection was told simulations of a fit it did not ask".to_string(),
                    ));
                }
            }
        }
        Ok(())
    }
}
