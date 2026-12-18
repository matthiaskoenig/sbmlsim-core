//! Evaluate a pre-initialization graph once when its tensors cannot change.
//! Only the output vector enters the SBML compiler. The original weights
//! remain in the parameter table for reporting and HDF5 export.
use super::{Array, Groups, Hybrid, Network, ParameterRow, Result, invalid};
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};

#[derive(Deserialize)]
struct Description {
    nn_model_id: String,
    inputs: Vec<Input>,
    layers: Vec<Module>,
}

#[derive(Deserialize)]
struct Input {
    input_id: String,
}

#[derive(Deserialize)]
struct Module {
    layer_id: String,
    layer_type: String,
}

pub(super) struct Frozen {
    layers: Vec<Module>,
    reason: String,
}

impl Frozen {
    pub(super) fn read(yaml: &[u8], reason: String) -> Result<(Network, Option<Self>)> {
        let model: Description = serde_norway::from_slice(yaml).map_err(invalid)?;
        if model.inputs.is_empty() {
            return Err(invalid("missing network inputs"));
        }
        let graph = Network {
            id: model.nn_model_id,
            inputs: model.inputs.into_iter().map(|i| i.input_id).collect(),
            nodes: Vec::new(),
            output: 0,
        };
        Ok((
            graph,
            Some(Self {
                layers: model.layers,
                reason,
            }),
        ))
    }

    pub(super) fn parameters(
        &self,
        hybrid: &mut Hybrid,
        arrays: &BTreeMap<String, Array>,
        groups: &Groups,
        used: &mut HashSet<String>,
        rows: &mut Vec<ParameterRow>,
    ) -> Result<()> {
        let prefix = format!("parameters/{}/", hybrid.graph.id);
        for layer in &self.layers {
            hybrid.summary.layers.push(layer.layer_type.clone());
        }
        for (path, array) in arrays {
            let Some(name) = path.strip_prefix(&prefix) else {
                continue;
            };
            let (layer, kind) = name.rsplit_once('/').ok_or_else(|| invalid(path))?;
            if !self.layers.iter().any(|m| m.layer_id == layer) {
                return Err(invalid(format!("unknown layer for {path}")));
            }
            hybrid.dataset(layer, kind, array, groups, used, rows)?;
        }
        if hybrid.summary.estimated != 0 {
            return Err(invalid(format!(
                "{}: this graph requires fixed parameters ({})",
                hybrid.graph.id, self.reason
            )));
        }
        Ok(())
    }

    pub(super) fn fold(
        self,
        hybrid: &mut Hybrid,
        yaml: &[u8],
        arrays: &BTreeMap<String, Array>,
    ) -> Result<()> {
        let id = &hybrid.graph.id;
        let mut inputs = Vec::new();
        for (port, names) in hybrid.inputs.iter().enumerate() {
            let [name] = names.as_slice() else {
                return Err(invalid(format!("{id}: expected one array per input")));
            };
            let prefix = format!("inputs/{name}/");
            let input = arrays
                .get(&format!("{prefix}0"))
                .ok_or_else(|| invalid(format!("{id}: missing fixed array '{name}'")))?;
            if arrays
                .keys()
                .filter(|path| path.starts_with(&prefix))
                .count()
                != 1
            {
                return Err(invalid(format!(
                    "{id}: condition-dependent array '{name}' cannot be folded"
                )));
            }
            hybrid.shapes.insert(port, input.shape.clone());
            inputs.push(input.clone());
        }
        let outputs = sbmlsim_sciml::predict(yaml, arrays, &inputs, false)
            .map_err(|e| invalid(format!("{id}: {e}")))?;
        let Ok([output]) = <[Array; 1]>::try_from(outputs) else {
            return Err(invalid(format!("{id}: expected a single output")));
        };
        if output.shape.len() != 1 || !output.data.iter().all(|v| v.is_finite()) {
            return Err(invalid(format!("{id}: expected a finite output vector")));
        }
        hybrid.folded = Some(output.data);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InMemory, Options, PetabProblem, Plan};
    use sbmlsim_sciml::{read_arrays, write_arrays};

    const WEIGHT: &str = "parameters/net/conv/weight";
    const NET:&str="
nn_model_id: net
inputs: [{input_id: signal}]
layers:
- {layer_id: conv, layer_type: Conv1d, args: {in_channels: 1, out_channels: 1, kernel_size: 1, bias: false}}
- {layer_id: norm, layer_type: LayerNorm, args: {normalized_shape: [4], eps: 0, elementwise_affine: false}}
- {layer_id: pool, layer_type: MaxPool1d, args: {kernel_size: 2}}
- {layer_id: flat, layer_type: Flatten, args: {start_dim: 0}}
forward:
- {name: x, op: placeholder, target: signal, args: []}
- {name: a, op: call_module, target: conv, args: [x]}
- {name: b, op: call_module, target: norm, args: [a]}
- {name: c, op: call_module, target: pool, args: [b]}
- {name: d, op: call_module, target: flat, args: [c]}
- {name: out, op: output, target: output, args: [d]}
";

