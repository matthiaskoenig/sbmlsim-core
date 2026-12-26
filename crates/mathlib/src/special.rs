//! The special functions of the distributions: the logarithm of the beta function, the
//! regularized incomplete beta and gamma functions, the error function, the gamma function
//! and the distribution functions and quantiles of the normal, the Student t, the
//! chi-squared and the binomial distribution, as scipy gives them.
//!
//! A function of a probability or a parameter outside of its domain, or of not a number, is not
//! a number, as in scipy. The tests hold every function to scipy and mpmath
//! (`crates/stats/oracles/special.json`): the normal distribution to 1e-13 relative, the logarithm of the
//! beta function to 1e-12, the incomplete beta function and the t and binomial distributions
//! to 1e-10, the binomial quantile exactly; the error function to 1e-15, the gamma function
//! and the chi-squared quantile to 1e-13, and the incomplete gamma function and the
//! chi-squared distribution function to 1e-13 times their condition `max(1, min(|x - a|,
//! (x - a)² / a))` (of mpmath at 40 digits, where scipy's `gammainc` is off by 1e-8 at 8 standard deviations
//! below the mean of `a` 1e6). The edges are scipy's, to the bit.
//!
//! The range of these digits: the continued fraction of the incomplete beta function loses
//! about `a * eps` relative when both of its parameters are large, so the incomplete beta
//! function keeps them for both parameters below about 1e6 (a large one with a small one,
//! below 40, takes an expansion without the loss) and the binomial distribution for up to
//! about 1e6 draws (6.7e-11 relative at 1e6, 2.3e-10 at 1e7). The t distribution keeps them
//! for every number of degrees of freedom. Where the loss would exceed about 1e-6, both
//! parameters above [`CF_MAX`], and where a continued fraction does not converge in
//! [`MAX_STEPS`] steps, a function gives not a number instead of a wrong value.
//!
//! References:
//!
//! - Press, W. H., Teukolsky, S. A., Vetterling, W. T., Flannery, B. P. (2007). Numerical
//!   Recipes, 3rd edition, sections 6.2 (the incomplete gamma function) and 6.4 (the
//!   incomplete beta function, its continued fraction by the method of Lentz).
//! - DiDonato, A. R., Morris, A. H. (1992). Algorithm 708: Significant digit computation of the
//!   incomplete beta function ratios. ACM Transactions on Mathematical Software 18(3):360-373,
//!   the expansion BGRAT for a large first parameter and a second one up to one, and the
//!   recurrence `bup`, which takes it to a second parameter above one.
//! - Temme, N. M. (1979). The asymptotic expansion of the incomplete gamma functions. SIAM
//!   Journal on Mathematical Analysis 10(4):757-766, and DLMF 8.12, the uniform expansion of a
//!   large parameter.
//! - Chen, J., Rubin, H. (1986). Bounds for the difference between median and mean of gamma
//!   and Poisson distributions. Statistics & Probability Letters 4(6):281-283.
//! - Wichura, M. J. (1988). Algorithm AS 241: The percentage points of the normal distribution.
//!   Journal of the Royal Statistical Society, Series C 37(3):477-484.

/// The logarithm of the square root of two pi, the constant of the formula of Stirling.
const LN_SQRT_2PI: f64 = 0.918_938_533_204_672_8;

/// The most degrees of freedom of a t distribution which is not the normal distribution: above,
/// the two differ by less than a rounding (by about `x^4 / (4 df)` relative).
const T_NORMAL_DF: f64 = 1e20;

/// The relative difference below which a value of the binomial distribution function reaches
/// a probability, a few roundings.
const BINOM_TIE: f64 = 8.0 * f64::EPSILON;

/// The smallest first parameter `a` of the incomplete beta function `I_x(a, b)` which takes the
/// expansion BGRAT, with a second parameter below [`BGRAT_B_MAX`] and an `x` above
/// [`BGRAT_X_MIN`]: there the continued fraction, a function of `x`, loses the digits of
/// `1 - x` by a factor of about `a`, while the expansion is a function of `ln x = log1p(-y)`.
const BGRAT_A_MIN: f64 = 100.0;

/// The second parameter below which the expansion BGRAT, of a second parameter up to one, takes
/// a larger one through the recurrence `I_x(a, b + 1) = I_x(a, b) + x^a y^b / (b B(a, b))` of
/// positive terms (`bup` of DiDonato and Morris, who take it below 40 as well).
const BGRAT_B_MAX: f64 = 40.0;

/// The smallest `x` of the expansion BGRAT, which converges for an `ln x` small against `a`;
/// DiDonato and Morris take it above 0.7 as well.
const BGRAT_X_MIN: f64 = 0.7;

/// The most steps of a continued fraction or a series, far more than they take to a rounding
/// (the continued fraction of the incomplete beta function takes a few dozen below its mean,
/// about the square root of its parameters at its mean); a function which does not converge
/// in them is not a number.
pub const MAX_STEPS: usize = 1_000_000;

/// The largest smaller parameter of the continued fraction of the incomplete beta function:
/// above, it loses more than about 1e-6 relative (`a * eps`; 2e-8 at 1e9, above one at 1e16),
/// and the function is not a number.
pub const CF_MAX: f64 = 1e10;

/// The logarithm of the gamma function, of libm.
fn ln_gamma(x: f64) -> f64 {
    libm::lgamma_r(x).0
}

/// The remainder of the formula of Stirling, `ln Γ(x) - ((x - 1/2) ln x - x + ln √(2π))`, for
/// `x >= 10` by its asymptotic series, the coefficients `B_2k / (2k (2k - 1))`: the first term
/// left out is 2e-18 at 10.
fn stirling_remainder(x: f64) -> f64 {
    let r = 1.0 / x;
    let r2 = r * r;
    r * (1.0 / 12.0
        + r2 * (-1.0 / 360.0
            + r2 * (1.0 / 1260.0
                + r2 * (-1.0 / 1680.0
                    + r2 * (1.0 / 1188.0
                        + r2 * (-691.0 / 360_360.0
                            + r2 * (1.0 / 156.0 + r2 * (-3617.0 / 122_400.0))))))))
}

