//! The least squares fit of a polynomial chaos expansion to every element of an output, the
//! choice of its degree by the corrected leave-one-out error and the indices of Sobol of its
//! coefficients: `sbmlsim.sensitivity.chaos.fit_chaos` and `PolynomialChaos` of sbmlsim 0.56.
//!
//! The candidate degrees are `1..=degree`, whose bases are the prefixes of the basis of
//! `degree` (ordered by their total degree), so one decomposition of the design matrix of the
//! largest candidate the points support serves every candidate: the thin QR of the first
//! columns of a matrix is the first columns of its `Q` and the leading block of its `R`. A
//! candidate is fitted when the points support it ([`supported`]: [`POINTS_PER_TERM`] points
//! per term and a degree of freedom left) and the leading block of `R` has full rank (no
//! diagonal value at most [`RANK_TOLERANCE`] times the largest); the first candidate which is
//! not ends the candidates.
//!
//! Every element keeps the candidate of the smallest corrected leave-one-out error, the first
//! of equal ones, as the strict comparison of sbmlsim does: the residuals of the fit held out
//! by their leverages, the diagonal of the hat matrix `Q Q'`, their mean square relative to the
//! variance of the element and corrected by `n / (n - p) (1 + tr((R'R)^-1))` for a fit of `p`
//! terms (Chapelle, Vapnik and Bengio 2002; Blatman and Sudret 2010). An element whose values do
//! not vary has an infinite error at every degree and keeps the degree 0 and zero coefficients;
//! a fit in which no element has a finite error is refused.
//!
//! The decomposition is a QR of Householder of this crate (the reflectors of LAPACK's
//! `dlarfg`, applied column by column), not the blocked QR of LAPACK numpy calls: the
//! coefficients agree with numpy's to the rounding of the decomposition (`1e-10` of the largest
//! coefficient on the fixtures of sbmlsim) and are the same bits on every target, natively and
//! in wasm, whatever the threads: every operation runs in a fixed order, a product of two
//! vectors in four fixed partial sums, and the threads split whole columns and whole elements.
//! The variance and the mean squares of an element are summed as numpy sums them (pairwise for
//! an output of one element, in the order of the points for several), so the decision that an
//! element is constant is numpy's, bitwise.

use crate::{Basis, ChaosError, expansion, usable};

/// The smallest number of points per term of the basis of a candidate degree; the
/// leave-one-out error of a fit with fewer points is not informative. The `POINTS_PER_TERM`
/// of sbmlsim.
pub const POINTS_PER_TERM: f64 = 2.0;

/// The relative tolerance of the rank of a design matrix, below which a candidate degree is
/// not fitted: the `RANK_TOLERANCE` of sbmlsim.
pub const RANK_TOLERANCE: f64 = 1e-10;

/// The largest degree of a fit without one, the default of `fit_chaos`.
pub const DEFAULT_DEGREE: i64 = 5;

/// The fewest operations a thread of the decomposition takes, below which a thread costs more
/// than the work it would do.
const WORK_PER_THREAD: usize = 1 << 17;

/// The shape of a sample: its points of a number of inputs and the rows of its values of a
/// number of elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    /// The points, the rows of the points.
    pub points: usize,
    /// The inputs, the columns of the points.
    pub inputs: usize,
    /// The rows of the values, one per point.
    pub rows: usize,
    /// The elements, the columns of the values.
    pub elements: usize,
}

/// The options of a fit, the keyword arguments of `fit_chaos`.
#[derive(Debug, Clone, PartialEq)]
pub struct FitOptions {
    /// The largest total degree of the basis, at least 1.
    pub degree: i64,
    /// The exponent of the hyperbolic truncation, in `(0, 1]`, see [`expansion`].
    pub q: f64,
    /// The largest number of inputs of a term, every number without one.
    pub max_interaction: Option<i64>,
    /// The names of the inputs, `x0..x{d-1}` without them.
    pub parameters: Option<Vec<String>>,
    /// The most threads of the fit; a fit does not depend on them.
    pub threads: usize,
}

