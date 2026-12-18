//! Native PEtab likelihood and posterior with a pre-initialization network.
//! The ODE solver sees scalar parameters and network outputs. A single Burn
//! reverse pass maps output derivatives back to the full parameter table.

use crate::{
    Executor, Noise, NoiseDistribution, Options, PetabError, PetabProblem, Plan, Prior,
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

/// A reusable PEtab fit objective in unscaled estimated parameter order.
pub struct Objective {
    executor: Executor,
    network: Network,
    estimated: Vec<ParameterRow>,
    // Empty for a likelihood-only fit. Otherwise aligned with the full table of
    // estimated parameters, including network weights absent from the ODE plan.
    priors: Vec<Option<Prior>>,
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
        let priors = if estimated.iter().any(|row| row.prior.is_some()) {
            estimated
                .iter()
                .map(ParameterRow::compile_prior)
                .collect::<Result<_, _>>()?
        } else {
            Vec::new()
        };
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
            priors,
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

    /// Whether an estimated model parameter, network input or weight has a prior.
    pub fn has_priors(&self) -> bool {
        !self.priors.is_empty()
    }

    /// Physical bounds intersected with prior support, as in the native fit.
    pub fn bounds(&self) -> Vec<(f64, f64)> {
        self.estimated
            .iter()
            .enumerate()
            .map(|(i, row)| {
                if let Some(Some(prior)) = self.priors.get(i) {
                    let (low, high) = prior.support();
                    (row.lower.max(low), row.upper.min(high))
                } else {
                    (row.lower, row.upper)
                }
            })
            .collect()
    }

    /// Negative log posterior and gradient when any estimated parameter has a
    /// prior, otherwise the negative log likelihood and gradient. All values
    /// use physical units. Fixed parameters contribute no prior terms.
    pub fn value_and_grad(&self, x: &[f64]) -> Result<(f64, Vec<f64>), PetabError> {
        let (mut value, mut gradient) = self.likelihood_and_grad(x)?;
        for (i, prior) in self.priors.iter().enumerate() {
            let row = &self.estimated[i];
            let (density, slope) = match prior {
                Some(p) => (
                    p.log_density(x[i]),
                    sbmlsim_fit::log_density_derivative(p.kind.fit_kind(), &p.parameters, x[i]),
                ),
                None if x[i] < row.lower || x[i] > row.upper => (f64::NEG_INFINITY, 0.),
                None => {
                    // Match Plan::cost_offset. An improper flat prior has density one.
                    let width = row.upper - row.lower;
                    (
                        if width.is_finite() {
                            -libm::log(width)
                        } else {
                            0.
                        },
                        0.,
                    )
                }
            };
            if !density.is_finite() || !slope.is_finite() {
                return Err(PetabError::Prior(format!(
                    "of '{}' has nonfinite log density or derivative at {}",
                    row.id, x[i]
                )));
            }
            value -= density;
            gradient[i] -= slope;
        }
        Ok((value, gradient))
    }

    /// Negative log likelihood and gradient in physical units, excluding all priors.
    pub fn likelihood_and_grad(&self, x: &[f64]) -> Result<(f64, Vec<f64>), PetabError> {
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
    fn native_scores_match_truncated_densities() {
        use crate::PriorKind::*;
        for (kind, parameters) in [
            (Normal, vec![0.4, 0.7]),
            (LogNormal, vec![0.4, 0.7]),
            (Uniform, vec![0.2, 3.0]),
            (LogUniform, vec![0.2, 3.0]),
            (Laplace, vec![0.4, 0.7]),
            (LogLaplace, vec![0.4, 0.7]),
            (Cauchy, vec![0.4, 0.7]),
            (Gamma, vec![2., 0.7]),
            (Exponential, vec![0.7]),
            (Rayleigh, vec![0.7]),
            (ChiSquare, vec![3.]),
        ] {
            let prior = Prior::new(kind, parameters, 0.3, 1.7).unwrap();
            let x = 1.2;
            let h = 1e-5;
            let central = (prior.log_density(x + h) - prior.log_density(x - h)) / (2. * h);
            let slope = sbmlsim_fit::log_density_derivative(kind.fit_kind(), &prior.parameters, x);
            assert!((central - slope).abs() < 1e-8, "{kind:?} {central} {slope}");
        }
    }

    #[cfg(feature = "cuda")]
    fn prior_problem(root: PathBuf) -> PetabProblem {
        let yaml = root.join("sciml_problem_import/006/petab/problem.yaml");
        let mut problem = PetabProblem::from_path(yaml).unwrap();
        for p in &mut problem.parameters {
            if p.id == "alpha" || p.id.starts_with("net1") {
                p.prior = Some(crate::problem::PriorSpec {
                    distribution: "normal".into(),
                    parameters: vec![0.3, 0.7],
                });
            }
        }
        problem
    }

    #[cfg(feature = "cuda")]
    #[test]
    #[ignore = "requires a CUDA GPU and SBMLSIM_SCIML_SUITE_PATH"]
    fn cuda_posterior_matches_cpu() {
        let root = PathBuf::from(std::env::var_os("SBMLSIM_SCIML_SUITE_PATH").unwrap());
        let problem = prior_problem(root.clone());
        let x = Plan::new(&problem, &Options::default()).unwrap().nominal();
        let cpu = Objective::new(problem, Device::Cpu).unwrap();
        let gpu = Objective::new(prior_problem(root), Device::Cuda(0)).unwrap();
        let (reference, expected) = cpu.value_and_grad(&x).unwrap();
        let (value, gradient) = gpu.value_and_grad(&x).unwrap();
        assert!((value - reference).abs() < 1e-8);
        assert_eq!(expected.len(), gradient.len());
        for (i, (a, b)) in expected.iter().zip(&gradient).enumerate() {
            assert!(
                (a - b).abs() < 1e-7 * (1. + a.abs()),
                "gradient {i}: {a} vs {b}"
            );
        }
    }

    #[test]
    fn posterior_uses_the_original_parameter_table_once() {
        // A two-input affine network with a fixed bias. No suite download or GPU needed.
        let mut files = crate::InMemory::new();
        for (name, body) in [
            ("problem.yaml", "format_version: 2.0.0
model_files: {m: {location: model.xml, language: sbml}}
mapping_files: [mapping.tsv]
parameter_files: [parameters.tsv]
observable_files: [observables.tsv]
measurement_files: [measurements.tsv]
extensions:
  sciml:
    version: 0.1.0
    required: true
    array_files: [array.h5]
    hybridization_files: [hybrid.tsv]
    neural_networks:
      net: {location: net.yaml, format: YAML, pre_initialization: true}
"),
            ("model.xml", r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="m"><listOfParameters>
<parameter id="p" value="0" constant="true"/>
<parameter id="a" value="1" constant="true"/>
</listOfParameters></model></sbml>"#),
            ("mapping.tsv", "petabEntityId\tmodelEntityId
x\tnet.inputs[0][0]
u\tnet.inputs[0][1]
y\tnet.outputs[0][0]
all\tnet.parameters
w\tnet.parameters[fc].weight[0,1]
"),
            ("hybrid.tsv", "targetId\ttargetValue\np\ty\n"),
            ("observables.tsv", "observableId\tobservableFormula\tnoiseFormula\nobs\tp+a\t1\n"),
            ("measurements.tsv", "observableId\ttime\tmeasurement\nobs\t0\t1\n"),
            ("parameters.tsv", "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tpriorDistribution\tpriorParameters
a\t0\t5\t1\ttrue\tnormal\t0.3;0.7
x\t0\t5\t2\ttrue\t\t
u\t0\t5\t3\ttrue\tnormal\t0.3;0.7
all\t-5\t5\tarray\tfalse\tnormal\t0.3;0.7
w\t-5\t5\tarray\ttrue\tnormal\t0.3;0.7
"),
            ("net.yaml", "nn_model_id: net
inputs: [{input_id: signal}]
layers:
- {layer_id: fc, layer_type: Linear, args: {in_features: 2, out_features: 1, bias: true}}
forward:
- {name: x, op: placeholder, target: signal, args: []}
- {name: y, op: call_module, target: fc, args: [x]}
- {name: out, op: output, target: output, args: [y]}
"),
        ] {
            files.insert(name.into(), body.as_bytes().to_vec());
        }
        use sbmlsim_sciml::{Array, write_arrays};
        let arrays = [
            (
                "parameters/net/fc/weight".into(),
                Array {
                    shape: vec![1, 2],
                    data: vec![0.4, 0.5],
                },
            ),
            (
                "parameters/net/fc/bias".into(),
                Array {
                    shape: vec![1],
                    data: vec![0.1],
                },
            ),
        ]
        .into_iter()
        .collect();
        files.insert("array.h5".into(), write_arrays(&arrays).unwrap());
        let problem = PetabProblem::read("problem.yaml", &files).unwrap();
        let full = Plan::new(&problem, &Options::default()).unwrap();
        let x = full.nominal();
        let objective = Objective::new(problem, Device::Cpu).unwrap();
        let (posterior, dpost) = objective.value_and_grad(&x).unwrap();
        let (likelihood, dll) = objective.likelihood_and_grad(&x).unwrap();
        assert_eq!(x, [1., 2., 3., 0.5]);
        for (&actual, expected) in dll.iter().zip([2.4, 0.96, 1.2, 7.2]) {
            assert!((actual - expected).abs() < 1e-8);
        }
        let log_prior: f64 = full.log_priors(&x).iter().map(|(_, value)| value).sum();
        assert!((posterior - likelihood + log_prior).abs() < 1e-10);
        for (i, p) in objective.parameters().iter().enumerate() {
            let slope = if p.prior.is_some() {
                (x[i] - 0.3) / 0.49
            } else {
                0.
            };
            assert!((dpost[i] - dll[i] - slope).abs() < 1e-9, "{}", p.id);
        }
    }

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
