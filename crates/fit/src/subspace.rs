//! The two-dimensional subspace subproblem of the trust region, the default subproblem of
//! fides (`subspace_solver: "2D"`, Fröhlich and Sorger 2022) after Coleman and Li (1994,
//! Fig. 12) and Byrd, Schnabel and Schultz (1988).
//!
//! The trust region subproblem `min g's + s'Bs/2, ||s|| <= delta` is solved in the subspace of
//! at most two directions instead of in the whole space:
//!
//! - `B` positive semidefinite and its Newton step `-pinv(B) g` inside the radius: the line
//!   of the Newton step (Case 0 of Coleman and Li);
//! - `B` positive semidefinite and the Newton step outside the radius: the plane of the
//!   Newton step and the gradient (Case 1);
//! - `B` indefinite: the plane of the eigenvector of its smallest eigenvalue and the vector
//!   of the Coleman-Li scaling `d` with the signs of the gradient (Case 2).
//!
//! The reduced problem of one or two dimensions is solved exactly by the eigendecomposition
//! of its matrix and the secular equation of Moré and Sorensen (1983) in the shifted variable
//! of fides' `solve_nd_trust_region_subproblem`, the hard case included. Every operation is
//! an addition, a multiplication, a division or a square root, and the eigendecomposition is
//! the cyclic Jacobi of [`sbmlsim_stats::linalg::eigh`], so a step has the same bits on every
//! target.
//!
//! Where the exact subproblem of scipy follows the full Levenberg-Marquardt curve of a nearly
//! singular model, whose steps along its flattest directions a curved valley does not hold,
//! the subspace keeps the step in the plane of the two directions which carry the decrease of
//! the model, the Newton step and the gradient, see `docs/fitting.md`.

use crate::loss::dot;

/// The relative tolerance of the norm of a step on the boundary of the trust region, fides'
/// `NORM_RTOL`.
const NORM_RTOL: f64 = 1e-10;

/// The eigenvalues within this tolerance of the smallest one, relative to the largest
/// absolute one, which the hard case takes as one eigenspace, fides' `EIG_RTOL`.
const EIG_RTOL: f64 = 10.0 * f64::EPSILON;

/// The largest number of Newton iterations on the secular equation before the bisection.
const NEWTON_ITERATIONS: usize = 100;

/// The largest number of bisections of the secular equation.
const BISECTIONS: usize = 500;

/// The model of a step in the space the trust region measures its radius in: the symmetric
/// positive semidefinite or indefinite matrix `B` (`n x n`) and its eigendecomposition, made
/// once per iteration.
#[derive(Clone, Debug)]
pub(crate) struct Model {
    n: usize,
    /// How `B v` is computed.
    product: Product,
    /// The eigenvalues of `B`, largest first.
    values: Vec<f64>,
    /// The eigenvectors of `B`, row major, column `j` the one of `values[j]`.
    vectors: Vec<f64>,
    /// The Newton step of a model of rows, of their singular value decomposition; `None` for a
    /// model of its matrix, whose Newton step is the one of its eigendecomposition.
    newton: Option<Vec<f64>>,
}

/// The product `B v` of a model.
#[derive(Clone, Debug)]
enum Product {
    /// `B`, row major, of a model of its matrix (the tests of an indefinite one).
    #[cfg(test)]
    Matrix(Vec<f64>),
    /// `A` (`m x n`, row major) of `B = A'A`.
    Rows(Vec<f64>),
}

impl Model {
    /// The model of the symmetric matrix `b` (`n x n`, row major); `None` for a value which
    /// is not finite or an eigendecomposition which does not converge. The trust region's
    /// models are of rows ([`Model::of_rows`]), positive semidefinite; this one is the general
    /// symmetric model of the tests, indefinite ones included.
    #[cfg(test)]
    pub(crate) fn of(b: Vec<f64>, n: usize) -> Option<Model> {
        let (values, vectors) = sbmlsim_stats::linalg::eigh(&b, n).ok()?;
        Some(Model {
            n,
            product: Product::Matrix(b),
            values,
            vectors,
            newton: None,
        })
    }

