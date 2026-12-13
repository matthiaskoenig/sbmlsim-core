//! The factorization against a dense LU with partial pivoting on random sparse matrices:
//! full and zero diagonals, reducible patterns, singular matrices, refactorizations after the
//! values changed, the transposed solve and the condition estimates.

use sbmlsim_sparse_lu::{Error, Natural, Numeric, Options, Ordering, Symbolic};

/// splitmix64, a small deterministic generator for the matrices of the tests.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    fn uniform(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A value of a random sign and a random magnitude over about `decades` decades around 1,
    /// scaled by an exact power of two (the same bits on every target, unlike `powf`).
    fn value(&mut self, decades: f64) -> f64 {
        let sign = if self.next() & 1 == 0 { 1.0 } else { -1.0 };
        let exponent = (decades * std::f64::consts::LOG2_10 * (self.uniform() - 0.5)).round();
        sign * (0.1 + self.uniform()) * 2f64.powi(exponent as i32)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn permutation(&mut self, n: usize) -> Vec<usize> {
        let mut perm: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            perm.swap(i, self.below(i + 1));
        }
        perm
    }
}

/// A sparse matrix as CSC with its dense copy.
#[derive(Clone)]
struct Matrix {
    n: usize,
    colptr: Vec<i32>,
    rowind: Vec<i32>,
    values: Vec<f64>,
}

impl Matrix {
    /// The matrix of the entries `(row, col, value)`, the later of two equal positions kept.
    fn from_entries(n: usize, entries: &[(usize, usize, f64)]) -> Matrix {
        let mut dense: Vec<Option<f64>> = vec![None; n * n];
        for &(r, c, v) in entries {
            dense[c * n + r] = Some(v);
        }
        let mut colptr = vec![0i32];
        let (mut rowind, mut values) = (Vec::new(), Vec::new());
        for c in 0..n {
            for r in 0..n {
                if let Some(v) = dense[c * n + r] {
                    rowind.push(r as i32);
                    values.push(v);
                }
            }
            colptr.push(rowind.len() as i32);
        }
        Matrix {
            n,
            colptr,
            rowind,
            values,
        }
    }

    /// The same pattern with the rows of every column in reverse order (unsorted rows).
    fn jumbled(&self) -> Matrix {
        let mut m = self.clone();
        for c in 0..self.n {
            let (s, e) = (m.colptr[c] as usize, m.colptr[c + 1] as usize);
            m.rowind[s..e].reverse();
            m.values[s..e].reverse();
        }
        m
    }

    fn dense(&self) -> Vec<f64> {
        let n = self.n;
        let mut a = vec![0.0; n * n];
        for c in 0..n {
            for p in self.colptr[c] as usize..self.colptr[c + 1] as usize {
                a[self.rowind[p] as usize * n + c] = self.values[p];
            }
        }
        a
    }

    fn multiply(&self, x: &[f64]) -> Vec<f64> {
        let mut y = vec![0.0; self.n];
        for c in 0..self.n {
            for p in self.colptr[c] as usize..self.colptr[c + 1] as usize {
                y[self.rowind[p] as usize] += self.values[p] * x[c];
            }
        }
        y
    }

    fn multiply_transposed(&self, x: &[f64]) -> Vec<f64> {
        let mut y = vec![0.0; self.n];
        for (c, slot) in y.iter_mut().enumerate() {
            for p in self.colptr[c] as usize..self.colptr[c + 1] as usize {
                *slot += self.values[p] * x[self.rowind[p] as usize];
            }
        }
        y
    }

    fn analyze(&self) -> Result<Symbolic, Error> {
        Symbolic::analyze(self.n, &self.colptr, &self.rowind, &mut Natural)
    }

    fn one_norm(&self) -> f64 {
        (0..self.n)
            .map(|c| {
                (self.colptr[c] as usize..self.colptr[c + 1] as usize)
                    .map(|p| self.values[p].abs())
                    .sum::<f64>()
            })
            .fold(0.0, f64::max)
    }
}

