//! Compiled kernels of a factorization: the refactorization and the solve of one pivot sequence
//! as straight-line C, which a host with a C compiler (the C target of a native model, crate
//! `sbmlsim-c`) compiles and hands back as a [`Kernel`].
//!
//! [`Numeric::refactor`] and [`Numeric::solve`] read the pattern of the factors from index
//! arrays at every entry, carry the column being eliminated in a dense work vector and branch
//! per column and per block. With the pattern and the pivot sequence fixed, the C of
//! [`Numeric::kernel_source`] is the same operations in the same order with the indices as
//! constants and the column in local variables: no index loads, no work vector to clear, no
//! loop overhead, and the compiler keeps the values of a column in registers. Every operation
//! is the IEEE operation of the generic code in its order (`-ffp-contract=off`, no fast math,
//! the flags of the C target), so a kernel gives the bits of the generic code; the [`Kernel`]
//! carries the [`Numeric::fingerprint`] of the factorization it was written for, and
//! [`Numeric::refactor_with`] and [`Numeric::solve_with`] take the generic path for any other.
//!
//! The kernels are compiled at `-O1` where the compiler is GCC: on straight-line functions of
//! tens of thousands of statements it compiles several times faster than `-O3` and the code
//! ran faster (the factorization of a 500 state model 19 against 30 µs).

use std::fmt::Write as _;

use super::Numeric;

/// The refactorization of a kernel: the values of the matrix (in the order of the pattern of
/// the analysis), the reciprocal scales of the rows, `L`, `U`, the pivots and the entries
/// outside the diagonal blocks to write, the threshold of the pivoting and whether to check
/// it; 0, or `k + 1` for a zero pivot at the position `k`, or with the check `-1` where the
/// threshold partial pivoting of [`Numeric::factor`] would not take the pivot of the kernel.
pub type RefactorFn = unsafe extern "C" fn(
    values: *const f64,
    rinv: *const f64,
    lx: *mut f64,
    ux: *mut f64,
    diag: *mut f64,
    ox: *mut f64,
    tolerance: f64,
    check: i32,
) -> i32;

/// The solve of a kernel: `b` in place, with the reciprocal scales, `L`, `U`, the pivots and the
/// entries outside the diagonal blocks.
pub type SolveFn = unsafe extern "C" fn(
    b: *mut f64,
    rinv: *const f64,
    lx: *const f64,
    ux: *const f64,
    diag: *const f64,
    ox: *const f64,
);

/// The compiled functions of [`Numeric::kernel_source`] and the fingerprint of the
/// factorization they were written for.
#[derive(Clone, Copy)]
pub struct Kernel {
    /// The [`Numeric::fingerprint`] of the factorization.
    pub fingerprint: u64,
    /// The refactorization, `<prefix>refactor` of the source.
    pub refactor: RefactorFn,
    /// The solve, `<prefix>solve` of the source.
    pub solve: SolveFn,
}

impl std::fmt::Debug for Kernel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kernel")
            .field("fingerprint", &format_args!("{:016x}", self.fingerprint))
            .finish_non_exhaustive()
    }
}

/// FNV-1a over 32-bit words.
pub(crate) struct Fnv(u64);

impl Fnv {
    pub(crate) fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    pub(crate) fn words(&mut self, words: impl IntoIterator<Item = u32>) {
        for word in words {
            for byte in word.to_le_bytes() {
                self.0 ^= u64::from(byte);
                self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    pub(crate) fn finish(&self) -> u64 {
        self.0
    }
}

/// The entries of the column `k` of a factor of the pointers `p` and the indices `index`: their
/// positions in the arrays of the factor and their rows, in the stored order.
fn column<'a>(p: &[u32], index: &'a [u32], k: usize) -> impl Iterator<Item = (usize, u32)> + 'a {
    let (start, end) = (p[k] as usize, p[k + 1] as usize);
    (start..end).zip(index[start..end].iter().copied())
}

impl Numeric {
    /// The statements of the kernels of this factorization, the measure of
    /// [`Numeric::kernel_source`]'s bound: the entries scattered, the eliminations, the entries
    /// of the factors written and the operations of the solve.
    pub fn kernel_statements(&self) -> usize {
        let mut eliminations = 0usize;
        for k in 0..self.n {
            for (_, j) in column(&self.up, &self.ui, k) {
                let j = j as usize;
                eliminations += (self.lp[j + 1] - self.lp[j]) as usize;
            }
        }
        let (l, u, off) = self.entries();
        self.rowind.len() + eliminations + 2 * (l + u + self.n) + off + 2 * self.n
    }

