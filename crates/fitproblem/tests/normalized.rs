//! The normalized residuals of data of a negative mean, e.g. the change of a quantity from its
//! baseline, which falls from zero.
//!
//! sbmlsim divides the residual of a measurement by the mean of the data of its mapping,
//! `(f - y) / mean * sqrt(w)`, whose square the sign of the mean does not change, and gives a
//! point of the weight zero (the error weighting of a measurement of zero, `|y / sd|`) the
//! residual zero. The curve of such a mapping has the standard deviations of the magnitude of
//! the mean, `|mean| / sqrt(w)`, and the infinite one of a point of the weight zero, and is
//! negated, so its residuals, the rows of its jacobian and the `IWRES` of its metrics are
//! sbmlsim's by sign and value.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fit::JacobianChoice;
use sbmlsim_fitproblem::analyses::{Analyses, ParameterSet, fit_metrics};
use sbmlsim_fitproblem::build;
use sbmlsim_fitproblem::document::{FitProblem, Residual};
use sbmlsim_fitproblem::native::Engines;
use sbmlsim_scan::Ordered;
use support::Case;
use support::engine::{loaded, point_of, problem, residuals};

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
    assert!(built.cost.request.curves[0].negated);
    assert!(!reference.cost.request.curves[0].negated);
    let noise = built.cost.request.curves[0].noise.clone().unwrap();
    let y = &negative.mappings[0].data.y;
    let mean = y.iter().sum::<f64>() / y.len() as f64;
    let w = &negative.mappings[0].weights;
    for x in [[0.2], [0.4]] {
        let point = point_of(&negative, &x);
        let got = residuals(&built.cost, &point).unwrap();
        // the predictions, out of the residuals of the data of the other sign
        let other = residuals(&reference.cost, &point).unwrap();
        // a point which carries no information has the residual `0.0`, never `-0.0`
        assert_eq!(got[0].to_bits(), 0.0f64.to_bits());
        for (i, (r, o)) in got.iter().zip(&other).enumerate().skip(1) {
            let f = -y[i] + o * noise[i];
            // sbmlsim's residual, with the sign of the mean
            let want = (f - y[i]) / mean * (w.curve * w.points[i]).sqrt();
            assert!(
                (r - want).abs() <= 1e-12 * want.abs(),
                "row {i}: {r} != {want}"
            );
        }
        // the rows of the jacobian follow the sign of the residuals: the predictions are the
        // same, the residuals of the other sign negated
        let jacobian = problem(&built.cost, JacobianChoice::Auto)
            .unwrap()
            .jacobian(&point)
            .unwrap();
        let mirrored = problem(&reference.cost, JacobianChoice::Auto)
            .unwrap()
            .jacobian(&point)
            .unwrap();
        for (i, (d, m)) in jacobian.iter().zip(&mirrored).enumerate() {
            // the differences of residuals of other data round otherwise
            assert!((d + m).abs() <= 1e-6 * m.abs(), "row {i}: {d} != -{m}");
        }
        assert!(jacobian[1..].iter().all(|d| *d != 0.0), "{jacobian:?}");
    }
}

#[test]
fn the_iwres_of_a_negative_mean_are_the_ones_of_sbmlsim() {
    let case = Case::read("toy_decay");
    let negative = normalized(&case, -1.0);
    let built = build(&negative, &case.models()).unwrap_or_else(|e| panic!("{}", e.message));
    let analyses = Analyses::new(&negative, &built).unwrap();
    let mut engines = Engines::new(
        &analyses,
        loaded(&built.cost),
        built.evaluation.as_ref().ok().map(loaded),
        Some(1),
        None,
    );
    let set = ParameterSet {
        sid: "k".to_string(),
        values: Ordered(vec![("k".to_string(), 0.2)]),
    };
    let metrics = match fit_metrics(&analyses, &mut engines, &set) {
        Ok(metrics) => metrics,
        Err(_) => panic!("the metrics of the set"),
    };
    let table = &metrics.datapoints;
    let column = |name: &str| table.columns.iter().position(|c| c == name).unwrap();
    let (iwres, ipred) = (column("IWRES"), column("IPRED"));
    let y = &negative.mappings[0].data.y;
    let mean = y.iter().sum::<f64>() / y.len() as f64;
    let w = &negative.mappings[0].weights;
    for (i, row) in table.rows.iter().enumerate() {
        let got = row[iwres].as_f64().unwrap();
        if i == 0 {
            assert_eq!(got.to_bits(), 0.0f64.to_bits(), "{got}");
            continue;
        }
        // sbmlsim's `-residuals_weighted`, `(y - f) / mean * sqrt(w)`
        let f = row[ipred].as_f64().unwrap();
        let want = (y[i] - f) / mean * (w.curve * w.points[i]).sqrt();
        assert!(
            (got - want).abs() <= 1e-12 * want.abs(),
            "row {i}: {got} != {want}"
        );
    }
}