/// The dense LU with partial pivoting of a row-major matrix: the solution of `A x = b`, or
/// `None` when a pivot is zero.
fn dense_solve(n: usize, a: &[f64], b: &[f64]) -> Option<Vec<f64>> {
    let mut a = a.to_vec();
    let mut x = b.to_vec();
    for k in 0..n {
        let p = (k..n).max_by(|&i, &j| a[i * n + k].abs().total_cmp(&a[j * n + k].abs()))?;
        if a[p * n + k] == 0.0 {
            return None;
        }
        for j in 0..n {
            a.swap(k * n + j, p * n + j);
        }
        x.swap(k, p);
        for i in k + 1..n {
            let f = a[i * n + k] / a[k * n + k];
            for j in k..n {
                a[i * n + j] -= f * a[k * n + j];
            }
            x[i] -= f * x[k];
        }
    }
    for k in (0..n).rev() {
        let mut s = x[k];
        for j in k + 1..n {
            s -= a[k * n + j] * x[j];
        }
        x[k] = s / a[k * n + k];
    }
    Some(x)
}

/// The exact condition number in the 1-norm from the dense inverse (Gauss-Jordan with partial
/// pivoting on the matrix and the identity beside it).
fn dense_condition(m: &Matrix) -> f64 {
    let n = m.n;
    let mut a = m.dense();
    let mut inverse = vec![0.0; n * n];
    for i in 0..n {
        inverse[i * n + i] = 1.0;
    }
    for k in 0..n {
        let p = (k..n)
            .max_by(|&i, &j| a[i * n + k].abs().total_cmp(&a[j * n + k].abs()))
            .unwrap();
        for j in 0..n {
            a.swap(k * n + j, p * n + j);
            inverse.swap(k * n + j, p * n + j);
        }
        let pivot = a[k * n + k];
        for j in 0..n {
            a[k * n + j] /= pivot;
            inverse[k * n + j] /= pivot;
        }
        for i in 0..n {
            if i == k {
                continue;
            }
            let f = a[i * n + k];
            if f == 0.0 {
                continue;
            }
            for j in 0..n {
                a[i * n + j] -= f * a[k * n + j];
                inverse[i * n + j] -= f * inverse[k * n + j];
            }
        }
    }
    let inverse_norm = (0..n)
        .map(|j| (0..n).map(|i| inverse[i * n + j].abs()).sum::<f64>())
        .fold(0.0, f64::max);
    m.one_norm() * inverse_norm
}

fn max_abs(v: &[f64]) -> f64 {
    v.iter().fold(0.0, |m, x| m.max(x.abs()))
}

/// Factorizes, solves `A x = b` and `A^T x = b` for a random `b` and checks the residuals
/// against the scale of the matrix and the solution; gives the factorization.
fn check_solves(m: &Matrix, random: &mut Random) -> (Symbolic, Numeric) {
    let symbolic = m.analyze().unwrap();
    let mut numeric = Numeric::new();
    numeric
        .factor(&symbolic, &m.values, &Options::default())
        .unwrap();
    check_with(m, &mut numeric, random);
    (symbolic, numeric)
}

