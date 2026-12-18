use sbmlsim_sciml::{Array, predict, read_network_arrays};
use std::collections::BTreeMap;

fn graph(op: &str, kwargs: &str) -> String {
    format!(
        "
nn_model_id: n
inputs: [{{input_id: x}}]
layers: []
forward:
- {{name: x, op: placeholder, target: x, args: []}}
- {{name: y, op: call_function, target: {op}, args: [x], kwargs: {kwargs}}}
- {{name: output, op: output, target: output, args: [y]}}
"
    )
}

fn vector(data: &[f64]) -> Array {
    Array {
        shape: vec![data.len()],
        data: data.to_vec(),
    }
}

#[test]
fn relu_preserves_nan() {
    let output = predict(
        graph("relu", "{}").as_bytes(),
        &BTreeMap::new(),
        &[vector(&[f64::NAN])],
        false,
    )
    .unwrap();
    assert!(output[0].data[0].is_nan());
}

#[test]
fn hybrid_activations_match_prediction() {
    let xs = [vector(&[-1000., -3., -0.1, 0., 0.5, 4., 1000.])];
    for (op, kwargs) in [
        ("sigmoid", "{}"),
        ("leaky_relu", "{negative_slope: 0.2}"),
        ("relu6", "{}"),
        ("hardtanh", "{min_val: -2, max_val: 4}"),
        ("tanhshrink", "{}"),
        ("softsign", "{}"),
        ("silu", "{}"),
        ("hardsigmoid", "{}"),
        ("hardswish", "{}"),
    ] {
        let yaml = graph(op, kwargs);
        let params = BTreeMap::new();
        let net = read_network_arrays(yaml.as_bytes(), &params).unwrap();
        let actual = net.evaluate(&xs).unwrap();
        assert_eq!(
            predict(yaml.as_bytes(), &params, &xs, false).unwrap(),
            [actual]
        );
    }
}

#[test]
fn dropout_is_identity_for_hybrid_inference() {
    for layer in [
        "Dropout",
        "Dropout1d",
        "Dropout2d",
        "Dropout3d",
        "AlphaDropout",
        "FeatureAlphaDropout",
    ] {
        let yaml=graph("drop","{}").replace("call_function","call_module").replace("layers: []",&format!("layers: [{{layer_id: drop, layer_type: {layer}, args: {{p: 0.3, inplace: false}}}}]"));
        let net = read_network_arrays(yaml.as_bytes(), &BTreeMap::new()).unwrap();
        let x = vector(&[1., 2., 3.]);
        assert_eq!(net.evaluate(std::slice::from_ref(&x)).unwrap(), x);
        let invalid = yaml.replace("p: 0.3", "p: 1.5");
        assert!(read_network_arrays(invalid.as_bytes(), &BTreeMap::new()).is_err());
    }
}

#[test]
fn invalid_activation_options_are_rejected() {
    for (name, kwargs) in [
        ("leaky_relu", "{negative_slope: .inf}"),
        ("hardtanh", "{min_val: 2, max_val: 1}"),
        ("sigmoid", "{negative_slope: 0.1}"),
    ] {
        assert!(read_network_arrays(graph(name, kwargs).as_bytes(), &BTreeMap::new()).is_err());
    }
}