impl Default for FitOptions {
    fn default() -> Self {
        Self {
            degree: DEFAULT_DEGREE,
            q: 1.0,
            max_interaction: None,
            parameters: None,
            threads: 1,
        }
    }
}

/// A polynomial chaos expansion of the elements of an output: `PolynomialChaos` of sbmlsim.
///
/// The expansion of every element shares the basis, in which the coefficients of the terms
/// above the degree of an element are zero, so the coefficients are one matrix whatever the
/// degrees are.
#[derive(Debug, Clone, PartialEq)]
pub struct ChaosFit {
    /// The names of the inputs, in the order of the inputs of the basis.
    pub parameters: Vec<String>,
    /// The basis of the largest degree.
    pub basis: Basis,
    /// The terms of the basis of every candidate degree `1..=degree`.
    pub counts: Vec<usize>,
    /// The elements of the output.
    pub elements: usize,
    /// The coefficients, a row per term and a column per element, row major.
    pub coefficients: Vec<f64>,
    /// The corrected leave-one-out error of every element, the share of the variance of its
    /// values the expansion does not predict; infinite for an element whose values do not vary.
    pub loo: Vec<f64>,
    /// The total degree of the basis of every element, 0 for an element no candidate fits.
    pub degree: Vec<u32>,
    /// The corrected leave-one-out error of every candidate degree which was fitted, a row
    /// per candidate from the degree 1 and a column per element, row major.
    pub candidate_loo: Vec<f64>,
}

/// Whether `n` points support a basis of `terms` terms: [`POINTS_PER_TERM`] points per term and
/// a degree of freedom for the correction of the leave-one-out error.
pub fn supported(n: usize, terms: usize) -> bool {
    n as f64 >= POINTS_PER_TERM * terms as f64 && n > terms + 1
}

/// Fits a chaos expansion of every element of an output on the unit cube: `fit_chaos` of
/// sbmlsim.
///
/// `points` are the points of the unit cube, a row of `shape.inputs` coordinates per point,
/// and `values` their values, a row of `shape.elements` values per point, both row major.
///
/// # Errors
///
/// In the order of sbmlsim: a degree below 1, parameters which are not one per input, a basis
/// [`expansion`] refuses, no candidate degree the points support, values of another number of
/// rows than the points and slices which are not of their shapes.
pub fn fit(
    points: &[f64],
    values: &[f64],
    shape: Shape,
    options: &FitOptions,
) -> Result<ChaosFit, ChaosError> {
    let Shape {
        points: n,
        inputs,
        rows,
        elements,
    } = shape;
    for (name, slice, rows, columns) in [
        ("points", points, n, inputs),
        ("values", values, rows, elements),
    ] {
        if rows.checked_mul(columns) != Some(slice.len()) {
            return Err(ChaosError::Shape(format!(
                "The {name} of {} values are not {rows} rows of {columns}.",
                slice.len()
            )));
        }
    }
    if options.degree < 1 {
        return Err(ChaosError::Degree(options.degree));
    }
    let parameters = match &options.parameters {
        Some(names) => names.clone(),
        None => (0..inputs).map(|k| format!("x{k}")).collect(),
    };
    if parameters.len() != inputs {
        return Err(ChaosError::Parameters {
            inputs,
            parameters: sbmlsim_stats::python::python_str_list(&parameters),
        });
    }
    let cap = match options.max_interaction {
        None => None,
        Some(cap) if cap < 1 => return Err(ChaosError::Interaction(cap)),
        Some(cap) => Some(usize::try_from(cap).unwrap_or(usize::MAX)),
    };
    // a degree past the integers of u32 has more terms than any basis is allowed
    let degree = u32::try_from(options.degree).unwrap_or(u32::MAX);
    let basis = expansion(inputs, degree, options.q, cap)?;
    let totals: Vec<u32> = (0..basis.len())
        .map(|term| basis.term(term).iter().map(|&(_, a)| a).sum())
        .collect();
    let counts: Vec<usize> = (1..=degree)
        .map(|candidate| totals.iter().filter(|&&total| total <= candidate).count())
        .collect();
    // one decomposition for every candidate degree, of the largest basis the points support:
    // the candidates after it are refused by the same budget
    let largest = counts
        .iter()
        .copied()
        .filter(|&terms| supported(n, terms))
        .max()
        .unwrap_or(0);
    if largest == 0 {
        return Err(ChaosError::Unsupported(n));
    }
    if rows != n {
        return Err(ChaosError::Rows {
            points: n,
            values: rows,
        });
    }
    let threads = usable(options.threads);
    let design = basis.prefix(largest).design_matrix(points, threads)?;
    let qr = Qr::of(&design, n, largest, threads);
    // the candidates up to the first the points do not support or whose block of R has no
    // full rank, as sbmlsim breaks there
    let mut fitted: Vec<usize> = Vec::new();
    for &terms in &counts {
        if !supported(n, terms) || !qr.full_rank(terms) {
            break;
        }
        fitted.push(terms);
    }
    let fit = qr.fit(values, elements, &fitted, threads);
    if !fit.loo.iter().any(|loo| loo.is_finite()) {
        return Err(ChaosError::Unsupported(n));
    }
    let mut coefficients = vec![0.0; basis.len() * elements];
    for (element, solved) in fit.solved.iter().enumerate() {
        for (term, &c) in solved.iter().enumerate() {
            coefficients[term * elements + element] = c;
        }
    }
    Ok(ChaosFit {
        parameters,
        basis,
        counts,
        elements,
        coefficients,
        loo: fit.loo,
        degree: fit.degree,
        candidate_loo: fit.candidate_loo,
    })
}