/// The logarithm of the beta function `B(a, b) = Γ(a) Γ(b) / Γ(a + b)` of positive `a` and
/// `b`, `scipy.special.betaln`.
///
/// A parameter of at least ten takes the formula of Stirling with its remainder, so the
/// logarithms of the gamma function, which grow as `x ln x`, do not cancel (the scheme of
/// `lbeta` of R): the result is accurate to a few roundings of itself, also for a large and a
/// small parameter, where betaln of scipy loses digits (1.5e-10 relative at 0.5 and 1e6).
/// Not a number for a parameter which is not positive, where scipy continues the function.
#[must_use]
pub fn ln_beta(a: f64, b: f64) -> f64 {
    if !(a > 0.0 && b > 0.0) {
        return f64::NAN;
    }
    let (p, q) = if a < b { (a, b) } else { (b, a) };
    if q.is_infinite() {
        return f64::NEG_INFINITY;
    }
    let ratio = p / (p + q);
    if p >= 10.0 {
        let correction = stirling_remainder(p) + stirling_remainder(q) - stirling_remainder(p + q);
        -0.5 * libm::log(q)
            + LN_SQRT_2PI
            + correction
            + (p - 0.5) * libm::log(ratio)
            + q * libm::log1p(-ratio)
    } else if q >= 10.0 {
        let correction = stirling_remainder(q) - stirling_remainder(p + q);
        ln_gamma(p) + correction + p - p * libm::log(p + q) + (q - 0.5) * libm::log1p(-ratio)
    } else {
        ln_gamma(p) + ln_gamma(q) - ln_gamma(p + q)
    }
}

/// The regularized incomplete beta function `I_x(a, b)` of positive `a` and `b` and `x` in
/// `[0, 1]`, `scipy.special.betainc`.
///
/// The continued fraction of the function by the method of Lentz, of `I_x(a, b)` below the
/// mean `(a + 1) / (a + b + 2)` and of `1 - I_(1-x)(b, a)` above it. Close to one, a large
/// first parameter with a small second one takes the expansion BGRAT of DiDonato and Morris
/// instead, whose digits do not depend on those of `x` but of `1 - x`.
///
/// Accurate to 1e-10 relative for both parameters below about 1e6, where the continued
/// fraction loses about `a * eps`; between 1e6 and [`CF_MAX`] (a large `a` with a `b` above
/// 40, outside the expansion BGRAT) it loses that silently, which only `binom_ppf` of the
/// intervals of more than 1e6 draws reaches, where it can move a rank at a near tie only; not
/// a number for both above [`CF_MAX`] and where it does
/// not converge in [`MAX_STEPS`] steps. As scipy, an infinite parameter is the limit: zero
/// below `x = 1` for an infinite `a`, one above `x = 0` for an infinite `b`, not a number for
/// both.
#[must_use]
pub fn beta_inc(a: f64, b: f64, x: f64) -> f64 {
    if !(a > 0.0 && b > 0.0 && (0.0..=1.0).contains(&x)) {
        return f64::NAN;
    }
    if a.is_infinite() && b.is_infinite() {
        return f64::NAN;
    }
    if a.is_infinite() {
        return if x == 1.0 { 1.0 } else { 0.0 };
    }
    if b.is_infinite() {
        return if x == 0.0 { 0.0 } else { 1.0 };
    }
    beta_inc_xy(a, b, x, 1.0 - x)
}

/// `I_x(a, b)` of `x` and `y = 1 - x`, both given, so a caller which knows the smaller one
/// exactly (the probability of a binomial distribution, the ratio of a t distribution) keeps
/// its digits.
fn beta_inc_xy(a: f64, b: f64, x: f64, y: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if y <= 0.0 {
        return 1.0;
    }
    if a == 1.0 && b == 1.0 {
        return x;
    }
    // the closed forms of a parameter one: I_x(a, 1) = x^a and I_x(1, b) = 1 - y^b
    if b == 1.0 {
        return libm::exp(a * ln_of(x, y));
    }
    if a == 1.0 {
        return -libm::expm1(b * ln_of(y, x));
    }
    // above the switch of a large a and a second parameter below one the expansion BGRAT as
    // well: the mass of the distribution is that close to one that I_x is small there, which
    // 1 - I_(1-x)(b, a) loses (to 2e-8 relative of I_0.9999(1000, 1e-8))
    let bgrat = a >= BGRAT_A_MIN && b < 1.0 && x > BGRAT_X_MIN;
    if x > (a + 1.0) / (a + b + 2.0) && !bgrat {
        1.0 - beta_inc_below_mean(b, a, y, x)
    } else {
        beta_inc_below_mean(a, b, x, y)
    }
}

/// The logarithm of `x` of `x` and `y = 1 - x`, through `log1p(-y)` for an `x` close to one.
fn ln_of(x: f64, y: f64) -> f64 {
    if x > 0.5 {
        libm::log1p(-y)
    } else {
        libm::log(x)
    }
}

/// `I_x(a, b)` of an `x` at most the mean `(a + 1) / (a + b + 2)`.
fn beta_inc_below_mean(a: f64, b: f64, x: f64, y: f64) -> f64 {
    if a >= BGRAT_A_MIN && b < BGRAT_B_MAX && x > BGRAT_X_MIN {
        return bgrat_up(a, b, x, y);
    }
    if a.min(b) > CF_MAX {
        return f64::NAN;
    }
    let front = libm::exp(a * ln_of(x, y) + b * ln_of(y, x) - ln_beta(a, b)) / a;
    front * beta_continued_fraction(a, b, x, MAX_STEPS)
}

/// `I_x(a, b)` of a large `a` and an `x` close to one: the expansion BGRAT of `I_x(a, b0)` of
/// `b0` in `(0, 1]`, `b` less a whole number `n`, and the `n` terms of the recurrence
/// `I_x(a, j + 1) = I_x(a, j) + x^a y^j / (j B(a, j))` from `b0` to `b`, all of them positive.
fn bgrat_up(a: f64, b: f64, x: f64, y: f64) -> f64 {
    let n = libm::ceil(b) - 1.0;
    let b0 = b - n;
    let mut sum = bgrat(a, b0, x, y);
    if n > 0.0 {
        let ln_x = ln_of(x, y);
        let ln_y = ln_of(y, x);
        // x^a y^j / (j B(a, j)) of j = b0, and of j + 1 its multiple y (a + j) / (j + 1)
        let mut term = libm::exp(a * ln_x + b0 * ln_y - libm::log(b0) - ln_beta(a, b0));
        let mut j = b0;
        for _ in 0..n as usize {
            sum += term;
            term *= y * (a + j) / (j + 1.0);
            j += 1.0;
        }
    }
    sum
}

