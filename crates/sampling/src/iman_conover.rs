//! The rank reordering of Iman and Conover, which gives the columns of a sample a rank
//! correlation and keeps their values, sbmlsim's `_iman_conover`.
//!
//! The scores are the van der Waerden scores `Φ⁻¹(i / (n + 1))` in random orders, freed of their
//! sample correlation (the inverse of the Cholesky factor `Q` of their correlation) and given the
//! target one (the Cholesky factor `L` of the correlation of the normal scores):
//! `T = S (Q⁻¹)ᵀ Lᵀ`. Every column of the sample is sorted into the ranks of its column of `T`,
//! so its values, and the strata of a Latin hypercube, stay. The orders of the scores are
//! permutations of the stream of the design, drawn again while their correlation has no
//! Cholesky factor (collinear scores, which a sample of few points can draw).
//!
//! Iman RL, Conover WJ (1982). A distribution-free approach to inducing rank correlation among
//! input variables. Communications in Statistics - Simulation and Computation 11:311-334.

use sbmlsim_sensitivity::random::Stream;
use sbmlsim_stats::linalg::cholesky;
use sbmlsim_stats::special::normal_ppf;

use crate::{Result, SamplingError};

/// How often the orders of the scores of a correlated hypercube are drawn again, sbmlsim's
/// `MAX_REDRAWS`.
pub const MAX_REDRAWS: usize = 100;

/// The Pearson correlation of the `d` columns of `n` rows of `s`, row-major, `d x d`,
/// `np.corrcoef(s, rowvar=False)`.
fn correlation(s: &[f64], n: usize, d: usize) -> Vec<f64> {
    let mut means = vec![0.0; d];
    for row in s.chunks(d) {
        for (m, x) in means.iter_mut().zip(row) {
            *m += x;
        }
    }
    for m in &mut means {
        *m /= n as f64;
    }
    let mut covariance = vec![0.0; d * d];
    for row in s.chunks(d) {
        for i in 0..d {
            let a = row[i] - means[i];
            for j in 0..=i {
                covariance[i * d + j] += a * (row[j] - means[j]);
            }
        }
    }
    let mut r = vec![0.0; d * d];
    for i in 0..d {
        for j in 0..=i {
            let value =
                covariance[i * d + j] / libm::sqrt(covariance[i * d + i] * covariance[j * d + j]);
            let value = if i == j { 1.0 } else { value.clamp(-1.0, 1.0) };
            r[i * d + j] = value;
            r[j * d + i] = value;
        }
    }
    r
}

/// The ranks of the values of a column, 0 the smallest; ties in the order of the rows.
fn ranks(column: &[f64]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..column.len()).collect();
    order.sort_by(|&a, &b| column[a].total_cmp(&column[b]).then(a.cmp(&b)));
    let mut ranks = vec![0; column.len()];
    for (rank, &row) in order.iter().enumerate() {
        ranks[row] = rank;
    }
    ranks
}

/// Reorders the `d` columns of the `n` rows of the sample `u`, row-major, to the ranks of scores
/// of the correlation whose Cholesky factor is `factor` (`d x d`, row-major, lower), drawing the
/// orders of the scores from `stream`, see the module.
///
/// # Errors
///
/// A sample of `d > 1` columns with no more points than columns (the message of sbmlsim), and
/// scores which stay collinear in [`MAX_REDRAWS`] draws.
pub fn iman_conover(
    u: Vec<f64>,
    n: usize,
    d: usize,
    factor: &[f64],
    stream: &mut Stream,
) -> Result<Vec<f64>> {
    if d == 1 {
        return Ok(u);
    }
    if n <= d {
        return Err(SamplingError::value(format!(
            "A correlated Latin hypercube of {d} targets needs more than {d} points, it has {n}."
        )));
    }
    let scores: Vec<f64> = (1..=n)
        .map(|i| normal_ppf(i as f64 / (n + 1) as f64))
        .collect();
    let mut s = vec![0.0; n * d];
    let mut column = scores.clone();
    let mut q = None;
    for _ in 0..MAX_REDRAWS {
        for j in 0..d {
            column.copy_from_slice(&scores);
            stream.shuffle(&mut column);
            for (i, &x) in column.iter().enumerate() {
                s[i * d + j] = x;
            }
        }
        q = cholesky(&correlation(&s, n, d), d);
        if q.is_some() {
            break;
        }
    }
    let Some(q) = q else {
        return Err(SamplingError::value(format!(
            "{n} points are too few for a correlated Latin hypercube of {d} targets: the scores \
             stay collinear after {MAX_REDRAWS} draws."
        )));
    };
    // T = S (Q⁻¹)ᵀ Lᵀ, a row at a time: y solves Q yᵀ = sᵀ (Q lower), t = L y
    let mut target = vec![0.0; n * d];
    let mut y = vec![0.0; d];
    for (row, out) in s.chunks(d).zip(target.chunks_mut(d)) {
        for i in 0..d {
            let mut sum = row[i];
            for k in 0..i {
                sum -= q[i * d + k] * y[k];
            }
            y[i] = sum / q[i * d + i];
        }
        for (j, t) in out.iter_mut().enumerate() {
            *t = (0..=j).map(|k| factor[j * d + k] * y[k]).sum();
        }
    }
    let mut out = vec![0.0; n * d];
    let mut values = vec![0.0; n];
    let mut column = vec![0.0; n];
    for k in 0..d {
        for i in 0..n {
            values[i] = u[i * d + k];
            column[i] = target[i * d + k];
        }
        values.sort_by(f64::total_cmp);
        for (i, rank) in ranks(&column).into_iter().enumerate() {
            out[i * d + k] = values[rank];
        }
    }
    Ok(out)
}