    fn files(estimate: bool, condition: bool) -> InMemory {
        let mut files = InMemory::new();
        for (name, text) in [
            (
                "problem.yaml",
                "format_version: 2.0.0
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
",
            ),
            (
                "model.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="m"><listOfParameters>
<parameter id="p" value="0" constant="true"/>
<parameter id="rate" value="1" constant="true"/>
</listOfParameters></model></sbml>"#,
            ),
            (
                "mapping.tsv",
                "petabEntityId\tmodelEntityId\nsignal\tnet.inputs[0]\nresult\tnet.outputs[0][1]\nps\tnet.parameters\n",
            ),
            (
                "hybrid.tsv",
                "targetId\ttargetValue\nsignal\tarray\np\tresult\n",
            ),
            (
                "observables.tsv",
                "observableId\tobservableFormula\tnoiseFormula\nobs\tp * rate\t1\n",
            ),
            (
                "measurements.tsv",
                "observableId\ttime\tmeasurement\nobs\t0\t1\n",
            ),
            ("net.yaml", NET),
        ] {
            files.insert(name.into(), text.as_bytes().to_vec());
        }
        let parameters = format!(
            "parameterId\tparameterScale\tlowerBound\tupperBound\tnominalValue\testimate\n\
             rate\tlin\t0\t10\t1\ttrue\n\
             ps\tlin\t-10\t10\tarray\t{estimate}\n"
        );
        files.insert("parameters.tsv".into(), parameters.into_bytes());
        let signal = Array {
            shape: vec![1, 4],
            data: vec![1., 1., 3., 3.],
        };
        let mut arrays = BTreeMap::from([
            ("inputs/signal/0".into(), signal.clone()),
            (
                WEIGHT.into(),
                Array {
                    shape: vec![1, 1, 1],
                    data: vec![2.],
                },
            ),
        ]);
        if condition {
            arrays.insert("inputs/signal/treated".into(), signal);
        }
        files.insert("array.h5".into(), write_arrays(&arrays).unwrap());
        files
    }

    #[test]
    fn folds_fixed_inputs_and_keeps_original_weights_for_export() {
        let problem = PetabProblem::read("problem.yaml", &files(false, false)).unwrap();
        let net = &problem.networks[0];
        assert_eq!(
            net.summary.layers,
            ["Conv1d", "LayerNorm", "MaxPool1d", "Flatten"]
        );
        assert_eq!(net.summary.inputs, ["signal"]);
        assert_eq!((net.summary.parameters, net.summary.estimated), (1, 0));
        let plan = Plan::new(&problem, &Options::default()).unwrap();
        let assignments = &plan.models[0].document.model.initial_assignments;
        assert_eq!(assignments.len(), 1);
        assert_eq!(assignments[0].symbol, "p");
        assert_eq!(
            assignments[0].math,
            Some(sbmlsim_sbml::math::Node::number(1.))
        );
        let arrays = read_arrays(&plan.network_arrays(&plan.nominal()).unwrap()).unwrap();
        assert_eq!(
            arrays[WEIGHT],
            Array {
                shape: vec![1, 1, 1],
                data: vec![2.]
            }
        );
        assert!(!arrays.contains_key("inputs/signal/0"));
    }

    #[test]
    fn rejects_invalid_graphs_and_preserves_output_checks() {
        let mut files = files(false, false);
        files.insert(
            "net.yaml".into(),
            NET.replace("args: [b]", "args: [missing]").into_bytes(),
        );
        let error = PetabProblem::read("problem.yaml", &files).unwrap_err();
        assert!(
            error.to_string().contains("unknown operand missing"),
            "{error}"
        );

        files.insert("net.yaml".into(), NET.as_bytes().to_vec());
        files.insert("mapping.tsv".into(), b"petabEntityId\tmodelEntityId\nsignal\tnet.inputs[0]\nresult\tnet.outputs[0][2]\nps\tnet.parameters\n".to_vec());
        let problem = PetabProblem::read("problem.yaml", &files).unwrap();
        let error = Plan::new(&problem, &Options::default()).unwrap_err();
        assert!(error.to_string().contains("missing output 2"), "{error}");
    }

    #[test]
    fn refuses_to_freeze_changing_arrays() {
        for (estimate, condition, reason) in [
            (true, false, "fixed parameters"),
            (false, true, "condition-dependent"),
        ] {
            let error =
                PetabProblem::read("problem.yaml", &files(estimate, condition)).unwrap_err();
            assert!(error.to_string().contains(reason), "{error}");
        }
    }
}
