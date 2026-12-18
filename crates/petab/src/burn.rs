//! Native PEtab negative log likelihood with a pre-initialization network.
//! The ODE solver sees scalar parameters and network outputs. A single Burn
//! reverse pass maps output derivatives back to the full parameter table.

use crate::{
    Executor, Noise, NoiseDistribution, Options, PetabError, PetabProblem, Plan,
    problem::ParameterRow,
};
use sbmlsim_burn::{Activation, Device, Layer, Network};
use sbmlsim_sciml::Node;
use std::collections::{HashMap, HashSet};

/// Dense layers and their PyTorch-order parameters.
pub struct Dense {
    pub input_size: usize,
    pub layers: Vec<Layer>,
    pub weights: Vec<f64>,
}

impl Dense {
    /// Convert a sequential network, rejecting graphs that would change semantics.
    pub fn from_graph(graph: sbmlsim_sciml::Network) -> Result<Self, PetabError> {
        let unsupported = || {
            PetabError::Unsupported("Burn expects a sequential network of distinct linear layers with bias and optional tanh or relu".into())
        };
        if graph.inputs.len() != 1
            || graph.output.checked_add(1) != Some(graph.nodes.len())
            || !matches!(graph.nodes.first(), Some(Node::Input(0)))
        {
            return Err(unsupported());
        }
        let mut seen = HashSet::new();
        let mut input_size = None;
        let mut layers: Vec<Layer> = Vec::new();
        let mut weights = Vec::new();
        for (i, node) in graph.nodes.into_iter().enumerate().skip(1) {
            match node {
                Node::Linear {
                    input,
                    layer,
                    weight,
                    bias: Some(bias),
                } if input == i - 1 => {
                    let &[out, n] = weight.shape.as_slice() else {
                        return Err(unsupported());
                    };
                    if !seen.insert(layer)
                        || layers.last().is_some_and(|prev| prev.output_size != n)
                        || out.checked_mul(n) != Some(weight.data.len())
                        || bias.data.len() != out
                    {
                        return Err(unsupported());
                    }
                    input_size.get_or_insert(n);
                    layers.push(Layer {
                        output_size: out,
                        activation: Activation::Linear,
                    });
                    weights.extend(weight.data);
                    weights.extend(bias.data);
                }
                Node::Tanh(j) | Node::Relu(j) if j == i - 1 => {
                    let last = layers.last_mut().ok_or_else(unsupported)?;
                    if last.activation != Activation::Linear {
                        return Err(unsupported());
                    }
                    last.activation = if matches!(node, Node::Tanh(_)) {
                        Activation::Tanh
                    } else {
                        Activation::Relu
                    };
                }
                _ => return Err(unsupported()),
            }
        }
        Ok(Self {
            input_size: input_size.ok_or_else(unsupported)?,
            layers,
            weights,
        })
    }
}

#[derive(Clone, Copy)]
enum Source {
    Estimated(usize),
    Fixed(f64),
}

impl Source {
    fn value(self, x: &[f64]) -> f64 {
        match self {
            Self::Estimated(i) => x[i],
            Self::Fixed(value) => value,
        }
    }
    fn accumulate(self, gradient: &mut [f64], derivative: f64) {
        if let Self::Estimated(i) = self {
            gradient[i] += derivative;
        }
    }
}

/// A reusable negative log likelihood, in unscaled estimated parameter order.
pub struct Objective {
    executor: Executor,
    network: Network,
    estimated: Vec<ParameterRow>,
    inputs: Vec<Source>,
    weights: Vec<Source>,
    direct: Vec<Source>,
    outputs: Vec<usize>,
    fixed_outputs: Option<Vec<f64>>,
}

fn error(e: impl std::fmt::Display) -> PetabError {
    PetabError::Invalid(format!("Burn PEtab objective: {e}"))
}

