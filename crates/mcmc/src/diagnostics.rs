//! The diagnostics of the chains of a sampling: the burn-in by the sequential Geweke test of
//! pyPESTO, the integrated autocorrelation time with the automatic window of Sokal as emcee
//! estimates it, the effective sample size, and the rank-normalized split R-hat of Vehtari et
//! al. 2021.
//!
//! A chain is a slice of `n` rows of `d` parameters, row major.

use serde::{Deserialize, Serialize};

use sbmlsim_stats::numpy::numpy_sum;
use sbmlsim_stats::special::{normal_cdf, normal_ppf};

/// The number of the starting points of the sequential Geweke test.
pub const FRAGMENTS: usize = 20;

/// The window of Sokal: the smallest lag `m` with `m >= C tau(m)`.
pub const WINDOW: f64 = 5.0;

/// The diagnostics of the chains of the posterior of a sampling.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Diagnostics {
    /// The burn-in, the largest of the burn-ins of the chains: the samples of every chain
    /// before it are no samples of the posterior.
    pub burn_in: usize,
    /// The burn-in of every chain of the posterior.
    pub burn_ins: Vec<usize>,
    /// Whether every chain passed the Geweke test from a burn-in on; without, the
    /// autocorrelation and the effective sample sizes are the ones of the whole chains.
    pub converged: bool,
    /// The integrated autocorrelation time of every parameter after the burn-in, of the mean of
    /// the autocorrelation functions of the chains.
    pub autocorrelation: Vec<f64>,
    /// The effective sample size of every parameter: the samples of all chains after the
    /// burn-in divided by its autocorrelation time.
    pub ess: Vec<f64>,
    /// The rank-normalized split R-hat of every parameter after the burn-in
    /// ([`split_rhat`]), which is near 1 for chains which sample one distribution; `NaN` of
    /// a parameter no chain moves and of chains of fewer than four samples.
    #[serde(default)]
    pub rhat: Vec<f64>,
}

/// The diagnostics of chains of the posterior of `n` samples of `d` parameters each: the
/// burn-in of every chain by [`geweke_burn_in`] of `zscore`, and the autocorrelation time and
/// effective sample size of every parameter after the largest of them.
#[must_use]
pub fn diagnose(chains: &[&[f64]], n: usize, d: usize, zscore: f64) -> Diagnostics {
    let burn_ins: Vec<usize> = chains
        .iter()
        .map(|chain| geweke_burn_in(chain, n, d, zscore))
        .collect();
    let burn_in = burn_ins.iter().copied().max().unwrap_or(0);
    let converged = !chains.is_empty() && burn_in < n;
    let from = if converged { burn_in } else { 0 };
    let kept: Vec<&[f64]> = chains.iter().map(|chain| &chain[from * d..n * d]).collect();
    let autocorrelation = autocorrelation_times(&kept, n - from, d);
    let total = (chains.len() * (n - from)) as f64;
    let ess = autocorrelation.iter().map(|tau| total / tau).collect();
    let rhat = split_rhat(&kept, n - from, d);
    Diagnostics {
        burn_in,
        burn_ins,
        converged,
        autocorrelation,
        ess,
        rhat,
    }
}

// ---------------------------------------------------------------------------------------------
// the potential scale reduction