fn check_with(m: &Matrix, numeric: &mut Numeric, random: &mut Random) {
    let n = m.n;
    let b: Vec<f64> = (0..n).map(|_| random.value(2.0)).collect();
    let condition = dense_condition(m);
    let reference = dense_solve(n, &m.dense(), &b).unwrap();
    let mut x = b.clone();
    numeric.solve(&mut x).unwrap();
    let residual: Vec<f64> = m.multiply(&x).iter().zip(&b).map(|(y, b)| y - b).collect();
    let scale = m.one_norm() * max_abs(&x) + max_abs(&b);
    assert!(
        max_abs(&residual) <= 1e-13 * n as f64 * scale,
        "residual {} of n = {n}",
        max_abs(&residual) / scale
    );
    let error = x
        .iter()
        .zip(&reference)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max);
    assert!(
        error <= 1e-12 * condition * max_abs(&reference),
        "error {error} with the condition {condition}"
    );
    let mut t = b.clone();
    numeric.solve_transposed(&mut t).unwrap();
    let residual: Vec<f64> = m
        .multiply_transposed(&t)
        .iter()
        .zip(&b)
        .map(|(y, b)| y - b)
        .collect();
    let scale = m.one_norm() * max_abs(&t) + max_abs(&b);
    assert!(max_abs(&residual) <= 1e-13 * n as f64 * scale);
}

/// A random matrix of order `n` with about `per_column` entries per column besides the
/// diagonal (kept with `diagonal`), values over `decades` decades.
fn random_matrix(
    random: &mut Random,
    n: usize,
    per_column: usize,
    diagonal: bool,
    decades: f64,
) -> Matrix {
    let mut entries = Vec::new();
    for c in 0..n {
        if diagonal {
            entries.push((
                c,
                c,
                random.value(decades) + if random.uniform() < 0.5 { 4.0 } else { 0.0 },
            ));
        }
        for _ in 0..per_column {
            entries.push((random.below(n), c, random.value(decades)));
        }
    }
    Matrix::from_entries(n, &entries)
}

/// The rows and the columns of `m` permuted.
fn permuted(m: &Matrix, rows: &[usize], cols: &[usize]) -> Matrix {
    let mut entries = Vec::new();
    for c in 0..m.n {
        for p in m.colptr[c] as usize..m.colptr[c + 1] as usize {
            entries.push((rows[m.rowind[p] as usize], cols[c], m.values[p]));
        }
    }
    Matrix::from_entries(m.n, &entries)
}

/// Whether the matrix is numerically nonsingular enough to compare with the dense solution.
fn well_conditioned(m: &Matrix) -> bool {
    dense_solve(m.n, &m.dense(), &vec![1.0; m.n]).is_some() && dense_condition(m) < 1e10
}

#[test]
fn random_matrices_with_a_full_diagonal_agree_with_the_dense_lu() {
    let mut random = Random(1);
    let mut checked = 0;
    for n in [1, 2, 3, 5, 8, 13, 21, 40, 64, 100] {
        for per_column in [0, 1, 2, 4] {
            for decades in [0.0, 4.0] {
                let m = random_matrix(&mut random, n, per_column, true, decades);
                if !well_conditioned(&m) {
                    continue;
                }
                check_solves(&m, &mut random);
                check_solves(&m.jumbled(), &mut random);
                checked += 1;
            }
        }
    }
    assert!(checked > 60, "{checked}");
}

#[test]
fn random_matrices_without_a_diagonal_need_the_transversal() {
    let mut random = Random(2);
    let mut checked = 0;
    for n in [2, 3, 7, 16, 33, 80] {
        for per_column in [1, 2, 3] {
            let m = random_matrix(&mut random, n, per_column, true, 1.0);
            let rows = random.permutation(n);
            let cols = random.permutation(n);
            let m = permuted(&m, &rows, &(0..n).collect::<Vec<_>>());
            let m = permuted(&m, &(0..n).collect::<Vec<_>>(), &cols);
            if !well_conditioned(&m) {
                continue;
            }
            let (symbolic, _) = check_solves(&m, &mut random);
            assert_eq!(symbolic.structural_rank(), n);
            checked += 1;
        }
    }
    assert!(checked > 12, "{checked}");
}

