//! Binding PEtab SciML networks to model parameters, conditions and observations.
//! The portable path lowers small graphs directly to the compiler's document.
//! Neither the source XML nor the user's arrays are modified.

use crate::{
    Files, PetabError, PetabProblem, Table, math,
    plan::{ParameterScale, formula},
    problem::{ConditionChange, Mapping, ParameterRow},
};
use sbmlsim_sbml::{
    Document, InitialAssignment, Parameter, Rule,
    math::{Node, Op},
};
use sbmlsim_sciml::{Array, Network, Node as Layer, read_arrays, read_network_arrays};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

type Result<T> = std::result::Result<T, PetabError>;
fn invalid(message: impl std::fmt::Display) -> PetabError {
    PetabError::Invalid(format!("PEtab SciML: {message}"))
}

#[derive(Deserialize)]
struct Config {
    version: String,
    array_files: Vec<String>,
    hybridization_files: Vec<String>,
    neural_networks: BTreeMap<String, Source>,
}

#[derive(Deserialize)]
struct Source {
    location: String,
    format: String,
    #[serde(default)]
    pre_initialization: bool,
}

/// Network metadata exposed to the dashboard. No weights are copied into JSON.
#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub id: String,
    pub pattern: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub layers: Vec<String>,
    pub parameters: usize,
    pub estimated: usize,
}

/// Network graph with scalar or array inputs, and targets of its output ports.
#[derive(Clone, Debug)]
pub struct Hybrid {
    pub summary: Summary,
    pub(crate) datasets: Vec<Dataset>,
    pub(crate) weights: Vec<String>,
    pub(crate) graph: Network,
    pub(crate) initial: bool,
    pub(crate) inputs: Vec<Vec<String>>,
    pub(crate) outputs: Vec<(usize, String, bool)>,
    pub(crate) constants: Vec<Parameter>,
    pub(crate) shapes: HashMap<usize, Vec<usize>>,
}

fn index(text: &str) -> Result<(usize, &str)> {
    let (number, rest) = text
        .strip_prefix('[')
        .and_then(|s| s.split_once(']'))
        .ok_or_else(|| invalid(format!("expected an index in '{text}'")))?;
    Ok((number.parse().map_err(invalid)?, rest))
}

fn element(id: &str, layer: &str, kind: &str, k: usize, shape: &[usize]) -> String {
    let mut index = k;
    let mut indices: Vec<_> = shape
        .iter()
        .rev()
        .map(|n| {
            let v = index % n;
            index /= n;
            v.to_string()
        })
        .collect();
    indices.reverse();
    let suffix = indices.join("_");
    format!("{id}__{layer}__{kind}__{suffix}")
        .replace(|c: char| !c.is_ascii_alphanumeric() && c != '_', "_")
}

pub(crate) fn scales(problem: &PetabProblem) -> HashMap<&str, ParameterScale> {
    let mut scales = HashMap::new();
    if problem.networks.is_empty() {
        return scales;
    }
    let table = &problem.tables.parameters;
    if let (Some(name), Some(column)) =
        (table.column("parameterId"), table.column("parameterScale"))
    {
        for row in &table.rows {
            if let Some(scale) = ParameterScale::from_name(&row[column]) {
                scales.insert(row[name].as_str(), scale);
            }
        }
    }
    for net in &problem.networks {
        scales.extend(
            net.weights
                .iter()
                .map(|name| (name.as_str(), ParameterScale::Linear)),
        );
    }
    scales
}

fn load_arrays(
    config: &Config,
    read: &impl Fn(&str) -> Result<Vec<u8>>,
) -> Result<BTreeMap<String, Array>> {
    if config.neural_networks.is_empty() {
        return Err(invalid("no networks"));
    }
    for (id, source) in &config.neural_networks {
        if !source.format.eq_ignore_ascii_case("yaml") {
            return Err(PetabError::Unsupported(format!(
                "network '{id}': the format '{}' is not supported",
                source.format
            )));
        }
    }
    let mut arrays = BTreeMap::new();
    for file in &config.array_files {
        for (key, array) in
            read_arrays(&read(file)?).map_err(|e| invalid(format!("{file}: {e}")))?
        {
            if let Some(previous) = arrays.insert(key.clone(), array)
                && (!key.starts_with("metadata/") || arrays[&key].data != previous.data)
            {
                return Err(invalid(format!("conflicting array '{key}'")));
            }
        }
    }
    Ok(arrays)
}