/// The rank-normalized split R-hat of every parameter of chains of `n` rows of `d` (Vehtari et
/// al. 2021): every chain is split into its two halves (without its middle sample, where `n`
/// is odd), the values of a parameter of all halves are replaced by the normal scores of
/// their ranks, `Phi^-1((r - 3 / 8) / (s + 1 / 4))` of the mean rank `r` among the `s` values,
/// and R-hat is `sqrt(((h - 1) / h W + B / h) / W)` of the mean `W` of the variances within
/// the halves of `h` samples and the variance `B / h` of their means. The answer is the
/// larger of the R-hat of the values (the bulk) and of their absolute deviations from their
/// median (the tails). `NaN` where a half has fewer than two samples and of a parameter
/// which is constant.
#[must_use]
pub fn split_rhat(chains: &[&[f64]], n: usize, d: usize) -> Vec<f64> {
    let half = n / 2;
    if chains.is_empty() || half < 2 {
        return vec![f64::NAN; d];
    }
    (0..d)
        .map(|j| {
            // the halves of every chain, one after the other
            let values: Vec<f64> = chains
                .iter()
                .flat_map(|chain| (0..half).chain(n - half..n).map(move |i| chain[i * d + j]))
                .collect();
            let mut sorted = values.clone();
            sorted.sort_by(f64::total_cmp);
            let median = 0.5 * (sorted[(sorted.len() - 1) / 2] + sorted[sorted.len() / 2]);
            let folded: Vec<f64> = values.iter().map(|v| (v - median).abs()).collect();
            let bulk = rhat_of(&normal_scores(&values), half);
            let tail = rhat_of(&normal_scores(&folded), half);
            // `f64::max` answers the other number of a `NaN`, the R-hat of the bulk of a
            // parameter whose deviations are all the same
            bulk.max(tail)
        })
        .collect()
}

/// The normal scores of the ranks of values, ties sharing their mean rank.
fn normal_scores(values: &[f64]) -> Vec<f64> {
    let s = values.len();
    let mut order: Vec<usize> = (0..s).collect();
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
    let mut scores = vec![0.0; s];
    let mut first = 0;
    while first < s {
        let mut last = first;
        while last + 1 < s && values[order[last + 1]] == values[order[first]] {
            last += 1;
        }
        // the mean of the ranks first + 1 ..= last + 1
        let rank = 0.5 * (first + last) as f64 + 1.0;
        let score = normal_ppf((rank - 0.375) / (s as f64 + 0.25));
        for &at in &order[first..=last] {
            scores[at] = score;
        }
        first = last + 1;
    }
    scores
}

/// R-hat of values of consecutive chains of `h` samples each; `NaN` without variance within
/// the chains.
fn rhat_of(values: &[f64], h: usize) -> f64 {
    let m = values.len() / h;
    let means: Vec<f64> = values
        .chunks(h)
        .map(|chain| numpy_sum(h, |i| chain[i]) / h as f64)
        .collect();
    let within = numpy_sum(m, |c| {
        let chain = &values[c * h..(c + 1) * h];
        numpy_sum(h, |i| (chain[i] - means[c]) * (chain[i] - means[c])) / (h - 1) as f64
    }) / m as f64;
    if within <= 0.0 || within.is_nan() {
        return f64::NAN;
    }
    let mean = numpy_sum(m, |c| means[c]) / m as f64;
    let between = if m > 1 {
        numpy_sum(m, |c| (means[c] - mean) * (means[c] - mean)) / (m - 1) as f64
    } else {
        0.0
    };
    libm::sqrt(((h - 1) as f64 / h as f64 * within + between) / within)
}

// ---------------------------------------------------------------------------------------------
// the burn-in

/// The spectral density at frequency zero of every column of `n` rows of `d`, pyPESTO's
/// `spectrum0`: each column centered, the mean of the squared Hann-weighted sums of its
/// batches of `floor(sqrt(n))` samples which overlap by half, over the sum of the squared
/// weights. `NaN` where no batch of two samples fits.
#[must_use]
pub fn spectrum0(x: &[f64], n: usize, d: usize) -> Vec<f64> {
    let nw = n.isqrt();
    let step = nw - nw / 2;
    let batches = if nw >= 2 { (n - nw / 2) / step } else { 0 };
    if batches == 0 {
        return vec![f64::NAN; d];
    }
    let pi = core::f64::consts::PI;
    let w: Vec<f64> = (1..=nw)
        .map(|i| 0.5 * (1.0 - libm::cos(2.0 * pi * i as f64 / (nw + 1) as f64)))
        .collect();
    let ww = numpy_sum(nw, |i| w[i] * w[i]);
    (0..d)
        .map(|j| {
            let mean = numpy_sum(n, |i| x[i * d + j]) / n as f64;
            let squares: Vec<f64> = (0..batches)
                .map(|b| {
                    let start = b * step;
                    let mut sum = 0.0;
                    for (i, wi) in w.iter().enumerate() {
                        sum += (x[(start + i) * d + j] - mean) * wi;
                    }
                    sum * sum
                })
                .collect();
            numpy_sum(batches, |b| squares[b]) / batches as f64 / ww
        })
        .collect()
}