    /// The C of the kernels of this factorization, or `None` without a valid factorization or
    /// with more than `max_statements` statements ([`Numeric::kernel_statements`]): the
    /// functions `int32_t <prefix>refactor(...)` ([`RefactorFn`]), `void <prefix>solve(...)`
    /// ([`SolveFn`]) and `uint64_t <prefix>fingerprint(void)`, the [`Numeric::fingerprint`]. The
    /// source needs `<math.h>` and `<stdint.h>`.
    pub fn kernel_source(&self, prefix: &str, max_statements: usize) -> Option<String> {
        if !self.valid || self.kernel_statements() > max_statements {
            return None;
        }
        let mut c = String::with_capacity(32 * self.kernel_statements());
        c.push_str(
            "#if defined(__GNUC__) && !defined(__clang__)\n#pragma GCC push_options\n\
             #pragma GCC optimize(\"O1\")\n#endif\n",
        );
        writeln!(
            c,
            "uint64_t {prefix}fingerprint(void) {{ return 0x{:016x}ull; }}",
            self.fingerprint
        )
        .unwrap();
        writeln!(
            c,
            "int32_t {prefix}refactor(const double *restrict v, const double *restrict rinv, \
             double *restrict lx, double *restrict ux, double *restrict diag, \
             double *restrict ox, double tol, int32_t check) {{"
        )
        .unwrap();
        self.write_refactor(&mut CSink(&mut c));
        c.push_str(" return 0;\n}\n");
        writeln!(
            c,
            "void {prefix}solve(double *restrict b, const double *restrict rinv, \
             const double *restrict lx, const double *restrict ux, \
             const double *restrict diag, const double *restrict ox) {{"
        )
        .unwrap();
        self.write_solve(&mut CSink(&mut c));
        c.push_str("}\n");
        c.push_str(
            "#if defined(__GNUC__) && !defined(__clang__)\n#pragma GCC pop_options\n#endif\n",
        );
        Some(c)
    }

    /// The factorization whose kernels a compiler writes for a model of `n` states with the
    /// Jacobian pattern `col_ptr`, `row_idx` (CSC, rows ascending): the pattern of the solver,
    /// a missing diagonal entry first in its column (CVODE prepends it to its column, as
    /// `csrc/sunmatrix_sparse_fixed.c` of `sbmlsim-csolvers` stores it), analyzed as the solver
    /// analyzes it (block triangular form, `ordering` for the blocks, which must be the one of
    /// the solver), and factorized with a matrix of it whose diagonal dominates: the matrices of
    /// a stiff integration are dominated by their diagonal, so the threshold partial pivoting
    /// of the solver keeps these diagonal pivots, and the factors have the structure of this
    /// factorization. `None` for a pattern which is not one of `n` columns or which the
    /// analysis refuses.
    pub fn for_kernel(
        n: usize,
        col_ptr: &[u32],
        row_idx: &[u32],
        ordering: &mut dyn crate::Ordering,
    ) -> Option<Numeric> {
        if col_ptr.len() != n + 1 {
            return None;
        }
        let mut colptr = Vec::with_capacity(n + 1);
        let mut rowind = Vec::with_capacity(row_idx.len() + n);
        colptr.push(0i32);
        for j in 0..n {
            let rows = row_idx.get(col_ptr[j] as usize..col_ptr[j + 1] as usize)?;
            if !rows.contains(&(j as u32)) {
                rowind.push(j as i32);
            }
            rowind.extend(rows.iter().map(|&r| r as i32));
            colptr.push(i32::try_from(rowind.len()).ok()?);
        }
        let symbolic = crate::Symbolic::analyze(n, &colptr, &rowind, ordering).ok()?;
        // distinct small values outside the diagonal, so no entry of the factors cancels to zero
        let mut values = Vec::with_capacity(rowind.len());
        for j in 0..n {
            let (start, end) = (colptr[j] as usize, colptr[j + 1] as usize);
            for (e, &row) in (start..end).zip(&rowind[start..end]) {
                values.push(if row as usize == j {
                    1.0
                } else {
                    1e-6 * (1.0 + (e % 97) as f64 / 97.0)
                });
            }
        }
        let mut numeric = Numeric::new();
        numeric
            .factor(&symbolic, &values, &crate::Options::default())
            .ok()?;
        Some(numeric)
    }

    /// Whether this factorization has kernels of at most `max_statements` statements
    /// ([`Numeric::kernel_statements`]), which [`Numeric::write_refactor`] and
    /// [`Numeric::write_solve`] write: a valid factorization.
    pub fn has_kernel(&self, max_statements: usize) -> bool {
        self.valid && self.kernel_statements() <= max_statements
    }