/// The continued fraction of `I_x(a, b) a B(a, b) / (x^a y^b)`, by the modified method of
/// Lentz (Numerical Recipes, `betacf`), to a rounding; not a number if it does not converge in
/// `max_steps` steps.
fn beta_continued_fraction(a: f64, b: f64, x: f64, max_steps: usize) -> f64 {
    const TINY: f64 = 1e-300;
    let guard = |value: f64| if value.abs() < TINY { TINY } else { value };
    let (sum, a_plus_one, a_minus_one) = (a + b, a + 1.0, a - 1.0);
    let mut c = 1.0;
    let mut d = 1.0 / guard(1.0 - sum * x / a_plus_one);
    let mut h = d;
    for step in 1..=max_steps {
        let m = step as f64;
        let m2 = 2.0 * m;
        // the even step
        let coefficient = m * (b - m) * x / ((a_minus_one + m2) * (a + m2));
        d = 1.0 / guard(1.0 + coefficient * d);
        c = guard(1.0 + coefficient / c);
        h *= d * c;
        // the odd step
        let coefficient = -(a + m) * (sum + m) * x / ((a + m2) * (a_plus_one + m2));
        d = 1.0 / guard(1.0 + coefficient * d);
        c = guard(1.0 + coefficient / c);
        let delta = d * c;
        h *= delta;
        if (delta - 1.0).abs() <= f64::EPSILON {
            return h;
        }
    }
    f64::NAN
}

/// `I_x(a, b)` of a large `a` and a `b` up to one by the asymptotic expansion BGRAT of
/// DiDonato and Morris (1992, equations 9 to 9.6), in the arrangement of
/// `beta_small_b_large_a_series` of Boost: with `T = a + (b - 1) / 2` and `u = -T ln x`,
/// `I_x(a, b) = Γ(a + b) / (Γ(a) T^b) Σ p_n J_n`, whose first term is the regularized upper
/// incomplete gamma function `Q(b, u)`.
fn bgrat(a: f64, b: f64, x: f64, y: f64) -> f64 {
    const TERMS: usize = 30;
    let b_minus_one = b - 1.0;
    let t = a + b_minus_one / 2.0;
    let ln_x = if y < 0.35 {
        libm::log1p(-y)
    } else {
        libm::log(x)
    };
    let u = -t * ln_x;
    let ln_gamma_b = ln_gamma(b);
    // the factor of the terms past the first, u^b e^-u / Γ(b)
    let h = libm::exp(b * libm::log(u) - u - ln_gamma_b);
    // Γ(a + b) / (Γ(a) T^b), through the beta function, whose formula of Stirling keeps it
    // accurate for a large a
    let ratio = libm::exp(ln_gamma_b - ln_beta(a, b) - b * libm::log(t));

    // (2m + 1)! of m = 0..TERMS
    let mut factorials = [1.0; TERMS + 1];
    for m in 1..=TERMS {
        factorials[m] = factorials[m - 1] * (2 * m) as f64 * (2 * m + 1) as f64;
    }
    let mut p = [0.0; TERMS];
    p[0] = 1.0;
    // J_n times h, from J_0 h = Q(b, u)
    let mut j = gamma_q(b, u);
    let mut sum = j;
    let ln_x_half_squared = (ln_x / 2.0) * (ln_x / 2.0);
    let mut ln_x_power = 1.0;
    let mut b2n = b;
    let t4 = 4.0 * t * t;
    for n in 1..TERMS {
        let mut pn = 0.0;
        for m in 1..n {
            pn += (m as f64 * b - n as f64) * p[n - m] / factorials[m];
        }
        p[n] = pn / n as f64 + b_minus_one / factorials[n];
        j = (b2n * (b2n + 1.0) * j + h * (u + b2n + 1.0) * ln_x_power) / t4;
        ln_x_power *= ln_x_half_squared;
        b2n += 2.0;
        let term = p[n] * j;
        sum += term;
        if term.abs() <= f64::EPSILON * sum.abs() {
            break;
        }
    }
    ratio * sum
}

/// The smallest parameter `a` of the incomplete gamma function which takes the uniform
/// asymptotic expansion of Temme with its first two terms: the first one left out is below
/// about `1e-3 / a^2` of the remainder, and the series and the continued fraction take about
/// `8.5 sqrt(a)` steps at the mean, 8500 at 1e6.
const TEMME_A_MIN: f64 = 1e6;

/// The coefficients of the Taylor series of `c0(η)` of the expansion of Temme, of `η^0` to
/// `η^23`, written exactly from their rational values (the first ones `-1/3`, `1/12`, `-2/135`,
/// `1/864`, as DiDonato and Morris give them).
const TEMME_C0: [f64; 24] = [
    -3.333_333_333_333_333e-1,
    8.333_333_333_333_333e-2,
    -1.481_481_481_481_481_5e-2,
    1.157_407_407_407_407_3e-3,
    3.527_336_860_670_194e-4,
    -1.787_551_440_329_218e-4,
    3.919_263_178_522_438e-5,
    -2.185_448_510_679_992e-6,
    -1.854_062_210_715_16e-6,
    8.296_711_340_953_087e-7,
    -1.766_595_273_682_607_8e-7,
    6.707_853_543_401_498e-9,
    1.026_180_978_424_030_9e-8,
    -4.382_036_018_453_353e-9,
    9.147_699_582_236_79e-10,
    -2.551_419_399_494_624_8e-11,
    -5.830_772_132_550_426e-11,
    2.436_194_802_066_741_5e-11,
    -5.027_669_280_114_175_5e-12,
    1.100_439_203_195_613_5e-13,
    3.371_763_262_400_985e-13,
    -1.392_388_722_418_162e-13,
    2.853_489_380_704_744_5e-14,
    -5.139_111_834_242_572e-16,
];

/// The coefficients of the Taylor series of `c1(η)`, of `η^0` to `η^19` (the first ones
/// `-1/540`, `-1/288`, `1/378`, `-77/77760`).
const TEMME_C1: [f64; 20] = [
    -1.851_851_851_851_852e-3,
    -3.472_222_222_222_222e-3,
    2.645_502_645_502_645_4e-3,
    -9.902_263_374_485_596e-4,
    2.057_613_168_724_279_8e-4,
    -4.018_775_720_164_609e-7,
    -1.809_855_033_448_997_7e-5,
    7.649_160_916_081_11e-6,
    -1.612_090_089_456_344_6e-6,
    4.647_127_802_807_434e-9,
    1.378_633_446_915_721e-7,
    -5.752_545_603_517_705e-8,
    1.195_162_859_977_814_8e-8,
    -1.754_324_171_974_764_7e-11,
    -1.009_154_371_060_041_3e-9,
    4.162_792_991_842_583e-10,
    -8.563_907_026_492_98e-11,
    6.067_215_101_604_758e-14,
    7.162_498_964_811_485_6e-12,
    -2.933_186_643_771_437e-12,
];