type Bindings = BTreeMap<String, String>;
type Groups = HashMap<String, ParameterRow>;

fn resolve_groups(
    config: &Config,
    table: &Table,
    mappings: &[Mapping],
    parameters: &[ParameterRow],
) -> Result<(Bindings, Groups)> {
    let mut bindings = Bindings::new();
    for row in mappings {
        if let Some(path) = &row.model
            && let Some((id, _)) = path.split_once('.')
            && config.neural_networks.contains_key(id)
            && bindings.insert(row.petab.clone(), path.clone()).is_some()
        {
            return Err(invalid(format!("duplicate mapping '{}'", row.petab)));
        }
    }
    let nominal = table.column("nominalValue");
    let mut groups = Groups::new();
    for (row, p) in table.rows.iter().zip(parameters) {
        let array = nominal.is_some_and(|k| row[k].trim() == "array");
        if let Some(key) = bindings.get(&p.id).filter(|k| k.contains(".parameters")) {
            if !array && p.nominal.is_none() {
                return Err(invalid(format!("missing nominalValue for '{key}'")));
            }
            if groups.insert(key.clone(), p.clone()).is_some() {
                return Err(invalid(format!("duplicate array '{key}'")));
            }
        } else if array {
            return Err(invalid(format!("unmapped array '{}'", p.id)));
        }
    }
    Ok((bindings, groups))
}

fn group_keys(id: &str, layer: &str, kind: &str) -> [String; 3] {
    [
        format!("{id}.parameters"),
        format!("{id}.parameters[{layer}]"),
        format!("{id}.parameters[{layer}].{kind}"),
    ]
}

fn initialize_groups(arrays: &mut BTreeMap<String, Array>, groups: &Groups) -> Result<()> {
    for (name, array) in arrays {
        let Some(path) = name.strip_prefix("parameters/") else {
            continue;
        };
        let Some((network, rest)) = path.split_once('/') else {
            return Err(invalid(name));
        };
        let Some((layer, kind)) = rest.rsplit_once('/') else {
            return Err(invalid(name));
        };
        let keys = group_keys(network, layer, kind);
        if let Some(value) = keys
            .iter()
            .rev()
            .find_map(|k| groups.get(k))
            .and_then(|p| p.nominal)
        {
            array.data.fill(value);
        }
    }
    Ok(())
}

pub(crate) fn initialize(
    config: serde_json::Value,
    files: &dyn Files,
    table: &Table,
    mappings: &[Mapping],
    parameters: &[ParameterRow],
) -> Result<BTreeMap<String, Array>> {
    let config: Config = serde_json::from_value(config).map_err(invalid)?;
    let mut arrays = load_arrays(&config, &|name| files.read(name).map_err(PetabError::File))?;
    let (_, groups) = resolve_groups(&config, table, mappings, parameters)?;
    initialize_groups(&mut arrays, &groups)?;
    arrays.retain(|name, _| name.starts_with("parameters/"));
    Ok(arrays)
}

