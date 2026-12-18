use sbmlsim_burn::{Activation::*, Device, Error, Layer, Network};

#[test]
fn batched_linear_layout_and_cache_refresh() {
    let net = Network::new(
        2,
        vec![Layer {
            output_size: 2,
            activation: Linear,
        }],
        Device::Cpu,
    )
    .unwrap();
    let x = [1., 2., 3., 4.];
    let mut w = [1., 2., 3., 4., 5., 6.];
    assert_eq!(net.forward(&x, &w).unwrap(), [10., 17., 16., 31.]);
    let v = net.vjp(&x, &w, &[1., 2., 3., 4.]).unwrap();
    assert_eq!(v.outputs, [10., 17., 16., 31.]);
    assert_eq!(v.inputs, [7., 10., 15., 22.]);
    assert_eq!(v.weights, [10., 14., 14., 20., 4., 6.]);
    w[4] += 1e-10;
    assert_eq!(net.forward(&x, &w).unwrap()[0], 10. + 1e-10);
}

#[test]
fn nonlinear_vjp_matches_central_differences() {
    for activation in [Tanh, Relu, Sigmoid] {
        let net = Network::new(
            2,
            vec![
                Layer {
                    output_size: 3,
                    activation,
                },
                Layer {
                    output_size: 1,
                    activation: Linear,
                },
            ],
            Device::Cpu,
        )
        .unwrap();
        let x = [1., -2., 0.5, 0.2];
        let w = [
            0.2, 0.3, -0.5, 0.4, 0.1, 0.9, 0.1, 0.6, -0.3, 1.3, -0.4, 0.8, 0.2,
        ];
        assert_eq!(w.len(), net.weight_count());
        let seed = [0.4, -0.3];
        let v = net.vjp(&x, &w, &seed).unwrap();
        let mut values = [x.as_slice(), w.as_slice()].concat();
        let loss = |z: &[f64]| {
            let y = net.forward(&z[..x.len()], &z[x.len()..]).unwrap();
            y[0] * seed[0] + y[1] * seed[1]
        };
        let h = 1e-5;
        for (i, grad) in v.inputs.into_iter().chain(v.weights).enumerate() {
            let old = values[i];
            values[i] = old + h;
            let plus = loss(&values);
            values[i] = old - h;
            let fd = (plus - loss(&values)) / (2. * h);
            values[i] = old;
            assert!(
                (grad - fd).abs() < 1e-8,
                "{activation:?} {i}: {grad} vs {fd}"
            );
        }
    }
}

#[test]
fn rejects_bad_shapes_before_dispatch() {
    assert!(matches!(
        Network::new(1, vec![], Device::Cpu),
        Err(Error::Dimensions)
    ));
    let net = Network::new(
        2,
        vec![Layer {
            output_size: 1,
            activation: Linear,
        }],
        Device::Cpu,
    )
    .unwrap();
    assert!(matches!(net.forward(&[1.], &[1.; 3]), Err(Error::Batch(2))));
    assert!(matches!(
        net.forward(&[1.; 2], &[1.; 2]),
        Err(Error::Length { .. })
    ));
    assert!(matches!(
        net.vjp(&[1.; 2], &[1.; 3], &[]),
        Err(Error::Length { .. })
    ));
}