    /// The model `B = A'A` of the rows `a` (`m x n`, row major) of a least squares model
    /// `|A s + f|^2 / 2`, of their singular value decomposition `A = U diag(s) V'` and `U'f`.
    ///
    /// The eigendecomposition of `B` is `V diag(s^2) V'` and its Newton step the least squares
    /// step `-V (U'f / s)`, the singular values below `max(m, n) eps` of the largest left out
    /// (the cut of `numpy.linalg.lstsq`). The singular values of the Jacobi decomposition are
    /// accurate relative to themselves, so a nearly singular model has a Newton step of the
    /// bits of its rows, where an eigendecomposition of `A'A` has small eigenvalues of its
    /// rounding alone.
    pub(crate) fn of_rows(
        a: Vec<f64>,
        m: usize,
        n: usize,
        s: &[f64],
        v: &[f64],
        uf: &[f64],
    ) -> Model {
        let largest = s.iter().fold(0.0_f64, |most, value| most.max(*value));
        let cut = m.max(n) as f64 * f64::EPSILON * largest;
        let mut newton = vec![0.0; n];
        for j in 0..n {
            if s[j] <= cut {
                continue;
            }
            let coefficient = -uf[j] / s[j];
            for (i, value) in newton.iter_mut().enumerate() {
                *value += coefficient * v[i * n + j];
            }
        }
        // the singular values are decreasing, as the eigenvalues of `eigh`
        Model {
            n,
            product: Product::Rows(a),
            values: s.iter().map(|value| value * value).collect(),
            vectors: v.to_vec(),
            newton: Some(newton),
        }
    }

    /// The step of the subspace subproblem of the gradient `g` within the radius `delta`;
    /// `scaling` is the diagonal of the Coleman-Li scaling, the second direction of an
    /// indefinite model (all ones without bounds).
    pub(crate) fn step(&self, g: &[f64], scaling: &[f64], delta: f64) -> Vec<f64> {
        let n = self.n;
        let subspace = self.subspace(g, scaling, delta);
        let k = subspace.len();
        // the reduced problem `S'BS`, `S'g` of the orthonormal columns of the subspace
        let bs: Vec<Vec<f64>> = subspace.iter().map(|s| self.times(s)).collect();
        let mut reduced = vec![0.0; k * k];
        for i in 0..k {
            for j in 0..k {
                reduced[i * k + j] = dot(&subspace[i], &bs[j]);
            }
        }
        // symmetric to the bit, which the eigendecomposition checks
        for i in 0..k {
            for j in 0..i {
                let mean = 0.5 * (reduced[i * k + j] + reduced[j * k + i]);
                reduced[i * k + j] = mean;
                reduced[j * k + i] = mean;
            }
        }
        let reduced_g: Vec<f64> = subspace.iter().map(|s| dot(s, g)).collect();
        let coefficients = solve_exact(&reduced, &reduced_g, k, delta);
        (0..n)
            .map(|i| (0..k).map(|j| subspace[j][i] * coefficients[j]).sum())
            .collect()
    }

    /// `B v`.
    fn times(&self, v: &[f64]) -> Vec<f64> {
        match &self.product {
            #[cfg(test)]
            Product::Matrix(b) => b.chunks(self.n).map(|row| dot(row, v)).collect(),
            Product::Rows(a) => {
                let av: Vec<f64> = a.chunks(self.n).map(|row| dot(row, v)).collect();
                (0..self.n)
                    .map(|j| {
                        a.chunks(self.n)
                            .zip(&av)
                            .map(|(row, value)| row[j] * value)
                            .sum()
                    })
                    .collect()
            }
        }
    }