    /// The refactorization of [`Numeric::refactor`] after the scaling, as the operations of a
    /// [`KernelSink`]: column by column, the scaled entries of the matrix into the locals of
    /// the column (those above its block into `ox` in their order), the eliminations in the
    /// stored order of `U`, the check of the pivoting, the pivot, then `L`. Nothing for a
    /// factorization which is not valid.
    pub fn write_refactor(&self, sink: &mut impl KernelSink) {
        if !self.valid {
            return;
        }
        let mut off = 0usize;
        let mut rows = Vec::new();
        let mut candidates = Vec::new();
        for block in self.blocks.windows(2) {
            let (k1, k2) = (block[0] as usize, block[1] as usize);
            for k in k1..k2 {
                rows.clear();
                rows.extend(
                    self.ui[self.up[k] as usize..self.up[k + 1] as usize]
                        .iter()
                        .chain(&[k as u32])
                        .chain(&self.li[self.lp[k] as usize..self.lp[k + 1] as usize])
                        .map(|&r| r as usize),
                );
                sink.column(k, &rows);
                let col = self.colperm[k] as usize;
                for e in self.colptr[col] as usize..self.colptr[col + 1] as usize {
                    let row = self.rowind[e] as usize;
                    let at = self.rowpos[row] as usize;
                    if at < k1 {
                        sink.scatter_outside(off, e, row);
                        off += 1;
                    } else {
                        sink.scatter(at, e, row);
                    }
                }
                for (q, j) in column(&self.up, &self.ui, k) {
                    sink.store_u(q, j as usize);
                    for (l, i) in column(&self.lp, &self.li, j as usize) {
                        sink.eliminate(i as usize, l, j as usize);
                    }
                }
                // the choice of the pivoting of `Numeric::factor`: the largest magnitude of the
                // candidates (a NaN is none), the diagonal kept at or above its threshold
                candidates.clear();
                candidates.push(k);
                candidates.extend(column(&self.lp, &self.li, k).map(|(_, i)| i as usize));
                sink.check(k, &candidates);
                sink.pivot(k);
                for (l, i) in column(&self.lp, &self.li, k) {
                    sink.store_l(l, i as usize, k);
                }
                sink.end_column(k);
            }
        }
    }

    /// The solve of [`Numeric::solve`] as the operations of a [`KernelSink`]: the scaled,
    /// permuted right hand side into locals, the blocks from the last on (the forward
    /// substitution with `L`, the backward one with `U`, the entries above the block), and the
    /// locals into `b` in the order of the columns. Nothing for a factorization which is not
    /// valid.
    pub fn write_solve(&self, sink: &mut impl KernelSink) {
        if !self.valid {
            return;
        }
        for (k, &row) in self.rowperm.iter().enumerate() {
            sink.load(k, row as usize);
        }
        for block in self.blocks.windows(2).rev() {
            let (k1, k2) = (block[0] as usize, block[1] as usize);
            if k2 - k1 == 1 {
                sink.divide(k1);
            } else {
                for k in k1..k2 {
                    for (q, i) in column(&self.lp, &self.li, k) {
                        sink.subtract(i as usize, Factor::L, q, k);
                    }
                }
                for k in (k1..k2).rev() {
                    sink.divide(k);
                    for (q, i) in column(&self.up, &self.ui, k) {
                        sink.subtract(i as usize, Factor::U, q, k);
                    }
                }
            }
            for k in k1..k2 {
                for (q, i) in column(&self.op, &self.oi, k) {
                    sink.subtract(i as usize, Factor::Outside, q, k);
                }
            }
        }
        for (k, &col) in self.colperm.iter().enumerate() {
            sink.store(col as usize, k);
        }
    }
}

/// The array of the factors a solve reads: `lx`, `ux` or `ox`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Factor {
    /// `lx`, the entries of `L` below the diagonal.
    L,
    /// `ux`, the entries of `U` above the diagonal.
    U,
    /// `ox`, the entries outside the diagonal blocks.
    Outside,
}

