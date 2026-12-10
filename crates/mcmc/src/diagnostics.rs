//! The diagnostics of the chains of a sampling: the burn-in by the sequential Geweke test of
//! pyPESTO, the integrated autocorrelation time with the automatic window of Sokal as emcee
//! estimates it, and the effective sample size.
//!
//! A chain is a slice of `n` rows of `d` parameters, row major.

use serde::{Deserialize, Serialize};

use sbmlsim_stats::numpy::numpy_sum;
use sbmlsim_stats::special::normal_cdf;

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
    Diagnostics {
        burn_in,
        burn_ins,
        converged,
        autocorrelation,
        ess,
    }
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
}
