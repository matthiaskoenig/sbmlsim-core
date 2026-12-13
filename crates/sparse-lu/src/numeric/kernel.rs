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
        self.write_refactor(&mut c, prefix);
        self.write_solve(&mut c, prefix);
        c.push_str(
            "#if defined(__GNUC__) && !defined(__clang__)\n#pragma GCC pop_options\n#endif\n",
        );
        Some(c)
    }

    /// The refactorization of [`Numeric::refactor`] after the scaling: column by column, the
    /// scaled entries of the matrix into the locals of the column (those above its block into
    /// `ox` in their order), the eliminations in the stored order of `U`, the pivot, then `L`.
    fn write_refactor(&self, c: &mut String, prefix: &str) {
        writeln!(
            c,
            "int32_t {prefix}refactor(const double *restrict v, const double *restrict rinv, \
             double *restrict lx, double *restrict ux, double *restrict diag, \
             double *restrict ox, double tol, int32_t check) {{"
        )
        .unwrap();
        let mut off = 0usize;
        for block in self.blocks.windows(2) {
            let (k1, k2) = (block[0] as usize, block[1] as usize);
            for k in k1..k2 {
                c.push_str(" {\n");
                let pivot = [k as u32];
                let rows = self.ui[self.up[k] as usize..self.up[k + 1] as usize]
                    .iter()
                    .chain(&pivot)
                    .chain(&self.li[self.lp[k] as usize..self.lp[k + 1] as usize]);
                for r in rows {
                    writeln!(c, "  double x{r} = 0.0;").unwrap();
                }
                let col = self.colperm[k] as usize;
                for e in self.colptr[col] as usize..self.colptr[col + 1] as usize {
                    let row = self.rowind[e] as usize;
                    let at = self.rowpos[row] as usize;
                    if at < k1 {
                        writeln!(c, "  ox[{off}] = v[{e}] * rinv[{row}];").unwrap();
                        off += 1;
                    } else {
                        writeln!(c, "  x{at} = v[{e}] * rinv[{row}];").unwrap();
                    }
                }
                for (q, j) in column(&self.up, &self.ui, k) {
                    writeln!(c, "  ux[{q}] = x{j};").unwrap();
                    for (l, i) in column(&self.lp, &self.li, j as usize) {
                        writeln!(c, "  x{i} -= lx[{l}] * x{j};").unwrap();
                    }
                }
                // the choice of the pivoting of `Numeric::factor`: the largest magnitude of the
                // candidates (a NaN is none), the diagonal kept at or above its threshold
                c.push_str("  if (check) {\n   double m = 0.0, a;\n");
                let candidates =
                    std::iter::once(k as u32).chain(column(&self.lp, &self.li, k).map(|(_, i)| i));
                for i in candidates {
                    writeln!(c, "   a = fabs(x{i}); if (a > m) m = a;").unwrap();
                }
                writeln!(
                    c,
                    "   if (!(m > 0.0) || !(fabs(x{k}) >= tol * m)) return -1;\n  }}"
                )
                .unwrap();
                writeln!(
                    c,
                    "  if (x{k} == 0.0) return {};\n  diag[{k}] = x{k};",
                    k + 1
                )
                .unwrap();
                for (l, i) in column(&self.lp, &self.li, k) {
                    writeln!(c, "  lx[{l}] = x{i} / x{k};").unwrap();
                }
                c.push_str(" }\n");
            }
        }
        c.push_str(" return 0;\n}\n");
    }

    /// The solve of [`Numeric::solve`]: the scaled, permuted right hand side into locals, the
    /// blocks from the last on (the forward substitution with `L`, the backward one with `U`,
    /// the entries above the block), and the locals into `b` in the order of the columns.
    fn write_solve(&self, c: &mut String, prefix: &str) {
        writeln!(
            c,
            "void {prefix}solve(double *restrict b, const double *restrict rinv, \
             const double *restrict lx, const double *restrict ux, \
             const double *restrict diag, const double *restrict ox) {{"
        )
        .unwrap();
        for (k, &row) in self.rowperm.iter().enumerate() {
            writeln!(c, " double w{k} = b[{row}] * rinv[{row}];").unwrap();
        }
        for block in self.blocks.windows(2).rev() {
            let (k1, k2) = (block[0] as usize, block[1] as usize);
            if k2 - k1 == 1 {
                writeln!(c, " w{k1} /= diag[{k1}];").unwrap();
            } else {
                for k in k1..k2 {
                    for (q, i) in column(&self.lp, &self.li, k) {
                        writeln!(c, " w{i} -= lx[{q}] * w{k};").unwrap();
                    }
                }
                for k in (k1..k2).rev() {
                    writeln!(c, " w{k} /= diag[{k}];").unwrap();
                    for (q, i) in column(&self.up, &self.ui, k) {
                        writeln!(c, " w{i} -= ux[{q}] * w{k};").unwrap();
                    }
                }
            }
            for k in k1..k2 {
                for (q, i) in column(&self.op, &self.oi, k) {
                    writeln!(c, " w{i} -= ox[{q}] * w{k};").unwrap();
                }
            }
        }
        for (k, &col) in self.colperm.iter().enumerate() {
            writeln!(c, " b[{col}] = w{k};").unwrap();
        }
        c.push_str("}\n");
    }
}
