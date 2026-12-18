//! An embedded BatchNorm, including its non-trainable PyTorch state.
use super::*;
use crate::{InMemory, Options, Plan};
use sbmlsim_sciml::write_arrays;

fn files() -> InMemory {
    let mut files = InMemory::new();
    for (name, text) in [
        ("problem.yaml","format_version: 2.0.0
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
      net: {location: net.yaml, format: YAML, pre_initialization: false}
"),
        ("model.xml",r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="m"><listOfParameters>
<parameter id="p" value="0" constant="true"/>
<parameter id="rate" value="1" constant="true"/>
</listOfParameters></model></sbml>"#),
        ("mapping.tsv","petabEntityId\tmodelEntityId\nsignal\tnet.inputs[0][0]\nresult\tnet.outputs[0][0]\nps\tnet.parameters\n"),
        ("hybrid.tsv","targetId\ttargetValue\nsignal\trate\np\tresult\n"),
        ("observables.tsv","observableId\tobservableFormula\tnoiseFormula\nobs\tp\t1\n"),
        ("measurements.tsv","observableId\ttime\tmeasurement\nobs\t0\t1\n"),
        ("parameters.tsv","parameterId\tparameterScale\tlowerBound\tupperBound\tnominalValue\testimate\nrate\tlin\t0\t10\t5\ttrue\nps\tlin\t-10\t10\tarray\ttrue\n"),
        ("net.yaml","
nn_model_id: net
inputs: [{input_id: signal}]
layers:
- {layer_id: bn, layer_type: BatchNorm1d, args: {num_features: 1, eps: 1, momentum: 0.1, track_running_stats: true, affine: true, bias: true}}
forward:
- {name: x, op: placeholder, target: signal, args: []}
- {name: y, op: call_module, target: bn, args: [x]}
- {name: out, op: output, target: output, args: [y]}
")
    ] {
        files.insert(name.into(), text.as_bytes().to_vec());
    }
    let arrays = [
        ("weight", 3.),
        ("bias", 2.),
        ("running_mean", 1.),
        ("running_var", 3.),
        ("num_batches_tracked", 42.),
    ]
    .into_iter()
    .map(|(key, v)| {
        (
            format!("parameters/net/bn/{key}"),
            Array {
                shape: if key == "num_batches_tracked" {
                    vec![]
                } else {
                    vec![1]
                },
                data: vec![v],
            },
        )
    })
    .collect();
    files.insert("array.h5".into(), write_arrays(&arrays).unwrap());
    files
}

fn plan(files: &InMemory) -> Plan {
    let problem = PetabProblem::read("problem.yaml", files).unwrap();
    Plan::new(
        &problem,
        &Options {
            parameter_jacobian: true,
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn export_preserves_buffers_and_reloads_fitted_affine_parameters() {
    let mut files = files();
    let original = plan(&files);
    assert_eq!(original.nominal(), [5., 3., 2.]);
    let point = [5., 4., -1.];
    let bytes = original.network_arrays(&point).unwrap();
    let arrays = read_arrays(&bytes).unwrap();
    for (name, expected) in [
        ("running_mean", 1.),
        ("running_var", 3.),
        ("num_batches_tracked", 42.),
    ] {
        assert_eq!(
            arrays[&format!("parameters/net/bn/{name}")].data,
            [expected]
        );
    }
    files.insert("array.h5".into(), bytes);
    assert_eq!(plan(&files).nominal(), point);
}

#[cfg(feature = "native")]
#[test]
fn native_sensitivities_include_input_scale_and_shift() {
    let plan = plan(&files());
    let x = plan.nominal();
    let engine = crate::Executor::new(plan).unwrap();
    let s = engine.evaluate_sensitivities(&x).unwrap();
    assert!(s.fallbacks.is_empty());
    assert_eq!(s.evaluation.simulated, [8.]);
    assert_eq!(s.derivatives, [1.5, 2., 1.]);
}

#[test]
fn numeric_parameter_group_does_not_replace_statistics() {
    let mut files = files();
    let table = String::from_utf8(files["parameters.tsv"].clone()).unwrap();
    files.insert(
        "parameters.tsv".into(),
        table.replace("array", "4").into_bytes(),
    );
    let p = plan(&files);
    assert_eq!(p.nominal(), [5., 4., 4.]);
    let arrays = read_arrays(&p.network_arrays(&p.nominal()).unwrap()).unwrap();
    assert_eq!(arrays["parameters/net/bn/running_mean"].data, [1.]);
    assert_eq!(arrays["parameters/net/bn/running_var"].data, [3.]);
}

#[cfg(feature = "native")]
#[test]
fn average_pool_propagates_batchnorm_gradients() {
    let mut files = files();
    files.insert("mapping.tsv".into(),b"petabEntityId\tmodelEntityId\nsignal\tnet.inputs[0]\nresult\tnet.outputs[0][1]\nps\tnet.parameters\n".to_vec());
    files.insert(
        "hybrid.tsv".into(),
        b"targetId\ttargetValue\nsignal\tarray\np\tresult\n".to_vec(),
    );
    files.insert(
        "net.yaml".into(),
        b"
nn_model_id: net
inputs: [{input_id: signal}]
layers:
- {layer_id: bn, layer_type: BatchNorm2d, args: {num_features: 1, eps: 1}}
- {layer_id: pool, layer_type: AvgPool2d, args: {kernel_size: 2, stride: [1,1]}}
- {layer_id: flat, layer_type: Flatten, args: {start_dim: 1, end_dim: -1}}
forward:
- {name: x, op: placeholder, target: signal, args: []}
- {name: y, op: call_module, target: bn, args: [x]}
- {name: z, op: call_module, target: pool, args: [y]}
- {name: v, op: call_module, target: flat, args: [z]}
- {name: out, op: output, target: output, args: [v]}
"
        .to_vec(),
    );
    let mut arrays = read_arrays(&files["array.h5"]).unwrap();
    arrays.insert(
        "inputs/signal/0".into(),
        Array {
            shape: vec![1, 2, 3],
            data: vec![1., 2., 4., 5., 6., 8.],
        },
    );
    files.insert("array.h5".into(), write_arrays(&arrays).unwrap());
    let p = plan(&files);
    let point = p.nominal();
    let e = crate::Executor::new(p).unwrap();
    let s = e.evaluate_sensitivities(&point).unwrap();
    assert!(s.fallbacks.is_empty());
    // The second window averages to 5 before normalization.
    assert_eq!(s.evaluation.simulated, [8.]);
    assert_eq!(s.derivatives, [0., 2., 1.]);
}

#[cfg(feature = "native")]
#[test]
fn dynamic_batchnorm_feedback_matches_analytic_sensitivities() {
    // x' = rate * (weight * (x - 1)/2 + bias), x(0) = 5.
    let mut files = files();
    files.insert("model.xml".into(),br#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="m"><listOfParameters>
<parameter id="p" value="0" constant="true"/>
<parameter id="rate" value="1" constant="true"/>
<parameter id="x" value="5" constant="false"/>
</listOfParameters>
<listOfRules><rateRule variable="x">
<math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>rate</ci><ci>p</ci></apply></math>
</rateRule></listOfRules></model></sbml>"#.to_vec());
    files.insert(
        "hybrid.tsv".into(),
        b"targetId\ttargetValue\nsignal\tx\np\tresult\n".to_vec(),
    );
    files.insert(
        "observables.tsv".into(),
        b"observableId\tobservableFormula\tnoiseFormula\nobs\tx\t1\n".to_vec(),
    );
    files.insert(
        "measurements.tsv".into(),
        b"observableId\ttime\tmeasurement\nobs\t0.1\t1\n".to_vec(),
    );
    let p = plan(&files);
    let point = p.nominal();
    let engine = crate::Executor::new(p).unwrap();
    let s = engine.evaluate_sensitivities(&point).unwrap();
    assert!(s.fallbacks.is_empty());
    let e = 0.75f64.exp();
    let expected = (16. * e - 1.) / 3.;
    assert!(
        (s.evaluation.simulated[0] - expected).abs() < 1e-4,
        "{:?}",
        s.evaluation.simulated
    );
    let gradient = [
        0.8 * e,
        4. / 3. * e - 4. / 9. * (e - 1.),
        2. / 3. * (e - 1.),
    ];
    assert_eq!(s.derivatives.len(), gradient.len());
    for (&a, b) in s.derivatives.iter().zip(gradient) {
        assert!((a - b).abs() < 1e-4, "{a} vs {b}");
    }
}
