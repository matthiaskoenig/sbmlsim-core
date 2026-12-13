//! The numeric factorization of a matrix of an analyzed pattern, its refactorization with the
//! kept pivot sequence, the solves with the matrix and its transpose and the estimates of its
//! condition.

use crate::{Error, NONE, Symbolic};

mod kernel;

pub use kernel::{Factor, Kernel, KernelSink, RefactorFn, SolveFn};

/// The settings of a factorization.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// The threshold of the partial pivoting: the diagonal entry of a column stays the pivot
    /// unless its magnitude falls below this share of the largest candidate of the column.
    /// 1 is plain partial pivoting, small values keep the fill-reducing ordering.
    pub tolerance: f64,
}

impl Default for Options {
    /// The threshold 0.001, the default of KLU.
    fn default() -> Options {
        Options { tolerance: 0.001 }
    }
}

/// The LU factors of the row-scaled, permuted matrix `C = P R^-1 A Q = L U`, block by block,
/// with the entries outside the diagonal blocks.
///
/// `R` scales every row by the power of two at or below the largest magnitude of the row (an
/// exact scaling, which rounds nothing), `P` and `Q` are the permutations of the analysis with
/// the pivoting of the rows within every block, `L` is unit lower and `U` upper triangular.
#[derive(Debug, Clone, Default)]
pub struct Numeric {
    n: usize,
    /// The identity of the analysis whose pattern and permutations the factorization holds, 0
    /// for none.
    symbolic: u64,
    /// Whether the factors are the ones of the last values given.
    valid: bool,
    /// The [`Numeric::fingerprint`] of the factorization, 0 for none.
    fingerprint: u64,
    /// The pattern of the analysis and its permutations, so that a refactorization and a
    /// solve need nothing else.
    colptr: Vec<u32>,
    rowind: Vec<u32>,
    colperm: Vec<u32>,
    blocks: Vec<u32>,
    /// The original row of every position after the pivoting, and its inverse.
    rowperm: Vec<u32>,
    rowpos: Vec<u32>,
    /// The reciprocal of the scale of every original row.
    rinv: Vec<f64>,
    /// `L` without its unit diagonal, by column, the rows as positions.
    lp: Vec<u32>,
    li: Vec<u32>,
    lx: Vec<f64>,
    /// `U` without its diagonal, by column, the rows as positions in the topological order
    /// of the factorization (the order in which a refactorization eliminates them).
    up: Vec<u32>,
    ui: Vec<u32>,
    ux: Vec<f64>,
    /// The pivots, the diagonal of `U`.
    diag: Vec<f64>,
    /// The entries of `C` outside the diagonal blocks, by column, the rows as positions.
    op: Vec<u32>,
    oi: Vec<u32>,
    ox: Vec<f64>,
    /// The dense column of the factorization, zero between columns.
    x: Vec<f64>,
    /// The work vectors of the solves and of the condition estimate.
    w: Vec<f64>,
    v: Vec<f64>,
    signs: Vec<f64>,
    /// The work arrays of the depth-first search of a factorization with pivoting: the
    /// position every position (before the pivoting) is the pivot of, the mark of the column
    /// which visited a position last, the next edge of every node on the stack, the stack and
    /// the rows reached, filled from the end.
    pinv: Vec<u32>,
    mark: Vec<u32>,
    next: Vec<u32>,
    stack: Vec<u32>,
    reach: Vec<u32>,
}

impl Numeric {
    /// An empty factorization, which [`Numeric::factor`] fills.
    pub fn new() -> Numeric {
        Numeric::default()
    }

    /// Factorizes the matrix of the pattern of `symbolic` with the `values` of its entries
    /// (at least `symbolic.nnz()`, in the order of the row indices), with threshold partial
    /// pivoting within every diagonal block, and keeps the pivot sequence for
    /// [`Numeric::refactor`]. Reuses the memory of the factorization before.
    pub fn factor(
        &mut self,
        symbolic: &Symbolic,
        values: &[f64],
        options: &Options,
    ) -> Result<(), Error> {
        let factored = self.factor_with_pivoting(symbolic, values, options);
        if factored.is_err() {
            // a failed column leaves its values in the dense column
            self.x.fill(0.0);
            self.fingerprint = 0;
        } else {
            self.fingerprint = self.structure_fingerprint();
        }
        factored
    }