#[test]
fn reducible_matrices_have_their_blocks() {
    let mut random = Random(3);
    for (sizes, per_column) in [
        (vec![1, 1, 1, 1], 1),
        (vec![3, 1, 4, 1, 5], 2),
        (vec![10, 10, 10], 3),
        (vec![1; 30], 2),
        (vec![2, 7, 1, 1, 20, 3], 2),
    ] {
        // an upper block triangular matrix with irreducible diagonal blocks (a cycle through
        // every block), then permuted
        let n: usize = sizes.iter().sum();
        let mut entries = Vec::new();
        let mut start = 0;
        for &size in &sizes {
            for i in 0..size {
                let c = start + i;
                entries.push((c, c, 3.0 + random.uniform()));
                if size > 1 {
                    entries.push((start + (i + 1) % size, c, random.value(1.0)));
                }
                for _ in 0..per_column {
                    // above or within the block: rows up to the end of the block
                    let r = random.below(start + size);
                    entries.push((r, c, random.value(1.0)));
                }
            }
            start += size;
        }
        let m = Matrix::from_entries(n, &entries);
        let rows = random.permutation(n);
        let cols = random.permutation(n);
        let m = permuted(&m, &rows, &cols);
        let (symbolic, numeric) = check_solves(&m, &mut random);
        assert_eq!(symbolic.blocks(), sizes.len(), "{sizes:?}");
        assert_eq!(
            symbolic.singletons(),
            sizes.iter().filter(|&&s| s == 1).count()
        );
        assert_eq!(symbolic.largest_block(), *sizes.iter().max().unwrap());
        let (_, _, off) = numeric.entries();
        assert_eq!(off + symbolic.block_entries(), symbolic.nnz());
    }
}

#[test]
fn zero_diagonals_of_a_dae_pivot_off_the_diagonal() {
    // the matrix of IDA: differential rows with cj on the diagonal, algebraic rows without a
    // diagonal entry, coupled to the differential states
    let mut random = Random(4);
    for (nd, na) in [(1, 1), (3, 2), (10, 5), (40, 20)] {
        let n = nd + na;
        let mut entries = Vec::new();
        for c in 0..nd {
            entries.push((c, c, 1e3 + random.value(1.0)));
            for _ in 0..2 {
                entries.push((random.below(nd), c, random.value(1.0)));
            }
        }
        for a in 0..na {
            // the algebraic variable a appears in the algebraic equation a and in a
            // differential equation, the algebraic equation a in a differential column
            let row = nd + a;
            let col = nd + a;
            entries.push((random.below(nd), col, random.value(1.0)));
            entries.push((row, random.below(nd), 1.0 + random.uniform()));
            entries.push((row, col, 0.0));
            entries.retain(|&(r, c, _)| !(r == row && c == col));
            entries.push((row, (a * 7) % nd, 2.0 + random.uniform()));
            entries.push((a % nd, col, 1.0 + random.uniform()));
        }
        let m = Matrix::from_entries(n, &entries);
        if !well_conditioned(&m) {
            continue;
        }
        check_solves(&m, &mut random);
    }
    // a structural zero on the diagonal which a pivot from below replaces
    let m = Matrix::from_entries(2, &[(1, 0, 1.0), (0, 1, 2.0), (1, 1, 3.0)]);
    let mut random = Random(5);
    check_solves(&m, &mut random);
    // an explicit zero on the diagonal: the pivoting takes the entry below
    let m = Matrix::from_entries(2, &[(0, 0, 0.0), (1, 0, 1.0), (0, 1, 2.0), (1, 1, 3.0)]);
    check_solves(&m, &mut random);
}

