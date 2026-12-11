//! The selection of a model of a problem among candidates which differ in the parameters they
//! estimate: the contract `select/1`, the model selection of petab-select and pyPESTO.
//!
//! A candidate is the problem with some of its parameters estimated and the others fixed at a
//! value, usually 0 for a term of the model which is then absent. A [`ModelSpace`] gives the
//! candidates: subspaces of the table `model_space.tsv` of petab-select, every parameter of a
//! subspace with its values, numbers it is fixed at or `estimate`, and every combination of
//! them a model. A parameter of the problem which no subspace names keeps its row of the
//! parameter table. A subspace may name a PEtab problem of its own
//! (`model_subspace_petab_yaml`), which the host maps to a plan; its candidates are plans of
//! that problem.
//!
//! Every candidate is fitted by a multistart: its plan is the plan of its problem with the
//! estimate flags and the nominal values of the candidate ([`Plan::with_choices`]), so its
//! models are the ones of the problem and nothing is compiled again; the starts are its
//! nominal values (inside the bounds) and points drawn from a seed as the starts of a fit
//! ([`crate::starts`]), uniformly in the space the fit searches or from the priors, but from one
//! uniform number per parameter of the tables and start, so a parameter starts at the same
//! values in every candidate which estimates it. A candidate which estimates no parameter is
//! evaluated once. With `hierarchical` every candidate is fitted hierarchically
//! ([`Executor::fit_hierarchical`]): the offsets, scalings and sigmas its problem marks are
//! solved in closed form.
//!
//! The candidates are compared by an information criterion of their best fit, as petab-select
//! computes it ([`sbmlsim_stats::metrics`]): `AIC = 2 k + 2 nllh`, `AICc = AIC + 2 k (k + 1) /
//! (n - k - 1)` and `BIC = k ln(n) + 2 nllh`, where `nllh` is the objective of PEtab (the
//! negative log-likelihood, the negative log posterior of a candidate with priors), `k` the
//! number of parameters the candidate estimates, the parameters of the noise and of the
//! observables (and the inner parameters of a hierarchical fit) included, as petab-select
//! counts the free parameters of its PEtab problem, and `n` the number of measurements of its
//! problem which enter the likelihood plus the number of the priors of the estimated
//! parameters.
//!
//! The search ([`Method`]) is the one of petab-select: `brute_force` fits every model of the
//! space; `forward` starts at the models of the fewest estimated parameters (or at a start
//! model), and every step fits the models which estimate the parameters of the current model
//! and the fewest more of the space, and moves to the best of them while it improves the
//! criterion by more than the threshold; `backward` steps from the most estimated parameters
//! down, `lateral` swaps estimated parameters for fixed ones; `famos` switches between them
//! as the FAMoS of Gabel et al. 2019 does ([`Famos`]). A model is fitted once. The steps are
//! generated from the current model, subspace by subspace, without enumerating the space, so
//! a stepwise search runs in a space of any size.
//!
//! [`Selection`] is the search, pure: it asks for the fits of the candidates of a step and is
//! told their outcomes. Natively [`Executor::select`] fits the candidates of a step side by
//! side on the threads of one pool of the batch, every start of every candidate next to each
//! other; a page drives [`SelectAsking`], which asks for the simulations of every fit of a step
//! at once and tells their results, so it fits the candidates of the batch, to the bit when its
//! simulations are the ones of the batch.

use std::collections::{BTreeSet, HashMap, HashSet};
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
use crate::starts::{StartSampling, open_uniform};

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
    /// The PEtab problem of its models, the column `model_subspace_petab_yaml` of
    /// petab-select: a name the host maps to a problem ([`Selection::with_problems`]); the
    /// problem of the selection without one, or for a name the host maps to none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub petab_yaml: Option<String>,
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
            #[serde(default)]
            petab_yaml: Option<String>,
            #[serde(deserialize_with = "ordered::entries")]
            parameters: Vec<(String, Values)>,
        }
        let raw = Raw::deserialize(deserializer)?;
        Ok(Subspace {
            id: raw.id,
            petab_yaml: raw.petab_yaml,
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

    /// Whether the ids of its models separate the indices of the values by `.`: a parameter
    /// of more than 10 values.
    fn wide(&self) -> bool {
        self.parameters.iter().any(|(_, values)| values.len() > 10)
    }

    /// Its model of the index `at[j]` of the value of every parameter `j`.
    #[must_use]
    pub fn model_at(&self, at: &[usize]) -> Model {
        let digits: Vec<String> = at.iter().map(ToString::to_string).collect();
        Model {
            id: format!(
                "{}-{}",
                self.id,
                digits.join(if self.wide() { "." } else { "" })
            ),
            subspace: self.id.clone(),
            parameters: self
                .parameters
                .iter()
                .zip(at)
                .map(|((id, values), &k)| (id.clone(), values[k]))
                .collect(),
        }
    }

    /// The indices of the values of the model of an id, `None` for no model of the subspace.
    fn locate(&self, id: &str) -> Option<Vec<usize>> {
        let rest = id.strip_prefix(self.id.as_str())?.strip_prefix('-')?;
        let digits: Vec<&str> = if self.wide() {
            rest.split('.').filter(|digit| !digit.is_empty()).collect()
        } else {
            rest.char_indices()
                .map(|(k, c)| &rest[k..k + c.len_utf8()])
                .collect()
        };
        if digits.len() != self.parameters.len() {
            return None;
        }
        let at: Vec<usize> = digits
            .iter()
            .map(|digit| digit.parse::<usize>().ok())
            .collect::<Option<_>>()?;
        at.iter()
            .zip(&self.parameters)
            .all(|(&k, (_, values))| k < values.len())
            .then_some(at)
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
    /// `model_subspace_id`, optionally `model_subspace_petab_yaml` (the problem of a subspace,
    /// [`Subspace::petab_yaml`]), and a column per parameter, whose cells are its values
    /// separated by `;`, numbers or `estimate`.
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
        let yaml = header
            .iter()
            .position(|column| *column == "model_subspace_petab_yaml");
        let skipped = |k: usize| k == id || Some(k) == yaml;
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
                petab_yaml: yaml
                    .map(|k| cells[k].trim().to_string())
                    .filter(|name| !name.is_empty()),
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
        let mut models = Vec::with_capacity(self.size().min(MAX_MODELS));
        self.each_model(|s, at| models.push(self.subspaces[s].model_at(at)));
        models
    }

    /// Calls `visit` with every model of the space in the order of [`ModelSpace::models`]: the
    /// index of its subspace and the indices of its values.
    fn each_model(&self, mut visit: impl FnMut(usize, &[usize])) {
        for (s, subspace) in self.subspaces.iter().enumerate() {
            if subspace
                .parameters
                .iter()
                .any(|(_, values)| values.is_empty())
            {
                continue;
            }
            let mut at = vec![0usize; subspace.parameters.len()];
            'models: loop {
                visit(s, &at);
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
    }

    /// The model of an id (`M1-011`), `None` for no model of the space.
    #[must_use]
    pub fn model(&self, id: &str) -> Option<Model> {
        self.locate(id)
            .map(|(s, at)| self.subspaces[s].model_at(&at))
    }

    /// The index of the subspace of the model of an id and the indices of its values.
    fn locate(&self, id: &str) -> Option<(usize, Vec<usize>)> {
        self.subspaces
            .iter()
            .enumerate()
            .find_map(|(s, subspace)| subspace.locate(id).map(|at| (s, at)))
    }

    /// The ids of the parameters its subspaces name, in the order they first name them.
    #[must_use]
    pub fn parameters(&self) -> Vec<String> {
        let mut ids: Vec<String> = Vec::new();
        for subspace in &self.subspaces {
            for (id, _) in &subspace.parameters {
                if !ids.contains(id) {
                    ids.push(id.clone());
                }
            }
        }
        ids
    }

    /// The names of the problems of its subspaces, each once, in their order.
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for name in self.subspaces.iter().filter_map(|s| s.petab_yaml.as_ref()) {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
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
    /// Steps from a start model to the models which estimate as many parameters, some fixed
    /// ones estimated and as many estimated ones fixed, the fewest swaps.
    Lateral,
    /// Fits every model of the space.
    #[serde(alias = "exhaustive")]
    BruteForce,
    /// Switches between forward, backward and lateral steps as FAMoS does, see [`Famos`].
    Famos,
}

/// The kind of a step of a search: the method which gave its candidates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Move {
    /// The models of the fewest more estimated parameters.
    Forward,
    /// The models of the fewest less estimated parameters.
    Backward,
    /// The models of as many estimated parameters, the fewest swapped.
    Lateral,
    /// The jump of FAMoS to the model most distant from every model fitted.
    MostDistant,
    /// Every model of the space.
    BruteForce,
}

impl Move {
    fn name(self) -> &'static str {
        match self {
            Move::Forward => "forward",
            Move::Backward => "backward",
            Move::Lateral => "lateral",
            Move::MostDistant => "most_distant",
            Move::BruteForce => "brute_force",
        }
    }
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

impl Criterion {
    fn name(self) -> &'static str {
        match self {
            Criterion::Aic => "AIC",
            Criterion::Aicc => "AICc",
            Criterion::Bic => "BIC",
        }
    }
}

/// A number of a model of petab-select: a number, or its text (`inf`, `.inf`, `nan`), as the
/// YAML of petab-select writes an infinite criterion.
fn lenient_number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    struct NumberVisitor;
    impl Visitor<'_> for NumberVisitor {
        type Value = f64;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a number")
        }
        fn visit_f64<E: de::Error>(self, value: f64) -> Result<f64, E> {
            Ok(value)
        }
        #[allow(clippy::cast_precision_loss)]
        fn visit_i64<E: de::Error>(self, value: i64) -> Result<f64, E> {
            Ok(value as f64)
        }
        #[allow(clippy::cast_precision_loss)]
        fn visit_u64<E: de::Error>(self, value: u64) -> Result<f64, E> {
            Ok(value as f64)
        }
        fn visit_str<E: de::Error>(self, text: &str) -> Result<f64, E> {
            let text = text.trim().trim_start_matches('+');
            let (sign, magnitude) = match text.strip_prefix('-') {
                Some(rest) => (-1.0, rest),
                None => (1.0, text),
            };
            match magnitude
                .trim_start_matches('.')
                .to_ascii_lowercase()
                .as_str()
            {
                "inf" | "infinity" => Ok(sign * f64::INFINITY),
                "nan" => Ok(f64::NAN),
                _ => text
                    .parse::<f64>()
                    .map_err(|_| E::custom(format!("'{text}' is no number"))),
            }
        }
    }
    deserializer.deserialize_any(NumberVisitor)
}

/// The criteria of a model of petab-select, by their names, in their order.
mod criteria_map {
    use super::{Deserializer, MapAccess, Visitor, de, fmt};