impl ChaosFit {
    /// The candidate degrees which were fitted, the rows of [`ChaosFit::candidate_loo`].
    pub fn candidates(&self) -> usize {
        self.candidate_loo
            .len()
            .checked_div(self.elements)
            .unwrap_or(0)
    }

    /// The mean of every element, the coefficient of the constant term.
    pub fn mean(&self) -> Vec<f64> {
        self.coefficients[..self.elements].to_vec()
    }

    /// The variance of every element, the sum of the squares of the other coefficients in the
    /// order of the terms.
    pub fn variance(&self) -> Vec<f64> {
        let mut variance = vec![0.0; self.elements];
        for row in self.coefficients.chunks(self.elements.max(1)).skip(1) {
            for (v, &c) in variance.iter_mut().zip(row) {
                *v += c * c;
            }
        }
        variance
    }

    /// The first order index of every input, a row per input and a column per element: the
    /// share of the variance of the terms which read the input alone, 0 of an element without
    /// variance.
    pub fn first_order(&self) -> Vec<f64> {
        self.shares(|term, input| {
            let factors = self.basis.term(term);
            factors.len() == 1 && factors[0].0 as usize == input
        })
    }

    /// The total index of every input, a row per input and a column per element: the share of
    /// the variance of the terms which read the input, 0 of an element without variance.
    pub fn total_order(&self) -> Vec<f64> {
        self.shares(|term, input| {
            self.basis
                .term(term)
                .iter()
                .any(|&(read, _)| read as usize == input)
        })
    }

    /// The interaction of every pair of inputs, over `(input, input, element)` row major: the
    /// share of the variance of the terms which read the two inputs and no other for the pairs
    /// `i < j`, `NaN` on and below the diagonal, as the second order indices of a Sobol
    /// analysis.
    pub fn second_order(&self) -> Vec<f64> {
        let (d, e) = (self.basis.inputs(), self.elements);
        let mut out = vec![f64::NAN; d * d * e];
        for i in 0..d {
            for j in i + 1..d {
                out[(i * d + j) * e..][..e].fill(0.0);
            }
        }
        for term in 0..self.basis.len() {
            if let &[(i, _), (j, _)] = self.basis.term(term) {
                let at = (i as usize * d + j as usize) * e;
                for (element, value) in out[at..][..e].iter_mut().enumerate() {
                    let c = self.coefficients[term * e + element];
                    *value += c * c;
                }
            }
        }
        let variance = self.variance();
        for i in 0..d {
            for j in i + 1..d {
                for (value, &v) in out[(i * d + j) * e..][..e].iter_mut().zip(&variance) {
                    *value = if v > 0.0 { *value / v } else { 0.0 };
                }
            }
        }
        out
    }