#[test]
fn singular_matrices_are_found() {
    // structurally singular: two columns with entries in the same row only
    let m = Matrix::from_entries(3, &[(0, 0, 1.0), (0, 1, 2.0), (1, 2, 1.0), (2, 2, 1.0)]);
    let symbolic = m.analyze().unwrap();
    assert_eq!(symbolic.structural_rank(), 2);
    let mut numeric = Numeric::new();
    assert!(matches!(
        numeric.factor(&symbolic, &m.values, &Options::default()),
        Err(Error::Singular { .. })
    ));
    assert!(!numeric.is_valid());
    assert!(numeric.solve(&mut [0.0; 3]).is_err());
    // numerically singular: two equal columns
    let m = Matrix::from_entries(
        3,
        &[
            (0, 0, 1.0),
            (1, 0, 2.0),
            (0, 1, 1.0),
            (1, 1, 2.0),
            (2, 2, 1.0),
        ],
    );
    let symbolic = m.analyze().unwrap();
    assert_eq!(symbolic.structural_rank(), 3);
    assert!(matches!(
        numeric.factor(&symbolic, &m.values, &Options::default()),
        Err(Error::Singular { .. })
    ));
    // a zero singleton
    let m = Matrix::from_entries(2, &[(0, 0, 0.0), (0, 1, 1.0), (1, 1, 1.0)]);
    let symbolic = m.analyze().unwrap();
    assert_eq!(symbolic.blocks(), 2);
    assert_eq!(
        numeric.factor(&symbolic, &m.values, &Options::default()),
        Err(Error::Singular { column: 0 })
    );
    // the same factorization recovers with regular values
    let regular = [2.0, 1.0, 1.0];
    numeric
        .factor(&symbolic, &regular, &Options::default())
        .unwrap();
    let mut x = [3.0, 1.0];
    numeric.solve(&mut x).unwrap();
    assert_eq!(x, [1.0, 1.0]);
}

#[test]
fn a_refactorization_gives_the_bits_of_a_factorization_with_the_same_pivots() {
    let mut random = Random(6);
    for n in [5, 20, 60] {
        let m = random_matrix(&mut random, n, 3, true, 2.0);
        if !well_conditioned(&m) {
            continue;
        }
        let (symbolic, mut numeric) = check_solves(&m, &mut random);
        let pivots = numeric.pivots().to_vec();
        numeric.refactor(&m.values).unwrap();
        assert_eq!(numeric.pivots(), &pivots[..]);
        let b: Vec<f64> = (0..n).map(|_| random.value(1.0)).collect();
        let (mut x, mut y) = (b.clone(), b.clone());
        numeric.solve(&mut x).unwrap();
        let mut fresh = Numeric::new();
        fresh
            .factor(&symbolic, &m.values, &Options::default())
            .unwrap();
        fresh.solve(&mut y).unwrap();
        assert_eq!(x, y);

        // new values of the same pattern, small changes keep the pivots good
        let mut changed = m.clone();
        for v in &mut changed.values {
            *v *= 1.0 + 0.01 * random.value(0.0);
        }
        numeric.refactor(&changed.values).unwrap();
        check_with(&changed, &mut numeric, &mut random);
        assert!(numeric.rcond() > 0.0);
    }
}

#[test]
fn the_pivot_sequence_can_go_bad_and_a_factorization_recovers() {
    // the pivots of [[1, 1], [1, 2]] are the diagonal; with a zero (1, 1) entry the kept
    // sequence has a zero pivot, which the refactorization reports; a tiny one makes the
    // pivots grow by 1e14 while the matrix stays well conditioned: the condition estimate,
    // which solves with the factors, stays small, the pivot growth shows the loss, and the
    // factorization with pivoting is accurate again
    let m = Matrix::from_entries(2, &[(0, 0, 1.0), (1, 0, 1.0), (0, 1, 1.0), (1, 1, 2.0)]);
    let symbolic = m.analyze().unwrap();
    let mut numeric = Numeric::new();
    numeric
        .factor(&symbolic, &m.values, &Options::default())
        .unwrap();
    let zero = [0.0, 1.0, 1.0, 2.0];
    assert_eq!(numeric.refactor(&zero), Err(Error::Singular { column: 0 }));
    assert!(numeric.solve(&mut [1.0, 1.0]).is_err());
    let tiny = [1e-14, 1.0, 1.0, 2.0];
    numeric.refactor(&tiny).unwrap();
    assert!(numeric.rcond() < 1e-13);
    assert!(numeric.condest(&tiny) < 100.0);
    assert!(numeric.pivot_growth(&tiny) < 1e-13);
    numeric
        .factor(&symbolic, &tiny, &Options::default())
        .unwrap();
    // pivoting took the row of the 1, and the condition of the matrix itself is small
    assert!(numeric.rcond() > 0.1);
    assert!(numeric.condest(&tiny) < 10.0);
    assert!(numeric.pivot_growth(&tiny) > 0.1);
    let b = [1.0 + 1e-14, 3.0];
    let mut x = b;
    numeric.solve(&mut x).unwrap();
    assert!(
        (x[0] - 1.0).abs() < 1e-14 && (x[1] - 1.0).abs() < 1e-14,
        "{x:?}"
    );
}

