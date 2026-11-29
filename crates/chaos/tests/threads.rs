//! A fit large enough that the threads split every part of it, the rows of the design matrix,
//! the columns of every reflector of the decomposition and the elements, gives the bits of one
//! thread on eight. The fits of the fixture of sbmlsim are too small for the reflectors and the
//! rows to be split.

#![cfg(not(target_family = "wasm"))]

use sbmlsim_chaos::{FitOptions, Shape, expansion, fit};

/// The points of a fixed sequence of a linear congruential generator in `[0, 1)`, row major.
fn points(n: usize, d: usize) -> Vec<f64> {
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    (0..n * d)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            #[allow(clippy::cast_precision_loss)]
            let unit = (state >> 11) as f64 / (1u64 << 53) as f64;
            unit
        })
        .collect()
}

#[test]
fn a_fit_split_over_its_rows_reflectors_and_elements_is_the_fit_of_one_thread() {
    let (n, d, degree, elements) = (2048, 4, 6u32, 3);
    // a basis of more than 200 terms, so a reflector is applied to more columns than one
    // thread takes
    let terms = expansion(d, degree, 1.0, None).expect("a basis").len();
    assert!(terms >= 200, "{terms} terms");
    let u = points(n, d);
    let values: Vec<f64> = u
        .chunks(d)
        .flat_map(|x| {
            [
                x[0] + 2.0 * x[1] * x[2] - x[3].powi(3),
                (3.0 * x[0]).sin() * x[1] + x[2] * x[3],
                (x[0] + x[1] + x[2] + x[3]).exp() / 10.0,
            ]
        })
        .collect();
    let shape = Shape {
        points: n,
        inputs: d,
        rows: n,
        elements,
    };
    let options = |threads| FitOptions {
        degree: i64::from(degree),
        threads,
        ..FitOptions::default()
    };
    let one = fit(&u, &values, shape, &options(1)).expect("a fit");
    assert_eq!(one.coefficients.len(), terms * elements);
    let many = fit(&u, &values, shape, &options(8)).expect("a fit");
    assert_eq!(many, one);
    let bits = |x: &[f64]| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&many.coefficients), bits(&one.coefficients));
    assert_eq!(bits(&many.loo), bits(&one.loo));
}
