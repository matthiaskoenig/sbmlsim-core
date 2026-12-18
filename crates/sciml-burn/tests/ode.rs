use sbmlsim_burn::{Activation, Device, Error, Layer, Network};

fn linear() -> Network {
    Network::new(
        1,
        vec![Layer {
            output_size: 1,
            activation: Activation::Linear,
        }],
        Device::Cpu,
    )
    .unwrap()
}

#[test]
fn batched_exponential_decay() {
    let net = linear();
    let times = [0., 0.2, 0.8, 1.];
    let x = [1., -2., 3.];
    let y = net.integrate(&x, &times, &[-0.7, 0.], 16).unwrap();
    for (&t, row) in times.iter().zip(y.chunks_exact(x.len())) {
        for (start, got) in x.iter().zip(row) {
            assert!((got - start * (-0.7 * t).exp()).abs() < 1e-8);
        }
    }
}

#[test]
fn reverse_rk4_matches_every_central_difference() {
    check_rk4_gradients(Device::Cpu);
}

#[cfg(feature = "cuda")]
#[test]
#[ignore = "requires an NVIDIA GPU and CUDA runtime"]
fn cuda_rk4_gradients() {
    check_rk4_gradients(Device::Cuda(0));
}

fn check_rk4_gradients(device: Device) {
    let net = Network::new(
        2,
        vec![
            Layer {
                output_size: 3,
                activation: Activation::Tanh,
            },
            Layer {
                output_size: 2,
                activation: Activation::Linear,
            },
        ],
        device,
    )
    .unwrap();
    let times = [0., 0.1, 0.35];
    let x = [0.1, 0.4, -0.5, 0.2];
    let w: Vec<_> = (0..net.weight_count())
        .map(|i| (i as f64 - 7.) * 0.06)
        .collect();
    let target: Vec<_> = (0..12).map(|i| i as f64 * 0.04).collect();
    let answer = net.ode_loss_and_grad(&x, &times, &target, &w, 2).unwrap();
    let mut z = [x.as_slice(), &w].concat();
    let loss = |z: &[f64]| {
        let y = net
            .integrate(&z[..x.len()], &times, &z[x.len()..], 2)
            .unwrap();
        y.iter()
            .zip(&target)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            / target.len() as f64
    };
    assert!((answer.loss - loss(&z)).abs() < 1e-12);
    for (i, d) in answer.initial.iter().chain(&answer.weights).enumerate() {
        let h = 1e-5;
        let old = z[i];
        z[i] = old + h;
        let plus = loss(&z);
        z[i] = old - h;
        let fd = (plus - loss(&z)) / (2. * h);
        z[i] = old;
        assert!((d - fd).abs() < 1e-8, "{i}: {d} vs {fd}");
    }
}

#[test]
fn invalid_grid_and_targets_are_errors() {
    let n = linear();
    for grid in [&[0.][..], &[0., 0.], &[0., f64::NAN], &[1., 0.]] {
        assert!(matches!(
            n.integrate(&[0.], grid, &[1., 2.], 1),
            Err(Error::TimeGrid)
        ));
    }
    assert!(matches!(
        n.integrate(&[1.], &[0., 1.], &[1., 2.], 0),
        Err(Error::TimeGrid)
    ));
    assert!(matches!(
        n.ode_loss_and_grad(&[1.], &[0., 1.], &[], &[1., 2.], 1),
        Err(Error::Length { .. })
    ));
}