pub(crate) fn bind(
    problem: &mut PetabProblem,
    files: &dyn Files,
    base: &str,
    config: serde_json::Value,
) -> Result<()> {
    let config: Config = serde_json::from_value(config).map_err(invalid)?;
    if config.version != "0.1.0" || problem.models.len() != 1 {
        return Err(PetabError::Unsupported(format!(
            "PEtab SciML {} with {} models",
            config.version,
            problem.models.len()
        )));
    }
    let read = |file: &str| {
        files
            .read(&format!("{base}{file}"))
            .map_err(PetabError::File)
    };
    let mut arrays = load_arrays(&config, &read)?;
    let (bindings, groups) = resolve_groups(
        &config,
        &problem.tables.parameters,
        &problem.mappings,
        &problem.parameters,
    )?;
    initialize_groups(&mut arrays, &groups)?;
    problem
        .mappings
        .retain(|row| !bindings.contains_key(&row.petab));
    problem.parameters.retain(|p| {
        !bindings
            .get(&p.id)
            .is_some_and(|key| groups.contains_key(key))
    });
    let mut connections = BTreeMap::new();
    for file in config.hybridization_files {
        let data = read(&file)?;
        let table =
            Table::read(&file, std::str::from_utf8(&data).map_err(invalid)?).map_err(invalid)?;
        let target = table.required("targetId").map_err(invalid)?;
        let value = table.required("targetValue").map_err(invalid)?;
        for row in table.rows {
            if connections
                .insert(row[target].clone(), row[value].clone())
                .is_some()
            {
                return Err(invalid(format!("duplicate target '{}'", row[target])));
            }
        }
    }
    let mut used = HashSet::new();
    let mut assigned = HashSet::new();
    for (id, source) in config.neural_networks {
        let graph = read_network_arrays(&read(&source.location)?, &arrays)
            .map_err(|e| invalid(format!("{id}: {e}")))?;
        if id != graph.id {
            return Err(invalid(format!("network '{id}' declares '{}'", graph.id)));
        }
        let mut hybrid = Hybrid {
            initial: source.pre_initialization,
            datasets: Vec::new(),
            weights: Vec::new(),
            summary: Summary {
                id: id.clone(),
                pattern: String::new(),
                inputs: vec![],
                outputs: vec![],
                layers: vec![],
                parameters: 0,
                estimated: 0,
            },
            inputs: vec![Vec::new(); graph.inputs.len()],
            graph,
            outputs: Vec::new(),
            constants: Vec::new(),
            shapes: HashMap::new(),
        };
        hybrid.parameters(&groups, &mut used, &mut problem.parameters)?;
        let mut ports = vec![BTreeMap::new(); hybrid.inputs.len()];
        for (name, path) in &bindings {
            let Some(path) = path.strip_prefix(&format!("{id}.")) else {
                continue;
            };
            if let Some(input) = path.strip_prefix("inputs") {
                let (port, rest) = index(input)?;
                let entries = ports.get_mut(port).ok_or_else(|| invalid(path))?;
                let value = connections.remove(name).unwrap_or_else(|| name.clone());
                if value == "array" && rest.is_empty() {
                    for (k, input) in hybrid
                        .array_input(port, name, &arrays, problem)?
                        .into_iter()
                        .enumerate()
                    {
                        if entries.insert(k, input).is_some() {
                            return Err(invalid(path));
                        }
                    }
                } else {
                    let (k, rest) = if rest.is_empty() {
                        (0, "")
                    } else {
                        index(rest)?
                    };
                    if !rest.is_empty() || entries.insert(k, value).is_some() {
                        return Err(invalid(path));
                    }
                    if problem
                        .conditions
                        .iter()
                        .any(|change| change.target == *name)
                    {
                        hybrid.constants.push(parameter(name, 0.0));
                    }
                }
            } else if let Some(output) = path.strip_prefix("outputs[0]") {
                let (k, rest) = index(output)?;
                if !rest.is_empty() {
                    return Err(invalid(path));
                }
                let targets: Vec<_> = connections
                    .iter()
                    .filter(|(_, v)| *v == name)
                    .map(|(k, _)| k.clone())
                    .collect();
                for target in targets {
                    connections.remove(&target);
                    if !assigned.insert(target.clone())
                        || problem.parameters.iter().any(|p| p.id == target)
                        || problem.conditions.iter().any(|c| c.target == target)
                    {
                        return Err(invalid(format!("conflicting writers of '{target}'")));
                    }
                    hybrid.outputs.push((k, target, true));
                }
                if problem.observables.iter().any(|o| {
                    [&o.formula, &o.noise_formula].iter().any(|text| {
                        math::parse(text).is_ok_and(|node| math::symbols(&node).contains(name))
                    })
                }) {
                    hybrid.outputs.push((k, name.clone(), false));
                }
            } else if !path.starts_with("parameters") {
                return Err(invalid(path));
            }
        }
        for (input, entries) in hybrid.inputs.iter_mut().zip(ports) {
            if entries.is_empty() || !entries.keys().copied().eq(0..entries.len()) {
                return Err(invalid(format!("missing input of '{id}'")));
            }
            input.extend(entries.into_values());
        }
        let summary = &mut hybrid.summary;
        summary.inputs = hybrid.inputs.iter().flatten().cloned().collect();
        summary.outputs = hybrid
            .outputs
            .iter()
            .map(|(_, target, _)| target.clone())
            .collect();
        summary.pattern = match (
            hybrid.outputs.iter().any(|v| v.2),
            hybrid.outputs.iter().any(|v| !v.2),
        ) {
            (false, false) => return Err(invalid(format!("unused network '{id}'"))),
            _ if hybrid.initial => "pre_initialization",
            (true, true) => "rhs+observable",
            (true, false) => "rhs",
            (false, true) => "observable",
        }
        .into();
        problem.networks.push(hybrid);
    }
    if let Some(target) = connections.keys().next() {
        return Err(invalid(format!("unbound target '{target}'")));
    }
    if let Some(group) = groups.keys().find(|name| !used.contains(*name)) {
        return Err(invalid(format!("unbound parameter group '{group}'")));
    }
    Ok(())
}