    /// The values of the expansion of every element at points of the unit cube, a row of the
    /// inputs per point: a row per point and a column per element, see [`Basis::predict`].
    ///
    /// # Errors
    ///
    /// For points which are no whole number of rows of the inputs.
    pub fn predict(&self, points: &[f64], threads: usize) -> Result<Vec<f64>, ChaosError> {
        self.basis
            .predict(points, &self.coefficients, self.elements, threads)
    }

    /// The share of the variance of the terms of a mask of a term and an input, over `(input,
    /// element)`: the squares of the coefficients of the terms in their order but the constant
    /// one, relative to the variance, 0 without variance.
    fn shares(&self, mask: impl Fn(usize, usize) -> bool) -> Vec<f64> {
        let (d, e) = (self.basis.inputs(), self.elements);
        let variance = self.variance();
        let mut out = vec![0.0; d * e];
        for (input, row) in out.chunks_mut(e.max(1)).enumerate().take(d) {
            for term in 1..self.basis.len() {
                if !mask(term, input) {
                    continue;
                }
                for (value, &c) in row.iter_mut().zip(&self.coefficients[term * e..][..e]) {
                    *value += c * c;
                }
            }
            for (value, &v) in row.iter_mut().zip(&variance) {
                *value = if v > 0.0 { *value / v } else { 0.0 };
            }
        }
        out
    }
}

/// The product of two vectors of the same length in four partial sums of the positions modulo
/// four, added as `(s0 + s1) + (s2 + s3)` and then the rest in order: a fixed order of the
/// operations, so the same bits on every target.
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut s = [0.0; 4];
    let (chunks_a, rest_a) = a.as_chunks::<4>();
    let (chunks_b, rest_b) = b.as_chunks::<4>();
    for (x, y) in chunks_a.iter().zip(chunks_b) {
        for k in 0..4 {
            s[k] += x[k] * y[k];
        }
    }
    let mut sum = (s[0] + s[1]) + (s[2] + s[3]);
    for (x, y) in rest_a.iter().zip(rest_b) {
        sum += x * y;
    }
    sum
}

/// The sum of values as numpy's `add.reduce` over the axis of the points sums a column of them:
/// pairwise (`pairwise_sum` of numpy: eight partial sums in blocks of up to 128 values, halves of
/// a multiple of eight above) where the column is contiguous, the one column of an output of one
/// element, and in the order of the points where it is strided, a column of several.
fn numpy_sum(values: &[f64], pairwise: bool) -> f64 {
    if pairwise {
        pairwise_sum(values)
    } else {
        values.iter().fold(0.0, |sum, &x| sum + x)
    }
}

/// `pairwise_sum` of numpy for doubles.
fn pairwise_sum(a: &[f64]) -> f64 {
    let n = a.len();
    if n < 8 {
        a.iter().fold(0.0, |sum, &x| sum + x)
    } else if n <= 128 {
        let mut r = [0.0; 8];
        r.copy_from_slice(&a[..8]);
        let blocks = n - n % 8;
        for chunk in a[8..blocks].as_chunks::<8>().0 {
            for (rj, &x) in r.iter_mut().zip(chunk) {
                *rj += x;
            }
        }
        let mut sum = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        for &x in &a[blocks..] {
            sum += x;
        }
        sum
    } else {
        let half = n / 2;
        let half = half - half % 8;
        pairwise_sum(&a[..half]) + pairwise_sum(&a[half..])
    }
}