/// The coefficients `(-1)^k ζ(k) / k` of `k = 2..55` of the Taylor series of `ln Γ(1 + a)`,
/// `-γ a + Σ (-1)^k ζ(k) / k a^k`, which converges for `|a| < 1` (Abramowitz and Stegun
/// 6.1.33), to a rounding for `|a| <= 1/2` in these terms.
const LN_GAMMA_1P: [f64; 54] = [
    0.8224670334241132,
    -0.40068563438653143,
    0.27058080842778454,
    -0.20738555102867398,
    0.1695571769974082,
    -0.1440498967688461,
    0.12550966952474304,
    -0.11133426586956469,
    0.1000994575127818,
    -0.09095401714582904,
    0.083353840546109,
    -0.0769325164113522,
    0.07143294629536133,
    -0.06666870588242046,
    0.06250095514121304,
    -0.058823978658684585,
    0.055555767627403614,
    -0.05263167937961666,
    0.05000004769810169,
    -0.047619070330142226,
    0.04545455629320467,
    -0.04347826605304026,
    0.04166666915034121,
    -0.04000000119214014,
    0.03846153903467518,
    -0.037037037312989324,
    0.035714285847333355,
    -0.034482758684919304,
    0.03333333336437758,
    -0.03225806453115042,
    0.03125000000727597,
    -0.030303030306558044,
    0.029411764707594344,
    -0.02857142857226011,
    0.027777777778181998,
    -0.027027027027223673,
    0.02631578947377995,
    -0.025641025641072283,
    0.025000000000022737,
    -0.024390243902450117,
    0.023809523809529224,
    -0.023255813953491015,
    0.02272727272727402,
    -0.022222222222222855,
    0.021739130434782917,
    -0.021276595744681003,
    0.02083333333333341,
    -0.02040816326530616,
    0.020000000000000018,
    -0.019607843137254912,
    0.019230769230769235,
    -0.01886792452830189,
    0.01851851851851852,
    -0.01818181818181818,
];

/// `ln Γ(1 + a)` of `a > -1`, to a few roundings of itself also for a small `a`, where
/// `ln Γ` of the rounded `1 + a` would lose the digits of `a`: the Taylor series for `|a| <=
/// 1/2`, `ln a + ln Γ(1 + (a - 1))` up to `a` 3/2, and `ln Γ(1 + a)` of libm above (the
/// scheme of `lgam1p` of scipy).
fn ln_gamma_1p(a: f64) -> f64 {
    if a.abs() <= 0.5 {
        a * (polynomial(&LN_GAMMA_1P, a) * a - std::f64::consts::EULER_GAMMA)
    } else if (a - 1.0).abs() < 0.5 {
        libm::log(a) + ln_gamma_1p(a - 1.0)
    } else {
        ln_gamma(1.0 + a)
    }
}

/// `ln(1 + u) - u` of `u > -1`, to a few roundings of itself: for `|u| < 1/2` by the series
/// of `ln(1 + u) = 2 atanh(r)`, `r = u / (2 + u)`, whose first term `2r - u = -u r` holds the
/// digits the difference would lose.
fn ln1p_minus(u: f64) -> f64 {
    if u.abs() >= 0.5 {
        return libm::log1p(u) - u;
    }
    let r = u / (2.0 + u);
    let r2 = r * r;
    let mut power = r * r2;
    let mut sum = 0.0;
    let mut k = 3.0;
    loop {
        let term = power / k;
        sum += term;
        if term.abs() <= f64::EPSILON * sum.abs() {
            break;
        }
        power *= r2;
        k += 2.0;
    }
    2.0 * sum - u * r
}

/// `ln(λ) - (λ - 1)` of `λ = x / a`, the exponent of the incomplete gamma function per unit of
/// `a`, without the loss of the difference close to `λ = 1`, where `x - a` is exact.
fn ln_ratio_minus(a: f64, x: f64) -> f64 {
    let ratio = x / a;
    if (0.5..=2.0).contains(&ratio) {
        ln1p_minus((x - a) / a)
    } else {
        libm::log(ratio) - (ratio - 1.0)
    }
}

/// The logarithm of `x^a e^-x / Γ(a)`, the factor of the series and the continued fraction of
/// the incomplete gamma function. From ten on through the formula of Stirling, `a (ln λ -
/// (λ - 1)) + ln √(a / 2π) - remainder(a)`, so the logarithms of `x^a` and `Γ(a)`, which grow
/// as `a ln a`, do not cancel.
fn ln_gamma_factor(a: f64, x: f64) -> f64 {
    if a < 10.0 {
        a * libm::log(x) - x - ln_gamma(a)
    } else {
        a * ln_ratio_minus(a, x) + 0.5 * libm::log(a) - LN_SQRT_2PI - stirling_remainder(a)
    }
}

/// `P(a, x)` by its series `x^a e^-x / Γ(a + 1) Σ x^n / ((a + 1) ... (a + n))` of positive
/// terms (Numerical Recipes, `gser`), whose first term is one, so a small `a` neither
/// overflows `1 / a` nor carries the rounding of `ln Γ(a) ≈ -ln a` into `P`; not a number if
/// it does not converge in [`MAX_STEPS`] steps.
fn gamma_p_series(a: f64, x: f64) -> f64 {
    let mut term = 1.0;
    let mut sum = term;
    let mut denominator = a;
    for _ in 0..MAX_STEPS {
        denominator += 1.0;
        term *= x / denominator;
        sum += term;
        if term.abs() <= sum.abs() * f64::EPSILON {
            // x^a e^-x / Γ(a + 1), of Γ(a + 1) = a Γ(a) through the formula of Stirling
            // from ten on
            let ln_factor = if a < 10.0 {
                a * libm::log(x) - x - ln_gamma_1p(a)
            } else {
                ln_gamma_factor(a, x) - libm::log(a)
            };
            return sum * libm::exp(ln_factor);
        }
    }
    f64::NAN
}

/// `Q(a, x)` of a small `a` and `x` up to 1.1 by the series of `γ(a, x) = Σ (-x)^n x^a /
/// (n! (a + n))`, `Q = -expm1(a ln x - ln Γ(1 + a)) - x^a / Γ(a) Σ_(n>=1) (-x)^n / (n! (a +
/// n))` (`igamc_series` of scipy), which keeps the digits of a `Q` of about `a E1(x)` that
/// `1 - P` loses; not a number if it does not converge in [`MAX_STEPS`] steps.
fn gamma_q_series(a: f64, x: f64) -> f64 {
    let mut factor = 1.0;
    let mut sum = 0.0;
    for n in 1..=MAX_STEPS {
        factor *= -x / n as f64;
        let term = factor / (a + n as f64);
        sum += term;
        if term.abs() <= f64::EPSILON * sum.abs() {
            let ln_x = libm::log(x);
            return -libm::expm1(a * ln_x - ln_gamma_1p(a))
                - libm::exp(a * ln_x - ln_gamma(a)) * sum;
        }
    }
    f64::NAN
}

