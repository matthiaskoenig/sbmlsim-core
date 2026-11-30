//! The normalized residuals of data of a negative mean, e.g. the change of a quantity from its
//! baseline, which falls from zero.
//!
//! sbmlsim divides the residual of a measurement by the mean of the data of its mapping,
//! `(f - y) / mean * sqrt(w)`, whose square the sign of the mean does not change, and gives a
//! point of the weight zero (the error weighting of a measurement of zero, `|y / sd|`) the
//! residual zero. The curve of such a mapping has the standard deviations of the magnitude of
//! the mean, `|mean| / sqrt(w)`, and the infinite one of a point of the weight zero.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::build;
use sbmlsim_fitproblem::document::{FitProblem, Residual};
use support::Case;
use support::engine::{point_of, residuals};

/// The document of the decay of the toy case with normalized residuals, its data multiplied by
/// `sign` and the first point of the weight zero.
fn normalized(case: &Case, sign: f64) -> FitProblem {
    let mut document = case.document();
    document.settings.residual = Residual::Normalized;
    let mapping = &mut document.mappings[0];
    for y in &mut mapping.data.y {
        *y *= sign;
    }
    mapping.weights.points[0] = 0.0;
    document
}

#[test]
fn the_noise_of_a_negative_mean_is_the_one_of_its_magnitude() {
    let case = Case::read("toy_decay");
    let positive = normalized(&case, 1.0);
    let negative = normalized(&case, -1.0);
    let of = |document: &FitProblem| {
        let built = build(document, &case.models()).unwrap_or_else(|e| panic!("{}", e.message));
        built.cost.request.curves[0].noise.clone().expect("a noise")
    };
    let noise = of(&negative);
    assert_eq!(noise, of(&positive));
    assert_eq!(noise[0], f64::INFINITY);
    assert!(noise[1..].iter().all(|sd| sd.is_finite() && *sd > 0.0));
}

#[test]
fn the_residuals_of_a_negative_mean_are_the_ones_of_sbmlsim() {
    let case = Case::read("toy_decay");
    let positive = normalized(&case, 1.0);
    let negative = normalized(&case, -1.0);
    let built = build(&negative, &case.models()).unwrap_or_else(|e| panic!("{}", e.message));
    let reference = build(&positive, &case.models()).unwrap_or_else(|e| panic!("{}", e.message));
    let noise = built.cost.request.curves[0].noise.clone().unwrap();
    let y = &negative.mappings[0].data.y;
    let mean = y.iter().sum::<f64>() / y.len() as f64;
    let w = &negative.mappings[0].weights;
    for x in [[0.2], [0.4]] {
        let point = point_of(&negative, &x);
        let got = residuals(&built.cost, &point).unwrap();
        // the predictions, out of the residuals of the data of the other sign
        let other = residuals(&reference.cost, &point).unwrap();
        for (i, (r, o)) in got.iter().zip(&other).enumerate() {
            if i == 0 {
                assert_eq!(*r, 0.0);
                continue;
            }
            let f = -y[i] + o * noise[i];
            let want = (f - y[i]) / mean * (w.curve * w.points[i]).sqrt();
            assert!(
                (r.abs() - want.abs()).abs() <= 1e-12 * want.abs(),
                "row {i}: {r} != {want}"
            );
        }
    }
}