/// Applies the reflector `I - tau v v'` (`v[0] = 1` implied) to the columns of `columns`, each
/// of the length of `v`, on at most `threads` threads.
fn reflect(v: &[f64], tau: f64, columns: &mut [f64], stride: usize, offset: usize, threads: usize) {
    let apply = |chunk: &mut [f64]| {
        for column in chunk.chunks_mut(stride) {
            let x = &mut column[offset..];
            let w = tau * (x[0] + dot(&v[1..], &x[1..]));
            x[0] -= w;
            for (xi, &vi) in x[1..].iter_mut().zip(&v[1..]) {
                *xi -= w * vi;
            }
        }
    };
    let count = columns.len() / stride;
    let threads = threads
        .min((count * v.len() * 4).div_ceil(WORK_PER_THREAD))
        .min(count)
        .max(1);
    if threads == 1 {
        apply(columns);
        return;
    }
    let per_thread = count.div_ceil(threads) * stride;
    std::thread::scope(|scope| {
        for chunk in columns.chunks_mut(per_thread) {
            let apply = &apply;
            scope.spawn(move || apply(chunk));
        }
    });
}

/// The thin QR of Householder of a design matrix of `n` rows and `p` columns.
struct Qr {
    n: usize,
    p: usize,
    /// `R`, column major, the upper triangle of `p x p`.
    r: Vec<f64>,
    /// The thin `Q`, column major, `n x p`.
    q: Vec<f64>,
}

/// What the fit of every element gives.
struct ElementFits {
    loo: Vec<f64>,
    degree: Vec<u32>,
    candidate_loo: Vec<f64>,
    /// The coefficients of the chosen candidate of every element, its terms only.
    solved: Vec<Vec<f64>>,
}

impl Qr {
    /// The decomposition of the row-major `n x p` matrix `x`.
    fn of(x: &[f64], n: usize, p: usize, threads: usize) -> Qr {
        // column major, so a column is a contiguous vector
        let mut a = vec![0.0; n * p];
        for (i, row) in x.chunks(p.max(1)).enumerate() {
            for (j, &value) in row.iter().enumerate() {
                a[j * n + i] = value;
            }
        }
        let mut taus = vec![0.0; p];
        for k in 0..p {
            let (head, tail) = a.split_at_mut((k + 1) * n);
            let column = &mut head[k * n + k..];
            let alpha = column[0];
            let sigma = dot(&column[1..], &column[1..]);
            // the reflector of `dlarfg`: none for a column which is zero below the diagonal
            if sigma == 0.0 {
                continue;
            }
            // the norm without the scaling of `dlarfg` against an overflow of its squares: the
            // values of a design matrix are products of orthonormal Legendre polynomials of the
            // unit cube, bounded by `sqrt(2k + 1)` per factor, far from it
            let norm = (alpha * alpha + sigma).sqrt();
            let beta = if alpha >= 0.0 { -norm } else { norm };
            taus[k] = (beta - alpha) / beta;
            let scale = 1.0 / (alpha - beta);
            column[1..].iter_mut().for_each(|value| *value *= scale);
            column[0] = beta;
            let v: Vec<f64> = std::iter::once(1.0)
                .chain(column[1..].iter().copied())
                .collect();
            reflect(&v, taus[k], tail, n, k, threads);
        }
        let mut r = vec![0.0; p * p];
        for j in 0..p {
            r[j * p..j * p + j + 1].copy_from_slice(&a[j * n..j * n + j + 1]);
        }
        // Q = H_0 ... H_{p-1} [I; 0], the reflectors applied backwards
        let mut q = vec![0.0; n * p];
        for j in 0..p {
            q[j * n + j] = 1.0;
        }
        for k in (0..p).rev() {
            if taus[k] == 0.0 {
                continue;
            }
            let v: Vec<f64> = std::iter::once(1.0)
                .chain(a[k * n + k + 1..(k + 1) * n].iter().copied())
                .collect();
            reflect(&v, taus[k], &mut q[k * n..], n, k, threads);
        }
        Qr { n, p, r, q }
    }

