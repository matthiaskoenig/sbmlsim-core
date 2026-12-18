use sbmlsim_sciml::{Array, read_arrays, write_arrays};
use std::collections::BTreeMap;

fn array(shape: &[usize], data: &[f64]) -> Array {
    Array {
        shape: shape.to_vec(),
        data: data.to_vec(),
    }
}

#[test]
fn nested_parameters_and_default_layout() {
    let mut arrays = BTreeMap::from([
        (
            "parameters/n/fc/weight".to_string(),
            array(&[2, 2], &[1., 2., 3., 4.]),
        ),
        ("parameters/n/fc/bias".to_string(), array(&[2], &[-1., 0.5])),
        (
            "inputs/image/cond1".to_string(),
            array(&[1, 2, 1], &[-2., 3.]),
        ),
        ("scalar".to_string(), array(&[], &[42.])),
    ]);
    let bytes = write_arrays(&arrays).unwrap();
    arrays.insert("metadata/pytorch_format".into(), array(&[], &[1.]));
    assert_eq!(read_arrays(&bytes).unwrap(), arrays);
    arrays.insert("metadata/pytorch_format".into(), array(&[], &[0.]));
    assert_eq!(
        read_arrays(&write_arrays(&arrays).unwrap()).unwrap(),
        arrays
    );
}

#[test]
fn cannot_silently_overwrite_unrepresentable_arrays() {
    for name in [
        "",
        "a/",
        "/x",
        "a//b",
        "a/./b",
        "..",
        "x\0y",
        "metadata",
        "metadata/pytorch_format/x",
    ] {
        assert!(
            write_arrays(&[(name.into(), array(&[], &[0.]))].into()).is_err(),
            "{name:?}"
        );
    }
    assert!(
        write_arrays(
            &[
                ("a".into(), array(&[], &[0.])),
                ("a/b".into(), array(&[], &[1.]))
            ]
            .into()
        )
        .is_err()
    );
    assert!(write_arrays(&[("a".into(), array(&[2], &[1.]))].into()).is_err());
    assert!(write_arrays(&[("metadata/pytorch_format".into(), array(&[], &[2.]))].into()).is_err());
}

#[test]
fn rejects_truncated_images() {
    let bytes = write_arrays(&BTreeMap::new()).unwrap();
    for end in [0, 8, bytes.len() / 2, bytes.len() - 1] {
        assert!(
            read_arrays(&bytes[..end]).is_err(),
            "accepted truncated file of {end} bytes"
        );
    }
}