/// The writer of a kernel ([`Numeric::write_refactor`], [`Numeric::write_solve`]): every
/// operation of the refactorization and the solve in their order, for a backend which writes
/// them as code (C in [`Numeric::kernel_source`], WebAssembly in the compiler of `model.wasm`).
/// The arrays are those of [`RefactorFn`] and [`SolveFn`]; `x{r}` is the local of the row `r`
/// of the column being refactored, `w{k}` the local of the position `k` of the solve.
pub trait KernelSink {
    /// The column `k` of the refactorization starts: `x{r} = 0.0` for every row of `rows`
    /// (the rows of `U`, the pivot `k`, the rows of `L`).
    fn column(&mut self, k: usize, rows: &[usize]);
    /// `x{at} = v[e] * rinv[row]`.
    fn scatter(&mut self, at: usize, e: usize, row: usize);
    /// `ox[off] = v[e] * rinv[row]`.
    fn scatter_outside(&mut self, off: usize, e: usize, row: usize);
    /// `ux[q] = x{j}`.
    fn store_u(&mut self, q: usize, j: usize);
    /// `x{i} -= lx[l] * x{j}`.
    fn eliminate(&mut self, i: usize, l: usize, j: usize);
    /// With `check`: the largest of `fabs(x{c})` over `candidates` from `0.0` on (`a > m`, so
    /// a NaN is none), and `return -1` unless `m > 0.0` and `fabs(x{k}) >= tol * m`.
    fn check(&mut self, k: usize, candidates: &[usize]);
    /// `if (x{k} == 0.0) return k + 1; diag[k] = x{k};`.
    fn pivot(&mut self, k: usize);
    /// `lx[l] = x{i} / x{k}`.
    fn store_l(&mut self, l: usize, i: usize, k: usize);
    /// The column `k` ends.
    fn end_column(&mut self, k: usize);
    /// `w{k} = b[row] * rinv[row]`.
    fn load(&mut self, k: usize, row: usize);
    /// `w{k} /= diag[k]`.
    fn divide(&mut self, k: usize);
    /// `w{i} -= factor[q] * w{k}`.
    fn subtract(&mut self, i: usize, factor: Factor, q: usize, k: usize);
    /// `b[col] = w{k}`.
    fn store(&mut self, col: usize, k: usize);
}

/// The C of [`Numeric::kernel_source`].
struct CSink<'a>(&'a mut String);

impl KernelSink for CSink<'_> {
    fn column(&mut self, _k: usize, rows: &[usize]) {
        self.0.push_str(" {\n");
        for r in rows {
            writeln!(self.0, "  double x{r} = 0.0;").unwrap();
        }
    }
    fn scatter(&mut self, at: usize, e: usize, row: usize) {
        writeln!(self.0, "  x{at} = v[{e}] * rinv[{row}];").unwrap();
    }
    fn scatter_outside(&mut self, off: usize, e: usize, row: usize) {
        writeln!(self.0, "  ox[{off}] = v[{e}] * rinv[{row}];").unwrap();
    }
    fn store_u(&mut self, q: usize, j: usize) {
        writeln!(self.0, "  ux[{q}] = x{j};").unwrap();
    }
    fn eliminate(&mut self, i: usize, l: usize, j: usize) {
        writeln!(self.0, "  x{i} -= lx[{l}] * x{j};").unwrap();
    }
    fn check(&mut self, k: usize, candidates: &[usize]) {
        self.0.push_str("  if (check) {\n   double m = 0.0, a;\n");
        for i in candidates {
            writeln!(self.0, "   a = fabs(x{i}); if (a > m) m = a;").unwrap();
        }
        writeln!(
            self.0,
            "   if (!(m > 0.0) || !(fabs(x{k}) >= tol * m)) return -1;\n  }}"
        )
        .unwrap();
    }
    fn pivot(&mut self, k: usize) {
        writeln!(
            self.0,
            "  if (x{k} == 0.0) return {};\n  diag[{k}] = x{k};",
            k + 1
        )
        .unwrap();
    }
    fn store_l(&mut self, l: usize, i: usize, k: usize) {
        writeln!(self.0, "  lx[{l}] = x{i} / x{k};").unwrap();
    }
    fn end_column(&mut self, _k: usize) {
        self.0.push_str(" }\n");
    }
    fn load(&mut self, k: usize, row: usize) {
        writeln!(self.0, " double w{k} = b[{row}] * rinv[{row}];").unwrap();
    }
    fn divide(&mut self, k: usize) {
        writeln!(self.0, " w{k} /= diag[{k}];").unwrap();
    }
    fn subtract(&mut self, i: usize, factor: Factor, q: usize, k: usize) {
        let array = match factor {
            Factor::L => "lx",
            Factor::U => "ux",
            Factor::Outside => "ox",
        };
        writeln!(self.0, " w{i} -= {array}[{q}] * w{k};").unwrap();
    }
    fn store(&mut self, col: usize, k: usize) {
        writeln!(self.0, " b[{col}] = w{k};").unwrap();
    }
}