    pub use super::ordered::serialize;

    pub fn entries<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<(String, f64)>, D::Error> {
        struct Number(f64);
        impl<'de> serde::Deserialize<'de> for Number {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Number, D::Error> {
                super::lenient_number(deserializer).map(Number)
            }
        }
        struct Entries;
        impl<'de> Visitor<'de> for Entries {
            type Value = Vec<(String, f64)>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object of the criteria by their names")
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(Vec::new())
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::new();
                while let Some((key, Number(value))) = map.next_entry::<String, Number>()? {
                    entries.push((key, value));
                }
                Ok(entries)
            }
        }
        deserializer.deserialize_any(Entries)
    }
}

/// A model a stepwise search starts at which need not be a model of the space: the model of
/// petab-select (`predecessor_model.yaml`, as YAML or as its JSON), of which the selection
/// reads `model_id`, `model_subspace_id`, `model_subspace_petab_yaml`, `parameters` and
/// `criteria`.
///
/// A start model with a value of the criterion of the request (or the `NLLH` it is computed
/// of) is not fitted: the search steps from it as from a model of that criterion, `inf` for one
/// every candidate improves (`NLLH: inf`, as the test case 0009 of petab-select gives it).
/// Without, it is fitted in the first step, as petab-select calibrates a predecessor model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartModel {
    /// Its id, `model_id`; the id of the model of the space of its subspace and parameters
    /// when there is one, `start` without either.
    #[serde(default, rename = "model_id", skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The id of its subspace, `model_subspace_id`.
    #[serde(
        default,
        rename = "model_subspace_id",
        skip_serializing_if = "Option::is_none"
    )]
    pub subspace: Option<String>,
    /// Its problem, `model_subspace_petab_yaml`; the one of its subspace, else the problem of
    /// the selection, without.
    #[serde(
        default,
        rename = "model_subspace_petab_yaml",
        skip_serializing_if = "Option::is_none"
    )]
    pub petab_yaml: Option<String>,
    /// Its parameters, `estimate` or a value; a parameter of its problem it does not name keeps
    /// its row of the parameter table.
    #[serde(
        default,
        serialize_with = "ordered::serialize",
        deserialize_with = "ordered::entries"
    )]
    pub parameters: Vec<(String, Choice)>,
    /// Its criteria by their names (`NLLH`, `AIC`, `AICc`, `BIC`).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "criteria_map::serialize",
        deserialize_with = "criteria_map::entries"
    )]
    pub criteria: Vec<(String, f64)>,
}

impl StartModel {
    /// The model of the YAML (or JSON) of a model of petab-select, `predecessor_model.yaml`.
    ///
    /// # Errors
    ///
    /// A text which is no such model.
    pub fn from_yaml(text: &str) -> Result<StartModel, PetabError> {
        serde_norway::from_str(text)
            .map_err(|error| PetabError::Invalid(format!("the start model: {error}")))
    }

    /// The value of a criterion it gives, by its name.
    fn criterion(&self, name: &str) -> Option<f64> {
        self.criteria
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| *value)
    }
}

/// The model a stepwise search starts at: a model of the space by its id, or a model of
/// petab-select.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Start {
    /// The id of a model of the space (`M1-000`).
    Id(String),
    /// A model of petab-select, see [`StartModel`].
    Model(StartModel),
}

impl From<&str> for Start {
    fn from(id: &str) -> Start {
        Start::Id(id.to_string())
    }
}

impl From<String> for Start {
    fn from(id: String) -> Start {
        Start::Id(id)
    }
}

impl From<StartModel> for Start {
    fn from(model: StartModel) -> Start {
        Start::Model(model)
    }
}

/// A rule of the method scheme of FAMoS: after the methods `previous_methods` (the last steps,
/// the oldest first) the next steps take `next_method`; `None` for the methods ends the search.
/// The rule of `previous_methods` `None` gives the first method.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemeRule {
    /// The methods of the last steps, the oldest first; `None` for the first method.
    pub previous_methods: Option<Vec<Move>>,
    /// The method of the next steps, `None` to end the search.
    pub next_method: Option<Move>,
}

/// The settings of FAMoS (Gabel et al. 2019, as petab-select implements it,
/// `candidate_space_arguments` of its problem).
///
/// The search starts with the first method of the scheme (forward) and keeps a method while
/// its steps improve the criterion of the best model of the run; a step which does not switches
/// the method by the scheme, the first rule whose `previous_methods` are the methods of the
/// last steps: backward after forward, forward after backward, lateral after a forward and a
/// backward step which both failed, and the end after a lateral step which failed. A lateral
/// step fits the models of one swap: one fixed parameter estimated and one estimated parameter
/// fixed, both of one set of `swap_parameter_sets`. Every candidate estimates a parameter of
/// every set of `critical_parameter_sets`. With `n_reattempts`, the end jumps to the model most
/// distant from every model fitted instead, that many times, and the search starts over from
/// it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Famos {
    /// Sets of parameters every candidate estimates one of.
    pub critical_parameter_sets: Vec<Vec<String>>,
    /// Sets of parameters a lateral step swaps within.
    pub swap_parameter_sets: Vec<Vec<String>>,
    /// The method scheme, the one of Gabel et al. without ([`Famos::default_scheme`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method_scheme: Option<Vec<SchemeRule>>,
    /// The jumps to the most distant model, 0 by default.
    pub n_reattempts: usize,
    /// Whether lateral steps go on while they improve the criterion (`true`) or a successful
    /// lateral step switches the method as the scheme says after a lateral step (`false`, the
    /// default).
    pub consecutive_laterals: bool,
}

impl Famos {
    /// The method scheme of Gabel et al., petab-select's `default_method_scheme`.
    #[must_use]
    pub fn default_scheme() -> Vec<SchemeRule> {
        let rule = |previous: Option<&[Move]>, next: Option<Move>| SchemeRule {
            previous_methods: previous.map(<[Move]>::to_vec),
            next_method: next,
        };
        vec![
            rule(Some(&[Move::Backward, Move::Forward]), Some(Move::Lateral)),
            rule(Some(&[Move::Forward, Move::Backward]), Some(Move::Lateral)),
            rule(Some(&[Move::Backward, Move::Lateral]), None),
            rule(Some(&[Move::Forward, Move::Lateral]), None),
            rule(Some(&[Move::Forward]), Some(Move::Backward)),
            rule(Some(&[Move::Backward]), Some(Move::Forward)),
            rule(Some(&[Move::Lateral]), Some(Move::Forward)),
            rule(Some(&[Move::MostDistant]), Some(Move::Forward)),
            rule(None, Some(Move::Forward)),
        ]
    }

    /// The scheme, the default without one.
    fn scheme(&self) -> Vec<SchemeRule> {
        self.method_scheme
            .clone()
            .unwrap_or_else(Famos::default_scheme)
    }

    /// The method after the methods `previous`, or the first method for `None`: `None` for no
    /// rule, `Some(None)` for the end.
    fn next(&self, previous: Option<&[Move]>) -> Option<Option<Move>> {
        let scheme = self.scheme();
        match previous {
            None => scheme
                .iter()
                .find(|rule| rule.previous_methods.is_none())
                .map(|rule| rule.next_method),
            Some(history) => scheme
                .iter()
                .find(|rule| {
                    rule.previous_methods.as_ref().is_some_and(|pattern| {
                        pattern.len() <= history.len()
                            && history[history.len() - pattern.len()..] == pattern[..]
                    })
                })
                .map(|rule| rule.next_method),
        }
    }
}

/// The fit of every candidate: a multistart of an optimizer of `sbmlsim-fit`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SelectFit {
    /// The starts of a candidate: its nominal values and `starts - 1` points drawn with
    /// `sampling`; at least 1, 5 by default.
    pub starts: usize,
    /// The seed of the drawn starts.
    pub seed: u64,
    /// How the starts are drawn: uniformly in the space of the fit (the default) or from the
    /// priors of the parameters, as the starts of a fit ([`crate::starts`]).
    pub sampling: StartSampling,
    /// The optimizer, the settings of [`Executor::fit`], whose tolerances are the ones of
    /// [`Plan::fit_settings`] where they give none.
    pub optimizer: Settings,
}