fn parameter(id: &str, value: f64) -> Parameter {
    Parameter {
        id: id.into(),
        value: Some(value),
        units: None,
        constant: true,
    }
}

pub(crate) fn validate_target(model: &sbmlsim_sbml::Model, name: &str) -> Result<()> {
    let present = model.parameters.iter().any(|p| p.id == name)
        || model.species.iter().any(|p| p.id == name)
        || model.compartments.iter().any(|p| p.id == name);
    let assigned = model.initial_assignments.iter().any(|a|a.symbol==name)
        || model.rules.iter().any(|r| matches!(r, Rule::Rate{variable,..} | Rule::Assignment{variable,..} if variable==name))
        || model.events.iter().any(|e|e.assignments.iter().any(|a|a.variable==name));
    if !present || assigned {
        return Err(invalid(format!(
            "missing or conflicting model target '{name}'"
        )));
    }
    Ok(())
}

impl Hybrid {
    fn array_input(
        &mut self,
        port: usize,
        name: &str,
        arrays: &BTreeMap<String, Array>,
        problem: &mut PetabProblem,
    ) -> Result<Vec<String>> {
        let prefix = format!("inputs/{name}/");
        let mut ids = Vec::new();
        let first = self.constants.len();
        for (key, array) in arrays {
            let Some(condition) = key.strip_prefix(&prefix) else {
                continue;
            };
            if !matches!(array.shape.len(), 1 | 3)
                || self
                    .shapes
                    .insert(port, array.shape.clone())
                    .is_some_and(|shape| shape != array.shape)
            {
                return Err(invalid(key));
            }
            if ids.is_empty() {
                for k in 0..array.data.len() {
                    let id = format!("{}_input_{}_{}", self.graph.id, name, k);
                    self.constants.push(parameter(&id, 0.0));
                    ids.push(id);
                }
            }
            for (k, (id, value)) in ids.iter().zip(&array.data).enumerate() {
                if condition == "0" {
                    self.constants[first + k].value = Some(*value);
                } else {
                    problem.conditions.push(ConditionChange {
                        condition: condition.into(),
                        target: id.clone(),
                        value: value.to_string(),
                    });
                }
            }
        }
        if ids.is_empty() {
            return Err(invalid(format!("missing array '{name}'")));
        }
        // Later periods inherit the preceding value. An experiment must have a
        // value at its first period, even when it has no condition table.
        if !arrays.contains_key(&format!("{prefix}0")) {
            for experiment in problem
                .measurements
                .iter()
                .map(|m| m.experiment.as_deref())
                .collect::<HashSet<_>>()
            {
                let periods = || {
                    problem
                        .periods
                        .iter()
                        .filter(|p| Some(p.experiment.as_str()) == experiment)
                };
                let first = periods().map(|p| p.time).min_by(f64::total_cmp);
                if !periods()
                    .filter(|p| Some(p.time) == first)
                    .filter_map(|p| p.condition.as_ref())
                    .any(|c| arrays.contains_key(&format!("{prefix}{c}")))
                {
                    return Err(invalid(format!(
                        "missing array '{name}' at start of experiment '{}'",
                        experiment.unwrap_or_default()
                    )));
                }
            }
        }
        Ok(ids)
    }