/// The p-value of the Geweke test of every column of `n` rows of `d`, pyPESTO's
/// `calculate_zscore` of `a = 0.1` and `b = 0.5`: the means of the first tenth and of the last
/// half compared with the variance of their spectral densities at zero. A difference of 0 has
/// the p-value 1, one of a variance which is not estimated (a part too short) the p-value
/// `NaN`.
#[must_use]
pub fn geweke_p_values(x: &[f64], n: usize, d: usize) -> Vec<f64> {
    let n_a = n / 10;
    let n_b = n / 2;
    let first = &x[..n_a * d];
    let last = &x[(n - n_b) * d..n * d];
    let spectrum_a = spectrum0(first, n_a, d);
    let spectrum_b = spectrum0(last, n_b, d);
    (0..d)
        .map(|j| {
            let mean_a = numpy_sum(n_a, |i| first[i * d + j]) / n_a as f64;
            let mean_b = numpy_sum(n_b, |i| last[i * d + j]) / n_b as f64;
            let difference = mean_a - mean_b;
            let z = if difference == 0.0 {
                0.0
            } else {
                difference / libm::sqrt(spectrum_a[j] / n_a as f64 + spectrum_b[j] / n_b as f64)
            };
            2.0 * normal_cdf(-z.abs())
        })
        .collect()
}

/// The burn-in of a chain of `n` rows of `d` by the sequential Geweke test of pyPESTO
/// (`burn_in_by_sequential_geweke`, Ballnus et al. 2017): the chain without its first
/// `floor(i n / 20)` samples, `i = 0, ..., 19`, is tested, the p-values of its parameters
/// combined by Bonferroni (`min(1, d min p)`, a `NaN` counting as 0), and the burn-in is the
/// first start not rejected by Holm's procedure of the family-wise level
/// `2 (1 - Phi(zscore))`; `n` for a chain shorter than 20 samples or of every start rejected.
#[must_use]
pub fn geweke_burn_in(x: &[f64], n: usize, d: usize, zscore: f64) -> usize {
    if n < FRAGMENTS || d == 0 {
        return n;
    }
    let starts: Vec<usize> = (0..FRAGMENTS).map(|i| i * n / FRAGMENTS).collect();
    let combined: Vec<f64> = starts
        .iter()
        .map(|&start| {
            let p = geweke_p_values(&x[start * d..n * d], n - start, d);
            let smallest = p
                .iter()
                .map(|&p| if p.is_nan() { 0.0 } else { p })
                .fold(f64::INFINITY, f64::min);
            (d as f64 * smallest).min(1.0)
        })
        .collect();
    let alpha = 2.0 * normal_cdf(-zscore);
    let mut order: Vec<usize> = (0..FRAGMENTS).collect();
    // numpy's stable argsort
    order.sort_by(|&a, &b| combined[a].total_cmp(&combined[b]));
    let mut rejected = [false; FRAGMENTS];
    for (rank, &index) in order.iter().enumerate() {
        if combined[index] > alpha / (FRAGMENTS - rank) as f64 {
            break;
        }
        rejected[index] = true;
    }
    rejected
        .iter()
        .position(|&rejected| !rejected)
        .map_or(n, |first| starts[first])
}

// ---------------------------------------------------------------------------------------------
// the autocorrelation

