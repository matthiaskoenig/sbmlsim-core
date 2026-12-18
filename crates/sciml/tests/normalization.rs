use sbmlsim_sciml::{Array, apply_layer, read_network_arrays};
use std::collections::BTreeMap;

const IMAGE: &str = "
nn_model_id: n
inputs: [{input_id: x}]
layers:
- {layer_id: bn, layer_type: BatchNorm2d, args: {num_features: 2, eps: 0.0, affine: false}}
forward:
- {name: x, op: placeholder, target: x, args: []}
- {name: y, op: call_module, target: bn, args: [x]}
- {name: out, op: output, target: output, args: [y]}
";

fn buffers() -> BTreeMap<String, Array> {
    [
        ("running_mean", vec![2., 3.]),
        ("running_var", vec![1., 4.]),
    ]
    .into_iter()
    .map(|(k, data)| {
        (
            format!("parameters/n/bn/{k}"),
            Array {
                shape: vec![2],
                data,
            },
        )
    })
    .collect()
}

#[test]
fn image_statistics_are_applied_channel_wise() {
    let arrays = buffers();
    let net = read_network_arrays(IMAGE.as_bytes(), &arrays).unwrap();
    let x = Array {
        shape: vec![2, 1, 2],
        data: vec![1., 3., 5., 9.],
    };
    let actual = net.evaluate(std::slice::from_ref(&x)).unwrap();
    assert_eq!(actual.data, [-1., 1., 1., 3.]);
    let batch = Array {
        shape: vec![1, 2, 1, 2],
        data: x.data.clone(),
    };
    let local = arrays
        .into_iter()
        .map(|(k, a)| (k.rsplit('/').next().unwrap().into(), a))
        .collect();
    let expected = apply_layer(
        "BatchNorm2d",
        &serde_json::json!({"num_features":2,"eps":0.0,"affine":false}),
        &local,
        &batch,
    )
    .unwrap();
    assert_eq!(actual.data, expected.data);
    assert!(
        net.evaluate(&[Array {
            shape: vec![1, 2, 2],
            data: x.data
        }])
        .is_err()
    );
}

#[test]
fn reject_invalid_statistics_and_shapes() {
    let mut arrays = buffers();
    let key = "parameters/n/bn/running_var";
    for bad in [-1., 0., f64::INFINITY, f64::NAN] {
        arrays.get_mut(key).unwrap().data[0] = bad;
        assert!(read_network_arrays(IMAGE.as_bytes(), &arrays).is_err());
    }
    arrays.get_mut(key).unwrap().shape = vec![1, 2];
    assert!(read_network_arrays(IMAGE.as_bytes(), &arrays).is_err());
    arrays.remove(key);
    assert!(read_network_arrays(IMAGE.as_bytes(), &arrays).is_err());
}

#[test]
fn pool_windows_preserve_channels_and_rectangular_stride() {
    let yaml = IMAGE.replace(
        "BatchNorm2d, args: {num_features: 2, eps: 0.0, affine: false}",
        "AvgPool2d, args: {kernel_size: [2,2], stride: [1,2]}",
    );
    let net = read_network_arrays(yaml.as_bytes(), &BTreeMap::new()).unwrap();
    let x = Array {
        shape: vec![2, 3, 4],
        data: (1..=24).map(f64::from).collect(),
    };
    let expected = apply_layer(
        "AvgPool2d",
        &serde_json::json!({"kernel_size":[2,2],"stride":[1,2]}),
        &BTreeMap::new(),
        &x,
    )
    .unwrap();
    assert_eq!(net.evaluate(&[x]).unwrap(), expected);
    for bad in [
        "padding: 1",
        "ceil_mode: true",
        "divisor_override: 3",
        "stride: 0",
    ] {
        let invalid = yaml.replace("stride: [1,2]", bad);
        assert!(read_network_arrays(invalid.as_bytes(), &BTreeMap::new()).is_err());
    }
}