    /// Whether the leading block of `terms` columns of `R` has full rank: no absolute value of
    /// its diagonal at most [`RANK_TOLERANCE`] times the largest. A diagonal with a `NaN` (of
    /// points which are not numbers) is taken as numpy's minimum takes it, which is `NaN` and
    /// not at most anything.
    fn full_rank(&self, terms: usize) -> bool {
        let diagonal: Vec<f64> = (0..terms).map(|k| self.r[k * self.p + k].abs()).collect();
        if diagonal.iter().any(|x| x.is_nan()) {
            return true;
        }
        let smallest = diagonal.iter().copied().fold(f64::INFINITY, f64::min);
        let largest = diagonal.iter().copied().fold(0.0, f64::max);
        smallest > RANK_TOLERANCE * largest
    }

    /// The sum of the squares of the inverse of the leading block of every size up to `terms`
    /// of `R`: a column of the inverse of an upper triangular matrix is the one of its leading
    /// block, so the squares are summed column by column.
    fn inverse_squares(&self, terms: usize) -> Vec<f64> {
        let p = self.p;
        let mut sums = Vec::with_capacity(terms);
        let mut total = 0.0;
        let mut x = vec![0.0; terms];
        for j in 0..terms {
            // the column j of the inverse, by back substitution of R x = e_j
            x[j] = 1.0 / self.r[j * p + j];
            for i in (0..j).rev() {
                let mut s = 0.0;
                for k in i + 1..=j {
                    s += self.r[k * p + i] * x[k];
                }
                x[i] = -s / self.r[i * p + i];
            }
            total += x[..=j].iter().map(|v| v * v).sum::<f64>();
            sums.push(total);
        }
        sums
    }

    /// Fits every element of the row-major `n x elements` values with the candidates of
    /// `fitted` terms, on at most `threads` threads.
    fn fit(
        &self,
        values: &[f64],
        elements: usize,
        fitted: &[usize],
        threads: usize,
    ) -> ElementFits {
        let n = self.n;
        let largest = fitted.last().copied().unwrap_or(0);
        let squares = self.inverse_squares(largest);
        let factors: Vec<f64> = fitted
            .iter()
            .map(|&terms| (n as f64 / (n - terms) as f64) * (1.0 + squares[terms - 1]))
            .collect();
        // the leverages of the points for every candidate, the diagonal of `Q Q'` of its columns
        let mut leverages = vec![0.0; fitted.len() * n];
        let mut leverage = vec![0.0; n];
        let mut from = 0;
        for (c, &terms) in fitted.iter().enumerate() {
            for column in from..terms {
                for (h, &qi) in leverage.iter_mut().zip(&self.q[column * n..][..n]) {
                    *h += qi * qi;
                }
            }
            from = terms;
            leverages[c * n..][..n].copy_from_slice(&leverage);
        }
        let held: Vec<f64> = leverages
            .iter()
            .map(|&h| (1.0 - h).max(f64::EPSILON))
            .collect();
        let work = n * largest.max(1) * 4;
        let threads = threads
            .min((elements * work).div_ceil(WORK_PER_THREAD))
            .min(elements)
            .max(1);
        let one = |range: std::ops::Range<usize>| -> Vec<ElementFit> {
            let mut y = vec![0.0; n];
            range
                .map(|element| {
                    for (i, yi) in y.iter_mut().enumerate() {
                        *yi = values[i * elements + element];
                    }
                    self.element(&y, fitted, &factors, &held, elements == 1)
                })
                .collect()
        };
        let per_element: Vec<ElementFit> = if threads == 1 {
            one(0..elements)
        } else {
            let per_thread = elements.div_ceil(threads);
            std::thread::scope(|scope| {
                let handles: Vec<_> = (0..elements)
                    .step_by(per_thread)
                    .map(|low| {
                        let one = &one;
                        scope.spawn(move || one(low..(low + per_thread).min(elements)))
                    })
                    .collect();
                handles
                    .into_iter()
                    .flat_map(|handle| handle.join().expect("a thread of the fit"))
                    .collect()
            })
        };
        let mut fits = ElementFits {
            loo: Vec::with_capacity(elements),
            degree: Vec::with_capacity(elements),
            candidate_loo: vec![0.0; fitted.len() * elements],
            solved: Vec::with_capacity(elements),
        };
        for (element, fit) in per_element.into_iter().enumerate() {
            for (c, &loo) in fit.candidates.iter().enumerate() {
                fits.candidate_loo[c * elements + element] = loo;
            }
            fits.loo.push(fit.loo);
            fits.degree.push(fit.degree);
            fits.solved.push(fit.coefficients);
        }
        fits
    }