    fn parameters(
        &mut self,
        groups: &HashMap<String, ParameterRow>,
        used: &mut HashSet<String>,
        rows: &mut Vec<ParameterRow>,
    ) -> Result<()> {
        let mut seen = HashSet::new();
        for node in &self.graph.nodes {
            let (layer, weight, bias) = match node {
                Layer::Input(_) => continue,
                Layer::Conv2d {
                    layer,
                    weight,
                    bias,
                    ..
                } => {
                    self.summary
                        .layers
                        .push(format!("Conv2d({},{})", weight.shape[1], weight.shape[0]));
                    if !seen.insert(layer) {
                        continue;
                    }
                    (layer, weight, bias)
                }
                Layer::Linear {
                    layer,
                    weight,
                    bias,
                    ..
                } => {
                    self.summary
                        .layers
                        .push(format!("Linear({},{})", weight.shape[1], weight.shape[0]));
                    if !seen.insert(layer) {
                        continue;
                    }
                    (layer, weight, bias)
                }
                _ => {
                    self.summary.layers.push(
                        match node {
                            Layer::Relu(_) => "ReLU",
                            Layer::Tanh(_) => "tanh",
                            Layer::Flatten(_) => "Flatten",
                            _ => "cat",
                        }
                        .into(),
                    );
                    continue;
                }
            };
            for (kind, array) in [("weight", Some(weight)), ("bias", bias.as_ref())] {
                let Some(array) = array else { continue };
                let mut selected = None;
                for key in group_keys(&self.graph.id, layer, kind) {
                    if let Some(p) = groups.get(&key) {
                        used.insert(key);
                        selected = Some(p);
                    }
                }
                let row = selected.ok_or_else(|| {
                    invalid(format!(
                        "missing parameters for '{}.{layer}.{kind}'",
                        self.graph.id
                    ))
                })?;
                self.datasets.push(Dataset {
                    name: format!("parameters/{}/{layer}/{kind}", self.graph.id),
                    shape: array.shape.clone(),
                    range: rows.len()..rows.len() + array.data.len(),
                });
                for (k, &value) in array.data.iter().enumerate() {
                    if !value.is_finite() {
                        return Err(invalid(format!("nonfinite {layer}.{kind}")));
                    }
                    let id = element(&self.graph.id, layer, kind, k, &array.shape);
                    self.weights.push(id.clone());
                    self.summary.parameters += 1;
                    self.summary.estimated += usize::from(row.estimate);
                    rows.push(ParameterRow {
                        id,
                        nominal: Some(value),
                        ..row.clone()
                    });
                }
            }
        }
        Ok(())
    }