/// Whether `Q(a, x)` of `x` up to 1.1 takes [`gamma_q_series`]: a small `a`, below
/// `-0.4 / ln x` up to one half and below `1.1 x` above (the switch of `igamc` of scipy);
/// else the series of `P`.
fn takes_q_series(a: f64, x: f64) -> bool {
    if x <= 0.5 {
        a <= -0.4 / libm::log(x)
    } else {
        a <= 1.1 * x
    }
}

/// `Q(a, x)` of `x >= a + 1` by its continued fraction, by the modified method of Lentz
/// (Numerical Recipes, `gcf`), not a number if it does not converge in [`MAX_STEPS`] steps.
fn gamma_q_continued_fraction(a: f64, x: f64) -> f64 {
    const TINY: f64 = 1e-300;
    let guard = |value: f64| if value.abs() < TINY { TINY } else { value };
    let mut bn = x + 1.0 - a;
    let mut c = 1.0 / TINY;
    let mut d = 1.0 / bn;
    let mut h = d;
    for step in 1..=MAX_STEPS {
        let i = step as f64;
        let an = -i * (i - a);
        bn += 2.0;
        d = 1.0 / guard(an * d + bn);
        c = guard(bn + an / c);
        let delta = d * c;
        h *= delta;
        if (delta - 1.0).abs() <= f64::EPSILON {
            return libm::exp(ln_gamma_factor(a, x)) * h;
        }
    }
    f64::NAN
}

/// A polynomial of the coefficients, lowest power first, at `x` (the scheme of Horner).
fn polynomial(coefficients: &[f64], x: f64) -> f64 {
    coefficients
        .iter()
        .rev()
        .fold(0.0, |sum, &coefficient| sum * x + coefficient)
}

/// `P(a, x)` and `Q(a, x)` of a large `a` by the uniform asymptotic expansion of Temme (DLMF
/// 8.12.3, 8.12.8): `Q = erfc(η √(a/2)) / 2 + e^(-a η²/2) / √(2πa) (c0(η) + c1(η) / a)` with
/// `η²/2 = λ - 1 - ln λ` of the sign of `λ - 1`, `λ = x / a`, and `P` the same with the signs
/// of `η` and of the sum turned. The coefficients are their Taylor series for `|η| <= 1` and
/// `c0 = 1/(λ-1) - 1/η`, `c1 = 1/η³ - 1/(λ-1)³ - 1/(λ-1)² - 1/(12 (λ-1))` above, where the
/// differences lose at most a few digits of a term below `1e-3` of the result.
fn gamma_temme(a: f64, x: f64) -> (f64, f64) {
    let exponent = ln_ratio_minus(a, x);
    let eta = libm::sqrt(-2.0 * exponent).copysign(x - a);
    let (c0, c1) = if eta.abs() <= 1.0 {
        (polynomial(&TEMME_C0, eta), polynomial(&TEMME_C1, eta))
    } else {
        let mu = x / a - 1.0;
        (
            1.0 / mu - 1.0 / eta,
            1.0 / (eta * eta * eta) - 1.0 / (mu * mu * mu) - 1.0 / (mu * mu) - 1.0 / (12.0 * mu),
        )
    };
    let z = eta * libm::sqrt(a / 2.0);
    let remainder =
        libm::exp(a * exponent) / libm::sqrt(2.0 * std::f64::consts::PI * a) * (c0 + c1 / a);
    (
        0.5 * libm::erfc(-z) - remainder,
        0.5 * libm::erfc(z) + remainder,
    )
}

/// The regularized lower and upper incomplete gamma functions `P(a, x)` and `Q(a, x)` of
/// `a` and `x` at least zero, both of one computation.
fn gamma_tails(a: f64, x: f64) -> (f64, f64) {
    if !(a >= 0.0 && x >= 0.0) || (a.is_infinite() && x.is_infinite()) {
        return (f64::NAN, f64::NAN);
    }
    // the limit of a parameter to zero, as scipy: one above zero, not a number at zero
    if a == 0.0 {
        return if x > 0.0 {
            (1.0, 0.0)
        } else {
            (f64::NAN, f64::NAN)
        };
    }
    if x == 0.0 || a.is_infinite() {
        return (0.0, 1.0);
    }
    if x.is_infinite() {
        return (1.0, 0.0);
    }
    // the closed forms of one half (the chi-squared distribution of one degree of freedom)
    // and of one (of two)
    if a == 0.5 {
        let root = libm::sqrt(x);
        return (libm::erf(root), libm::erfc(root));
    }
    if a == 1.0 {
        return (-libm::expm1(-x), libm::exp(-x));
    }
    if a >= TEMME_A_MIN {
        return gamma_temme(a, x);
    }
    if x <= 1.1 && takes_q_series(a, x) {
        let q = gamma_q_series(a, x);
        return (1.0 - q, q);
    }
    if x < a + 1.0 {
        let p = gamma_p_series(a, x);
        (p, 1.0 - p)
    } else {
        let q = gamma_q_continued_fraction(a, x);
        (1.0 - q, q)
    }
}

/// The regularized lower incomplete gamma function `P(a, x) = γ(a, x) / Γ(a)` of `a` and `x`
/// at least zero, `scipy.special.gammainc`.
///
/// The series of `P` below `x = a + 1` and the continued fraction of `Q = 1 - P` above
/// (Numerical Recipes, section 6.2), their factor `x^a e^-x / Γ(a)` through the formula of
/// Stirling from ten on, for a small `a` up to `x` 1.1 the series of `Q` of scipy
/// (`igamc_series`, a `Q` of about `a E1(x)`), the closed forms of `a` one half and one, and
/// from 1e6 on the uniform asymptotic expansion of Temme. The tests hold it to mpmath at 40
/// digits (`crates/stats/oracles/special.json`), to 1e-13 times `max(1, min(|x - a|, (x - a)² / a))`, the
/// growth of the rounding of the exponent `a (ln λ - (λ - 1))`, `λ = x / a`. As scipy, not a number for a negative parameter, an `x` below zero and `P(0,
/// 0)`, and the limits `P(0, x) = 1` of a positive `x` and `P(∞, x) = 0` of a finite one.
#[must_use]
pub fn gamma_p(a: f64, x: f64) -> f64 {
    gamma_tails(a, x).0
}

/// The regularized upper incomplete gamma function `Q(a, x) = Γ(a, x) / Γ(a) = 1 - P(a, x)`,
/// `scipy.special.gammaincc`, of the same computation as [`gamma_p`], the smaller of the two
/// directly.
#[must_use]
pub fn gamma_q(a: f64, x: f64) -> f64 {
    gamma_tails(a, x).1
}