    /// The orthonormal directions of the subspace of a step, fides' `TRStep2D`.
    fn subspace(&self, g: &[f64], scaling: &[f64], delta: f64) -> Vec<Vec<f64>> {
        let n = self.n;
        if n == 1 {
            return vec![vec![1.0]];
        }
        let largest = self
            .values
            .iter()
            .fold(0.0_f64, |most, v| most.max(v.abs()));
        let smallest = self.values[n - 1];
        let positive = smallest > -f64::EPSILON * largest;
        let (mut first, second) = if positive {
            let newton = self
                .newton
                .clone()
                .unwrap_or_else(|| self.newton(g, largest));
            if norm(&newton) < delta {
                // Case 0: the Newton step is inside the radius
                return normalized(newton).map_or_else(|| vec![gradient_line(g)], |n| vec![n]);
            }
            // Case 1: the Newton step and the gradient
            (newton, g.to_vec())
        } else {
            // Case 2: the eigenvector of the smallest eigenvalue, whose direction is compatible
            // with the bounds (Coleman and Li, Theorem 5), and the scaling with the signs of the
            // gradient
            let eigenvector: Vec<f64> = (0..n).map(|i| self.vectors[i * n + n - 1]).collect();
            let signs: Vec<f64> = (0..n)
                .map(|i| {
                    let sign = if g[i] > 0.0 {
                        1.0
                    } else if g[i] < 0.0 {
                        -1.0
                    } else {
                        1.0
                    };
                    scaling[i] * sign
                })
                .collect();
            (eigenvector, signs)
        };
        let Some(unit) = normalized(std::mem::take(&mut first)) else {
            return vec![gradient_line(g)];
        };
        let along = dot(&unit, &second);
        let orthogonal: Vec<f64> = second
            .iter()
            .zip(&unit)
            .map(|(s, u)| s - u * along)
            .collect();
        if norm(&orthogonal) > f64::EPSILON
            && let Some(other) = normalized(orthogonal)
        {
            vec![unit, other]
        } else {
            vec![unit]
        }
    }

    /// The Newton step of the smallest norm, `-pinv(B) g`, the eigenvalues below `eps` of the
    /// largest one taken as zero (the cut of `scipy.linalg.lstsq`).
    fn newton(&self, g: &[f64], largest: f64) -> Vec<f64> {
        let n = self.n;
        let cut = f64::EPSILON * largest;
        let mut step = vec![0.0; n];
        for j in 0..n {
            let value = self.values[j];
            if value.abs() <= cut {
                continue;
            }
            let projection: f64 = (0..n).map(|i| self.vectors[i * n + j] * g[i]).sum();
            let coefficient = -projection / value;
            for (i, s) in step.iter_mut().enumerate() {
                *s += coefficient * self.vectors[i * n + j];
            }
        }
        step
    }
}

/// The unit vector of the steepest descent, the subspace of a model without a usable Newton
/// step (a gradient of zero gives the first axis).
fn gradient_line(g: &[f64]) -> Vec<f64> {
    normalized(g.iter().map(|v| -v).collect()).unwrap_or_else(|| {
        let mut axis = vec![0.0; g.len()];
        axis[0] = 1.0;
        axis
    })
}

/// The Euclidean norm.
fn norm(x: &[f64]) -> f64 {
    libm::sqrt(dot(x, x))
}

/// `x / ||x||`, `None` for a norm which is zero or not finite.
fn normalized(x: Vec<f64>) -> Option<Vec<f64>> {
    let length = norm(&x);
    (length > 0.0 && length.is_finite()).then(|| x.iter().map(|v| v / length).collect())
}