impl Default for SelectFit {
    fn default() -> SelectFit {
        SelectFit {
            starts: 5,
            seed: 0,
            sampling: StartSampling::Uniform,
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
    /// The model a stepwise search starts at: the id of a model of the space (`M1-000`) or a
    /// model of petab-select ([`StartModel`]); without, the first step fits the models of the
    /// fewest (`forward`, `famos`) or the most (`backward`) estimated parameters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<Start>,
    /// How much a step must lower the criterion to be taken, petab-select's
    /// `criterion_threshold`; 0 by default, not negative.
    pub threshold: f64,
    /// The most models a step may fit, [`MAX_MODELS`] without: a brute force search of a larger
    /// space is refused before anything is fitted, a stepwise search ends at a step of more
    /// candidates ([`Stop::MaxModels`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_models: Option<usize>,
    /// The most steps of a stepwise search, its first step included; no limit without.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<usize>,
    /// The settings of FAMoS, of the method `famos` alone; its defaults without.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub famos: Option<Famos>,
    /// Whether every candidate is fitted hierarchically ([`Executor::fit_hierarchical`]): the
    /// offsets, scalings and sigmas its problem marks are solved in closed form and count in
    /// `k` as the estimated parameters they are.
    pub hierarchical: bool,
    /// The fit of every candidate.
    pub fit: SelectFit,
}

impl SelectRequest {
    /// Checks the contract and the settings.
    ///
    /// # Errors
    ///
    /// A contract which is not `select/1`, a brute force search of a space larger than its
    /// limit, a space without models, a threshold which is negative or not finite, a start of a
    /// brute force search, a lateral search without a start, settings of FAMoS of another
    /// method and settings it refuses, no starts and no steps.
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
        if self.method == Method::BruteForce && size > limit {
            return Err(PetabError::Invalid(format!(
                "the model space has {size} models, more than the {limit} of max_models"
            )));
        }
        if limit == 0 {
            return Err(PetabError::Invalid(
                "a step fits at least one model: max_models is at least 1".to_string(),
            ));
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
        if self.method == Method::Lateral && self.start.is_none() {
            return Err(PetabError::Invalid(
                "a lateral search steps from a start model: give one".to_string(),
            ));
        }
        if self.famos.is_some() && self.method != Method::Famos {
            return Err(PetabError::Invalid(
                "the settings of FAMoS are of the method famos alone".to_string(),
            ));
        }
        if self.method == Method::Famos {
            self.check_famos()?;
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

    /// The checks of the settings of FAMoS, petab-select's.
    fn check_famos(&self) -> Result<(), PetabError> {
        let famos = self.famos.clone().unwrap_or_default();
        let scheme = famos.scheme();
        let mut methods = Vec::new();
        for rule in &scheme {
            methods.extend(rule.previous_methods.iter().flatten().copied());
            methods.extend(rule.next_method);
        }
        if let Some(method) = methods.iter().find(|method| **method == Move::BruteForce) {
            return Err(PetabError::Invalid(format!(
                "the method scheme of FAMoS switches between forward, backward, lateral and \
                 most_distant, not {}",
                method.name()
            )));
        }
        let first = famos.next(None).ok_or_else(|| {
            PetabError::Invalid(
                "the method scheme of FAMoS has no rule of previous_methods null, the first \
                 method"
                    .to_string(),
            )
        })?;
        let Some(first) = first else {
            return Err(PetabError::Invalid(
                "the first method of the method scheme of FAMoS is no method".to_string(),
            ));
        };
        if self.start.is_none() && !matches!(first, Move::Forward | Move::Backward) {
            return Err(PetabError::Invalid(format!(
                "the first method of FAMoS, {}, does not start without a start model",
                first.name()
            )));
        }
        if self.start.is_none() && !famos.critical_parameter_sets.is_empty() {
            return Err(PetabError::Invalid(
                "FAMoS with critical parameter sets starts at a start model which estimates a \
                 parameter of each: give one"
                    .to_string(),
            ));
        }
        if methods.contains(&Move::Lateral) && famos.swap_parameter_sets.is_empty() {
            return Err(PetabError::Invalid(
                "the lateral steps of FAMoS swap within swap_parameter_sets: give them".to_string(),
            ));
        }
        if !famos.consecutive_laterals && famos.next(Some(&[Move::Lateral])).is_none() {
            return Err(PetabError::Invalid(
                "the method scheme of FAMoS has no method after a lateral step, which a search \
                 of consecutive_laterals false takes after one"
                    .to_string(),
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

    /// The criteria of a candidate without a fit, every one infinite.
    fn none() -> Criteria {
        Criteria {
            aic: f64::INFINITY,
            aicc: f64::INFINITY,
            bic: f64::INFINITY,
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
    /// failed), in the order of [`Candidate::estimated`]; of a hierarchical fit the inner
    /// parameters at their optimum there.
    pub x: Vec<f64>,
    /// Why it failed.
    pub error: Option<String>,
}

impl CandidateRun {
    /// The run of a fit of `sbmlsim-fit` ending at the estimated parameters `x`, whose cost
    /// carries `offset` on top of the objective.
    fn of_fit(
        start: usize,
        fit: &Fit,
        offset: f64,
        message: Option<String>,
        x: Vec<f64>,
    ) -> CandidateRun {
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
            x,
            error: failed.then(|| message.unwrap_or_else(|| sbmlsim_fit::FAILED_RUN.to_string())),
        }
    }

    /// The run of a hierarchical fit of `sbmlsim-fit` from the estimated parameters `start`:
    /// the inner parameters at the optimum (`None` for a fit which failed, which leaves them
    /// at their start) complete the outer ones of the fit, and an optimum without inner
    /// parameters fails the run there.
    fn of_hierarchical(
        k: usize,
        fit: &Fit,
        offset: f64,
        message: Option<String>,
        plan: &Plan,
        start: &[f64],
        inner: Option<Result<Vec<f64>, String>>,
    ) -> CandidateRun {
        let inner_start = plan.inner_start(start).unwrap_or_default();
        let point = |inner: &[f64]| {
            plan.hierarchical_point(&fit.values, inner)
                .unwrap_or_else(|_| start.to_vec())
        };
        match inner {
            None => CandidateRun::of_fit(k, fit, offset, message, point(&inner_start)),
            Some(Ok(inner)) => CandidateRun::of_fit(k, fit, offset, message, point(&inner)),
            Some(Err(error)) => CandidateRun {
                start: k,
                objective: f64::INFINITY,
                status: sbmlsim_fit::FAILED_RUN.to_string(),
                iterations: fit.iterations,
                evaluations: fit.evaluations,
                x: point(&inner_start),
                error: Some(format!(
                    "the hierarchical fit ended at {:?}, where {error}",
                    fit.values
                )),
            },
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

/// The message of an optimum of a hierarchical fit where a condition of an inner measurement
/// fails, the one of `sbmlsim-fit`.
fn no_inner_optimum() -> String {
    sbmlsim_fit::FitError::Inner(
        "has no optimum at the point: a condition of an inner measurement fails to integrate \
         there"
            .to_string(),
    )
    .to_string()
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
    /// The id of its subspace, empty for a start model of none.
    pub subspace: String,
    /// The name of its problem ([`Subspace::petab_yaml`]) when it is not the problem of the
    /// selection.
    #[serde(default)]
    pub problem: Option<String>,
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
    /// The ids of every parameter of its problem it estimates, in the order of the parameter
    /// table.
    pub estimated: Vec<String>,
    /// The ids of the inner parameters of a hierarchical fit among them, empty for a fit of
    /// every parameter.
    #[serde(default)]
    pub inner_parameters: Vec<String>,
    /// Their values at the best optimum.
    pub x: Vec<f64>,
    /// The objective of PEtab at the best optimum, the `nllh` of the criteria: the negative
    /// log-likelihood, the negative log posterior of a candidate with priors; `inf` when the
    /// candidate has no fit.
    pub objective: f64,
    /// The number of parameters it estimates, `k` of the criteria, the inner parameters of a
    /// hierarchical fit included.
    pub n_estimated: usize,
    /// The number of the measurements of its problem which enter the likelihood.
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
    /// The method which gave its candidates; `None` in an answer of a version before 0.83.
    #[serde(default)]
    pub method: Option<Move>,
    /// The model it started from, `None` for the first step, a brute force search and the jump
    /// of FAMoS to the most distant model.
    pub predecessor: Option<String>,
    /// The models it fitted, in their order.
    pub candidates: Vec<String>,
    /// The best of them by the criterion, `None` when none has a fit.
    pub best: Option<String>,
    /// Whether the search moved to the best: the first step of a stepwise search always does,
    /// a later one when the best lowers the criterion of its predecessor by more than the
    /// threshold, and the jump of FAMoS always.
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
    /// the threshold; of FAMoS, the method scheme ended after such a step.
    NoImprovement,
    /// The space has no model left to step to; of FAMoS, by any method the scheme switched to.
    NoCandidates,
    /// The search took `max_steps` steps.
    MaxSteps,
    /// The next step had more candidates than `max_models`.
    MaxModels,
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
    /// Whether the candidates were fitted hierarchically.
    #[serde(default)]
    pub hierarchical: bool,
    /// Every candidate fitted, in the order the search fitted them.
    pub candidates: Vec<Candidate>,
    /// The steps of the search, in their order.
    pub steps: Vec<Step>,
    /// The candidates with a fit by their criterion, the lowest first, with their Akaike
    /// weights.
    pub ranking: Vec<Ranked>,
    /// The id of the model selected: the model a stepwise search ended at, the best model of a
    /// brute force search and of FAMoS; `None` when no candidate has a fit. A start model given
    /// with its criterion which no candidate improves is selected, and is no candidate.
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
    /// The index of its problem: 0 the problem of the selection, `k` the `k`-th of the others
    /// of [`Selection::with_problems`].
    pub problem: usize,
    /// Its plan, [`Plan::with_choices`].
    pub plan: Plan,
    /// The starts of its fit, the values of its estimated parameters inside their bounds; the
    /// first its nominal values. Empty for a candidate which estimates nothing, which is
    /// evaluated at its nominal values.
    pub starts: Vec<Vec<f64>>,
    /// The settings of its optimizer, with the tolerances of [`Plan::fit_settings`].
    pub settings: Settings,
    /// Whether it is fitted hierarchically, from the outer values of every start.
    pub hierarchical: bool,
}

/// A problem whose plans the candidates are.
#[derive(Clone, Debug)]
struct Basis {
    plan: Plan,
    /// Its name, `None` for the problem of the selection.
    name: Option<String>,
    n_measurements: usize,
    /// The column of the uniform draws of the starts of every parameter of its table.
    columns: Vec<usize>,
}

/// What the search knows of a subspace.
#[derive(Clone, Debug)]
struct Sub {
    /// The index of its problem.
    problem: usize,
    /// The index among the parameters of the space of every parameter of the subspace.
    at: Vec<usize>,
    /// The index of the value `estimate` of every parameter, `None` for one it fixes always.
    estimate: Vec<Option<usize>>,
    /// The indices of the fixed values of every parameter.
    fixed: Vec<Vec<usize>>,
    /// The parameters of the space it does not name which the table of its problem estimates.
    implied: BTreeSet<usize>,
    /// Whether a parameter has no value, so that the subspace has no model.
    empty: bool,
}

/// A model of the search, of the space or a start model.
#[derive(Clone, Debug)]
struct Point {
    model: Model,
    /// The index of its problem.
    problem: usize,
    /// Its subspace and the index of the value of every parameter; `None` for a start model
    /// which is no model of the space.
    place: Option<(usize, Vec<usize>)>,
    /// The parameters of the space it estimates, by their indices.
    estimated: BTreeSet<usize>,
}

/// The model a search is at, and its criterion.
#[derive(Clone, Debug)]
struct At {
    point: Point,
    criterion: f64,
}

/// Where FAMoS is.
#[derive(Clone, Debug)]
struct FamosState {
    settings: Famos,
    /// The method of the next steps.
    method: Move,
    /// The method of every step, and the first method.
    history: Vec<Move>,
    /// The best candidates by the criterion, at most `cap`: what a jump is the most distant to.
    best_models: Vec<usize>,
    cap: usize,
    /// The jumps left.
    reattempts: usize,
    /// Whether the last lateral step improved, which switches to the method after a lateral
    /// step.
    swap_done: bool,
    /// The most distant model the next step jumps to.
    jump: Option<Point>,
}

/// Calls `visit` with every combination of `k` of `0..n`, increasing, in lexicographic order.
fn each_combination(n: usize, k: usize, mut visit: impl FnMut(&[usize])) {
    if k > n {
        return;
    }
    let mut pick: Vec<usize> = (0..k).collect();
    loop {
        visit(&pick);
        let Some(i) = (0..k).rev().find(|&i| pick[i] < n - k + i) else {
            return;
        };
        pick[i] += 1;
        for j in i + 1..k {
            pick[j] = pick[j - 1] + 1;
        }
    }
}

/// The search of a selection, see the module: it asks for the fits of the candidates of a step
/// ([`Selection::ask`]) and takes their outcomes ([`Selection::tell`]).
#[derive(Clone, Debug)]
pub struct Selection {
    bases: Vec<Basis>,
    request: SelectRequest,
    /// The settings of the optimizer of the request, before the tolerances of a plan.
    optimizer: Settings,
    /// The parameters of the space, and their indices by their ids.
    ids: Vec<String>,
    index: HashMap<String, usize>,
    subs: Vec<Sub>,
    /// The uniform draws of the starts after the first, a row per start, a column per
    /// parameter of the tables of the problems.
    draws: Vec<Vec<f64>>,
    /// The candidate of every model fitted, by its id.
    fitted: HashMap<String, usize>,
    candidates: Vec<Candidate>,
    /// The point of every candidate.
    points: Vec<Point>,
    steps: Vec<Step>,
    /// The model the search is at, `None` for the virtual initial model of petab-select.
    current: Option<At>,
    /// The best model of the search.
    best: Option<At>,
    /// A start model to fit in the first step.
    start: Option<Point>,
    /// The method and the models of the step asked for and not told yet.
    asked: Option<(Move, Vec<Point>)>,
    stop: Option<Stop>,
    famos: Option<FamosState>,
}

impl Selection {
    /// The selection of a request among the candidates of a plan, every subspace of the space
    /// in it.
    ///
    /// # Errors
    ///
    /// As [`Selection::with_problems`].
    pub fn new(plan: &Plan, request: &SelectRequest) -> Result<Selection, PetabError> {
        Selection::with_problems(plan, &[], request)
    }

    /// The selection of a request among the candidates of a plan and of other problems by their
    /// names: a subspace whose problem ([`Subspace::petab_yaml`]) is among `others` selects in
    /// it, every other one in `plan`. The host maps the names, relative to what it read the
    /// space from.
    ///
    /// # Errors
    ///
    /// As [`SelectRequest::check`]; a space which names a parameter the table of its problem
    /// has not or estimates one whose bounds are no interval (not finite, for more than one
    /// start); a start which is no model of the space, or a start model of a parameter the
    /// table has not; a hierarchical selection of a problem without inner parameters, or of a
    /// space which names one; a start model of FAMoS which estimates no parameter of a critical
    /// set.
    #[allow(clippy::too_many_lines)]
    pub fn with_problems(
        plan: &Plan,
        others: &[(String, Plan)],
        request: &SelectRequest,
    ) -> Result<Selection, PetabError> {
        request.check()?;
        // the problems, and the columns of the draws of their parameters: the table of the
        // problem of the selection first, every other parameter after it
        let mut bases = vec![Basis {
            plan: plan.clone(),
            name: None,
            n_measurements: plan.measurements.iter().filter(|m| m.enters).count(),
            columns: (0..plan.parameters.len()).collect(),
        }];
        // the parameters of the other problems take their columns in the order the space names
        // the problems, whatever the order of `others` a host hands in
        let mut named = request.space.problems();
        if let Some(Start::Model(model)) = &request.start
            && let Some(name) = &model.petab_yaml
            && !named.contains(name)
        {
            named.push(name.clone());
        }
        let rank = |name: &String| named.iter().position(|known| known == name);
        let mut order: Vec<usize> = (0..others.len()).collect();
        order.sort_by(|&a, &b| {
            (rank(&others[a].0).unwrap_or(usize::MAX), &others[a].0)
                .cmp(&(rank(&others[b].0).unwrap_or(usize::MAX), &others[b].0))
        });
        let mut extra: Vec<String> = Vec::new();
        let mut columns_of: Vec<Vec<usize>> = vec![Vec::new(); others.len()];
        for &other in &order {
            columns_of[other] = others[other]
                .1
                .parameters
                .iter()
                .map(
                    |parameter| match plan.parameters.iter().position(|p| p.id == parameter.id) {
                        Some(column) => column,
                        None => {
                            let at = extra
                                .iter()
                                .position(|id| *id == parameter.id)
                                .unwrap_or_else(|| {
                                    extra.push(parameter.id.clone());
                                    extra.len() - 1
                                });
                            plan.parameters.len() + at
                        }
                    },
                )
                .collect();
        }
        for ((name, other), columns) in others.iter().zip(columns_of) {
            bases.push(Basis {
                plan: other.clone(),
                name: Some(name.clone()),
                n_measurements: other.measurements.iter().filter(|m| m.enters).count(),
                columns,
            });
        }
        let problem_of = |name: Option<&String>| {
            name.and_then(|name| others.iter().position(|(known, _)| known == name))
                .map_or(0, |k| k + 1)
        };
        let ids = request.space.parameters();
        let index: HashMap<String, usize> = ids
            .iter()
            .enumerate()
            .map(|(k, id)| (id.clone(), k))
            .collect();
        let mut subs = Vec::with_capacity(request.space.subspaces.len());
        let mut used = BTreeSet::new();
        for subspace in &request.space.subspaces {
            let problem = problem_of(subspace.petab_yaml.as_ref());
            let basis = &bases[problem];
            let at: Vec<usize> = subspace
                .parameters
                .iter()
                .map(|(id, _)| index[id])
                .collect();
            let estimate: Vec<Option<usize>> = subspace
                .parameters
                .iter()
                .map(|(_, values)| values.iter().position(|v| *v == Choice::Estimate))
                .collect();
            let fixed: Vec<Vec<usize>> = subspace
                .parameters
                .iter()
                .map(|(_, values)| {
                    (0..values.len())
                        .filter(|&k| values[k] != Choice::Estimate)
                        .collect()
                })
                .collect();
            let implied = ids
                .iter()
                .enumerate()
                .filter(|(_, id)| {
                    !subspace.parameters.iter().any(|(named, _)| named == *id)
                        && basis
                            .plan
                            .parameters
                            .iter()
                            .any(|parameter| parameter.id == **id && parameter.estimate)
                })
                .map(|(k, _)| k)
                .collect();
            let empty = subspace
                .parameters
                .iter()
                .any(|(_, values)| values.is_empty());
            // the model which estimates every parameter it can: every parameter of the subspace
            // is one of the table of its problem, and every one it estimates can be drawn
            if !empty {
                let most: Vec<(String, Choice)> = subspace
                    .parameters
                    .iter()
                    .map(|(id, values)| {
                        let value = if values.contains(&Choice::Estimate) {
                            Choice::Estimate
                        } else {
                            values[0]
                        };
                        (id.clone(), value)
                    })
                    .collect();
                check_candidate(
                    basis,
                    &most,
                    request,
                    &format!("the subspace {}", subspace.id),
                )?;
                used.insert(problem);
            }
            subs.push(Sub {
                problem,
                at,
                estimate,
                fixed,
                implied,
                empty,
            });
        }
        let mut famos = (request.method == Method::Famos).then(|| {
            let settings = request.famos.clone().unwrap_or_default();
            let method = settings.next(None).flatten().unwrap_or(Move::Forward);
            FamosState {
                cap: if settings.n_reattempts > 0 { 100 } else { 1 },
                reattempts: settings.n_reattempts,
                settings,
                method,
                history: vec![method],
                best_models: Vec::new(),
                swap_done: false,
                jump: None,
            }
        });
        let mut stream = Stream::new(request.fit.seed);
        let mut draws: Vec<Vec<f64>> = (1..request.fit.starts)
            .map(|_| {
                plan.parameters
                    .iter()
                    .map(|_| open_uniform(&mut stream))
                    .collect()
            })
            .collect();
        for row in &mut draws {
            row.extend(extra.iter().map(|_| 0.0));
        }
        for row in &mut draws {
            for value in row.iter_mut().skip(plan.parameters.len()) {
                *value = open_uniform(&mut stream);
            }
        }
        let mut optimized = request.clone();
        optimized.fit.optimizer = plan.fit_settings(&request.fit.optimizer);
        let mut selection = Selection {
            optimizer: request.fit.optimizer.clone(),
            fitted: HashMap::new(),
            candidates: Vec::new(),
            points: Vec::new(),
            steps: Vec::new(),
            current: None,
            best: None,
            start: None,
            asked: None,
            stop: None,
            famos: None,
            draws,
            subs,
            index,
            ids,
            request: optimized,
            bases,
        };
        match &request.start {
            None => {}
            Some(Start::Id(id)) => {
                let (s, at) = request.space.locate(id).ok_or_else(|| {
                    PetabError::Invalid(format!("the start {id} is no model of the space"))
                })?;
                selection.start = Some(selection.point(s, at));
            }
            Some(Start::Model(model)) => {
                let point = selection.start_point(model, &problem_of)?;
                used.insert(point.problem);
                check_candidate(
                    &selection.bases[point.problem],
                    &point.model.parameters,
                    request,
                    "the start model",
                )?;
                let criterion = request.criterion;
                let given = model.criterion(criterion.name()).or_else(|| {
                    let nllh = model.criterion("NLLH")?;
                    let (_, k, n_priors, n_measurements, _) = selection.counts(&point).ok()?;
                    Some(Criteria::of(nllh, k, n_measurements + n_priors).get(criterion))
                });
                match given {
                    Some(value) => {
                        let at = At {
                            point,
                            criterion: value,
                        };
                        if value.is_finite() {
                            selection.best = Some(at.clone());
                        }
                        selection.current = Some(at);
                    }
                    None => selection.start = Some(point),
                }
            }
        }
        if request.hierarchical {
            for &problem in &used {
                let basis = &selection.bases[problem];
                let inner = basis.plan.inner_plan()?;
                let names: Vec<&String> = selection
                    .request
                    .space
                    .subspaces
                    .iter()
                    .zip(&selection.subs)
                    .filter(|(_, sub)| sub.problem == problem)
                    .flat_map(|(subspace, _)| subspace.parameters.iter().map(|(id, _)| id))
                    .chain(
                        selection
                            .start
                            .iter()
                            .chain(selection.current.iter().map(|at| &at.point))
                            .filter(|point| point.problem == problem)
                            .flat_map(|point| point.model.parameters.iter().map(|(id, _)| id)),
                    )
                    .collect();
                if let Some((k, kind)) = inner
                    .parameters
                    .iter()
                    .find(|(k, _)| names.contains(&&basis.plan.parameters[*k].id))
                {
                    return Err(PetabError::Invalid(format!(
                        "the model space names the {} {}, which a hierarchical fit solves in \
                         closed form: select among the other parameters",
                        kind.name(),
                        basis.plan.parameters[*k].id
                    )));
                }
            }
        }
        if let Some(state) = &famos {
            let start = selection
                .start
                .as_ref()
                .or(selection.current.as_ref().map(|at| &at.point));
            if let Some(point) = start
                && let Some(set) = state
                    .settings
                    .critical_parameter_sets
                    .iter()
                    .find(|set| !set.iter().any(|id| selection.estimates_id(point, id)))
            {
                return Err(PetabError::Invalid(format!(
                    "the start model of FAMoS estimates none of the critical parameters {}",
                    set.join(", ")
                )));
            }
        }
        selection.famos = famos.take();
        Ok(selection)
    }

    /// The point of a start model, see [`StartModel`].
    fn start_point(
        &self,
        model: &StartModel,
        problem_of: &impl Fn(Option<&String>) -> usize,
    ) -> Result<Point, PetabError> {
        let space = &self.request.space;
        let s = model
            .subspace
            .as_ref()
            .and_then(|id| space.subspaces.iter().position(|s| s.id == *id));
        let problem = match (&model.petab_yaml, s) {
            (Some(name), _) => problem_of(Some(name)),
            (None, Some(s)) => self.subs[s].problem,
            (None, None) => 0,
        };
        let plan = &self.bases[problem].plan;
        // the model of the space of its subspace and its parameters
        let place = s.and_then(|s| {
            let subspace = &space.subspaces[s];
            if model.parameters.len() != subspace.parameters.len() {
                return None;
            }
            let at: Vec<usize> = subspace
                .parameters
                .iter()
                .map(|(id, values)| {
                    let (_, choice) = model.parameters.iter().find(|(named, _)| named == id)?;
                    values.iter().position(|value| value == choice)
                })
                .collect::<Option<_>>()?;
            (self.subs[s].problem == problem).then_some((s, at))
        });
        let id = match &place {
            Some((s, at)) => space.subspaces[*s].model_at(at).id,
            None => model.id.clone().unwrap_or_else(|| "start".to_string()),
        };
        let estimated = self
            .ids
            .iter()
            .enumerate()
            .filter(
                |(_, id)| match model.parameters.iter().find(|(named, _)| named == *id) {
                    Some((_, choice)) => *choice == Choice::Estimate,
                    None => plan
                        .parameters
                        .iter()
                        .any(|parameter| parameter.id == **id && parameter.estimate),
                },
            )
            .map(|(k, _)| k)
            .collect();
        Ok(Point {
            model: Model {
                id,
                subspace: model.subspace.clone().unwrap_or_default(),
                parameters: model.parameters.clone(),
            },
            problem,
            place,
            estimated,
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

    /// The index of the first model of every problem among the models of all of them, the
    /// models of the problem of the selection first, then the ones of the others in their
    /// order: the numbering of the models of the simulations of [`SelectAsking`].
    #[must_use]
    pub fn model_offsets(&self) -> Vec<usize> {
        let mut offset = 0;
        self.bases
            .iter()
            .map(|basis| {
                let at = offset;
                offset += basis.plan.models.len();
                at
            })
            .collect()
    }

    /// The fits of the candidates of the next step, `None` once the search ended.
    ///
    /// # Errors
    ///
    /// An ask before the step asked for last was told, a candidate whose plan cannot be
    /// derived, and a method scheme of FAMoS which does not switch.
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
        let Some((method, points)) = self.next_step()? else {
            return Ok(None);
        };
        let limit = self.request.max_models.unwrap_or(MAX_MODELS);
        if points.len() > limit {
            self.stop = Some(Stop::MaxModels);
            return Ok(None);
        }
        let tasks = points
            .iter()
            .map(|point| self.task(point))
            .collect::<Result<Vec<_>, _>>()?;
        self.steps.push(Step {
            step: self.steps.len() + 1,
            method: Some(method),
            predecessor: match method {
                Move::MostDistant | Move::BruteForce => None,
                _ => self.current.as_ref().map(|at| at.point.model.id.clone()),
            },
            candidates: points.iter().map(|point| point.model.id.clone()).collect(),
            best: None,
            accepted: false,
        });
        self.asked = Some((method, points));
        Ok(Some(tasks))
    }

    /// The method and the models of the next step; `None` with the reason in `stop` once the
    /// search ended.
    fn next_step(&mut self) -> Result<Option<(Move, Vec<Point>)>, PetabError> {
        let first = match self.request.method {
            Method::Forward => Move::Forward,
            Method::Backward => Move::Backward,
            Method::Lateral => Move::Lateral,
            Method::BruteForce => Move::BruteForce,
            Method::Famos => self.famos.as_ref().map_or(Move::Forward, |f| f.method),
        };
        // a start model is fitted alone first
        if let Some(start) = self.start.take() {
            return Ok(Some((first, vec![start])));
        }
        match self.request.method {
            Method::BruteForce => {
                if !self.steps.is_empty() {
                    self.stop = Some(Stop::Exhausted);
                    return Ok(None);
                }
                let mut points = Vec::new();
                self.request
                    .space
                    .each_model(|s, at| points.push(self.point(s, at.to_vec())));
                Ok(Some((Move::BruteForce, points)))
            }
            Method::Forward | Method::Backward | Method::Lateral => {
                let points = self.neighbors(first);
                if points.is_empty() {
                    self.stop = Some(Stop::NoCandidates);
                    return Ok(None);
                }
                Ok(Some((first, points)))
            }
            Method::Famos => {
                // the states the switches without candidates passed: a scheme which cycles
                // through methods none of which has a candidate (a lateral step without
                // consecutive laterals switches to forward, forward to backward, backward to
                // lateral) ends instead of switching forever
                let mut seen: Vec<(Move, bool, Vec<Move>)> = Vec::new();
                loop {
                    let state = self.famos.as_mut().expect("the state of FAMoS");
                    if let Some(jump) = state.jump.take() {
                        return Ok(Some((Move::MostDistant, vec![jump])));
                    }
                    let method = state.method;
                    let points = self.neighbors(method);
                    if !points.is_empty() {
                        return Ok(Some((method, points)));
                    }
                    let state = self.famos.as_ref().expect("the state of FAMoS");
                    let longest = state
                        .settings
                        .scheme()
                        .iter()
                        .filter_map(|rule| rule.previous_methods.as_ref().map(Vec::len))
                        .max()
                        .unwrap_or(0);
                    let tail =
                        state.history[state.history.len().saturating_sub(longest)..].to_vec();
                    let now = (state.method, state.swap_done, tail);
                    if seen.contains(&now) {
                        self.stop = Some(Stop::NoCandidates);
                        return Ok(None);
                    }
                    seen.push(now);
                    // no candidate: the method switches as after a step which did not improve,
                    // a lateral one without consecutive laterals as after a successful one
                    let state = self.famos.as_mut().expect("the state of FAMoS");
                    if method == Move::Lateral && !state.settings.consecutive_laterals {
                        state.swap_done = true;
                    }
                    self.famos_switch(true)?;
                    if self.stop.is_some() {
                        return Ok(None);
                    }
                    let state = self.famos.as_mut().expect("the state of FAMoS");
                    state.history.push(state.method);
                }
            }
        }
    }

    /// The point of a model of the space.
    fn point(&self, s: usize, at: Vec<usize>) -> Point {
        let sub = &self.subs[s];
        let subspace = &self.request.space.subspaces[s];
        let mut estimated = sub.implied.clone();
        for (j, &k) in at.iter().enumerate() {
            if subspace.parameters[j].1[k] == Choice::Estimate {
                estimated.insert(sub.at[j]);
            }
        }
        Point {
            model: subspace.model_at(&at),
            problem: sub.problem,
            place: Some((s, at)),
            estimated,
        }
    }

    /// The models of a subspace which estimate the parameters of `mask` and fix the others,
    /// at every combination of their fixed values, those which `keep` keeps.
    fn models_of(&self, s: usize, mask: &[bool], keep: &impl Fn(&Point) -> bool) -> Vec<Point> {
        let sub = &self.subs[s];
        let options: Vec<Vec<usize>> = mask
            .iter()
            .enumerate()
            .map(|(j, &estimated)| {
                if estimated {
                    sub.estimate[j].into_iter().collect()
                } else {
                    sub.fixed[j].clone()
                }
            })
            .collect();
        if options.iter().any(Vec::is_empty) {
            return Vec::new();
        }
        let mut points = Vec::new();
        let mut digit = vec![0usize; options.len()];
        'models: loop {
            let at: Vec<usize> = digit.iter().zip(&options).map(|(&d, o)| o[d]).collect();
            let point = self.point(s, at);
            if keep(&point) {
                points.push(point);
            }
            for k in (0..digit.len()).rev() {
                digit[k] += 1;
                if digit[k] < options[k].len() {
                    continue 'models;
                }
                digit[k] = 0;
            }
            break;
        }
        points
    }

    /// Whether a model estimates a parameter: of the model, of the space, or of its table.
    fn estimates_id(&self, point: &Point, id: &str) -> bool {
        if let Some((_, choice)) = point.model.parameters.iter().find(|(named, _)| named == id) {
            return *choice == Choice::Estimate;
        }
        if let Some(&k) = self.index.get(id) {
            return point.estimated.contains(&k);
        }
        self.bases[point.problem]
            .plan
            .parameters
            .iter()
            .any(|parameter| parameter.id == id && parameter.estimate)
    }

    /// Whether FAMoS takes a candidate of a step: it estimates a parameter of every critical
    /// set, and a lateral step swaps parameters of one swap set.
    fn allowed(&self, point: &Point, method: Move) -> bool {
        let Some(state) = &self.famos else {
            return true;
        };
        let settings = &state.settings;
        if !settings
            .critical_parameter_sets
            .iter()
            .all(|set| set.iter().any(|id| self.estimates_id(point, id)))
        {
            return false;
        }
        if method == Move::Lateral {
            let Some(current) = &self.current else {
                return false;
            };
            let swapped: Vec<&str> = current
                .point
                .estimated
                .symmetric_difference(&point.estimated)
                .map(|&k| self.ids[k].as_str())
                .collect();
            return settings
                .swap_parameter_sets
                .iter()
                .any(|set| swapped.iter().all(|id| set.iter().any(|known| known == id)));
        }
        true
    }

    /// The candidates of a step of a method from the current model: in every subspace the
    /// models of the fewest more (forward) or less (backward) estimated parameters, or of the
    /// fewest swapped (lateral), which were not fitted before and FAMoS takes, and of those of
    /// every subspace the nearest, in the order of the space.
    fn neighbors(&self, method: Move) -> Vec<Point> {
        let keep = |point: &Point| {
            !self.fitted.contains_key(&point.model.id) && self.allowed(point, method)
        };
        let mut nearest: Option<usize> = None;
        let mut found: Vec<Point> = Vec::new();
        for s in 0..self.subs.len() {
            if self.subs[s].empty {
                continue;
            }
            let Some((distance, points)) = self.subspace_neighbors(s, method, &keep) else {
                continue;
            };
            match nearest {
                Some(d) if distance > d => {}
                Some(d) if distance == d => found.extend(points),
                _ => {
                    nearest = Some(distance);
                    found = points;
                }
            }
        }
        found.sort_by(|a, b| a.place.cmp(&b.place));
        found
    }

    /// The candidates of a step in a subspace and their distance to the current model: the
    /// number of parameters more or less, or swapped.
    #[allow(clippy::too_many_lines)]
    fn subspace_neighbors(
        &self,
        s: usize,
        method: Move,
        keep: &impl Fn(&Point) -> bool,
    ) -> Option<(usize, Vec<Point>)> {
        let sub = &self.subs[s];
        let n = sub.at.len();
        let size = |mask: &[bool]| mask.iter().filter(|&&e| e).count() + sub.implied.len();
        let Some(current) = &self.current else {
            // the virtual initial model of petab-select: the models of the fewest (forward) or
            // the most (backward) estimated parameters
            let mask: Vec<bool> = match method {
                Move::Forward => sub.fixed.iter().map(Vec::is_empty).collect(),
                Move::Backward => sub.estimate.iter().map(Option::is_some).collect(),
                _ => return None,
            };
            let points = self.models_of(s, &mask, keep);
            let distance = match method {
                Move::Forward => size(&mask),
                _ => self.ids.len() - size(&mask),
            };
            return (!points.is_empty()).then_some((distance, points));
        };
        let c = &current.point.estimated;
        let named: BTreeSet<usize> = sub.at.iter().copied().collect();
        let in_c: Vec<bool> = sub.at.iter().map(|k| c.contains(k)).collect();
        match method {
            Move::Forward => {
                // every parameter of the current model stays estimated
                if c.iter()
                    .any(|k| !named.contains(k) && !sub.implied.contains(k))
                    || (0..n).any(|j| in_c[j] && sub.estimate[j].is_none())
                {
                    return None;
                }
                let base: Vec<bool> = (0..n).map(|j| in_c[j] || sub.fixed[j].is_empty()).collect();
                let optional: Vec<usize> = (0..n)
                    .filter(|&j| !base[j] && sub.estimate[j].is_some())
                    .collect();
                for k in 0..=optional.len() {
                    let mut found = Vec::new();
                    each_combination(optional.len(), k, |pick| {
                        let mut mask = base.clone();
                        for &i in pick {
                            mask[optional[i]] = true;
                        }
                        if size(&mask) > c.len() {
                            found.extend(self.models_of(s, &mask, keep));
                        }
                    });
                    if let Some(first) = found.first() {
                        return Some((first.estimated.len() - c.len(), found));
                    }
                }
                None
            }
            Move::Backward => {
                // no parameter the current model fixes becomes estimated
                if sub.implied.iter().any(|k| !c.contains(k))
                    || (0..n).any(|j| !in_c[j] && sub.fixed[j].is_empty())
                {
                    return None;
                }
                let base: Vec<bool> = (0..n)
                    .map(|j| in_c[j] && sub.estimate[j].is_some())
                    .collect();
                let removable: Vec<usize> = (0..n)
                    .filter(|&j| base[j] && !sub.fixed[j].is_empty())
                    .collect();
                for k in 0..=removable.len() {
                    let mut found = Vec::new();
                    each_combination(removable.len(), k, |pick| {
                        let mut mask = base.clone();
                        for &i in pick {
                            mask[removable[i]] = false;
                        }
                        if size(&mask) < c.len() {
                            found.extend(self.models_of(s, &mask, keep));
                        }
                    });
                    if let Some(first) = found.first() {
                        return Some((c.len() - first.estimated.len(), found));
                    }
                }
                None
            }
            Move::Lateral => {
                // as many parameters estimated, the fewest swapped: one swap in FAMoS
                let extra_out = c
                    .iter()
                    .filter(|k| !named.contains(k) && !sub.implied.contains(k))
                    .count();
                let extra_in = sub.implied.iter().filter(|k| !c.contains(k)).count();
                let forced_out = (0..n)
                    .filter(|&j| in_c[j] && sub.estimate[j].is_none())
                    .count();
                let forced_in = (0..n)
                    .filter(|&j| !in_c[j] && sub.fixed[j].is_empty())
                    .count();
                let base: Vec<bool> = (0..n)
                    .map(|j| (in_c[j] && sub.estimate[j].is_some()) || sub.fixed[j].is_empty())
                    .collect();
                let swappable = |j: usize| sub.estimate[j].is_some() && !sub.fixed[j].is_empty();
                let into: Vec<usize> = (0..n).filter(|&j| !in_c[j] && swappable(j)).collect();
                let out: Vec<usize> = (0..n).filter(|&j| in_c[j] && swappable(j)).collect();
                let added = extra_in + forced_in;
                let removed = extra_out + forced_out;
                let widest = if self.famos.is_some() {
                    1
                } else {
                    self.ids.len()
                };
                for w in added.max(removed).max(1)..=widest {
                    let (a, b) = (w - added, w - removed);
                    if a > into.len() || b > out.len() {
                        break;
                    }
                    let mut found = Vec::new();
                    each_combination(into.len(), a, |pick_in| {
                        each_combination(out.len(), b, |pick_out| {
                            let mut mask = base.clone();
                            for &i in pick_in {
                                mask[into[i]] = true;
                            }
                            for &i in pick_out {
                                mask[out[i]] = false;
                            }
                            found.extend(self.models_of(s, &mask, keep));
                        });
                    });
                    if !found.is_empty() {
                        return Some((w, found));
                    }
                }
                None
            }
            Move::MostDistant | Move::BruteForce => None,
        }
    }

    /// The fit of a model.
    fn task(&self, point: &Point) -> Result<Task, PetabError> {
        let basis = &self.bases[point.problem];
        let plan = basis.plan.with_choices(&point.model.parameters)?;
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
            let mut starts = vec![nominal];
            if !self.draws.is_empty() {
                let draw = plan.start_draw(self.request.fit.sampling)?;
                starts.extend(
                    self.draws
                        .iter()
                        .map(|draws| draw.point(|k| draws[basis.columns[k]])),
                );
            }
            starts
        };
        Ok(Task {
            id: point.model.id.clone(),
            problem: point.problem,
            settings: basis.plan.fit_settings(&self.optimizer),
            hierarchical: self.hierarchical(&plan)?,
            plan,
            starts,
        })
    }

    /// Whether a candidate of a plan is fitted hierarchically: of a hierarchical selection, and
    /// estimating a parameter which is no inner one; a candidate which estimates inner
    /// parameters alone is fitted as it is, to their optimum.
    fn hierarchical(&self, plan: &Plan) -> Result<bool, PetabError> {
        if !self.request.hierarchical {
            return Ok(false);
        }
        Ok(plan.estimated().len() > plan.inner_plan()?.parameters.len())
    }

    /// The parameters a model estimates and what its criteria count: the ids of its estimated
    /// parameters, their number `k`, the number of their priors and of the measurements, and
    /// the ids of the inner parameters of a hierarchical fit.
    #[allow(clippy::type_complexity)]
    fn counts(
        &self,
        point: &Point,
    ) -> Result<(Vec<String>, usize, usize, usize, Vec<String>), PetabError> {
        let basis = &self.bases[point.problem];
        let plan = &basis.plan;
        let estimated: Vec<usize> = estimates(plan, &point.model.parameters)?
            .into_iter()
            .enumerate()
            .filter_map(|(k, estimate)| estimate.then_some(k))
            .collect();
        let n_priors = estimated
            .iter()
            .filter(|&&k| plan.parameters[k].prior.is_some())
            .count();
        let inner = if self.hierarchical(&plan.with_choices(&point.model.parameters)?)? {
            plan.inner_plan()?
                .parameters
                .iter()
                .map(|(k, _)| plan.parameters[*k].id.clone())
                .collect()
        } else {
            Vec::new()
        };
        Ok((
            estimated
                .iter()
                .map(|&k| plan.parameters[k].id.clone())
                .collect(),
            estimated.len(),
            n_priors,
            basis.n_measurements,
            inner,
        ))
    }

    /// The model of a candidate, where the search is when it moves to it.
    fn at(&self, candidate: usize) -> At {
        At {
            point: self.points[candidate].clone(),
            criterion: self.candidates[candidate]
                .criteria
                .get(self.request.criterion),
        }
    }

    /// Takes the outcomes of the fits of the step asked for last, in its order.
    ///
    /// # Errors
    ///
    /// A tell without an ask, outcomes which are not one per candidate of the step, and a
    /// method scheme of FAMoS which does not switch.
    pub fn tell(&mut self, calibrations: Vec<Calibration>) -> Result<(), PetabError> {
        let Some((method, step)) = self.asked.take() else {
            return Err(PetabError::Invalid(
                "the selection was told the fits of no step it asked for".to_string(),
            ));
        };
        if calibrations.len() != step.len() {
            let n = step.len();
            self.asked = Some((method, step));
            return Err(PetabError::Invalid(format!(
                "the selection asked for {n} fits and was told {}",
                calibrations.len()
            )));
        }
        let criterion = self.request.criterion;
        let number = self.steps.len();
        let predecessor = self.steps.last().and_then(|step| step.predecessor.clone());
        // the candidates of the step and the best of them
        let mut fitted = Vec::with_capacity(step.len());
        let mut best: Option<usize> = None;
        for (point, calibration) in step.into_iter().zip(calibrations) {
            let (estimated, k, n_priors, n_measurements, inner_parameters) = self.counts(&point)?;
            let criteria = if calibration.error.is_none() {
                Criteria::of(calibration.objective, k, n_measurements + n_priors)
            } else {
                Criteria::none()
            };
            let index = self.candidates.len();
            self.candidates.push(Candidate {
                id: point.model.id.clone(),
                subspace: point.model.subspace.clone(),
                problem: self.bases[point.problem].name.clone(),
                step: number,
                predecessor: predecessor.clone(),
                parameters: point.model.parameters.clone(),
                estimated,
                inner_parameters,
                x: calibration.x,
                objective: calibration.objective,
                n_estimated: k,
                n_measurements,
                n_priors,
                criteria,
                runs: calibration.runs,
                error: calibration.error,
            });
            self.fitted.insert(point.model.id.clone(), index);
            self.points.push(point);
            fitted.push(index);
            let value = criteria.get(criterion);
            if value.is_finite()
                && best.is_none_or(|b| value < self.candidates[b].criteria.get(criterion))
            {
                best = Some(index);
            }
            if value.is_finite() && self.best.as_ref().is_none_or(|at| value < at.criterion) {
                self.best = Some(self.at(index));
            }
        }
        if let Some(last) = self.steps.last_mut() {
            last.best = best.map(|b| self.candidates[b].id.clone());
        }
        if self.request.method == Method::Famos {
            return self.famos_tell(method, &fitted);
        }
        let accepted = match (self.request.method, &self.current, best) {
            (_, _, None) => false,
            (Method::BruteForce, _, Some(_)) | (_, None, Some(_)) => true,
            (_, Some(current), Some(b)) => {
                self.candidates[b].criteria.get(criterion)
                    < current.criterion - self.request.threshold
            }
        };
        if let Some(last) = self.steps.last_mut() {
            last.accepted = accepted;
        }
        if accepted && let Some(b) = best {
            self.current = Some(self.at(b));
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

    /// FAMoS takes the candidates of a step, petab-select's `update_after_calibration`: a
    /// candidate better than the best model of the run is the new one, the best candidates are
    /// kept for a jump, and a step without a better one switches the method.
    fn famos_tell(&mut self, method: Move, fitted: &[usize]) -> Result<(), PetabError> {
        let criterion = self.request.criterion;
        let threshold = self.request.threshold;
        if method == Move::MostDistant {
            // the model jumped to starts a new run, whatever its criterion
            if let Some(&jumped) = fitted.first() {
                self.current = Some(self.at(jumped));
            }
            if let Some(last) = self.steps.last_mut() {
                last.accepted = true;
            }
            return Ok(());
        }
        let mut improved = false;
        for &c in fitted {
            let value = self.candidates[c].criteria.get(criterion);
            if !value.is_finite() {
                continue;
            }
            if self
                .current
                .as_ref()
                .is_none_or(|at| value < at.criterion - threshold)
            {
                improved = true;
                self.current = Some(self.at(c));
            }
            let candidates = &self.candidates;
            let state = self.famos.as_mut().expect("the state of FAMoS");
            let value_of = |k: usize| candidates[k].criteria.get(criterion);
            if state.best_models.len() < state.cap
                || value < value_of(state.best_models[state.cap - 1])
            {
                // before the candidates of an equal criterion, as `bisect_left`
                let at = state.best_models.partition_point(|&k| value_of(k) < value);
                state.best_models.insert(at, c);
                state.best_models.truncate(state.cap);
            }
        }
        if let Some(last) = self.steps.last_mut() {
            last.accepted = improved;
        }
        let state = self.famos.as_mut().expect("the state of FAMoS");
        let mut switch = !improved;
        if method == Move::Lateral && !state.settings.consecutive_laterals {
            state.swap_done = true;
            switch = true;
        }
        if switch {
            self.famos_switch(false)?;
        }
        if self.stop.is_none() {
            let state = self.famos.as_mut().expect("the state of FAMoS");
            state.history.push(state.method);
        }
        Ok(())
    }

    /// Switches the method of FAMoS by its scheme, petab-select's `switch_method`: after a
    /// successful lateral step to the method after a lateral step, else to the method of the
    /// first rule of the methods of the last steps; the end jumps to the most distant model
    /// while jumps are left, and ends the search else.
    fn famos_switch(&mut self, empty: bool) -> Result<(), PetabError> {
        let state = self.famos.as_mut().expect("the state of FAMoS");
        let previous = state.method;
        let next = if state.swap_done {
            state
                .settings
                .scheme()
                .into_iter()
                .find(|rule| rule.previous_methods.as_deref() == Some(&[Move::Lateral][..]))
                .map(|rule| rule.next_method)
        } else {
            state.settings.next(Some(&state.history))
        };
        let names = || {
            state
                .history
                .iter()
                .map(|method| method.name())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let Some(next) = next else {
            return Err(PetabError::Invalid(format!(
                "the method scheme of FAMoS has no rule after the methods {}",
                names()
            )));
        };
        if next == Some(previous) {
            return Err(PetabError::Invalid(format!(
                "the method scheme of FAMoS does not switch from {} after the methods {}",
                previous.name(),
                names()
            )));
        }
        match next {
            None if state.reattempts > 0 => {
                state.reattempts -= 1;
                self.jump();
            }
            None => {
                self.stop = Some(if empty {
                    Stop::NoCandidates
                } else {
                    Stop::NoImprovement
                });
            }
            Some(method) => {
                if previous == Move::Lateral {
                    state.swap_done = false;
                }
                state.method = method;
            }
        }
        Ok(())
    }

    /// The jump of FAMoS to the model most distant from every model fitted: the next step fits
    /// it alone and the search starts over from it with the method after a jump.
    fn jump(&mut self) {
        let Some(point) = self.most_distant() else {
            self.stop = Some(Stop::NoImprovement);
            return;
        };
        let state = self.famos.as_mut().expect("the state of FAMoS");
        state.jump = Some(point);
        state.method = state
            .settings
            .scheme()
            .into_iter()
            .find(|rule| rule.previous_methods.as_deref() == Some(&[Move::MostDistant][..]))
            .and_then(|rule| rule.next_method)
            .unwrap_or(Move::Forward);
        self.current = None;
    }

    /// The most distant model, petab-select's `get_most_distant`: of the complements of the
    /// best models (every parameter of the space they fix estimated, every one they estimate
    /// fixed), the one whose least distance to a model fitted is the largest, a model of the
    /// subspace of its best model (every fixed parameter at its first fixed value), with a
    /// parameter of every critical set it misses; `None` for none at a distance or fitted.
    fn most_distant(&self) -> Option<Point> {
        let state = self.famos.as_ref()?;
        let mut most = 0;
        let mut chosen: Option<(usize, BTreeSet<usize>)> = None;
        for &b in &state.best_models {
            let complement: BTreeSet<usize> = (0..self.ids.len())
                .filter(|k| !self.points[b].estimated.contains(k))
                .collect();
            let least = self
                .points
                .iter()
                .map(|point| point.estimated.symmetric_difference(&complement).count())
                .min()
                .unwrap_or(self.ids.len());
            if least > most {
                most = least;
                chosen = Some((b, complement));
            }
        }
        let (b, complement) = chosen?;
        let (s, _) = self.points[b].place.clone()?;
        let sub = &self.subs[s];
        let subspace = &self.request.space.subspaces[s];
        let mut mask: Vec<bool> = (0..sub.at.len())
            .map(|j| {
                (complement.contains(&sub.at[j]) && sub.estimate[j].is_some())
                    || sub.fixed[j].is_empty()
            })
            .collect();
        for set in &state.settings.critical_parameter_sets {
            let covered = set.iter().any(|id| {
                match subspace
                    .parameters
                    .iter()
                    .position(|(named, _)| named == id)
                {
                    Some(j) => mask[j],
                    None => self.bases[sub.problem]
                        .plan
                        .parameters
                        .iter()
                        .any(|p| p.id == *id && p.estimate),
                }
            });
            if !covered
                && let Some(j) = set.iter().find_map(|id| {
                    subspace
                        .parameters
                        .iter()
                        .position(|(named, _)| named == id)
                        .filter(|&j| sub.estimate[j].is_some())
                })
            {
                mask[j] = true;
            }
        }
        self.models_of(s, &mask, &|point: &Point| {
            !self.fitted.contains_key(&point.model.id)
        })
        .into_iter()
        .next()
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
        let selected = if self.request.method == Method::Famos {
            &self.best
        } else {
            &self.current
        };
        SelectAnswer {
            contract: SELECT_CONTRACT.to_string(),
            method: self.request.method,
            criterion,
            threshold: self.request.threshold,
            hierarchical: self.request.hierarchical,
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
            selected: selected.as_ref().map(|at| at.point.model.id.clone()),
            stop: self.stop.unwrap_or(Stop::MaxSteps),
            fit: self.request.fit.clone(),
            seconds,
        }
    }
}

/// Checks a candidate of choices of a problem before anything is fitted: every parameter is
/// one of its table, every one it estimates has bounds which are an interval and, for more than
/// one start, can be drawn.
fn check_candidate(
    basis: &Basis,
    choices: &[(String, Choice)],
    request: &SelectRequest,
    what: &str,
) -> Result<(), PetabError> {
    let candidate = basis.plan.with_choices(choices)?;
    if request.fit.starts > 1 {
        candidate
            .start_draw(request.fit.sampling)
            .map_err(|error| match error {
                PetabError::Invalid(message) => PetabError::Invalid(format!("{what}: {message}")),
                error => error,
            })?;
    }
    Ok(())
}

/// The values of the outer parameters of a hierarchical fit of a start of every estimated
/// parameter, in their order.
fn outer_of(plan: &Plan, start: &[f64]) -> Result<Vec<f64>, PetabError> {
    let inner: Vec<usize> = plan.inner_plan()?.parameters.iter().map(|p| p.0).collect();
    Ok(plan
        .estimated()
        .iter()
        .zip(start)
        .filter(|(k, _)| !inner.contains(k))
        .map(|(_, value)| *value)
        .collect())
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
        self.select_with(request, &[], threads)
    }

    /// Selects a model of the problem and of other problems by their names, the problems of
    /// the subspaces ([`Selection::with_problems`]): one pool of the batch holds the models of
    /// every problem, each compiled once, and every step fits its candidates of any problem
    /// side by side on it.
    ///
    /// # Errors
    ///
    /// As [`Selection::with_problems`], and a pool of the batch which cannot be started.
    pub fn select_with(
        &self,
        request: &SelectRequest,
        others: &[(String, &Executor)],
        threads: usize,
    ) -> Result<SelectAnswer, PetabError> {
        use rayon::prelude::*;
        use std::sync::Arc;

        let began = std::time::Instant::now();
        let plans: Vec<(String, Plan)> = others
            .iter()
            .map(|(name, executor)| (name.clone(), executor.plan().clone()))
            .collect();
        let mut selection = Selection::with_problems(self.plan(), &plans, request)?;
        let executors: Vec<&Executor> = std::iter::once(self)
            .chain(others.iter().map(|(_, executor)| *executor))
            .collect();
        let mut models = Vec::new();
        let mut offsets = Vec::with_capacity(executors.len());
        for executor in &executors {
            offsets.push(models.len());
            models.extend(executor.model_arcs());
        }
        let total = models.len();
        let workers = Arc::new(
            sbmlsim_batch::Workers::of_models(models, threads.max(1))
                .map_err(|error| PetabError::Engine(error.to_string()))?,
        );
        // the ids of the models of the pool a problem names, every model of another problem by
        // an id no condition names
        let ids: Vec<Vec<String>> = executors
            .iter()
            .zip(&offsets)
            .map(|(executor, &offset)| {
                (0..total)
                    .map(|g| {
                        match g
                            .checked_sub(offset)
                            .and_then(|k| executor.plan().models.get(k))
                        {
                            Some(model) => model.id.clone(),
                            None => format!("\u{0}{g}"),
                        }
                    })
                    .collect()
            })
            .collect();
        while let Some(tasks) = selection.ask()? {
            let calibrations = workers.install(|| {
                tasks
                    .par_iter()
                    .map(|task| {
                        calibrate(task, &ids[task.problem], offsets[task.problem], &workers)
                    })
                    .collect::<Vec<_>>()
            });
            selection.tell(calibrations)?;
        }
        Ok(selection.answer(began.elapsed().as_secs_f64()))
    }
}

/// The fit of a candidate on a pool of the batch whose models of its problem are named `ids`
/// and start at `offset`: its multistart, or the evaluation of a candidate which estimates
/// nothing.
#[cfg(feature = "native")]
fn calibrate(
    task: &Task,
    ids: &[String],
    offset: usize,
    workers: &std::sync::Arc<sbmlsim_batch::Workers>,
) -> Calibration {
    let plan = &task.plan;
    if task.starts.is_empty() {
        let requests = plan.requests(&[]);
        let items: Vec<_> = requests.iter().zip(&plan.simulations).collect();
        let results: Vec<Result<SimulationResult, String>> = workers
            .map_at(
                &items,
                |(_, simulation)| offset + simulation.model,
                |instance, (request, _)| instance.simulate(request),
            )
            .into_iter()
            .map(|result| result.map_err(|error| error.to_string()))
            .collect();
        return Calibration::of_evaluation(&plan.evaluate(&[], &results));
    }
    let engine = |error: sbmlsim_fit::FitError| PetabError::Engine(error.to_string());
    let opened = (|| {
        let offset = plan.cost_offset()?;
        let (problem, outer) = if task.hierarchical {
            let (definition, inner) = plan.hierarchical_definition(&task.starts[0])?;
            let problem =
                sbmlsim_fit::Problem::of_workers(definition, ids, std::sync::Arc::clone(workers))
                    .and_then(|problem| problem.with_inner(inner))
                    .map_err(engine)?;
            let outer = task
                .starts
                .iter()
                .map(|start| outer_of(plan, start))
                .collect::<Result<Vec<_>, _>>()?;
            (problem, outer)
        } else {
            let definition = plan.definition(&task.starts[0])?;
            let problem =
                sbmlsim_fit::Problem::of_workers(definition, ids, std::sync::Arc::clone(workers))
                    .map_err(engine)?;
            (problem, task.starts.clone())
        };
        let points = problem.start_points(&outer).map_err(engine)?;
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
            Ok((_, fit)) if task.hierarchical => {
                let inner = (fit.status != sbmlsim_fit::FAILED_RUN)
                    .then(|| problem.inner_optimum(&fit.x).map_err(|e| e.to_string()));
                CandidateRun::of_hierarchical(k, &fit, offset, None, plan, &task.starts[k], inner)
            }
            Ok((_, fit)) => {
                let x = fit.values.clone();
                CandidateRun::of_fit(k, &fit, offset, None, x)
            }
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
    /// the candidates of a step. The model of a simulation is numbered among the models of
    /// every problem ([`Selection::model_offsets`]).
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
        offset: usize,
        evaluation: Option<Evaluation>,
    },
    /// The multistart, a fit of every start; of a hierarchical fit with its plan.
    Fit {
        offset: f64,
        models: usize,
        hierarchical: Option<Box<Plan>>,
        runs: Vec<Running>,
    },
    /// A candidate whose fit cannot start.
    Failed(Calibration),
}

/// The fit of a start: its asking, its start and its run once it is done.
#[derive(Debug)]
struct Running {
    asking: Asking,
    start: Vec<f64>,
    done: Option<CandidateRun>,
    /// The optimum of a hierarchical fit whose simulations were asked for, to solve its inner
    /// parameters, and the values of its varying targets.
    optimum: Option<(Fit, Vec<f64>)>,
}

/// The simulations of an ask of one fit: of the evaluation of the candidate `candidate` or of
/// its start `run`, of its optimum for `optimum`.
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
    offsets: Vec<usize>,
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
        SelectAsking::with_problems(plan, &[], request)
    }

    /// The selection of a request among the candidates of a plan and of other problems by
    /// their names, see [`Selection::with_problems`]; the models of the simulations it asks for
    /// are numbered among the models of every problem ([`Selection::model_offsets`]).
    ///
    /// # Errors
    ///
    /// As [`Selection::with_problems`].
    pub fn with_problems(
        plan: &Plan,
        others: &[(String, Plan)],
        request: &SelectRequest,
    ) -> Result<SelectAsking, PetabError> {
        let selection = Selection::with_problems(plan, others, request)?;
        Ok(SelectAsking {
            offsets: selection.model_offsets(),
            selection,
            step: None,
            slots: Vec::new(),
        })
    }

    /// The search.
    #[must_use]
    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    /// The problem of a model of a simulation it asks for and its index among the models of
    /// that problem.
    #[must_use]
    pub fn model_of(&self, model: usize) -> (usize, usize) {
        let problem = self.offsets.partition_point(|&at| at <= model) - 1;
        (problem, model - self.offsets[problem])
    }

    fn open(task: Task, models_offset: usize) -> Fitting {
        let plan = task.plan;
        if task.starts.is_empty() {
            let evaluation = plan.simulations.is_empty().then(|| plan.evaluate(&[], &[]));
            return Fitting::Evaluate {
                plan: Box::new(plan),
                offset: models_offset,
                evaluation,
            };
        }
        let opened = (|| {
            let offset = plan.cost_offset()?;
            let models: Vec<String> = plan.models.iter().map(|model| model.id.clone()).collect();
            let engine = |error: sbmlsim_fit::FitError| PetabError::Engine(error.to_string());
            let (definition, inner) = if task.hierarchical {
                let (definition, inner) = plan.hierarchical_definition(&task.starts[0])?;
                (definition, Some(inner))
            } else {
                (plan.definition(&task.starts[0])?, None)
            };
            let runs = task
                .starts
                .iter()
                .enumerate()
                .map(|(k, start)| {
                    let point = if task.hierarchical {
                        outer_of(&plan, start)?
                    } else {
                        start.clone()
                    };
                    let opening =
                        Opening::new(definition.clone(), &models).and_then(
                            |opening| match &inner {
                                Some(inner) => opening.with_inner(inner.clone()),
                                None => Ok(opening),
                            },
                        );
                    Ok(Running {
                        asking: Asking::open(
                            opening.map_err(engine)?,
                            task.settings.clone(),
                            vec![point],
                        )
                        .numbered_from(k as u64),
                        start: start.clone(),
                        done: None,
                        optimum: None,
                    })
                })
                .collect::<Result<Vec<_>, PetabError>>()?;
            Ok::<_, PetabError>(Fitting::Fit {
                offset,
                models: models_offset,
                hierarchical: task.hierarchical.then(|| Box::new(plan.clone())),
                runs,
            })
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
    #[allow(clippy::too_many_lines)]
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
                        let offsets = &self.offsets;
                        self.step = Some(
                            tasks
                                .into_iter()
                                .map(|task| {
                                    let at = offsets[task.problem];
                                    SelectAsking::open(task, at)
                                })
                                .collect(),
                        );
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
                        offset,
                        evaluation: None,
                    } => {
                        let n = plan.simulations.len();
                        simulations.extend((0..n).map(|k| Simulation {
                            condition: k,
                            model: *offset + plan.simulations[k].model,
                            request: plan.request(k, &[]),
                        }));
                        self.slots.push(Slot {
                            candidate: c,
                            run: None,
                            count: n,
                        });
                    }
                    Fitting::Fit {
                        offset,
                        models,
                        hierarchical,
                        runs,
                    } => {
                        for (r, running) in runs.iter_mut().enumerate() {
                            if running.done.is_some() {
                                continue;
                            }
                            let Running {
                                asking,
                                start,
                                done,
                                optimum,
                            } = running;
                            let shift = |mut simulation: Simulation| {
                                simulation.model += *models;
                                simulation
                            };
                            match asking.ask() {
                                Ok(Ask::Simulate(asked)) => {
                                    self.slots.push(Slot {
                                        candidate: c,
                                        run: Some(r),
                                        count: asked.len(),
                                    });
                                    simulations.extend(asked.into_iter().map(shift));
                                }
                                Ok(Ask::Done(fit)) => {
                                    let message = asking.messages().first().cloned().flatten();
                                    let Some(plan) = hierarchical.as_deref() else {
                                        let x = fit.values.clone();
                                        *done = Some(CandidateRun::of_fit(
                                            r, &fit, *offset, message, x,
                                        ));
                                        continue;
                                    };
                                    // the inner parameters of the optimum of a hierarchical
                                    // fit: of its evaluation, as `Problem::inner_optimum` of
                                    // the batch, else out of the simulations of the optimum
                                    let failed = fit.status == sbmlsim_fit::FAILED_RUN;
                                    let problem = asking.problem().filter(|_| !failed);
                                    let known = match problem {
                                        None => Some(None),
                                        Some(problem) => problem
                                            .inner_remembered(&fit.x)
                                            .map(|inner| Some(inner.map_err(|e| e.to_string()))),
                                    };
                                    match (known, problem) {
                                        (Some(inner), _) => {
                                            *done = Some(CandidateRun::of_hierarchical(
                                                r, &fit, *offset, message, plan, start, inner,
                                            ));
                                        }
                                        (None, Some(problem)) => {
                                            let values = problem.values(&fit.x);
                                            let asked: Vec<Simulation> = (0..problem
                                                .n_conditions())
                                                .map(|condition| {
                                                    shift(problem.simulation(condition, &values))
                                                })
                                                .collect();
                                            self.slots.push(Slot {
                                                candidate: c,
                                                run: Some(r),
                                                count: asked.len(),
                                            });
                                            simulations.extend(asked);
                                            *optimum = Some((fit, values));
                                        }
                                        (None, None) => unreachable!("a run without a problem"),
                                    }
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
                (
                    Fitting::Evaluate {
                        plan, evaluation, ..
                    },
                    None,
                ) => {
                    let told: Vec<Result<SimulationResult, String>> = told
                        .into_iter()
                        .map(|result| result.map_err(|error| error.to_string()))
                        .collect();
                    *evaluation = Some(plan.evaluate(&[], &told));
                }
                (
                    Fitting::Fit {
                        runs,
                        offset,
                        hierarchical,
                        ..
                    },
                    Some(r),
                ) => {
                    let running = &mut runs[r];
                    if let Some((fit, values)) = running.optimum.take() {
                        // the simulations of the optimum of a hierarchical fit
                        let tables: Vec<Option<SimulationResult>> =
                            told.into_iter().map(Result::ok).collect();
                        let inner = running
                            .asking
                            .problem()
                            .and_then(|problem| problem.inner_values(&values, &tables))
                            .ok_or_else(no_inner_optimum);
                        let message = running.asking.messages().first().cloned().flatten();
                        let plan = hierarchical.as_deref().expect("a hierarchical fit");
                        running.done = Some(CandidateRun::of_hierarchical(
                            r,
                            &fit,
                            *offset,
                            message,
                            plan,
                            &running.start,
                            Some(inner),
                        ));
                    } else if let Err(error) = running.asking.tell(told) {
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