/// The `x` of `P(a, x) = p` of a positive finite `a` and a `p` in `[0, 1]`,
/// `scipy.special.gammaincinv`: zero at zero, infinite at one.
///
/// The smaller tail, `P` below one half and `Q = 1 - p` (exact) above, by the method of
/// Newton on its logarithm in `ln x`, in which both tails are concave (the logarithm of a
/// gamma variable has a log-concave density), from the quantile of Wilson and Hilferty, and
/// guarded by bisection between bounds of the quantile: below, `x^a / Γ(a + 1)` bounds `P`
/// from above; between, the median, which is between `a - 1/3` and `a` (Chen and Rubin 1986);
/// above, the bound of Chernoff `Q <= e^-x (e x / a)^a`, whose root is below `(√a + √(-ln
/// q))²`. A quantile below 1e-300 is the one of `x^a / Γ(a + 1)`, which `P` is there to a
/// rounding.
#[must_use]
pub fn gamma_p_inv(a: f64, p: f64) -> f64 {
    if !(a > 0.0 && a.is_finite() && (0.0..=1.0).contains(&p)) {
        return f64::NAN;
    }
    if p == 0.0 {
        return 0.0;
    }
    if p == 1.0 {
        return f64::INFINITY;
    }
    // 1 - p is exact for p of at least one half
    if p >= 0.5 {
        gamma_inv(a, 1.0 - p, true, libm::log(p))
    } else {
        gamma_inv(a, p, false, libm::log(p))
    }
}

/// The `x` of `Q(a, x) = q` of a positive finite `a` and a `q` in `[0, 1]`,
/// `scipy.special.gammainccinv`: infinite at zero, zero at one.
///
/// The quantile of [`gamma_p_inv`] of `p = 1 - q`, from `q` itself where it is the smaller
/// tail, so an upper tail below the rounding of `1 - q` keeps its digits (the quantile of a
/// truncation far in the upper tail of a gamma distribution).
#[must_use]
pub fn gamma_q_inv(a: f64, q: f64) -> f64 {
    if !(a > 0.0 && a.is_finite() && (0.0..=1.0).contains(&q)) {
        return f64::NAN;
    }
    if q == 0.0 {
        return f64::INFINITY;
    }
    if q == 1.0 {
        return 0.0;
    }
    // 1 - q is exact for q of at least one half; where it is not, its logarithm only bounds
    // the quantile from below
    let ln_p = libm::log(1.0 - q);
    if q <= 0.5 {
        gamma_inv(a, q, true, ln_p)
    } else {
        gamma_inv(a, 1.0 - q, false, ln_p)
    }
}

/// The quantile of [`gamma_p_inv`] and [`gamma_q_inv`] of the smaller tail `tail`, the upper
/// one `Q` or the lower one `P`, and the logarithm `ln_p` of the lower tail.
fn gamma_inv(a: f64, tail: f64, upper: bool, ln_p: f64) -> f64 {
    // P(a, x) <= x^a / Γ(a + 1): the quantile is at least the one of the bound, and below
    // 1e-300 it is that one, where the factor e^-x of P is one to a rounding
    let ln_power = (ln_p + ln_gamma(a + 1.0)) / a;
    if ln_power <= LN_TINY_QUANTILE {
        return libm::exp(ln_power);
    }
    let ln_a = libm::log(a);
    let (low, high) = if upper {
        let median_low = if a > 1.0 / 3.0 {
            libm::log(a - 1.0 / 3.0)
        } else {
            f64::NEG_INFINITY
        };
        let chernoff = 2.0 * libm::log(libm::sqrt(a) + libm::sqrt(-libm::log(tail)));
        (ln_power.max(median_low), chernoff.max(ln_a))
    } else {
        (ln_power, ln_a)
    };
    let (low, high) = (low - 1e-3, high + 1e-3);
    // the quantile of Wilson and Hilferty, `a (1 - 1/(9a) + z / (3 √a))³`
    let z = if upper {
        -normal_ppf(tail)
    } else {
        normal_ppf(tail)
    };
    let cube = 1.0 - 1.0 / (9.0 * a) + z / (3.0 * libm::sqrt(a));
    let guess = a * cube * cube * cube;
    let start = if guess > 0.0 && libm::log(guess) > low && libm::log(guess) < high {
        guess
    } else {
        libm::exp(0.5 * (low.max(-700.0) + high))
    };
    gamma_newton(a, tail, upper, start, low, high)
}

/// The logarithm of the smallest quantile of the incomplete gamma function which the method
/// of Newton looks for: below, `P(a, x)` is `x^a / Γ(a + 1)` to a rounding.
const LN_TINY_QUANTILE: f64 = -690.775_527_898_213_7;

/// The `x` of `T(a, x) = target`, `T` the lower tail `P` or the upper tail `Q`, by the
/// method of Newton on `ln T` in `s = ln x` from `start`, guarded by bisection in `[low, high]` of `s`; the
/// steps in `x` itself (`x + x expm1(δs)`), so the quantile keeps the digits of `x` and not
/// only those of `ln x`.
fn gamma_newton(a: f64, target: f64, upper: bool, start: f64, low: f64, high: f64) -> f64 {
    let (mut low, mut high) = (low, high);
    let mut x = start;
    // the point of the smallest residual so far, which a cycle of steps of a few roundings
    // (the noise of ln T over its slope) returns, and the number of such steps
    let (mut best, mut best_x) = (f64::INFINITY, start);
    let mut small_steps = 0;
    for _ in 0..400 {
        let (p, q) = gamma_tails(a, x);
        let tail = if upper { q } else { p };
        if tail.is_nan() {
            return f64::NAN;
        }
        let ln_value = libm::log(tail);
        // ln(T / target) of the quotient, which keeps the digits the difference of two
        // logarithms of a small tail (ln 1e-200 is -460) would lose
        let ratio = tail / target;
        let f = if ratio.is_finite() && ratio > 0.0 {
            libm::log(ratio)
        } else {
            ln_value - libm::log(target)
        };
        if f == 0.0 {
            return x;
        }
        if f.abs() < best {
            (best, best_x) = (f.abs(), x);
        }
        let s = libm::log(x);
        // the lower tail grows with x, the upper one falls
        if (f > 0.0) != upper {
            high = s;
        } else {
            low = s;
        }
        let scale = low.abs().max(high.abs()).max(1.0);
        if high - low <= 4.0 * f64::EPSILON * scale {
            return best_x;
        }
        // d ln P / d ln x = x^a e^-x / (Γ(a) P), and minus that of Q
        let slope = libm::exp(ln_gamma_factor(a, x) - ln_value);
        let step = if upper { f / slope } else { -f / slope };
        // a step below the rounding of `ln x` lands on a bound, and is one in x itself
        if step.is_finite() && s + step >= low && s + step <= high {
            // a small step in x itself, which keeps the digits of x, a large one in ln x
            if step.abs() > 0.5 {
                x = libm::exp(s + step);
                continue;
            }
            let change = libm::expm1(step);
            let next = x + x * change;
            if change.abs() <= 2.0 * f64::EPSILON || next == x {
                return next;
            }
            if change.abs() <= 64.0 * f64::EPSILON {
                small_steps += 1;
                if small_steps >= 4 {
                    return best_x;
                }
            }
            x = next;
        } else {
            x = libm::exp(0.5 * (low + high));
        }
    }
    best_x
}