#[test]
fn the_condition_estimate_is_close_to_the_condition() {
    let mut random = Random(7);
    let mut checked = 0;
    for n in [1, 2, 4, 10, 30, 70] {
        for decades in [0.0, 3.0, 6.0] {
            let m = random_matrix(&mut random, n, 2, true, decades);
            if !well_conditioned(&m) {
                continue;
            }
            let (_, mut numeric) = check_solves(&m, &mut random);
            let estimate = numeric.condest(&m.values);
            let exact = dense_condition(&m);
            // a lower bound, within a factor of 3 of the exact condition on these matrices
            assert!(estimate <= exact * (1.0 + 1e-10), "{estimate} > {exact}");
            assert!(estimate >= exact / 3.0, "{estimate} << {exact} (n = {n})");
            checked += 1;
        }
    }
    assert!(checked > 10);
}

#[test]
fn values_of_another_size_and_solves_before_a_factorization_fail() {
    let m = Matrix::from_entries(2, &[(0, 0, 1.0), (1, 1, 1.0)]);
    let symbolic = m.analyze().unwrap();
    let mut numeric = Numeric::new();
    assert!(numeric.solve(&mut [1.0, 1.0]).is_err());
    assert!(numeric.refactor(&m.values).is_err());
    assert!(
        numeric
            .factor(&symbolic, &[1.0], &Options::default())
            .is_err()
    );
    numeric
        .factor(&symbolic, &m.values, &Options::default())
        .unwrap();
    assert!(numeric.refactor(&[1.0]).is_err());
    assert!(numeric.solve(&mut [1.0]).is_err());
}

/// An ordering which reverses every block, and one which returns no permutation.
struct Reversed;

impl Ordering for Reversed {
    fn order(&mut self, n: usize, _: &[i32], _: &[i32], perm: &mut [i32]) -> bool {
        for (new, slot) in perm.iter_mut().enumerate() {
            *slot = (n - 1 - new) as i32;
        }
        true
    }
}

struct Broken;

impl Ordering for Broken {
    fn order(&mut self, _: usize, _: &[i32], _: &[i32], perm: &mut [i32]) -> bool {
        perm.fill(0);
        true
    }
}

#[test]
fn the_ordering_of_the_blocks_permutes_them_symmetrically() {
    let mut random = Random(8);
    let m = random_matrix(&mut random, 30, 3, true, 1.0);
    let natural = m.analyze().unwrap();
    let reversed = Symbolic::analyze(m.n, &m.colptr, &m.rowind, &mut Reversed).unwrap();
    let b: Vec<f64> = (0..m.n).map(|_| random.value(1.0)).collect();
    let mut solutions = Vec::new();
    for symbolic in [&natural, &reversed] {
        let mut numeric = Numeric::new();
        numeric
            .factor(symbolic, &m.values, &Options::default())
            .unwrap();
        let mut x = b.clone();
        numeric.solve(&mut x).unwrap();
        solutions.push(x);
        // the matched entries stay on the diagonal
        let rows = symbolic.row_permutation();
        let cols = symbolic.column_permutation();
        for at in 0..m.n {
            let c = cols[at] as usize;
            let column = &m.rowind[m.colptr[c] as usize..m.colptr[c + 1] as usize];
            assert!(column.contains(&(rows[at] as i32)));
        }
    }
    let difference = solutions[0]
        .iter()
        .zip(&solutions[1])
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max);
    assert!(difference < 1e-10 * max_abs(&solutions[0]));
    assert_eq!(
        Symbolic::analyze(m.n, &m.colptr, &m.rowind, &mut Broken).unwrap_err(),
        Error::Ordering
    );
}

