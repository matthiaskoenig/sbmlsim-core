use sbmlsim_sciml::{Array, apply_layer, predict, read_arrays};
use std::collections::BTreeMap;
use std::fs;

#[test]
#[ignore = "set ML_MODEL_IMPORT to the pinned PEtab SciML ml_model_import directory"]
fn reference_predictions() {
    let root = std::path::PathBuf::from(std::env::var_os("ML_MODEL_IMPORT").unwrap());
    for id in 1..=54 {
        let dir = root.join(format!("{id:03}"));
        let yaml = fs::read(dir.join("net.yaml")).unwrap();
        let solution: BTreeMap<String, serde_norway::Value> =
            serde_norway::from_slice(&fs::read(dir.join("solutions.yaml")).unwrap()).unwrap();
        let dropout = solution.contains_key("dropout");
        for (i, file) in solution["net_output"]
            .as_sequence()
            .unwrap()
            .iter()
            .enumerate()
        {
            let load = |path: &serde_norway::Value| {
                let name = path.as_str().unwrap();
                read_arrays(&fs::read(dir.join(name)).unwrap())
                    .unwrap_or_else(|e| panic!("{id}/{name}: {e}"))
            };
            let samples = |path: &serde_norway::Value, prefix: &str| {
                load(path)
                    .into_iter()
                    .find(|(k, _)| k.starts_with(prefix))
                    .unwrap()
                    .1
            };
            let inputs: Vec<_> = solution
                .iter()
                .filter(|(k, _)| k.starts_with("net_input"))
                .map(|(_, files)| samples(&files[i], "inputs/"))
                .collect();
            let weights = solution
                .get("net_ps")
                .map(|files| load(&files[i]))
                .unwrap_or_default();
            let expected = samples(file, "outputs/");
            let outputs = predict(&yaml, &weights, &inputs, dropout)
                .unwrap_or_else(|e| panic!("{id} sample {i}: {e}"));
            assert_eq!(outputs.len(), 1);
            let actual = &outputs[0];
            assert_eq!(actual.shape, expected.shape, "{id} sample {i}");
            // The reference generator uses a wider tolerance for sampled AlphaDropout.
            let tol = if !dropout {
                1e-3
            } else if std::str::from_utf8(&yaml).unwrap().contains("AlphaDropout") {
                2e-2
            } else {
                1e-2
            };
            for (&a, &b) in actual.data.iter().zip(&expected.data) {
                assert!(
                    (a - b).abs() <= tol,
                    "{id} sample {i}: {a} differs from {b}"
                );
            }
        }
    }
}

fn array(shape: &[usize], data: &[f64]) -> Array {
    Array {
        shape: shape.to_vec(),
        data: data.to_vec(),
    }
}

#[test]
fn dropout_reference_mode_is_explicit() {
    let yaml = b"
nn_model_id: n
inputs: [{input_id: x}]
layers:
- {layer_id: drop, layer_type: AlphaDropout, args: {p: 0.5}}
forward:
- {name: x, op: placeholder, target: x, args: []}
- {name: y, op: call_module, target: drop, args: [x]}
- {name: output, op: output, target: output, args: [[y,x]]}
";
    let x = array(&[2], &[-1., 2.]);
    let run = |mode| predict(yaml, &BTreeMap::new(), std::slice::from_ref(&x), mode).unwrap();
    assert_eq!(run(false), [x.clone(), x.clone()]);
    let reference = run(true);
    assert_eq!(reference[1], x);
    let alpha = 1.7580993408473766f64;
    let gain = 0.5 / (0.5 + 0.25 * alpha.powi(2)).sqrt();
    assert!((reference[0].data[0] + gain).abs() < 1e-14);
}

#[test]
fn batch_statistics_and_running_statistics() {
    let input = array(&[2, 2], &[1., 2., 3., 6.]);
    let args = serde_json::json!({"eps":0.0,"num_features":2,"affine":false});
    let run = |params| apply_layer("BatchNorm1d", &args, &params, &input);
    let mut params = BTreeMap::new();
    assert_eq!(run(params.clone()).unwrap().data, [-1., -1., 1., 1.]);
    params.insert("running_mean".into(), array(&[2], &[0., 2.]));
    assert!(run(params.clone()).is_err());
    params.insert("running_var".into(), array(&[2], &[1., 4.]));
    assert_eq!(run(params).unwrap().data, [1., 0., 3., 2.]);
}

#[test]
fn log_softmax_is_stable_across_columns() {
    let input = array(&[2, 2], &[-1000., 2000., 1000., 2000.]);
    let args = serde_json::json!({"dim":-2});
    let output = apply_layer("log_softmax", &args, &BTreeMap::new(), &input).unwrap();
    let half = -std::f64::consts::LN_2;
    assert_eq!(output.data, [-2000., half, 0., half]);
    let args = serde_json::json!({"dim":2});
    assert!(apply_layer("log_softmax", &args, &BTreeMap::new(), &input).is_err());
}