/// The integrated autocorrelation time of every parameter of chains of `n` rows of `d`, as
/// emcee's `integrated_time` of `c = 5`: the autocorrelation function of every chain
/// (centered, of the fast Fourier transform padded to twice the next power of two), their
/// mean, `tau(m) = 2 sum_(t <= m) rho(t) - 1`, and `tau` at the smallest lag `m >= 5 tau(m)`
/// (the last lag where there is none). A parameter which no chain moves has the time `n`, so
/// its effective sample size is the number of the chains.
#[must_use]
pub fn autocorrelation_times(chains: &[&[f64]], n: usize, d: usize) -> Vec<f64> {
    if n == 0 || chains.is_empty() {
        return vec![f64::NAN; d];
    }
    (0..d)
        .map(|j| {
            let mut mean_rho = vec![0.0; n];
            let mut moving = 0;
            for chain in chains {
                let column: Vec<f64> = (0..n).map(|i| chain[i * d + j]).collect();
                if let Some(rho) = autocorrelation_function(&column) {
                    for (sum, r) in mean_rho.iter_mut().zip(rho) {
                        *sum += r;
                    }
                    moving += 1;
                }
            }
            if moving == 0 {
                return n as f64;
            }
            let mut tau = -1.0;
            let mut last = 0.0;
            for (m, rho) in mean_rho.iter().enumerate() {
                tau += 2.0 * rho / f64::from(moving);
                last = tau;
                if m as f64 >= WINDOW * tau {
                    return tau;
                }
            }
            last
        })
        .collect()
}

/// The normalized autocorrelation function of a series, emcee's `autocorr_func_1d`; `None` of
/// a constant one.
#[must_use]
pub fn autocorrelation_function(x: &[f64]) -> Option<Vec<f64>> {
    let n = x.len();
    let size = 2 * n.next_power_of_two();
    let mean = numpy_sum(n, |i| x[i]) / n as f64;
    let mut re = vec![0.0; size];
    let mut im = vec![0.0; size];
    for (r, v) in re.iter_mut().zip(x) {
        *r = v - mean;
    }
    fft(&mut re, &mut im, false);
    for (r, i) in re.iter_mut().zip(im.iter_mut()) {
        *r = *r * *r + *i * *i;
        *i = 0.0;
    }
    fft(&mut re, &mut im, true);
    let first = re[0];
    if first <= 0.0 || !first.is_finite() {
        return None;
    }
    Some(re[..n].iter().map(|r| r / first).collect())
}