    /// The fit of one element of the values `y`, one per point.
    ///
    /// `pairwise` is whether numpy reduces the values of the element pairwise, which it does for
    /// the one column of an output of one element, and in the order of the points otherwise.
    fn element(
        &self,
        y: &[f64],
        fitted: &[usize],
        factors: &[f64],
        held: &[f64],
        pairwise: bool,
    ) -> ElementFit {
        let n = self.n;
        let largest = fitted.last().copied().unwrap_or(0);
        // the variance of numpy, `y.var(axis=0)`: the mean, then the mean square of the
        // deviations, summed as numpy sums them, so an element is constant (an infinite error)
        // exactly where its variance of numpy is zero, also of a constant whose sum is inexact
        let mean = numpy_sum(y, pairwise) / n as f64;
        let mut squares: Vec<f64> = y.iter().map(|&v| (v - mean) * (v - mean)).collect();
        let variance = numpy_sum(&squares, pairwise) / n as f64;
        let z: Vec<f64> = (0..largest)
            .map(|column| dot(&self.q[column * n..][..n], y))
            .collect();
        let mut prediction = vec![0.0; n];
        let mut candidates = Vec::with_capacity(fitted.len());
        let (mut best, mut chosen) = (f64::INFINITY, None);
        let mut from = 0;
        for (c, &terms) in fitted.iter().enumerate() {
            for column in from..terms {
                let zk = z[column];
                for (value, &qi) in prediction.iter_mut().zip(&self.q[column * n..][..n]) {
                    *value += qi * zk;
                }
            }
            from = terms;
            for (((square, &yi), &fi), &hi) in squares
                .iter_mut()
                .zip(y)
                .zip(&prediction)
                .zip(&held[c * n..][..n])
            {
                let held_out = (yi - fi) / hi;
                *square = held_out * held_out;
            }
            let error = numpy_sum(&squares, pairwise) / n as f64;
            let loo = if variance > 0.0 {
                factors[c] * error / variance
            } else {
                f64::INFINITY
            };
            candidates.push(loo);
            if loo < best {
                best = loo;
                chosen = Some(c);
            }
        }
        let (degree, coefficients) = match chosen {
            None => (0, Vec::new()),
            Some(c) => (c as u32 + 1, self.solve(&z[..fitted[c]])),
        };
        ElementFit {
            loo: best,
            degree,
            candidates,
            coefficients,
        }
    }

    /// The solution `x` of `R x = z` of the leading block of the length of `z`, by back
    /// substitution.
    fn solve(&self, z: &[f64]) -> Vec<f64> {
        let p = self.p;
        let terms = z.len();
        let mut x = vec![0.0; terms];
        for i in (0..terms).rev() {
            let mut s = z[i];
            for k in i + 1..terms {
                s -= self.r[k * p + i] * x[k];
            }
            x[i] = s / self.r[i * p + i];
        }
        x
    }
}