    /// Bind each intermediate once. Initial networks run during initialization,
    /// while dynamic nodes participate in the ordinary dependency/Jacobian passes.
    pub(crate) fn compile(
        &self,
        document: &mut Document,
        aliases: &HashMap<String, String>,
    ) -> Result<()> {
        let model = &mut document.model;
        let mut taken: HashSet<_> = model
            .parameters
            .iter()
            .map(|p| p.id.clone())
            .chain(model.species.iter().map(|s| s.id.clone()))
            .chain(model.compartments.iter().map(|c| c.id.clone()))
            .collect();
        for weight in &self.weights {
            if !taken.insert(weight.clone()) || aliases.contains_key(weight) {
                return Err(invalid(format!("duplicate weight symbol '{weight}'")));
            }
        }
        for p in &self.constants {
            if !taken.insert(p.id.clone()) {
                return Err(invalid(format!("duplicate input '{}'", p.id)));
            }
            model.parameters.push(p.clone());
        }
        let mut define = |name: String, node: Node, existing: bool| -> Result<Node> {
            if existing {
                validate_target(model, &name)?;
                if !self.initial {
                    let p = model
                        .parameters
                        .iter_mut()
                        .find(|p| p.id == name)
                        .ok_or_else(|| invalid(format!("'{name}' must be an RHS parameter")))?;
                    p.constant = false;
                }
            } else {
                if !taken.insert(name.clone()) {
                    return Err(invalid(format!("duplicate model symbol '{name}'")));
                }
                model.parameters.push(Parameter {
                    id: name.clone(),
                    constant: self.initial,
                    units: None,
                    value: None,
                });
            }
            if self.initial {
                model.initial_assignments.push(InitialAssignment {
                    id: None,
                    symbol: name.clone(),
                    math: Some(node),
                });
            } else {
                model.rules.push(Rule::Assignment {
                    id: None,
                    variable: name.clone(),
                    math: Some(node),
                });
            }
            Ok(Node::Symbol(name))
        };
        let mut values: Vec<Vec<Node>> = Vec::new();
        let id = &self.graph.id;
        // Bound scalar expansion separately from tensor storage. A small
        // kernel or a repeated concatenation can imply millions of terms.
        let mut budget = 1_000_000usize;
        let mut reserve = |terms: usize| -> Result<()> {
            budget = budget.checked_sub(terms).ok_or_else(|| {
                PetabError::Unsupported(format!("network '{id}' exceeds the scalar compiler limit"))
            })?;
            Ok(())
        };
        for (i, layer) in self.graph.nodes.iter().enumerate() {
            let node = match layer {
                Layer::Input(k) => self.inputs[*k]
                    .iter()
                    .map(|v| formula(v, aliases))
                    .collect::<Result<Vec<_>>>()?,
                Layer::Flatten(input) => {
                    reserve(values[*input].len())?;
                    values[*input].clone()
                }
                Layer::Conv2d {
                    input,
                    layer,
                    weight,
                    bias,
                } => {
                    let Layer::Input(port) = self.graph.nodes[*input] else {
                        return Err(invalid("Conv2d requires an array input"));
                    };
                    let Some([c, h, w]) = self.shapes.get(&port).map(Vec::as_slice) else {
                        return Err(invalid("expected a C,H,W input"));
                    };
                    let [out, channels, kh, kw] = weight.shape.as_slice() else {
                        return Err(invalid("expected OIHW weights"));
                    };
                    if c != channels || kh > h || kw > w {
                        return Err(invalid("invalid convolution dimensions"));
                    }
                    reserve(
                        weight
                            .data
                            .len()
                            .saturating_mul(h - kh + 1)
                            .saturating_mul(w - kw + 1),
                    )?;
                    let mut nodes = Vec::new();
                    for o in 0..*out {
                        for y in 0..=h - kh {
                            for x in 0..=w - kw {
                                let mut terms = Vec::new();
                                for ch in 0..*c {
                                    for r in 0..*kh {
                                        for s in 0..*kw {
                                            let p = element(
                                                id,
                                                layer,
                                                "weight",
                                                ((o * c + ch) * kh + r) * kw + s,
                                                &weight.shape,
                                            );
                                            let v = &values[*input][(ch * h + y + r) * w + x + s];
                                            terms.push(Node::Apply {
                                                op: Op::Times,
                                                args: vec![v.clone(), Node::Symbol(p)],
                                            });
                                        }
                                    }
                                }
                                if let Some(b) = bias {
                                    terms
                                        .push(Node::Symbol(element(id, layer, "bias", o, &b.shape)))
                                }
                                nodes.push(define(
                                    format!("{id}__unit__{i}_{}", nodes.len()),
                                    Node::Apply {
                                        op: Op::Plus,
                                        args: terms,
                                    },
                                    false,
                                )?);
                            }
                        }
                    }
                    nodes
                }
                Layer::Cat(parts) => {
                    let mut result = Vec::new();
                    for &p in parts {
                        reserve(values[p].len())?;
                        result.extend_from_slice(&values[p]);
                    }
                    result
                }
                Layer::Relu(k) | Layer::Tanh(k) => {
                    reserve(values[*k].len())?;
                    let mut result = Vec::new();
                    for (j, v) in values[*k].iter().enumerate() {
                        let expr = if matches!(layer, Layer::Relu(_)) {
                            Node::Apply {
                                op: Op::Max,
                                args: vec![v.clone(), Node::number(0.0)],
                            }
                        } else {
                            Node::Apply {
                                op: Op::Tanh,
                                args: vec![v.clone()],
                            }
                        };
                        result.push(define(format!("{id}__unit__{i}_{j}"), expr, false)?);
                    }
                    result
                }
                Layer::Linear {
                    input,
                    layer,
                    weight,
                    bias,
                } => {
                    reserve(weight.data.len())?;
                    let xs = &values[*input];
                    let n = weight.shape[1];
                    if n != xs.len() {
                        return Err(invalid(format!(
                            "{id}.{layer} expects {n} inputs, got {}",
                            xs.len()
                        )));
                    }
                    let mut nodes = Vec::new();
                    for j in 0..weight.shape[0] {
                        let mut terms = Vec::with_capacity(n + 1);
                        for (k, x) in xs.iter().enumerate() {
                            let w = element(id, layer, "weight", j * n + k, &weight.shape);
                            terms.push(Node::Apply {
                                op: Op::Times,
                                args: vec![x.clone(), Node::Symbol(w)],
                            });
                        }
                        if let Some(b) = bias {
                            terms.push(Node::Symbol(element(id, layer, "bias", j, &b.shape)))
                        }
                        nodes.push(define(
                            format!("{id}__unit__{i}_{j}"),
                            Node::Apply {
                                op: Op::Plus,
                                args: terms,
                            },
                            false,
                        )?);
                    }
                    nodes
                }
            };
            values.push(node);
        }
        for (k, name, existing) in &self.outputs {
            let node = values[self.graph.output]
                .get(*k)
                .ok_or_else(|| invalid(format!("{id}: missing output {k}")))?;
            let target = aliases.get(name).unwrap_or(name);
            define(target.clone(), node.clone(), *existing)?;
        }
        Ok(())
    }
}

/// Parameter slice for one network tensor, including its fixed entries.
#[derive(Clone, Debug)]
pub(crate) struct Dataset {
    name: String,
    shape: Vec<usize>,
    range: std::ops::Range<usize>,
}

impl crate::Plan {
    /// An HDF5 array file with all network parameters at an estimated point.
    /// The caller retains the original problem's separate input datasets.
    pub fn network_arrays(&self, x: &[f64]) -> Result<Vec<u8>> {
        if self.datasets.is_empty() {
            return Err(invalid("no network weights"));
        }
        if self.estimated().len() != x.len() || !x.iter().all(|v| v.is_finite()) {
            return Err(invalid("expected one finite value per estimated parameter"));
        }
        let values = self.values(x);
        let mut arrays = BTreeMap::new();
        for d in &self.datasets {
            arrays.insert(
                d.name.clone(),
                Array {
                    shape: d.shape.clone(),
                    data: values[d.range.clone()].to_vec(),
                },
            );
        }
        sbmlsim_sciml::write_arrays(&arrays).map_err(invalid)
    }
}