    /// [`Numeric::factor`], which leaves the dense column dirty when it fails.
    fn factor_with_pivoting(
        &mut self,
        symbolic: &Symbolic,
        values: &[f64],
        options: &Options,
    ) -> Result<(), Error> {
        self.valid = false;
        let n = symbolic.n;
        let nnz = symbolic.rowind.len();
        if values.len() < nnz {
            return Err(Error::NotFactorized);
        }
        let values = &values[..nnz];
        self.prepare(symbolic);
        self.scale(values);

        let tolerance = if options.tolerance.is_finite() {
            options.tolerance.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let Numeric {
            colptr,
            rowind,
            colperm,
            blocks,
            rowperm,
            rowpos,
            rinv,
            lp,
            li,
            lx,
            up,
            ui,
            ux,
            diag,
            op,
            oi,
            ox,
            x,
            pinv,
            mark,
            next,
            stack,
            reach,
            ..
        } = self;
        let rowpos0 = &symbolic.rowpos;
        let rowperm0 = &symbolic.rowperm;
        lp.clear();
        li.clear();
        lx.clear();
        up.clear();
        ui.clear();
        ux.clear();
        op.clear();
        oi.clear();
        ox.clear();
        lp.push(0);
        up.push(0);
        op.push(0);
        pinv.clear();
        pinv.resize(n, NONE);
        mark.clear();
        mark.resize(n, NONE);

        for block in blocks.windows(2) {
            let (k1, k2) = (block[0] as usize, block[1] as usize);
            if k2 - k1 == 1 {
                // a block of one entry: its pivot and the entries above the block
                let col = colperm[k1] as usize;
                let mut pivot = 0.0;
                for p in colptr[col] as usize..colptr[col + 1] as usize {
                    let row = rowind[p] as usize;
                    let value = values[p] * rinv[row];
                    let at = rowpos0[row] as usize;
                    if at == k1 {
                        pivot = value;
                    } else {
                        oi.push(rowpos[row]);
                        ox.push(value);
                    }
                }
                if pivot == 0.0 || pivot.is_nan() {
                    return Err(Error::Singular { column: k1 });
                }
                diag[k1] = pivot;
                pinv[k1] = k1 as u32;
                let row = rowperm0[k1];
                rowperm[k1] = row;
                rowpos[row as usize] = k1 as u32;
                lp.push(li.len() as u32);
                up.push(ui.len() as u32);
                op.push(oi.len() as u32);
                continue;
            }
            for k in k1..k2 {
                let col = colperm[k] as usize;
                let stamp = k as u32;
                let mut top = n;
                // the column scattered into `x` by the positions before the pivoting, the
                // entries above the block aside, and the rows it reaches through `L`, in
                // topological order in `reach[top..n]`
                for p in colptr[col] as usize..colptr[col + 1] as usize {
                    let row = rowind[p] as usize;
                    let value = values[p] * rinv[row];
                    let at = rowpos0[row] as usize;
                    if at < k1 {
                        oi.push(rowpos[row]);
                        ox.push(value);
                        continue;
                    }
                    x[at] = value;
                    if mark[at] == stamp {
                        continue;
                    }
                    // the depth-first search from `at` in the graph of the columns of `L`
                    mark[at] = stamp;
                    stack.clear();
                    stack.push(at as u32);
                    if pinv[at] != NONE {
                        next[at] = lp[pinv[at] as usize];
                    }
                    while let Some(&node) = stack.last() {
                        let node = node as usize;
                        let pivot = pinv[node];
                        let mut deeper = false;
                        if pivot != NONE {
                            let end = lp[pivot as usize + 1];
                            let mut q = next[node];
                            while q < end {
                                let to = li[q as usize] as usize;
                                q += 1;
                                if mark[to] != stamp {
                                    mark[to] = stamp;
                                    next[node] = q;
                                    if pinv[to] != NONE {
                                        next[to] = lp[pinv[to] as usize];
                                    }
                                    stack.push(to as u32);
                                    deeper = true;
                                    break;
                                }
                            }
                        }
                        if !deeper {
                            stack.pop();
                            top -= 1;
                            reach[top] = node as u32;
                        }
                    }
                }
                op.push(oi.len() as u32);

                // the sparse triangular solve with the columns of `L` before it, in the
                // topological order, which gives the column of `U`
                for &node in &reach[top..n] {
                    let pivot = pinv[node as usize];
                    if pivot == NONE {
                        continue;
                    }
                    let xj = x[node as usize];
                    let (start, end) =
                        (lp[pivot as usize] as usize, lp[pivot as usize + 1] as usize);
                    scatter_sub(x, &li[start..end], &lx[start..end], xj);
                    ui.push(pivot);
                    ux.push(xj);
                }
                up.push(ui.len() as u32);

                // the pivot: the diagonal entry unless it is below the threshold of the
                // largest candidate, the first largest candidate then
                let mut largest = 0.0f64;
                let mut chosen = NONE;
                for &node in &reach[top..n] {
                    if pinv[node as usize] != NONE {
                        continue;
                    }
                    let magnitude = x[node as usize].abs();
                    if magnitude > largest {
                        largest = magnitude;
                        chosen = node;
                    }
                }
                if chosen == NONE {
                    return Err(Error::Singular { column: k });
                }
                if pinv[k] == NONE && mark[k] == stamp && x[k].abs() >= tolerance * largest {
                    chosen = k as u32;
                }
                let pivot = x[chosen as usize];
                pinv[chosen as usize] = k as u32;
                diag[k] = pivot;
                for &node in &reach[top..n] {
                    if pinv[node as usize] == NONE {
                        li.push(node);
                        lx.push(x[node as usize] / pivot);
                    }
                }
                lp.push(li.len() as u32);
                for &node in &reach[top..n] {
                    x[node as usize] = 0.0;
                }
            }
            // the rows of `L` of the block as positions after the pivoting, and the pivoted
            // order of its rows
            for q in lp[k1] as usize..lp[k2] as usize {
                li[q] = pinv[li[q] as usize];
            }
            for at in k1..k2 {
                let k = pinv[at] as usize;
                let row = rowperm0[at];
                rowperm[k] = row;
                rowpos[row as usize] = k as u32;
            }
        }
        self.valid = true;
        Ok(())
    }

    /// Factorizes the matrix with new `values` of the same pattern with the pivot sequence and
    /// the pattern of the factors of the last [`Numeric::factor`], without a search and
    /// without allocating. Fails with [`Error::Singular`] when a pivot of the sequence is zero
    /// (then the factors are invalid until the next successful factorization); a pivot which
    /// is small but not zero is the caller's to judge with [`Numeric::rcond`] and
    /// [`Numeric::condest`].
    pub fn refactor(&mut self, values: &[f64]) -> Result<(), Error> {
        let nnz = self.rowind.len();
        if self.lp.len() != self.n + 1 || values.len() < nnz {
            self.valid = false;
            return Err(Error::NotFactorized);
        }
        self.valid = false;
        let values = &values[..nnz];
        self.scale(values);
        let Numeric {
            colptr,
            rowind,
            colperm,
            blocks,
            rowpos,
            rinv,
            lp,
            li,
            lx,
            up,
            ui,
            ux,
            diag,
            ox,
            x,
            ..
        } = self;
        debug_assert!(ox.len() == self.oi.len() && x.iter().all(|&v| v == 0.0));
        let mut off = 0usize;
        for block in blocks.windows(2) {
            let (k1, k2) = (block[0] as usize, block[1] as usize);
            for k in k1..k2 {
                let col = colperm[k] as usize;
                let entries = colptr[col] as usize..colptr[col + 1] as usize;
                let pivot = refactor_column(
                    x,
                    Scatter {
                        rows: &rowind[entries.clone()],
                        values: &values[entries],
                        rinv,
                        rowpos,
                        first: k1,
                    },
                    &mut ox[..],
                    &mut off,
                    (&up[k..k + 2], &ui[..], &mut ux[..]),
                    (lp, li, lx),
                    k,
                );
                if pivot == 0.0 {
                    return Err(Error::Singular { column: k });
                }
                diag[k] = pivot;
            }
        }
        self.valid = true;
        Ok(())
    }

    /// Solves `A x = b` in place: `b` holds the right hand side (at least `n` values) and
    /// becomes the solution.
    pub fn solve(&mut self, b: &mut [f64]) -> Result<(), Error> {
        if !self.valid || b.len() < self.n {
            return Err(Error::NotFactorized);
        }
        let Numeric {
            colperm,
            blocks,
            rowperm,
            rinv,
            lp,
            li,
            lx,
            up,
            ui,
            ux,
            diag,
            op,
            oi,
            ox,
            w,
            ..
        } = self;
        for (slot, &row) in w.iter_mut().zip(rowperm.iter()) {
            *slot = b[row as usize] * rinv[row as usize];
        }
        for block in blocks.windows(2).rev() {
            let (k1, k2) = (block[0] as usize, block[1] as usize);
            if k2 - k1 == 1 {
                w[k1] /= diag[k1];
            } else {
                forward(w, lp, li, lx, k1, k2);
                backward(w, up, ui, ux, diag, k1, k2);
            }
            forward(w, op, oi, ox, k1, k2);
        }
        for (&value, &col) in w.iter().zip(colperm.iter()) {
            b[col as usize] = value;
        }
        Ok(())
    }

    /// Solves `A^T x = b` in place, as [`Numeric::solve`].
    pub fn solve_transposed(&mut self, b: &mut [f64]) -> Result<(), Error> {
        if !self.valid || b.len() < self.n {
            return Err(Error::NotFactorized);
        }
        let Numeric {
            colperm,
            blocks,
            rowperm,
            rinv,
            lp,
            li,
            lx,
            up,
            ui,
            ux,
            diag,
            op,
            oi,
            ox,
            w,
            ..
        } = self;
        for (slot, &col) in w.iter_mut().zip(colperm.iter()) {
            *slot = b[col as usize];
        }
        for block in blocks.windows(2) {
            let (k1, k2) = (block[0] as usize, block[1] as usize);
            for k in k1..k2 {
                let (start, end) = (op[k] as usize, op[k + 1] as usize);
                w[k] = gather_sub(w[k], w, &oi[start..end], &ox[start..end]);
            }
            for k in k1..k2 {
                let (start, end) = (up[k] as usize, up[k + 1] as usize);
                w[k] = gather_sub(w[k], w, &ui[start..end], &ux[start..end]) / diag[k];
            }
            for k in (k1..k2).rev() {
                let (start, end) = (lp[k] as usize, lp[k + 1] as usize);
                w[k] = gather_sub(w[k], w, &li[start..end], &lx[start..end]);
            }
        }
        for (&value, &row) in w.iter().zip(rowperm.iter()) {
            b[row as usize] = value * rinv[row as usize];
        }
        Ok(())
    }

    /// A cheap estimate of the reciprocal condition of the factors: the smallest over the
    /// largest magnitude of the pivots, 0 when a pivot is zero (1 for a matrix of order 0).
    /// A pivot which is not a number is left out.
    pub fn rcond(&self) -> f64 {
        if !self.valid {
            return 0.0;
        }
        let mut smallest = f64::INFINITY;
        let mut largest = 0.0f64;
        for &pivot in &self.diag {
            let magnitude = pivot.abs();
            if magnitude < smallest {
                smallest = magnitude;
            }
            if magnitude > largest {
                largest = magnitude;
            }
        }
        if self.n == 0 {
            1.0
        } else if largest == 0.0 || smallest == 0.0 {
            0.0
        } else {
            smallest / largest
        }
    }

    /// The reciprocal pivot growth of the factors of the matrix of `values` (the ones of the
    /// last factorization): the smallest ratio over the columns of the diagonal blocks of the
    /// largest magnitude of the scaled column of the matrix to the largest magnitude of the
    /// column of `U`. Near 1 the elimination was stable; a small value means that the
    /// elimination grew entries far beyond the ones of the matrix and lost their accuracy,
    /// which a refactorization on a pivot sequence chosen for other values can do while the
    /// matrix itself is well conditioned (and [`Numeric::condest`], which solves with the
    /// factors, small). 0 without a valid factorization.
    pub fn pivot_growth(&self, values: &[f64]) -> f64 {
        let nnz = self.rowind.len();
        if !self.valid || values.len() < nnz {
            return 0.0;
        }
        let mut smallest = 1.0f64;
        for block in self.blocks.windows(2) {
            let (k1, k2) = (block[0] as usize, block[1] as usize);
            for k in k1..k2 {
                let col = self.colperm[k] as usize;
                let mut matrix = 0.0f64;
                for p in self.colptr[col] as usize..self.colptr[col + 1] as usize {
                    let row = self.rowind[p] as usize;
                    if self.rowpos[row] as usize >= k1 {
                        matrix = matrix.max((values[p] * self.rinv[row]).abs());
                    }
                }
                let mut factor = self.diag[k].abs();
                for value in &self.ux[self.up[k] as usize..self.up[k + 1] as usize] {
                    factor = factor.max(value.abs());
                }
                if factor > 0.0 {
                    smallest = smallest.min(matrix / factor);
                }
            }
        }
        smallest
    }

    /// The estimate of the condition number of the matrix of `values` (the ones of the last
    /// factorization) in the 1-norm, `||A||_1` times the estimate of `||A^-1||_1` of Hager
    /// (1984) as refined by Higham (1988, the one of LAPACK `dlacn2`): at most five solves
    /// with the matrix and its transpose, and one more with the alternating vector, whose
    /// estimate it takes when larger. Infinite without a valid factorization.
    pub fn condest(&mut self, values: &[f64]) -> f64 {
        let n = self.n;
        let nnz = self.rowind.len();
        if !self.valid || values.len() < nnz {
            return f64::INFINITY;
        }
        if n == 0 {
            return 0.0;
        }
        let mut norm = 0.0f64;
        for col in 0..n {
            let mut sum = 0.0;
            for value in &values[self.colptr[col] as usize..self.colptr[col + 1] as usize] {
                sum += value.abs();
            }
            if sum > norm {
                norm = sum;
            }
        }
        let mut v = std::mem::take(&mut self.v);
        let mut signs = std::mem::take(&mut self.signs);
        v.clear();
        v.resize(n, 1.0 / n as f64);
        signs.clear();
        signs.resize(n, 0.0);
        let estimate = self.inverse_norm(&mut v, &mut signs);
        self.v = v;
        self.signs = signs;
        norm * estimate
    }

    /// The estimate of `||A^-1||_1` of [`Numeric::condest`], with `v` starting as the vector
    /// of `1/n` and `signs` of `n` values to work in.
    fn inverse_norm(&mut self, v: &mut [f64], signs: &mut [f64]) -> f64 {
        let n = self.n;
        let one_norm = |v: &[f64]| v.iter().map(|value| value.abs()).sum::<f64>();
        let sign = |value: f64| if value >= 0.0 { 1.0 } else { -1.0 };
        // the first index of the largest magnitude
        let largest = |v: &[f64]| {
            let mut at = 0;
            for (i, value) in v.iter().enumerate() {
                if value.abs() > v[at].abs() {
                    at = i;
                }
            }
            at
        };
        let solve = |numeric: &mut Numeric, v: &mut [f64]| numeric.solve(v).is_ok();
        let solve_t = |numeric: &mut Numeric, v: &mut [f64]| numeric.solve_transposed(v).is_ok();

        if !solve(self, v) {
            return f64::INFINITY;
        }
        let mut estimate = one_norm(v);
        if n == 1 {
            return estimate;
        }
        for (s, value) in signs.iter_mut().zip(v.iter_mut()) {
            *s = sign(*value);
            *value = *s;
        }
        if !solve_t(self, v) {
            return f64::INFINITY;
        }
        let mut j = largest(v);
        let mut iteration = 2;
        loop {
            v.fill(0.0);
            v[j] = 1.0;
            if !solve(self, v) {
                return f64::INFINITY;
            }
            let previous = estimate;
            estimate = one_norm(v);
            let repeated = v
                .iter()
                .zip(signs.iter())
                .all(|(&value, &s)| sign(value) == s);
            if repeated || estimate <= previous {
                break;
            }
            for (s, value) in signs.iter_mut().zip(v.iter_mut()) {
                *s = sign(*value);
                *value = *s;
            }
            if !solve_t(self, v) {
                return f64::INFINITY;
            }
            let last = j;
            j = largest(v);
            if v[last].abs() == v[j].abs() || iteration >= 5 {
                break;
            }
            iteration += 1;
        }
        // the alternating vector, which catches what the iteration misses
        let mut alternating = 1.0;
        for (i, value) in v.iter_mut().enumerate() {
            *value = alternating * (1.0 + i as f64 / (n - 1) as f64);
            alternating = -alternating;
        }
        if !solve(self, v) {
            return f64::INFINITY;
        }
        let alternative = 2.0 * one_norm(v) / (3 * n) as f64;
        if alternative > estimate {
            estimate = alternative;
        }
        estimate
    }

    /// Whether the factors are the ones of the last values given.
    pub fn is_valid(&self) -> bool {
        self.valid
    }

    /// The fingerprint of the structure of the factorization: the pattern of the analysis, its
    /// permutations with the pivoting, the patterns of `L`, `U` and of the entries outside the
    /// diagonal blocks, in their stored orders; 0 without a factorization. Two factorizations
    /// of one fingerprint run the same operations in their refactorizations and solves, which
    /// is what a [`Kernel`] of one of them computes.
    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    /// The fingerprint of the structure of the current factors, see [`Numeric::fingerprint`].
    fn structure_fingerprint(&self) -> u64 {
        let mut h = kernel::Fnv::new();
        h.words([self.n as u32]);
        for part in [
            &self.colptr,
            &self.rowind,
            &self.colperm,
            &self.blocks,
            &self.rowperm,
            &self.rowpos,
            &self.lp,
            &self.li,
            &self.up,
            &self.ui,
            &self.op,
            &self.oi,
        ] {
            h.words([part.len() as u32]);
            h.words(part.iter().copied());
        }
        // 0 is the fingerprint of no factorization
        h.finish().max(1)
    }

    /// [`Numeric::refactor`] through the compiled `kernel` of [`Numeric::kernel_source`] where
    /// it was written for this factorization (its fingerprint is [`Numeric::fingerprint`]),
    /// else the generic refactorization: the same factors to the bit.
    ///
    /// # Safety
    ///
    /// The functions of `kernel` are the compiled C of [`Numeric::kernel_source`] of a
    /// factorization of the fingerprint of the kernel, with the flags which keep every
    /// operation of the C (no contraction into fused multiply adds, no fast math).
    #[allow(unsafe_code)]
    pub unsafe fn refactor_with(&mut self, values: &[f64], kernel: &Kernel) -> Result<(), Error> {
        let nnz = self.rowind.len();
        if kernel.fingerprint != self.fingerprint
            || self.lp.len() != self.n + 1
            || values.len() < nnz
        {
            return self.refactor(values);
        }
        self.valid = false;
        self.scale(&values[..nnz]);
        // SAFETY: the kernel reads `nnz` values and `n` scales and writes the entries of the
        // factors of this structure, which the arrays hold (the contract of the function)
        let zero = unsafe {
            (kernel.refactor)(
                values.as_ptr(),
                self.rinv.as_ptr(),
                self.lx.as_mut_ptr(),
                self.ux.as_mut_ptr(),
                self.diag.as_mut_ptr(),
                self.ox.as_mut_ptr(),
                0.0,
                0,
            )
        };
        if zero != 0 {
            return Err(Error::Singular {
                column: (zero - 1) as usize,
            });
        }
        self.valid = true;
        Ok(())
    }

    /// [`Numeric::factor`] through the compiled `kernel` where this factorization already has
    /// its structure (its fingerprint, the analysis `symbolic`) and the threshold partial
    /// pivoting of the factorization keeps the pivot of the kernel in every column, which the
    /// kernel checks: then the pivot sequence, the structure and every operation are those of
    /// the factorization with pivoting, and so are the factors to the bit. Else (another
    /// structure, a pivot the pivoting would not take, a singular matrix) the factorization with
    /// pivoting.
    ///
    /// # Safety
    ///
    /// As [`Numeric::refactor_with`].
    #[allow(unsafe_code)]
    pub unsafe fn factor_with(
        &mut self,
        symbolic: &Symbolic,
        values: &[f64],
        options: &Options,
        kernel: &Kernel,
    ) -> Result<(), Error> {
        let nnz = self.rowind.len();
        if kernel.fingerprint != self.fingerprint
            || self.symbolic != symbolic.id
            || self.lp.len() != self.n + 1
            || values.len() < nnz
        {
            return self.factor(symbolic, values, options);
        }
        let tolerance = if options.tolerance.is_finite() {
            options.tolerance.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.valid = false;
        self.scale(&values[..nnz]);
        // SAFETY: as in `refactor_with`
        let kept = unsafe {
            (kernel.refactor)(
                values.as_ptr(),
                self.rinv.as_ptr(),
                self.lx.as_mut_ptr(),
                self.ux.as_mut_ptr(),
                self.diag.as_mut_ptr(),
                self.ox.as_mut_ptr(),
                tolerance,
                1,
            )
        };
        if kept != 0 {
            return self.factor(symbolic, values, options);
        }
        self.valid = true;
        Ok(())
    }

    /// [`Numeric::solve`] through the compiled `kernel` where it was written for this
    /// factorization, else the generic solve: the same solution to the bit.
    ///
    /// # Safety
    ///
    /// As [`Numeric::refactor_with`].
    #[allow(unsafe_code)]
    pub unsafe fn solve_with(&mut self, b: &mut [f64], kernel: &Kernel) -> Result<(), Error> {
        if kernel.fingerprint != self.fingerprint || !self.valid || b.len() < self.n {
            return self.solve(b);
        }
        // SAFETY: the kernel reads and writes `n` values of `b` and reads the factors of this
        // structure (the contract of the function)
        unsafe {
            (kernel.solve)(
                b.as_mut_ptr(),
                self.rinv.as_ptr(),
                self.lx.as_ptr(),
                self.ux.as_ptr(),
                self.diag.as_ptr(),
                self.ox.as_ptr(),
            )
        };
        Ok(())
    }

    /// The order of the factorized matrix.
    pub fn n(&self) -> usize {
        self.n
    }

    /// The entries of `L` and `U` without their diagonals, and of the blocks above the diagonal
    /// blocks.
    pub fn entries(&self) -> (usize, usize, usize) {
        (self.li.len(), self.ui.len(), self.oi.len())
    }

    /// The pivots, the diagonal of `U`, by position.
    pub fn pivots(&self) -> &[f64] {
        &self.diag
    }

    /// The original row of every position after the pivoting.
    pub fn row_permutation(&self) -> &[u32] {
        &self.rowperm
    }

    /// Sizes the arrays of the factorization for `symbolic` and copies its pattern and
    /// permutations, reusing the memory of the factorization before.
    fn prepare(&mut self, symbolic: &Symbolic) {
        let n = symbolic.n;
        if self.symbolic == symbolic.id && self.n == n {
            // the copy is there, and `x` is zero between factorizations
            return;
        }
        self.symbolic = symbolic.id;
        self.n = n;
        copy(&mut self.colptr, &symbolic.colptr);
        copy(&mut self.rowind, &symbolic.rowind);
        copy(&mut self.colperm, &symbolic.colperm);
        copy(&mut self.blocks, &symbolic.blocks);
        copy(&mut self.rowperm, &symbolic.rowperm);
        copy(&mut self.rowpos, &symbolic.rowpos);
        for vector in [&mut self.rinv, &mut self.diag, &mut self.x, &mut self.w] {
            vector.clear();
            vector.resize(n, 0.0);
        }
        for vector in [&mut self.next, &mut self.reach] {
            vector.clear();
            vector.resize(n, 0);
        }
    }

    /// The reciprocal scale of every row: the power of two at or below its largest magnitude,
    /// so that the scaled rows have their largest magnitudes in `[1, 2)` and the scaling rounds
    /// nothing; 1 for a row without a finite nonzero magnitude.
    fn scale(&mut self, values: &[f64]) {
        let rinv = &mut self.rinv;
        rinv.fill(0.0);
        for (&row, value) in self.rowind.iter().zip(values) {
            let magnitude = value.abs();
            if magnitude > rinv[row as usize] {
                rinv[row as usize] = magnitude;
            }
        }
        for slot in rinv.iter_mut() {
            *slot = reciprocal_power_of_two(*slot);
        }
    }
}

/// The reciprocal of the power of two at or below `magnitude`, 1 for zero, a subnormal, an
/// infinite or a NaN magnitude.
fn reciprocal_power_of_two(magnitude: f64) -> f64 {
    let biased = ((magnitude.to_bits() >> 52) & 0x7ff) as i64;
    if biased == 0 || biased == 0x7ff {
        return 1.0;
    }
    // the exponent `e` of the magnitude in [-1022, 1023], the reciprocal `2^-e`, which is
    // subnormal for `e = 1023`
    let exponent = biased - 1023;
    if exponent == 1023 {
        return f64::from_bits(1u64 << 51);
    }
    f64::from_bits(((1023 - exponent) as u64) << 52)
}

/// The entries of a column of the matrix for a refactorization: their rows and values, the
/// reciprocal scales and the positions of the rows, and the first position of the block of
/// the column (a row before it is outside the diagonal block).
struct Scatter<'a> {
    rows: &'a [u32],
    values: &'a [f64],
    rinv: &'a [f64],
    rowpos: &'a [u32],
    first: usize,
}

/// The column `k` of a refactorization: scatters the scaled column of the matrix into `x` (the
/// entries above its block into `ox` from `off` on), eliminates the entries of `U` of the
/// column in their stored order with the columns of `L` before it, writes the column of `U`
/// and of `L` and leaves `x` zero; gives the pivot, after which the column of `L` is not
/// written when it is zero.
///
/// The arrays are the ones of the factors and of the pattern of the analysis, which only the
/// factorization and the analysis write: every row of the matrix, every position and every
/// index of the factors is below the length of `x` (the order), the pattern of the column of
/// the factors holds every row the column of the matrix scatters to, `ox` has an entry for
/// every entry above a block (checked in debug builds).
#[inline(always)]
#[allow(unsafe_code)]
fn refactor_column(
    x: &mut [f64],
    column: Scatter<'_>,
    ox: &mut [f64],
    off: &mut usize,
    (up, ui, ux): (&[u32], &[u32], &mut [f64]),
    (lp, li, lx): (&[u32], &[u32], &mut [f64]),
    k: usize,
) -> f64 {
    let n = x.len();
    debug_assert!(column.rows.len() == column.values.len() && k < n && lp.len() == n + 1);
    debug_assert!(
        column
            .rows
            .iter()
            .all(|&r| (r as usize) < column.rowpos.len())
    );
    debug_assert!(column.rowpos.iter().all(|&p| (p as usize) < n));
    debug_assert!(up.len() == 2 && (up[1] as usize) <= ui.len().min(ux.len()));
    debug_assert!(
        ui[up[0] as usize..up[1] as usize]
            .iter()
            .all(|&i| (i as usize) < k)
    );
    debug_assert!(
        (lp[n] as usize) <= li.len().min(lx.len()) && li.iter().all(|&i| (i as usize) < n)
    );
    // SAFETY: the invariants of the factors and of the pattern above
    unsafe {
        for (&row, &value) in column.rows.iter().zip(column.values) {
            let row = row as usize;
            let scaled = value * *column.rinv.get_unchecked(row);
            let at = *column.rowpos.get_unchecked(row) as usize;
            if at < column.first {
                *ox.get_unchecked_mut(*off) = scaled;
                *off += 1;
            } else {
                *x.get_unchecked_mut(at) = scaled;
            }
        }
        for q in *up.get_unchecked(0) as usize..*up.get_unchecked(1) as usize {
            let pivot = *ui.get_unchecked(q) as usize;
            let xj = *x.get_unchecked(pivot);
            *ux.get_unchecked_mut(q) = xj;
            *x.get_unchecked_mut(pivot) = 0.0;
            let end = *lp.get_unchecked(pivot + 1) as usize;
            let mut l = *lp.get_unchecked(pivot) as usize;
            while l < end {
                let i = *li.get_unchecked(l) as usize;
                *x.get_unchecked_mut(i) -= *lx.get_unchecked(l) * xj;
                l += 1;
            }
        }
        let pivot = *x.get_unchecked(k);
        *x.get_unchecked_mut(k) = 0.0;
        let (start, end) = (
            *lp.get_unchecked(k) as usize,
            *lp.get_unchecked(k + 1) as usize,
        );
        for l in start..end {
            let at = *li.get_unchecked(l) as usize;
            if pivot != 0.0 {
                *lx.get_unchecked_mut(l) = *x.get_unchecked(at) / pivot;
            }
            *x.get_unchecked_mut(at) = 0.0;
        }
        pivot
    }
}

/// The columns `k1..k2` of a unit lower triangular factor (or of the entries outside the
/// diagonal blocks) applied to `w`: `w[index[q]] -= values[q] * w[k]` for the entries `q` of
/// every column `k` in ascending order, the forward substitution.
///
/// The arrays are the ones of the factors: `pointers` ascend, `pointers[k2]` is at most the
/// length of `index` and `values`, every index is below the length of `w` and `k1 <= k2 <=
/// w.len() < pointers.len()`, which only the factorization writes (checked in debug builds).
/// Without the check of every access the loop is the one of the C of a sparse solver.
#[inline(always)]
#[allow(unsafe_code)]
fn forward(w: &mut [f64], pointers: &[u32], index: &[u32], values: &[f64], k1: usize, k2: usize) {
    debug_assert!(k1 <= k2 && k2 <= w.len() && k2 < pointers.len());
    debug_assert!(pointers[k1..=k2].windows(2).all(|p| p[0] <= p[1]));
    debug_assert!((pointers[k2] as usize) <= index.len().min(values.len()));
    debug_assert!(
        index[pointers[k1] as usize..pointers[k2] as usize]
            .iter()
            .all(|&i| (i as usize) < w.len())
    );
    // SAFETY: the invariants of the factors above
    unsafe {
        let mut q = *pointers.get_unchecked(k1) as usize;
        for k in k1..k2 {
            let end = *pointers.get_unchecked(k + 1) as usize;
            let xk = *w.get_unchecked(k);
            while q < end {
                let i = *index.get_unchecked(q) as usize;
                *w.get_unchecked_mut(i) -= *values.get_unchecked(q) * xk;
                q += 1;
            }
        }
    }
}

/// The columns `k1..k2` of an upper triangular factor without its diagonal `diag` applied to
/// `w` from the last column on: `w[k] /= diag[k]`, then `w[index[q]] -= values[q] * w[k]` for
/// the entries of the column in ascending order, the backward substitution; the arrays as in
/// [`forward`], and `diag` as long as `w`.
#[inline(always)]
#[allow(unsafe_code)]
fn backward(
    w: &mut [f64],
    pointers: &[u32],
    index: &[u32],
    values: &[f64],
    diag: &[f64],
    k1: usize,
    k2: usize,
) {
    debug_assert!(k1 <= k2 && k2 <= w.len() && k2 < pointers.len() && diag.len() >= k2);
    debug_assert!(pointers[k1..=k2].windows(2).all(|p| p[0] <= p[1]));
    debug_assert!((pointers[k2] as usize) <= index.len().min(values.len()));
    debug_assert!(
        index[pointers[k1] as usize..pointers[k2] as usize]
            .iter()
            .all(|&i| (i as usize) < w.len())
    );
    // SAFETY: the invariants of the factors above
    unsafe {
        for k in (k1..k2).rev() {
            let xk = *w.get_unchecked(k) / *diag.get_unchecked(k);
            *w.get_unchecked_mut(k) = xk;
            let end = *pointers.get_unchecked(k + 1) as usize;
            let mut q = *pointers.get_unchecked(k) as usize;
            while q < end {
                let i = *index.get_unchecked(q) as usize;
                *w.get_unchecked_mut(i) -= *values.get_unchecked(q) * xk;
                q += 1;
            }
        }
    }
}

/// `target[index[i]] -= values[i] * a` for every `i`, the kernel of the eliminations and the
/// solves.
///
/// Every index is below `target.len()`: the indices are the ones of the factors, positions of
/// a matrix of order `n`, which only the factorization writes, and every vector they index has
/// `n` values (checked in debug builds). Without the check of every access the loop is the
/// one of the C of a sparse solver.
#[inline(always)]
#[allow(unsafe_code)]
fn scatter_sub(target: &mut [f64], index: &[u32], values: &[f64], a: f64) {
    debug_assert_eq!(index.len(), values.len());
    debug_assert!(index.iter().all(|&i| (i as usize) < target.len()));
    for (&i, &value) in index.iter().zip(values) {
        // SAFETY: every index of the factors is below the order, the length of `target`
        unsafe { *target.get_unchecked_mut(i as usize) -= value * a };
    }
}

/// `start - sum values[i] * source[index[i]]`, in the order of the entries, the kernel of the
/// transposed solve; the indices as in [`scatter_sub`].
#[inline(always)]
#[allow(unsafe_code)]
fn gather_sub(start: f64, source: &[f64], index: &[u32], values: &[f64]) -> f64 {
    debug_assert_eq!(index.len(), values.len());
    debug_assert!(index.iter().all(|&i| (i as usize) < source.len()));
    let mut sum = start;
    for (&i, &value) in index.iter().zip(values) {
        // SAFETY: every index of the factors is below the order, the length of `source`
        sum -= value * unsafe { *source.get_unchecked(i as usize) };
    }
    sum
}

/// Copies `from` into `into`, reusing its memory.
fn copy(into: &mut Vec<u32>, from: &[u32]) {
    into.clear();
    into.extend_from_slice(from);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scales_are_exact_powers_of_two() {
        assert_eq!(reciprocal_power_of_two(1.0), 1.0);
        assert_eq!(reciprocal_power_of_two(1.5), 1.0);
        assert_eq!(reciprocal_power_of_two(2.0), 0.5);
        assert_eq!(reciprocal_power_of_two(0.75), 2.0);
        assert!(reciprocal_power_of_two(1e-300) * 1e-300 >= 1.0);
        assert!(reciprocal_power_of_two(1e-300) * 1e-300 < 2.0);
        assert_eq!(reciprocal_power_of_two(f64::MAX), 2f64.powi(-1023));
        assert_eq!(reciprocal_power_of_two(f64::MIN_POSITIVE), 2f64.powi(1022));
        assert_eq!(reciprocal_power_of_two(0.0), 1.0);
        assert_eq!(reciprocal_power_of_two(f64::MIN_POSITIVE / 2.0), 1.0);
        assert_eq!(reciprocal_power_of_two(f64::INFINITY), 1.0);
        assert_eq!(reciprocal_power_of_two(f64::NAN), 1.0);
    }
}