impl Objective {
    /// Compile the mechanistic model once, excluding the network weights from its Jacobian.
    pub fn new(mut problem: PetabProblem, device: Device) -> Result<Self, PetabError> {
        if problem.networks.len() != 1 {
            return Err(PetabError::Unsupported(
                "Burn requires one pre-initialization network".into(),
            ));
        }
        let net = problem.networks.pop().unwrap();
        if !net.initial
            || !net.constants.is_empty()
            || !net.shapes.is_empty()
            || net.outputs.is_empty()
            || net.outputs.iter().any(|o| !o.2)
            || !problem.conditions.is_empty()
        {
            return Err(PetabError::Unsupported("Burn requires pre-initialization with scalar table inputs, no condition changes and outputs targeting the model".into()));
        }
        let dense = Dense::from_graph(net.graph)?;
        let nout = dense.layers.last().unwrap().output_size;
        let network = Network::new(dense.input_size, dense.layers, device).map_err(error)?;
        if net.inputs[0].len() != dense.input_size
            || net.weights.len() != network.weight_count()
            || net.outputs.iter().any(|o| o.0 >= nout)
        {
            return Err(error("network bindings do not match tensor dimensions"));
        }
        let mut estimated = Vec::new();
        let mut sources = HashMap::new();
        for row in &problem.parameters {
            let source = if row.estimate {
                estimated.push(row.clone());
                Source::Estimated(estimated.len() - 1)
            } else {
                Source::Fixed(
                    row.nominal
                        .ok_or_else(|| error(format!("missing nominal value for {}", row.id)))?,
                )
            };
            if sources.insert(row.id.clone(), source).is_some() {
                return Err(error(format!("duplicate parameter {}", row.id)));
            }
        }
        let resolve = |id: &String| {
            sources.get(id).copied().ok_or_else(|| {
                PetabError::Unsupported(format!(
                    "Burn needs scalar parameter '{id}' in the PEtab table"
                ))
            })
        };
        let inputs = net.inputs[0]
            .iter()
            .map(resolve)
            .collect::<Result<Vec<_>, _>>()?;
        let weights = net
            .weights
            .iter()
            .map(resolve)
            .collect::<Result<Vec<_>, _>>()?;
        let fixed_outputs = if inputs
            .iter()
            .chain(&weights)
            .all(|s| matches!(s, Source::Fixed(_)))
        {
            let fixed = |values: &[Source]| values.iter().map(|p| p.value(&[])).collect::<Vec<_>>();
            Some(
                network
                    .forward(&fixed(&inputs), &fixed(&weights))
                    .map_err(error)?,
            )
        } else {
            None
        };
        let model = sbmlsim_sbml::read(&problem.models[0].sbml)
            .map_err(error)?
            .model;
        // A scalar input can also be a mechanistic parameter or enter a
        // measurement directly. Only omit inputs used exclusively by Burn.
        let mut network_only: HashSet<_> = net.inputs[0].iter().map(String::as_str).collect();
        for id in model
            .parameters
            .iter()
            .map(|p| &p.id)
            .chain(model.species.iter().map(|s| &s.id))
            .chain(model.compartments.iter().map(|c| &c.id))
            .chain(problem.mappings.iter().map(|m| &m.petab))
        {
            network_only.remove(id.as_str());
        }
        let expressions = problem
            .observables
            .iter()
            .flat_map(|o| [&o.formula, &o.noise_formula])
            .chain(
                problem
                    .measurements
                    .iter()
                    .flat_map(|m| m.observable_parameters.iter().chain(&m.noise_parameters)),
            );
        for expression in expressions {
            for symbol in expression.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                network_only.remove(symbol);
            }
        }
        network_only.extend(net.weights.iter().map(String::as_str));
        problem
            .parameters
            .retain(|p| !network_only.contains(p.id.as_str()));
        let direct = problem
            .parameters
            .iter()
            .filter(|p| p.estimate)
            .map(|p| sources[&p.id])
            .collect();
        let mut outputs = Vec::new();
        for (index, id, _) in net.outputs {
            let target = problem
                .mappings
                .iter()
                .find(|m| m.petab == id)
                .and_then(|m| m.model.as_ref())
                .unwrap_or(&id);
            crate::sciml::validate_target(&model, target)?;
            outputs.push(index);
            problem.parameters.push(ParameterRow {
                id,
                lower: f64::NEG_INFINITY,
                upper: f64::INFINITY,
                nominal: Some(0.),
                estimate: true,
                prior: None,
                parameter_type: None,
            });
        }
        let plan = Plan::new(
            &problem,
            &Options {
                parameter_jacobian: true,
                ..Default::default()
            },
        )?;
        if plan
            .measurements
            .iter()
            .any(|m| m.enters && !matches!(m.noise, Noise::Number(_)))
        {
            return Err(PetabError::Unsupported(
                "Burn objective requires constant numeric measurement noise".into(),
            ));
        }
        let executor = Executor::new(plan)?;
        Ok(Self {
            executor,
            network,
            estimated,
            inputs,
            weights,
            direct,
            outputs,
            fixed_outputs,
        })
    }

    /// The original estimated parameters, including trainable network weights.
    pub fn parameters(&self) -> &[ParameterRow] {
        &self.estimated
    }

    /// Negative log likelihood and its gradient in physical units, excluding priors.
    pub fn value_and_grad(&self, x: &[f64]) -> Result<(f64, Vec<f64>), PetabError> {
        if x.len() != self.estimated.len() || !x.iter().all(|v| v.is_finite()) {
            return Err(error(format!(
                "expected {} finite parameter values",
                self.estimated.len()
            )));
        }
        let gather = |sources: &[Source]| sources.iter().map(|p| p.value(x)).collect::<Vec<_>>();
        let mut graph = None;
        let y = if let Some(outputs) = &self.fixed_outputs {
            outputs.as_slice()
        } else {
            graph
                .insert(
                    self.network
                        .track(&gather(&self.inputs), &gather(&self.weights))
                        .map_err(error)?,
                )
                .outputs()
        };
        let mut reduced = gather(&self.direct);
        reduced.extend(self.outputs.iter().map(|&i| y[i]));
        let result = self.executor.evaluate_sensitivities(&reduced)?;
        let eval = result.evaluation;
        if let Some((_, message)) = eval.failures.first() {
            return Err(PetabError::Engine(message.clone()));
        }
        let mut adjoint = vec![0.; reduced.len()];
        for (i, m) in self.executor.plan().measurements.iter().enumerate() {
            if !m.enters {
                continue;
            }
            let simulated = eval.simulated[i];
            let sigma = eval.sigma[i];
            let r = m.distribution.residual(m.value, simulated, sigma);
            let slope = match m.distribution {
                NoiseDistribution::Normal | NoiseDistribution::LogNormal => r,
                _ if r == 0. => 0.,
                _ => r.signum(),
            };
            let factor = -slope
                / sigma
                / if m.distribution.logarithmic() {
                    simulated
                } else {
                    1.
                };
            for (j, a) in adjoint.iter_mut().enumerate() {
                *a += factor * result.derivatives[i * reduced.len() + j];
            }
        }
        let mut gradient = vec![0.; x.len()];
        let (direct, output) = adjoint.split_at(self.direct.len());
        for (p, &g) in self.direct.iter().zip(direct) {
            p.accumulate(&mut gradient, g);
        }
        if let Some(graph) = graph {
            let mut seed = vec![0.; graph.outputs().len()];
            for (&i, &g) in self.outputs.iter().zip(output) {
                seed[i] += g;
            }
            let vjp = graph.backward(&seed).map_err(error)?;
            for (p, g) in self
                .inputs
                .iter()
                .chain(&self.weights)
                .zip(vjp.inputs.into_iter().chain(vjp.weights))
            {
                p.accumulate(&mut gradient, g);
            }
        }
        if !eval.llh.is_finite() || !gradient.iter().all(|g| g.is_finite()) {
            return Err(error("nonfinite likelihood or derivative"));
        }
        Ok((-eval.llh, gradient))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn estimated_input_does_not_expand_the_ode_jacobian() {
        let Some(root) = std::env::var_os("SBMLSIM_SCIML_SUITE_PATH") else {
            return;
        };
        let yaml = PathBuf::from(root).join("sciml_problem_import/006/petab/problem.yaml");
        let problem = PetabProblem::from_path(yaml).unwrap();
        let objective = Objective::new(problem, Device::Cpu).unwrap();
        let plan = objective.executor.plan();
        let targets: Vec<_> = plan
            .estimated()
            .iter()
            .map(|&i| plan.parameters[i].target.as_str())
            .collect();
        assert_eq!(targets, ["alpha", "delta", "beta", "gamma"]);
        let nominal: Vec<_> = objective
            .parameters()
            .iter()
            .map(|p| p.nominal.unwrap())
            .collect();
        let (value, gradient) = objective.value_and_grad(&nominal).unwrap();
        assert!((value + 33.306381502948284).abs() < 0.001);
        assert_eq!(objective.parameters()[3].id, "net1_input_pre2_est");
        assert!((gradient[3] + 34.888004014527766).abs() < 0.1);
    }
}