/// The discrete Fourier transform of a complex series of a length of a power of two in
/// place, radix 2 (the inverse unscaled).
fn fft(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    let mut length = 2;
    while length <= n {
        let angle = sign * 2.0 * core::f64::consts::PI / length as f64;
        let half = length / 2;
        let twiddles: Vec<(f64, f64)> = (0..half)
            .map(|k| (libm::cos(angle * k as f64), libm::sin(angle * k as f64)))
            .collect();
        for start in (0..n).step_by(length) {
            for (k, &(wr, wi)) in twiddles.iter().enumerate() {
                let (a, b) = (start + k, start + k + half);
                let (xr, xi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                re[b] = re[a] - xr;
                im[b] = im[a] - xi;
                re[a] += xr;
                im[a] += xi;
            }
        }
        length <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_autocorrelation_of_a_series_is_its_direct_sum() {
        let x: Vec<f64> = (0..37)
            .map(|i| libm::sin(i as f64 * 0.7) + 0.1 * i as f64)
            .collect();
        let rho = autocorrelation_function(&x).unwrap();
        let mean = x.iter().sum::<f64>() / 37.0;
        let c = |t: usize| {
            (0..37 - t)
                .map(|i| (x[i] - mean) * (x[i + t] - mean))
                .sum::<f64>()
        };
        for t in [0, 1, 5, 36] {
            assert!((rho[t] - c(t) / c(0)).abs() < 1e-12, "{t}");
        }
        assert!(autocorrelation_function(&[2.0; 10]).is_none());
    }

    #[test]
    fn the_time_of_an_autoregressive_series_is_its_known_one() {
        // AR(1) of phi has tau = (1 + phi) / (1 - phi)
        let mut stream = sbmlsim_sensitivity::random::Stream::new(3);
        let phi: f64 = 0.8;
        let mut x = vec![0.0; 200_000];
        for i in 1..x.len() {
            x[i] = phi * x[i - 1] + crate::chain::normal(&mut stream);
        }
        let tau = autocorrelation_times(&[&x], x.len(), 1)[0];
        assert!((tau - 9.0).abs() < 0.5, "{tau}");
    }

    #[test]
    fn a_chain_which_drifts_has_its_burn_in() {
        // a decay to a stationary white noise: the burn-in is the decay
        let mut stream = sbmlsim_sensitivity::random::Stream::new(5);
        let n = 2000;
        let x: Vec<f64> = (0..n)
            .map(|i| 20.0 * libm::exp(-(i as f64) / 60.0) + crate::chain::normal(&mut stream))
            .collect();
        let burn_in = geweke_burn_in(&x, n, 1, 2.0);
        assert!(burn_in > 0 && burn_in <= 500, "{burn_in}");
        // a stationary chain has none
        let noise: Vec<f64> = (0..n).map(|_| crate::chain::normal(&mut stream)).collect();
        assert_eq!(geweke_burn_in(&noise, n, 1, 2.0), 0);
        // nor a constant one, whose means are equal
        assert_eq!(geweke_burn_in(&[1.0; 100], 100, 1, 2.0), 0);
        // a short one did not converge
        assert_eq!(geweke_burn_in(&[1.0; 19], 19, 1, 2.0), 19);
    }

    #[test]
    fn the_split_rhat_tells_chains_of_one_distribution() {
        let mut stream = sbmlsim_sensitivity::random::Stream::new(7);
        let n = 4000;
        let mut noise =
            || -> Vec<f64> { (0..n).map(|_| crate::chain::normal(&mut stream)).collect() };
        let (a, b) = (noise(), noise());
        // chains of one distribution
        let same = split_rhat(&[&a, &b], n, 1)[0];
        assert!((same - 1.0).abs() < 0.01, "{same}");
        // chains of other means: the bulk
        let moved: Vec<f64> = b.iter().map(|v| v + 3.0).collect();
        assert!(split_rhat(&[&a, &moved], n, 1)[0] > 1.5);
        // chains of other scales: the tails
        let wide: Vec<f64> = b.iter().map(|v| 5.0 * v).collect();
        assert!(split_rhat(&[&a, &wide], n, 1)[0] > 1.1);
        // a chain which drifts differs between its halves
        let drift: Vec<f64> = a
            .iter()
            .enumerate()
            .map(|(i, v)| v + i as f64 / 500.0)
            .collect();
        assert!(split_rhat(&[&drift], n, 1)[0] > 1.5);
        // a constant parameter and a chain too short for two halves have none
        assert!(split_rhat(&[&[1.0; 100]], 100, 1)[0].is_nan());
        assert!(split_rhat(&[&a[..3]], 3, 1)[0].is_nan());
        // the plain formula of two halves of a chain without ties: h = 2, the scores of the
        // ranks 1..4
        let scores: Vec<f64> = (1..=4)
            .map(|r| normal_ppf((f64::from(r) - 0.375) / 4.25))
            .collect();
        let x = [0.1, 0.4, 0.2, 0.9];
        let z = [scores[0], scores[2], scores[1], scores[3]];
        let means = [(z[0] + z[1]) / 2.0, (z[2] + z[3]) / 2.0];
        let within = ((z[0] - means[0]).powi(2) * 2.0 + (z[2] - means[1]).powi(2) * 2.0) / 2.0;
        let between = (means[0] - means[1]).powi(2) / 2.0;
        let bulk = ((0.5 * within + between) / within).sqrt();
        assert!(split_rhat(&[&x], 4, 1)[0] >= bulk - 1e-12);
    }
}