/// The distribution function of the standard normal distribution, `scipy.stats.norm.cdf`:
/// `erf` around zero and `erfc` in the tails, the scheme of `ndtr` of scipy (the one of
/// `sbmlsim_mathlib`, which the draws of distrib compute with).
#[must_use]
pub fn normal_cdf(x: f64) -> f64 {
    crate::f::math_normal_cdf(x)
}

/// The quantile of the standard normal distribution, `scipy.stats.norm.ppf`: the algorithm AS
/// 241 of Wichura (of `sbmlsim_mathlib`), minus and plus infinity at zero and one.
#[must_use]
pub fn normal_ppf(p: f64) -> f64 {
    crate::f::math_normal_ppf(p)
}

/// The distribution function of the Student t distribution of `df` degrees of freedom,
/// `scipy.stats.t.cdf`: `I_z(df / 2, 1 / 2) / 2` of `z = df / (df + x^2)` for a negative `x`
/// and its complement for a positive one; above 1e20 degrees of freedom the normal
/// distribution.
#[must_use]
pub fn t_cdf(x: f64, df: f64) -> f64 {
    if x.is_nan() || df.is_nan() || df <= 0.0 {
        return f64::NAN;
    }
    if df > T_NORMAL_DF {
        return normal_cdf(x);
    }
    if x == 0.0 {
        return 0.5;
    }
    let tail = t_tail(x.abs(), df);
    if x < 0.0 { tail } else { 1.0 - tail }
}

/// The lower tail `P(T <= -t)` of a positive `t`, from `z = df / (df + t^2)` and its
/// complement `t^2 / (df + t^2)`, both without a difference; far out, where `z` underflows,
/// the first term `z^a / (a B(a, 1/2))` of the series of `I_z(a, 1/2)`, `a = df / 2`, whose
/// next one is below `a z` of it.
fn t_tail(t: f64, df: f64) -> f64 {
    let ln_df = libm::log(df);
    let ln_r = ln_df - 2.0 * libm::log(t);
    if ln_r < -46.0 && ln_r + ln_df.max(0.0) < -37.0 {
        let a = df / 2.0;
        return 0.5 * libm::exp(a * ln_r - libm::log(a) - ln_beta(a, 0.5));
    }
    let (z, w) = if t * t > df {
        let r = df / t / t;
        (r / (1.0 + r), 1.0 / (1.0 + r))
    } else {
        let r = t * t / df;
        (1.0 / (1.0 + r), r / (1.0 + r))
    };
    0.5 * beta_inc_xy(df / 2.0, 0.5, z, w)
}

/// The logarithm of the density of the Student t distribution at a positive `t`.
fn t_ln_pdf(t: f64, df: f64) -> f64 {
    let ln_df = libm::log(df);
    // ln(1 + t^2 / df), without an overflow of t^2
    let ln_ratio = if t * t > df {
        2.0 * libm::log(t) - ln_df + libm::log1p(df / t / t)
    } else {
        libm::log1p(t * t / df)
    };
    -ln_beta(df / 2.0, 0.5) - 0.5 * ln_df - (df + 1.0) / 2.0 * ln_ratio
}

/// The quantile of the Student t distribution of `df` degrees of freedom, `scipy.stats.t.ppf`.
///
/// The tail of the smaller probability `q` by the method of Newton on `ln P(T <= -e^s) - ln q`
/// in `s`, the logarithm of the quantile, in which the tail of every t distribution is close to
/// a line, from the normal quantile, which bounds it from below, and guarded by bisection
/// between it and the quantile of the power law of the tail, which bounds it from above. Above
/// 1e20 degrees of freedom the normal quantile.
#[must_use]
pub fn t_ppf(p: f64, df: f64) -> f64 {
    if !((0.0..=1.0).contains(&p) && df > 0.0) {
        return f64::NAN;
    }
    if df > T_NORMAL_DF {
        return normal_ppf(p);
    }
    if p == 0.0 {
        return f64::NEG_INFINITY;
    }
    if p == 1.0 {
        return f64::INFINITY;
    }
    if p == 0.5 {
        return 0.0;
    }
    // 1 - p is exact for p of at least one half
    let (q, sign) = if p < 0.5 { (p, -1.0) } else { (1.0 - p, 1.0) };
    sign * t_tail_quantile(q, df)
}

/// The positive `t` of `P(T <= -t) = q` of a `q` below one half.
fn t_tail_quantile(q: f64, df: f64) -> f64 {
    let ln_q = libm::log(q);
    // the normal quantile is closer to zero than every t quantile
    let normal = -normal_ppf(q);
    // the tail of the density is below k (t^2 / df)^(-(df + 1) / 2), whose integral is q at
    // the bound above
    let ln_bound = ((df / 2.0 - 1.0) * libm::log(df) - ln_beta(df / 2.0, 0.5) - ln_q) / df;
    let mut low = libm::log(normal) - 1e-3;
    let mut high = ln_bound.max(low) + 1e-3;
    let mut s = low + 1e-3;
    for _ in 0..200 {
        let t = libm::exp(s);
        let tail = t_tail(t, df);
        let ln_tail = libm::log(tail);
        let f = ln_tail - ln_q;
        if f == 0.0 {
            break;
        }
        if f > 0.0 {
            low = s;
        } else {
            high = s;
        }
        // d ln P(T <= -e^s) / ds = -t pdf(t) / P(T <= -t)
        let slope = -libm::exp(s + t_ln_pdf(t, df) - ln_tail);
        let mut next = s - f / slope;
        if !(next > low && next < high) {
            next = 0.5 * (low + high);
        }
        let step = (next - s).abs();
        s = next;
        let scale = low.abs().max(high.abs()).max(1.0);
        if step <= 2.0 * f64::EPSILON * scale || high - low <= 2.0 * f64::EPSILON * scale {
            break;
        }
    }
    libm::exp(s)
}

