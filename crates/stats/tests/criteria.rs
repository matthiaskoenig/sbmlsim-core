//! The information criteria of a fit of a likelihood and the Akaike weights against values
//! computed by hand, and against the criteria petab-select gives its test cases.

use sbmlsim_stats::metrics::{aic, aicc, akaike_weights, bic};

#[test]
fn the_criteria_are_the_formulas_of_petab_select() {
    // nllh 10, k 3, n 20: AIC 2 * 3 + 20, AICc AIC + 2 * 3 * 4 / 16, BIC 3 ln 20 + 20
    assert_eq!(aic(10.0, 3), 26.0);
    assert_eq!(aicc(10.0, 3, 20), 27.5);
    assert_eq!(bic(10.0, 3, 20), 3.0 * 20f64.ln() + 20.0);
    assert!((bic(10.0, 3, 20) - 28.987_196_820_661_97).abs() < 1e-12);
    // the test cases 0001, 0003 and 0004 of petab-select: 6 measurements
    assert!((aic(-4.087_702_752_023_436, 1) - -6.175_405_504_046_871).abs() < 1e-12);
    assert!((bic(-4.087_702_752_022_770_4, 1, 6) - -6.383_646_034_817_486).abs() < 1e-12);
    assert!((aicc(-4.352_662_995_594_862, 2, 6) - -0.705_325_991_189_724_3).abs() < 1e-12);
}

#[test]
fn the_corrected_aic_has_no_correction_without_parameters_and_none_for_too_few_data() {
    assert_eq!(aicc(5.5, 0, 6), 11.0);
    assert_eq!(aicc(5.5, 0, 1), 11.0);
    assert_eq!(aicc(5.5, 5, 6), f64::INFINITY);
    assert_eq!(aicc(5.5, 4, 6), 8.0 + 11.0 + 40.0);
    assert!(bic(1.0, 1, 0).is_nan());
}

#[test]
fn the_akaike_weights_are_the_relative_likelihoods_normalized() {
    let weights = akaike_weights(&[10.0, 12.0, 10.0, f64::INFINITY, f64::NAN]);
    let e = (-1.0f64).exp();
    let total = 2.0 + e;
    assert!((weights[0] - 1.0 / total).abs() < 1e-15);
    assert!((weights[1] - e / total).abs() < 1e-15);
    assert_eq!(weights[0], weights[2]);
    assert_eq!(weights[3], 0.0);
    assert_eq!(weights[4], 0.0);
    assert!((weights.iter().sum::<f64>() - 1.0).abs() < 1e-15);
    assert_eq!(akaike_weights(&[f64::NAN]), [0.0]);
    assert_eq!(akaike_weights(&[]), Vec::<f64>::new());
}