/// The exact solution of `min g's + s'Bs/2, ||s|| <= delta` of a small symmetric `B` (`k x k`,
/// row major), fides' `solve_nd_trust_region_subproblem`: the Newton step of a positive
/// definite `B` inside the radius, else the root of the secular equation
/// `1 / ||s(mu)|| - 1 / delta` in the shift `mu` of the eigenvalues from the smallest one, by
/// Newton's method from below and the bisection, else the hard case.
pub(crate) fn solve_exact(b: &[f64], g: &[f64], k: usize, delta: f64) -> Vec<f64> {
    if delta == 0.0 {
        return vec![0.0; k];
    }
    let Ok((values, vectors)) = sbmlsim_stats::linalg::eigh(b, k) else {
        // a model which is not finite: the steepest descent to the radius
        let length = norm(g);
        return if length > 0.0 && length.is_finite() {
            g.iter().map(|v| -v * delta / length).collect()
        } else {
            vec![0.0; k]
        };
    };
    // `w = -V'g`, so that `s(mu) = V (w / (shifted + mu))`
    let w: Vec<f64> = (0..k)
        .map(|j| -(0..k).map(|i| vectors[i * k + j] * g[i]).sum::<f64>())
        .collect();
    let minimum = values[k - 1];
    let shifted: Vec<f64> = values.iter().map(|v| v - minimum).collect();
    let point = |mu: f64| -> Vec<f64> {
        let coefficients: Vec<f64> = (0..k).map(|j| w[j] / (shifted[j] + mu)).collect();
        (0..k)
            .map(|i| (0..k).map(|j| vectors[i * k + j] * coefficients[j]).sum())
            .collect()
    };
    let start = if minimum > 0.0 {
        let s = point(minimum);
        if norm(&s) <= delta * (1.0 + NORM_RTOL) {
            return s;
        }
        minimum
    } else {
        0.0
    };
    let length = |mu: f64| -> f64 {
        libm::sqrt(
            (0..k)
                .map(|j| {
                    let c = w[j] / (shifted[j] + mu);
                    c * c
                })
                .sum(),
        )
    };
    let secular = |mu: f64| 1.0 / length(mu) - 1.0 / delta;
    if secular(start) < 0.0 {
        let lower = (0..k)
            .map(|j| w[j].abs() / delta - shifted[j])
            .fold(start, f64::max);
        let upper = lower.max(norm(&w) / delta);
        let tolerance = (1e-12 * lower).max(f64::MIN_POSITIVE);
        if length(lower).is_finite() {
            // the secular equation is concave and increasing: Newton's iterates from below
            // increase toward the root
            let mut mu = lower;
            for _ in 0..NEWTON_ITERATIONS {
                let size = length(mu);
                let phi = 1.0 / size - 1.0 / delta;
                let slope = (0..k)
                    .map(|j| {
                        let shift = shifted[j] + mu;
                        let c = w[j] / shift;
                        c * c / shift
                    })
                    .sum::<f64>()
                    / (size * size * size);
                if slope.is_nan() || slope <= 0.0 || !phi.is_finite() {
                    break;
                }
                let next = mu - phi / slope;
                let converged = (next - mu).abs() <= tolerance + 1e-12 * mu.abs();
                mu = next;
                if converged {
                    break;
                }
            }
            let s = point(mu);
            if mu.is_finite() && norm(&s) <= delta * (1.0 + NORM_RTOL) {
                return s;
            }
        }
        let root = if secular(upper) <= 0.0 {
            upper
        } else {
            let (mut low, mut high) = (lower, upper);
            for _ in 0..BISECTIONS {
                let middle = 0.5 * (low + high);
                if middle <= low || middle >= high || high - low <= tolerance {
                    break;
                }
                if secular(middle) < 0.0 {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            high
        };
        let s = point(root);
        if root.is_finite() && norm(&s) <= delta * (1.0 + NORM_RTOL) {
            return s;
        }
    }
    // the hard case: the gradient is orthogonal to the eigenspace of the smallest eigenvalue
    let largest = values.iter().fold(0.0_f64, |most, v| most.max(v.abs()));
    let degenerate: Vec<bool> = shifted.iter().map(|s| *s <= EIG_RTOL * largest).collect();
    let coefficients: Vec<f64> = (0..k)
        .map(|j| {
            if degenerate[j] {
                0.0
            } else {
                w[j] / shifted[j]
            }
        })
        .collect();
    let mut s: Vec<f64> = (0..k)
        .map(|i| (0..k).map(|j| vectors[i * k + j] * coefficients[j]).sum())
        .collect();
    let size = norm(&s);
    if size > delta {
        for v in &mut s {
            *v *= delta / size;
        }
    }
    let sigma = libm::sqrt((delta * delta - dot(&s, &s)).max(0.0));
    // the direction of the eigenspace along which the model falls most: the projection of
    // `-g` onto it, else its first eigenvector
    let projected: Vec<f64> = (0..k)
        .map(|i| {
            (0..k)
                .filter(|j| degenerate[*j])
                .map(|j| vectors[i * k + j] * w[j])
                .sum()
        })
        .collect();
    let direction =
        normalized(projected).unwrap_or_else(|| (0..k).map(|i| vectors[i * k + k - 1]).collect());
    for (v, d) in s.iter_mut().zip(&direction) {
        *v += sigma * d;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::{Model, solve_exact};
    use crate::loss::dot;

    /// The value of the model `g's + s'Bs/2`.
    fn value(b: &[f64], g: &[f64], s: &[f64]) -> f64 {
        let n = g.len();
        let bs: Vec<f64> = b.chunks(n).map(|row| dot(row, s)).collect();
        dot(g, s) + 0.5 * dot(s, &bs)
    }

    fn norm(x: &[f64]) -> f64 {
        dot(x, x).sqrt()
    }

    /// The minimum of the model on a fine grid of the disc of radius `delta`, a reference of
    /// the exact solution in two dimensions.
    fn grid_minimum(b: &[f64], g: &[f64], delta: f64) -> f64 {
        let mut best = 0.0_f64;
        let steps = 400;
        for i in 0..=steps {
            for j in 0..=steps {
                let s = [
                    delta * (2.0 * i as f64 / steps as f64 - 1.0),
                    delta * (2.0 * j as f64 / steps as f64 - 1.0),
                ];
                if norm(&s) <= delta {
                    best = best.min(value(b, g, &s));
                }
            }
            for a in 0..steps {
                let angle = 2.0 * std::f64::consts::PI * a as f64 / steps as f64;
                let s = [delta * angle.cos(), delta * angle.sin()];
                best = best.min(value(b, g, &s));
            }
        }
        best
    }

    #[test]
    fn an_interior_newton_step_of_a_positive_definite_model_is_taken() {
        let b = [4.0, 1.0, 1.0, 3.0];
        let g = [1.0, 2.0];
        let s = solve_exact(&b, &g, 2, 10.0);
        // B s = -g
        assert!((4.0 * s[0] + s[1] + 1.0).abs() < 1e-14);
        assert!((s[0] + 3.0 * s[1] + 2.0).abs() < 1e-14);
    }

    #[test]
    fn a_boundary_step_is_the_minimum_on_the_disc() {
        for (b, g, delta) in [
            // positive definite, the Newton step outside
            ([4.0, 1.0, 1.0, 3.0], [1.0, 2.0], 0.1),
            // indefinite
            ([2.0, 0.0, 0.0, -1.0], [1.0, 0.5], 1.0),
            // singular
            ([1.0, 1.0, 1.0, 1.0], [1.0, -0.3], 2.0),
            // negative definite
            ([-1.0, 0.2, 0.2, -3.0], [0.1, 0.1], 0.5),
        ] {
            let s = solve_exact(&b, &g, 2, delta);
            assert!(norm(&s) <= delta * (1.0 + 1e-9), "{s:?} outside {delta}");
            let reference = grid_minimum(&b, &g, delta);
            let found = value(&b, &g, &s);
            assert!(
                found <= reference + 1e-6 * (1.0 + reference.abs()),
                "{b:?} {g:?}: {found} above the grid's {reference}"
            );
        }
    }

    #[test]
    fn the_hard_case_steps_along_the_eigenvector_of_the_smallest_eigenvalue() {
        // the gradient orthogonal to the eigenvector of -2: the step fills the radius along it
        let b = [-2.0, 0.0, 0.0, 1.0];
        let g = [0.0, 1.0];
        let delta = 3.0;
        let s = solve_exact(&b, &g, 2, delta);
        assert!((norm(&s) - delta).abs() < 1e-9, "{s:?}");
        assert!((s[1] + 1.0 / 3.0).abs() < 1e-9, "{s:?}");
        let reference = grid_minimum(&b, &g, delta);
        assert!(value(&b, &g, &s) <= reference + 1e-6);
    }

    #[test]
    fn a_nearly_singular_model_steps_in_the_plane_of_the_newton_step_and_the_gradient() {
        // a valley: one curvature of 1e-12, the gradient mostly along the stiff direction
        let n = 3;
        let b = vec![1.0, 0.0, 0.0, 0.0, 1e-12, 0.0, 0.0, 0.0, 100.0];
        let g = [1.0, 1e-9, 1.0];
        let model = Model::of(b.clone(), n).unwrap();
        let delta = 0.5;
        let s = model.step(&g, &[1.0; 3], delta);
        assert!(norm(&s) <= delta * (1.0 + 1e-9), "{s:?}");
        // a descent step, no worse than the steepest descent to the radius
        let length = norm(&g);
        let cauchy: Vec<f64> = g.iter().map(|v| -v * delta / length).collect();
        assert!(value(&b, &g, &s) < 0.0);
        assert!(value(&b, &g, &s) <= value(&b, &g, &cauchy) + 1e-12);
        // in the span of the Newton step and the gradient
        let newton = [-1.0, -1e3, -0.01];
        let cross = [
            newton[1] * g[2] - newton[2] * g[1],
            newton[2] * g[0] - newton[0] * g[2],
            newton[0] * g[1] - newton[1] * g[0],
        ];
        assert!(
            dot(&cross, &s).abs() < 1e-9 * norm(&cross) * norm(&s),
            "{s:?}"
        );
    }

    #[test]
    fn an_indefinite_model_takes_the_direction_of_negative_curvature() {
        let n = 2;
        let b = vec![1.0, 0.0, 0.0, -1.0];
        let g = [0.5, 0.0];
        let model = Model::of(b.clone(), n).unwrap();
        let s = model.step(&g, &[1.0, 1.0], 1.0);
        assert!((norm(&s) - 1.0).abs() < 1e-9, "{s:?}");
        // the negative curvature is used: the model falls below what the positive part allows
        assert!(value(&b, &g, &s) < -0.125, "{}", value(&b, &g, &s));
    }

    #[test]
    fn an_interior_newton_step_is_the_whole_step() {
        let n = 3;
        let b = vec![2.0, 0.5, 0.0, 0.5, 3.0, 0.1, 0.0, 0.1, 1.0];
        let g = [0.1, -0.2, 0.05];
        let model = Model::of(b.clone(), n).unwrap();
        let s = model.step(&g, &[1.0; 3], 10.0);
        let bs: Vec<f64> = b.chunks(n).map(|row| dot(row, &s)).collect();
        for k in 0..n {
            assert!((bs[k] + g[k]).abs() < 1e-14, "{bs:?}");
        }
    }

    #[test]
    fn a_model_of_rows_takes_the_least_squares_step_of_its_rows() {
        // |A s + f|^2 / 2 of a full rank A: the interior step solves A'A s = -A'f
        let (m, n) = (3, 2);
        let a = vec![1.0, 2.0, 0.5, -1.0, 3.0, 0.25];
        let f = [0.1, -0.2, 0.3];
        let decomposition = crate::svd::svd(&a, m, n).unwrap();
        let uf: Vec<f64> = (0..n)
            .map(|k| (0..m).map(|i| decomposition.u[i * n + k] * f[i]).sum())
            .collect();
        let g: Vec<f64> = (0..n)
            .map(|j| (0..m).map(|i| a[i * n + j] * f[i]).sum())
            .collect();
        let model = Model::of_rows(a.clone(), m, n, &decomposition.s, &decomposition.v, &uf);
        let s = model.step(&g, &[1.0; 2], 100.0);
        let ata = |v: &[f64]| -> Vec<f64> {
            let av: Vec<f64> = a.chunks(n).map(|row| dot(row, v)).collect();
            (0..n)
                .map(|j| (0..m).map(|i| a[i * n + j] * av[i]).sum())
                .collect()
        };
        let bs = ata(&s);
        for k in 0..n {
            assert!((bs[k] + g[k]).abs() < 1e-13, "{bs:?} {g:?}");
        }
        // a rank deficient A: the step of the smallest norm, no step along its null space
        let a = vec![1.0, 1.0, 2.0, 2.0, 0.0, 0.0];
        let decomposition = crate::svd::svd(&a, m, n).unwrap();
        let uf: Vec<f64> = (0..n)
            .map(|k| (0..m).map(|i| decomposition.u[i * n + k] * f[i]).sum())
            .collect();
        let g: Vec<f64> = (0..n)
            .map(|j| (0..m).map(|i| a[i * n + j] * f[i]).sum())
            .collect();
        let model = Model::of_rows(a, m, n, &decomposition.s, &decomposition.v, &uf);
        let s = model.step(&g, &[1.0; 2], 100.0);
        assert!((s[0] - s[1]).abs() < 1e-14, "{s:?}");
        assert!((s[0] - 0.03).abs() < 1e-12, "{s:?}");
    }

    #[test]
    fn a_step_of_one_variable_is_the_one_dimensional_solution() {
        let model = Model::of(vec![2.0], 1).unwrap();
        assert_eq!(model.step(&[4.0], &[1.0], 10.0), vec![-2.0]);
        assert_eq!(model.step(&[4.0], &[1.0], 0.5), vec![-0.5]);
        let flat = Model::of(vec![0.0], 1).unwrap();
        assert_eq!(flat.step(&[-1.0], &[1.0], 0.25), vec![0.25]);
    }
}
