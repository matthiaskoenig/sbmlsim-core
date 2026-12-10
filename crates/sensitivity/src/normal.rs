//! The quantile of the standard normal distribution, which scales an interval.

/// The quantile of the standard normal distribution at `p`, the algorithm AS 241 (PPND16) of
/// Wichura 1988, accurate to about 1e-16: `z(conf_level)` of an interval is
/// `normal_quantile(0.5 + conf_level / 2)`, as `scipy.stats.norm.ppf` gives it to SALib.
///
/// Not a number outside of `(0, 1)` and for not a number. The algorithm is the one of
/// `sbmlsim_mathlib`, which the draws of distrib of a model compute with.
///
/// Wichura, M. J. (1988). Algorithm AS 241: The percentage points of the normal distribution.
/// Journal of the Royal Statistical Society, Series C 37(3):477-484.
#[must_use]
pub fn normal_quantile(p: f64) -> f64 {
    if !(p > 0.0 && p < 1.0) {
        return f64::NAN;
    }
    sbmlsim_mathlib::f::math_normal_ppf(p)
}

#[cfg(test)]
mod tests {
    use super::normal_quantile;

    #[test]
    fn the_quantiles_of_the_intervals_are_those_of_scipy() {
        // scipy.stats.norm.ppf
        for (p, expected) in [
            (0.975, 1.959_963_984_540_054),
            (0.95, 1.644_853_626_951_472_2),
            (0.995, 2.575_829_303_548_900_4),
            (0.75, 0.674_489_750_196_081_7),
            (0.5, 0.0),
            (0.025, -1.959_963_984_540_054_5),
            (1e-12, -7.034_483_825_301_131),
        ] {
            let found = normal_quantile(p);
            assert!(
                (found - expected).abs() <= 4.0 * f64::EPSILON * expected.abs().max(1.0),
                "{p}: {found} != {expected}"
            );
        }
        assert!(normal_quantile(0.0).is_nan());
        assert!(normal_quantile(1.0).is_nan());
        assert!(normal_quantile(f64::NAN).is_nan());
    }
}
