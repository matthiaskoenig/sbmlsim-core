//! The thin singular value decomposition of a dense matrix, which the trust region of a least
//! squares optimizer solves its subproblem with.
//!
//! One-sided Jacobi (Hestenes): the columns of `A` are rotated in pairs until every pair is
//! orthogonal to the rounding of their product, the rotations accumulate into `V`, the norms of
//! the columns are the singular values and the columns divided by them are `U`. It needs only
//! additions, multiplications, divisions and square roots, so its bits are the same on every
//! target, and it computes a small singular value to a high relative accuracy.

/// The sweeps over every pair of columns before the decomposition gives up.
const MAX_SWEEPS: usize = 64;

/// The thin singular value decomposition `A = U diag(s) V^T` of an `m x n` matrix.
#[derive(Clone, Debug)]
pub(crate) struct Svd {
    /// `m x n`, row major: the left singular vectors as columns, zero for a singular value of
    /// zero.
    pub u: Vec<f64>,
    /// The `n` singular values, decreasing.
    pub s: Vec<f64>,
    /// `n x n`, row major: the right singular vectors as columns.
    pub v: Vec<f64>,
}

/// The decomposition of `a` (`m x n`, row major), or `None` when a value is not finite or the
/// sweeps do not converge.
pub(crate) fn svd(a: &[f64], m: usize, n: usize) -> Option<Svd> {
    if a.iter().any(|value| !value.is_finite()) {
        return None;
    }
    // the columns of A and of V, column major, so a rotation runs over contiguous memory
    let mut columns = vec![0.0; m * n];
    for row in 0..m {
        for column in 0..n {
            columns[column * m + row] = a[row * n + column];
        }
    }
    let mut v = vec![0.0; n * n];
    for k in 0..n {
        v[k * n + k] = 1.0;
    }
    // the rounding of the product of two columns of `m` rows, the tolerance of LAPACK's
    // `dgesvj`: a pair which a rotation made orthogonal stays a few epsilons of their norms
    // apart from zero, so a tolerance of one epsilon rotates it again in every sweep
    let tolerance = (m as f64).sqrt() * f64::EPSILON;
    let mut converged = n < 2;
    for _ in 0..MAX_SWEEPS {
        if converged {
            break;
        }
        let mut rotated = false;
        for p in 0..n {
            for q in p + 1..n {
                let (mut alpha, mut beta, mut gamma) = (0.0, 0.0, 0.0);
                for i in 0..m {
                    let x = columns[p * m + i];
                    let y = columns[q * m + i];
                    alpha += x * x;
                    beta += y * y;
                    gamma += x * y;
                }
                if gamma == 0.0 || gamma.abs() <= tolerance * (alpha * beta).sqrt() {
                    continue;
                }
                rotated = true;
                let zeta = (beta - alpha) / (2.0 * gamma);
                let t = zeta.signum() / (zeta.abs() + (1.0 + zeta * zeta).sqrt());
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = c * t;
                for i in 0..m {
                    let x = columns[p * m + i];
                    let y = columns[q * m + i];
                    columns[p * m + i] = c * x - s * y;
                    columns[q * m + i] = s * x + c * y;
                }
                for i in 0..n {
                    let x = v[p * n + i];
                    let y = v[q * n + i];
                    v[p * n + i] = c * x - s * y;
                    v[q * n + i] = s * x + c * y;
                }
            }
        }
        converged = !rotated;
    }
    if !converged {
        return None;
    }
    let norms: Vec<f64> = (0..n)
        .map(|k| {
            columns[k * m..(k + 1) * m]
                .iter()
                .map(|x| x * x)
                .sum::<f64>()
                .sqrt()
        })
        .collect();
    // decreasing singular values, a tie in the order of the columns
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&i, &j| norms[j].total_cmp(&norms[i]).then(i.cmp(&j)));
    let mut u = vec![0.0; m * n];
    let mut s = vec![0.0; n];
    let mut vs = vec![0.0; n * n];
    for (to, &from) in order.iter().enumerate() {
        s[to] = norms[from];
        if norms[from] > 0.0 {
            for row in 0..m {
                u[row * n + to] = columns[from * m + row] / norms[from];
            }
        }
        for row in 0..n {
            vs[row * n + to] = v[from * n + row];
        }
    }
    Some(Svd { u, s, v: vs })
}

#[cfg(test)]
mod tests {
    use super::svd;

    /// `U diag(s) V^T` of a decomposition.
    fn product(u: &[f64], s: &[f64], v: &[f64], m: usize, n: usize) -> Vec<f64> {
        let mut a = vec![0.0; m * n];
        for i in 0..m {
            for j in 0..n {
                a[i * n + j] = (0..n).map(|k| u[i * n + k] * s[k] * v[j * n + k]).sum();
            }
        }
        a
    }

    #[test]
    fn a_decomposition_is_its_matrix_with_orthonormal_vectors() {
        let (m, n) = (5, 3);
        let a = [
            1.0, 2.0, 3.0, 4.0, -5.0, 6.0, 7.0, 8.0, 10.0, -1.0, 0.5, 2.0, 3.0, 1.0, -4.0,
        ];
        let d = svd(&a, m, n).unwrap();
        let back = product(&d.u, &d.s, &d.v, m, n);
        for (x, y) in a.iter().zip(&back) {
            assert!((x - y).abs() < 1e-13, "{x} {y}");
        }
        assert!(d.s.windows(2).all(|w| w[0] >= w[1]), "{:?}", d.s);
        for p in 0..n {
            for q in 0..n {
                let vv: f64 = (0..n).map(|i| d.v[i * n + p] * d.v[i * n + q]).sum();
                let uu: f64 = (0..m).map(|i| d.u[i * n + p] * d.u[i * n + q]).sum();
                let identity = if p == q { 1.0 } else { 0.0 };
                assert!((vv - identity).abs() < 1e-14 && (uu - identity).abs() < 1e-14);
            }
        }
    }

    #[test]
    fn a_rank_deficient_matrix_has_a_singular_value_of_zero() {
        // the third column is the sum of the first two
        let a = [1.0, 2.0, 3.0, 4.0, 5.0, 9.0, -1.0, 1.0, 0.0, 2.0, 0.0, 2.0];
        let d = svd(&a, 4, 3).unwrap();
        assert!(d.s[2] < 1e-14 * d.s[0], "{:?}", d.s);
    }

    #[test]
    fn the_sweeps_end_at_the_rounding_of_the_products_of_a_tall_matrix() {
        // the scaled jacobian of a trust region of Boehm_JProteomeRes2014 with its rows of the
        // bounds, whose products of orthogonal columns stay a few epsilons apart from zero
        const MATRIX: &str = include_str!("../tests/data/trust_region_105x9.txt");
        let a: Vec<f64> = MATRIX.lines().map(|x| x.parse().unwrap()).collect();
        let (m, n) = (105, 9);
        let d = svd(&a, m, n).expect("the sweeps converge");
        let back = product(&d.u, &d.s, &d.v, m, n);
        let largest = a.iter().fold(0.0f64, |l, x| l.max(x.abs()));
        for (x, y) in a.iter().zip(&back) {
            assert!((x - y).abs() <= 1e-13 * largest, "{x} {y}");
        }
    }

    #[test]
    fn a_matrix_of_a_value_which_is_not_finite_has_none() {
        assert!(svd(&[1.0, f64::NAN], 1, 2).is_none());
    }
}