/// The fit of one element.
struct ElementFit {
    loo: f64,
    degree: u32,
    candidates: Vec<f64>,
    coefficients: Vec<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Points of the unit cube of a Kronecker sequence: the coordinate `j` of the point `k` is
    /// the fraction of `(k + 0.5) sqrt(p_j)` of the prime `p_j`, so the inputs are independent.
    fn points(n: usize, d: usize) -> Vec<f64> {
        const PRIMES: [f64; 8] = [2.0, 3.0, 5.0, 7.0, 11.0, 13.0, 17.0, 19.0];
        (0..n * d)
            .map(|at| ((at / d) as f64 + 0.5) * PRIMES[at % d].sqrt())
            .map(f64::fract)
            .collect()
    }

    #[test]
    fn a_polynomial_of_the_basis_is_fitted_exactly() {
        // y = 1 + 2 P1(u0) + 0.5 P1(u0) P1(u1), the degree 2 of two inputs
        let (n, d) = (40, 2);
        let u = points(n, d);
        let p1 = |x: f64| 3.0_f64.sqrt() * (2.0 * x - 1.0);
        let y: Vec<f64> = u
            .chunks(2)
            .map(|x| 1.0 + 2.0 * p1(x[0]) + 0.5 * p1(x[0]) * p1(x[1]))
            .collect();
        let shape = Shape {
            points: n,
            inputs: d,
            rows: n,
            elements: 1,
        };
        let options = FitOptions {
            degree: 3,
            ..FitOptions::default()
        };
        let chaos = fit(&u, &y, shape, &options).unwrap();
        // the terms (0,0), (1,0), (0,1), (2,0), (1,1), (0,2), ...
        let expected = [1.0, 2.0, 0.0, 0.0, 0.5, 0.0];
        for (term, &c) in expected.iter().enumerate() {
            assert!((chaos.coefficients[term] - c).abs() < 1e-12, "term {term}");
        }
        assert!((chaos.mean()[0] - 1.0).abs() < 1e-12);
        assert!((chaos.variance()[0] - 4.25).abs() < 1e-12);
        let s1 = chaos.first_order();
        assert!((s1[0] - 4.0 / 4.25).abs() < 1e-12 && s1[1].abs() < 1e-12);
        let s2 = chaos.second_order();
        assert!((s2[1] - 0.25 / 4.25).abs() < 1e-12);
        assert!(s2[0].is_nan() && s2[2].is_nan() && s2[3].is_nan());
    }

    #[test]
    fn the_reflectors_give_an_orthonormal_q_and_r() {
        let (n, p) = (30, 7);
        let x: Vec<f64> = points(n, p).iter().map(|u| u * u - 0.3).collect();
        let qr = Qr::of(&x, n, p, 1);
        for i in 0..p {
            for j in 0..p {
                let g = dot(&qr.q[i * n..][..n], &qr.q[j * n..][..n]);
                let expected = if i == j { 1.0 } else { 0.0 };
                assert!((g - expected).abs() < 1e-13, "Q'Q[{i}, {j}] = {g}");
            }
        }
        for i in 0..n {
            for j in 0..p {
                let qr_ij: f64 = (0..=j).map(|k| qr.q[k * n + i] * qr.r[j * p + k]).sum();
                assert!((qr_ij - x[i * p + j]).abs() < 1e-13);
            }
        }
    }

    #[test]
    fn shapes_and_options_which_do_not_fit_are_refused() {
        let u = points(50, 2);
        let y = vec![0.0; 50];
        let shape = Shape {
            points: 50,
            inputs: 2,
            rows: 50,
            elements: 1,
        };
        let fails = |options: FitOptions, shape: Shape| fit(&u, &y, shape, &options).unwrap_err();
        assert_eq!(
            fails(
                FitOptions {
                    max_interaction: Some(-1),
                    ..FitOptions::default()
                },
                shape
            ),
            ChaosError::Interaction(-1)
        );
        assert!(matches!(
            fails(FitOptions::default(), Shape { rows: 49, ..shape }),
            ChaosError::Shape(_)
        ));
        // every element constant: no element has a finite error
        assert_eq!(
            fails(FitOptions::default(), shape),
            ChaosError::Unsupported(50)
        );
    }
}