#[test]
fn plain_partial_pivoting_takes_the_largest_candidate() {
    // with the threshold 1 the diagonal 1 loses to the 3 below it, with the default it stays
    let m = Matrix::from_entries(2, &[(0, 0, 1.0), (1, 0, 3.0), (0, 1, 1.0), (1, 1, 1.0)]);
    let symbolic = m.analyze().unwrap();
    let mut numeric = Numeric::new();
    numeric
        .factor(&symbolic, &m.values, &Options { tolerance: 1.0 })
        .unwrap();
    assert_eq!(numeric.row_permutation(), &[1, 0]);
    numeric
        .factor(&symbolic, &m.values, &Options::default())
        .unwrap();
    assert_eq!(numeric.row_permutation(), &[0, 1]);
}

#[test]
fn a_large_banded_matrix_factorizes_without_fill_outside_the_band() {
    // a tridiagonal matrix of order 2000 keeps the band: no fill with the diagonal pivots
    let n = 2000;
    let mut entries = Vec::new();
    for i in 0..n {
        entries.push((i, i, 4.0));
        if i > 0 {
            entries.push((i - 1, i, -1.0));
            entries.push((i, i - 1, -1.0));
        }
    }
    let m = Matrix::from_entries(n, &entries);
    let symbolic = m.analyze().unwrap();
    let mut numeric = Numeric::new();
    numeric
        .factor(&symbolic, &m.values, &Options::default())
        .unwrap();
    assert_eq!(numeric.entries(), (n - 1, n - 1, 0));
    let x: Vec<f64> = (0..n).map(|i| (i % 7) as f64 - 3.0).collect();
    let mut b = m.multiply(&x);
    numeric.solve(&mut b).unwrap();
    let error = b
        .iter()
        .zip(&x)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max);
    assert!(error < 1e-13, "{error}");
}

/// The bits of the factors and the solutions of a fixed set of matrices, the same on every
/// target (CI runs the tests for wasm32-wasip1 as well): an FNV-1a hash over the pivots and
/// the solutions of factorizations, refactorizations and both solves.
#[test]
fn the_bits_are_the_same_on_every_target() {
    let mut random = Random(9);
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut fold = |values: &[f64]| {
        for value in values {
            for byte in value.to_bits().to_le_bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
    };
    for n in [3, 10, 40, 120] {
        let m = random_matrix(&mut random, n, 3, true, 3.0);
        let symbolic = m.analyze().unwrap();
        let mut numeric = Numeric::new();
        numeric
            .factor(&symbolic, &m.values, &Options::default())
            .unwrap();
        fold(numeric.pivots());
        let b: Vec<f64> = (0..n).map(|_| random.value(2.0)).collect();
        let mut x = b.clone();
        numeric.solve(&mut x).unwrap();
        fold(&x);
        let mut changed = m.values.clone();
        for v in &mut changed {
            *v *= 1.0 + 0.1 * random.value(0.0);
        }
        numeric.refactor(&changed).unwrap();
        fold(numeric.pivots());
        let mut x = b.clone();
        numeric.solve_transposed(&mut x).unwrap();
        fold(&x);
        fold(&[
            numeric.rcond(),
            numeric.condest(&changed),
            numeric.pivot_growth(&changed),
        ]);
    }
    assert_eq!(hash, 0x9661_206b_7472_840c, "{hash:#018x}");
}
