use sbmlsim_sciml::{read_arrays, read_network_arrays};

const NET: &str = "
nn_model_id: n
inputs: [{input_id: a}, {input_id: b}]
layers:
- layer_id: fc
  layer_type: Linear
  args: {in_features: 2, out_features: 1, bias: false}
forward:
- {name: x, op: placeholder, target: x, args: []}
- {name: y, op: placeholder, target: y, args: []}
- {name: z, op: call_function, target: cat, args: [[y, x]], kwargs: {dim: 0}}
- {name: f, op: call_module, target: fc, args: [z]}
- {name: output, op: output, target: output, args: [f]}
";

fn weights(shape: &[usize]) -> std::collections::BTreeMap<String, sbmlsim_sciml::Array> {
    [(
        "parameters/n/fc/weight".to_string(),
        sbmlsim_sciml::Array {
            shape: shape.to_vec(),
            data: vec![2., -3.],
        },
    )]
    .into()
}

#[test]
fn preserves_operand_and_weight_order() {
    use sbmlsim_sciml::Node;
    let net = read_network_arrays(NET.as_bytes(), &weights(&[1, 2])).unwrap();
    assert_eq!(net.inputs, ["a", "b"]);
    assert!(matches!(&net.nodes[2], Node::Cat(inputs) if inputs == &[1,0]));
    assert!(
        matches!(&net.nodes[net.output], Node::Linear { input: 2, weight, bias: None, .. } if weight.data == [2., -3.])
    );
}

#[test]
fn rejects_malformed_parameters_and_forward_references() {
    assert!(read_arrays(b"invalid").is_err());
    let wrong = read_network_arrays(NET.as_bytes(), &weights(&[2, 1])).unwrap_err();
    assert!(wrong.contains("parameters/n/fc/weight"), "{wrong}");
    let yaml = NET.replace("[y, x]", "[y, f]");
    let reference = read_network_arrays(yaml.as_bytes(), &weights(&[1, 2])).unwrap_err();
    assert!(reference.contains("unknown operand f"), "{reference}");
}

#[test]
fn convolution_uses_channel_first_cross_correlation() {
    use sbmlsim_sciml::{Array, Network, Node};
    let net = Network {
        id: "n".into(),
        inputs: vec!["image".into()],
        nodes: vec![
            Node::Input(0),
            Node::Conv2d {
                input: 0,
                layer: "conv".into(),
                weight: Array {
                    shape: vec![1, 2, 2, 2],
                    data: vec![1., 0., 0., -1., 0., 1., 0., 0.],
                },
                bias: Some(Array {
                    shape: vec![1],
                    data: vec![1.],
                }),
            },
            Node::Flatten(1),
        ],
        output: 2,
    };
    let image = Array {
        shape: vec![2, 2, 3],
        data: (1..=12).map(f64::from).collect(),
    };
    assert_eq!(
        net.evaluate(&[image]).unwrap(),
        Array {
            shape: vec![2],
            data: vec![5., 6.]
        }
    );
}

#[test]
fn hdf5_numeric_roundtrip() {
    let mut builder = hdf5_pure::FileBuilder::new();
    builder
        .create_dataset("a")
        .with_f64_data(&[2., -3.])
        .with_shape(&[1, 2]);
    let arrays = read_arrays(&builder.finish().unwrap()).unwrap();
    assert_eq!(arrays["a"].data, [2., -3.]);
    assert_eq!(arrays["a"].shape, [1, 2]);
}