/// The distribution function of the binomial distribution of `n` draws of the probability `p`
/// at `k`, `scipy.stats.binom.cdf`: `I_(1-p)(n - k, k + 1)`, of `p` itself as the complement,
/// so a small probability keeps its digits. Accurate to 1e-10 relative for up to about 1e6
/// draws (see [`beta_inc`]).
#[must_use]
pub fn binom_cdf(k: u64, n: u64, p: f64) -> f64 {
    if !(0.0..=1.0).contains(&p) {
        return f64::NAN;
    }
    if k >= n || p == 0.0 {
        return 1.0;
    }
    if p == 1.0 {
        return 0.0;
    }
    beta_inc_xy((n - k) as f64, (k + 1) as f64, 1.0 - p, p)
}

/// The quantile of the binomial distribution of `n` draws of the probability `p`,
/// `scipy.stats.binom.ppf`: the smallest `k` whose distribution function reaches `q`, by
/// bisection of the support, as a double; as scipy -1 at `q` zero and `n` at `q` one.
///
/// A distribution function within eight roundings of `q` (relative) reaches it: a `q`
/// which is a value of the distribution function, of a decimal probability
/// (`binom.ppf(0.81, 2, 0.1)`) or as scipy computes it, is a tie which the last digits of
/// either decide, and scipy mostly takes it as reached.
#[must_use]
pub fn binom_ppf(q: f64, n: u64, p: f64) -> f64 {
    if !((0.0..=1.0).contains(&q) && (0.0..=1.0).contains(&p)) {
        return f64::NAN;
    }
    if q == 0.0 {
        return -1.0;
    }
    if q == 1.0 {
        return n as f64;
    }
    let (mut low, mut high) = (0, n);
    while low < high {
        let middle = low + (high - low) / 2;
        if binom_cdf(middle, n, p) >= q * (1.0 - BINOM_TIE) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low as f64
}

/// The distribution function of the Poisson distribution of the mean `mu` at `k`,
/// `scipy.stats.poisson.cdf`: `Q(floor(k) + 1, mu)` of [`gamma_q`], zero below zero. Not a
/// number of a mean which is negative, infinite or not a number, or of a `k` which is not a
/// number; a mean of zero has all its mass at zero.
#[must_use]
pub fn poisson_cdf(k: f64, mu: f64) -> f64 {
    if !(mu >= 0.0 && mu.is_finite()) || k.is_nan() {
        return f64::NAN;
    }
    if k < 0.0 {
        return 0.0;
    }
    if mu == 0.0 || k == f64::INFINITY {
        return 1.0;
    }
    gamma_q(libm::floor(k) + 1.0, mu)
}

/// The quantile of the Poisson distribution of the mean `mu`, `scipy.stats.poisson.ppf`: the
/// smallest `k` whose distribution function reaches `q`, as a double; as scipy -1 at `q` zero
/// and infinite at `q` one. A distribution function within eight roundings of `q` reaches it,
/// as the one of [`binom_ppf`].
///
/// By bisection of the counts up to a bound the distribution function reaches: the mean plus
/// ten of its standard deviations plus ten, doubled until it does.
#[must_use]
pub fn poisson_ppf(q: f64, mu: f64) -> f64 {
    if !(mu >= 0.0 && mu.is_finite() && (0.0..=1.0).contains(&q)) {
        return f64::NAN;
    }
    if q == 0.0 {
        return -1.0;
    }
    if q == 1.0 {
        return if mu == 0.0 { 0.0 } else { f64::INFINITY };
    }
    let reached = |k: f64| poisson_cdf(k, mu) >= q * (1.0 - BINOM_TIE);
    let mut low = 0.0;
    let mut high = libm::ceil(mu + 10.0 * libm::sqrt(mu) + 10.0);
    while !reached(high) {
        if high >= 2f64.powi(52) {
            // a count above the integers of a double: its distribution function is not one
            return f64::NAN;
        }
        low = high + 1.0;
        high *= 2.0;
    }
    while low < high {
        let middle = low + libm::floor((high - low) / 2.0);
        if reached(middle) {
            high = middle;
        } else {
            low = middle + 1.0;
        }
    }
    low
}

/// The distribution function of the chi-squared distribution of `df` degrees of freedom,
/// `scipy.stats.chi2.cdf`: `P(df / 2, x / 2)` of [`gamma_p`]. As scipy, zero below the
/// support (an `x` of at most zero), one at infinity, and not a number of degrees of freedom
/// which are not positive or not a number; infinitely many give zero of a finite `x`, and
/// degrees of freedom whose half underflows to zero give one above zero.
#[must_use]
pub fn chi2_cdf(x: f64, df: f64) -> f64 {
    if x.is_nan() || df.is_nan() || df <= 0.0 {
        return f64::NAN;
    }
    if x <= 0.0 {
        return 0.0;
    }
    if x.is_infinite() {
        return 1.0;
    }
    gamma_p(df / 2.0, x / 2.0)
}

/// The quantile of the chi-squared distribution of `df` degrees of freedom,
/// `scipy.stats.chi2.ppf`: `2 x` of `P(df / 2, x) = p` of [`gamma_p_inv`]. As scipy, zero at
/// zero and infinite at one of any positive degrees of freedom, infinitely many included, not
/// a number in between of infinitely many or of degrees of freedom whose half underflows to
/// zero, and not a number of a `p` outside of `[0, 1]` and of degrees of freedom which are not
/// positive or not a number.
#[must_use]
pub fn chi2_ppf(p: f64, df: f64) -> f64 {
    if !((0.0..=1.0).contains(&p) && df > 0.0) {
        return f64::NAN;
    }
    if p == 0.0 {
        return 0.0;
    }
    if p == 1.0 {
        return f64::INFINITY;
    }
    2.0 * gamma_p_inv(df / 2.0, p)
}

/// The error function `erf(x) = 2 / √π ∫_0^x e^(-t²) dt`, `scipy.special.erf`, of libm:
/// `±1` at `±∞`, the sign of a zero kept, not a number of not a number.
#[must_use]
pub fn erf(x: f64) -> f64 {
    libm::erf(x)
}

/// The gamma function, `scipy.special.gamma`, of libm: infinite past about 171.62 and
/// at a zero of its sign, not a number at a negative whole number and at minus infinity, a
/// zero of the sign of the function below about -184.
#[must_use]
pub fn gamma(x: f64) -> f64 {
    libm::tgamma(x)
}

#[cfg(test)]
mod tests {
    use super::{MAX_STEPS, beta_continued_fraction};

    #[test]
    fn a_continued_fraction_which_does_not_converge_is_not_a_number() {
        // at the mean of two large parameters it takes about the square root of them in steps
        let (a, b, x) = (1e6, 1e6, 0.5);
        assert!(beta_continued_fraction(a, b, x, MAX_STEPS).is_finite());
        assert!(beta_continued_fraction(a, b, x, 10).is_nan());
    }
}
