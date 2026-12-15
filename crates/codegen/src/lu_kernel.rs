//! The compiled kernels of the sparse LU in `model.wasm`: the exports [`LU_FINGERPRINT`],
//! [`LU_REFACTOR`] and [`LU_SOLVE`] of `sbmlsim_abi`.
//!
//! The engine factorizes `I - gamma J` on the pattern of the Jacobian with its diagonal. The
//! matrices of a stiff integration are dominated by their diagonal, so the threshold partial
//! pivoting of the solver keeps the diagonal pivots of the ordering, and the structure of the
//! factors is known before the integration ([`Numeric::for_kernel`], with AMD, the ordering of
//! the solver). For it the module carries the refactorization and the solve of
//! `sbmlsim-sparse-lu` as straight-line WebAssembly: the operations of
//! [`Numeric::write_refactor`] and [`Numeric::write_solve`] in their order, the indices as the
//! offsets of the loads and stores, the column and the solution in locals. The C target of a
//! native model writes the same operations as C (`Numeric::kernel_source`), and both give the
//! bits of the generic code of the solver, which runs for a factorization of another
//! fingerprint (another pivot sequence).
//!
//! A refactorization above `Limits::lu_refactor_bytes` ([`LU_REFACTOR_BYTES`](crate::LU_REFACTOR_BYTES),
//! well below the limits of a function) is split at the boundaries of its columns into helper
//! functions, which share nothing but the arrays, so the split costs a call per helper and
//! gives the bits of the function as one; engines compile the small helpers sooner (V8 tiers
//! them up in parallel). A column alone above it is a helper of its own, and a column alone
//! above the limits of a function leaves the model without kernels. The solve keeps its
//! solution in locals and is one function, so a model whose solve is above the limits, or
//! whose kernels are above `Limits::lu_kernel` statements, has no kernel. So has a model of
//! at most [`SPARSE_THRESHOLD`] states, a DAE and a model with delays, which the engine does
//! not integrate with this solver by default.

use sbmlsim_abi::{LU_FINGERPRINT, LU_REFACTOR, LU_SOLVE, SPARSE_THRESHOLD, SparsityPattern};
use sbmlsim_sparse_lu::{Factor, KernelSink, Numeric};
use wasm_encoder::ValType::{F64, I32, I64};
use wasm_encoder::{BlockType, InstructionSink, MemArg, MemArgTarget};

use crate::wasm::{Limits, ModuleBuilder, RawCode, body_size, call_defined};

/// The parameters of the refactorization: `v`, `rinv`, `lx`, `ux`, `diag`, `ox`, `tol`, `check`.
const REFACTOR_PARAMS: [wasm_encoder::ValType; 8] = [I32, I32, I32, I32, I32, I32, F64, I32];
/// The parameters of the solve: `b`, `rinv`, `lx`, `ux`, `diag`, `ox`.
const SOLVE_PARAMS: [wasm_encoder::ValType; 6] = [I32; 6];
const V: u32 = 0;
const RINV: u32 = 1;
const LX: u32 = 2;
const UX: u32 = 3;
const DIAG: u32 = 4;
const OX: u32 = 5;
const TOL: u32 = 6;
const CHECK: u32 = 7;
/// The locals of a function of the refactorization after its parameters: the largest
/// magnitude `m` and the magnitude `a` of the check, then the rows of the column.
const M: u32 = 8;
const A: u32 = 9;
const X0: u32 = 10;
/// The first local of the solution `w` in the solve, after its parameters.
const W0: u32 = 6;

/// The memory argument of the `f64` at index `i` of an array.
fn at(i: usize) -> MemArg {
    MemArg {
        offset: 8 * i as u64,
        align: 3,
        target: MemArgTarget::Memory(0),
        ordering: None,
    }
}

/// The kernels of the sparse LU of a model: the functions of the refactorization, the solve
/// and the fingerprint, built once and added to every module of the model which the code
/// generation tries ([`LuKernel::add`]).
pub(crate) struct LuKernel {
    chunks: Vec<Chunk>,
    solve: Vec<u8>,
    n: usize,
    fingerprint: u64,
}

impl LuKernel {
    /// The kernels of a model of `n_states` states with the Jacobian `pattern`, where the
    /// engine integrates it with the sparse solver by default (more than [`SPARSE_THRESHOLD`]
    /// states, no algebraic states, no delays) and the kernels are within `limits`.
    pub(crate) fn build(
        n_states: usize,
        n_algebraic: u32,
        delays: bool,
        pattern: &SparsityPattern,
        limits: Limits,
    ) -> Option<LuKernel> {
        if n_states <= SPARSE_THRESHOLD || n_algebraic != 0 || delays || limits.lu_kernel == 0 {
            return None;
        }
        let numeric = Numeric::for_kernel(
            n_states,
            &pattern.col_ptr,
            &pattern.row_idx,
            &mut sbmlsim_sparse_lu::Amd::new(),
        )?;
        if !numeric.has_kernel(limits.lu_kernel) {
            return None;
        }
        Some(LuKernel {
            chunks: refactor_chunks(&numeric, n_states, limits)?,
            solve: solve_code(&numeric, n_states, limits)?,
            n: n_states,
            fingerprint: numeric.fingerprint(),
        })
    }

    /// Adds the functions of the kernels to the module and exports them.
    pub(crate) fn add(&self, m: &mut ModuleBuilder) {
        // the refactorization: one function, or helpers of the columns called in order by it
        if let [chunk] = self.chunks.as_slice() {
            m.raw(
                Some(LU_REFACTOR),
                &REFACTOR_PARAMS,
                &[I32],
                RawCode {
                    integers: 0,
                    floats: chunk.floats,
                    code: chunk.code.clone(),
                    calls: Vec::new(),
                },
            );
        } else {
            let mut code = Vec::new();
            let mut calls = Vec::new();
            for chunk in &self.chunks {
                let helper = m.raw(
                    None,
                    &REFACTOR_PARAMS,
                    &[I32],
                    RawCode {
                        integers: 0,
                        floats: chunk.floats,
                        code: chunk.code.clone(),
                        calls: Vec::new(),
                    },
                );
                let mut sink = InstructionSink::new(&mut code);
                for p in 0..REFACTOR_PARAMS.len() as u32 {
                    sink.local_get(p);
                }
                call_defined(&mut code, &mut calls, helper);
                // the status of the helper: return it unless 0 (the local 8, an i32)
                InstructionSink::new(&mut code)
                    .local_tee(8)
                    .if_(BlockType::Empty)
                    .local_get(8)
                    .return_()
                    .end();
            }
            InstructionSink::new(&mut code).i32_const(0);
            m.raw(
                Some(LU_REFACTOR),
                &REFACTOR_PARAMS,
                &[I32],
                RawCode {
                    integers: 1,
                    floats: 0,
                    code,
                    calls,
                },
            );
        }
        m.raw(
            Some(LU_SOLVE),
            &SOLVE_PARAMS,
            &[],
            RawCode {
                integers: 0,
                floats: self.n as u32,
                code: self.solve.clone(),
                calls: Vec::new(),
            },
        );
        let mut code = Vec::new();
        InstructionSink::new(&mut code).i64_const(self.fingerprint as i64);
        m.raw(
            Some(LU_FINGERPRINT),
            &[],
            &[I64],
            RawCode {
                integers: 0,
                floats: 0,
                code,
                calls: Vec::new(),
            },
        );
    }
}

/// The code of a function of the refactorization (without its final `end`) and its `f64`
/// locals.
struct Chunk {
    code: Vec<u8>,
    floats: u32,
}

/// The functions of the refactorization within `limits`, split at the columns above
/// `limits.lu_refactor_bytes`, or `None` where a column alone is above the limits.
fn refactor_chunks(numeric: &Numeric, n: usize, limits: Limits) -> Option<Vec<Chunk>> {
    let mut sink = RefactorSink {
        chunks: Vec::new(),
        code: Vec::new(),
        floats: 2,
        column_start: 0,
        column_floats: 0,
        local: vec![u32::MAX; n],
        limits,
        failed: false,
    };
    numeric.write_refactor(&mut sink);
    if sink.failed {
        return None;
    }
    let mut chunks = sink.chunks;
    InstructionSink::new(&mut sink.code).i32_const(0);
    chunks.push(Chunk {
        code: sink.code,
        floats: sink.floats,
    });
    Some(chunks)
}

/// The [`KernelSink`] of the refactorization: the row `r` of a column in the local
/// `local[r]`, assigned when the column starts.
struct RefactorSink {
    /// The functions closed before the current one.
    chunks: Vec<Chunk>,
    code: Vec<u8>,
    /// The `f64` locals of the current function (`m`, `a` and the rows of its largest column).
    floats: u32,
    /// The start of the current column in `code`.
    column_start: usize,
    /// The `f64` locals of the current column.
    column_floats: u32,
    local: Vec<u32>,
    limits: Limits,
    /// A column alone above the limits.
    failed: bool,
}

impl RefactorSink {
    fn sink(&mut self) -> InstructionSink<'_> {
        InstructionSink::new(&mut self.code)
    }
    fn x(&self, r: usize) -> u32 {
        self.local[r]
    }
}

impl KernelSink for RefactorSink {
    fn column(&mut self, _k: usize, rows: &[usize]) {
        self.column_start = self.code.len();
        self.column_floats = 2 + rows.len() as u32;
        for (slot, &r) in rows.iter().enumerate() {
            self.local[r] = X0 + slot as u32;
        }
        let mut sink = InstructionSink::new(&mut self.code);
        for slot in 0..rows.len() as u32 {
            sink.f64_const(0.0.into()).local_set(X0 + slot);
        }
    }
    fn scatter(&mut self, at_: usize, e: usize, row: usize) {
        let x = self.x(at_);
        self.sink()
            .local_get(V)
            .f64_load(at(e))
            .local_get(RINV)
            .f64_load(at(row))
            .f64_mul()
            .local_set(x);
    }
    fn scatter_outside(&mut self, off: usize, e: usize, row: usize) {
        self.sink()
            .local_get(OX)
            .local_get(V)
            .f64_load(at(e))
            .local_get(RINV)
            .f64_load(at(row))
            .f64_mul()
            .f64_store(at(off));
    }
    fn store_u(&mut self, q: usize, j: usize) {
        let x = self.x(j);
        self.sink().local_get(UX).local_get(x).f64_store(at(q));
    }
    fn eliminate(&mut self, i: usize, l: usize, j: usize) {
        let (xi, xj) = (self.x(i), self.x(j));
        self.sink()
            .local_get(xi)
            .local_get(LX)
            .f64_load(at(l))
            .local_get(xj)
            .f64_mul()
            .f64_sub()
            .local_set(xi);
    }
    fn check(&mut self, k: usize, candidates: &[usize]) {
        let xs: Vec<u32> = candidates.iter().map(|&c| self.x(c)).collect();
        let xk = self.x(k);
        let mut sink = self.sink();
        sink.local_get(CHECK)
            .if_(BlockType::Empty)
            .f64_const(0.0.into())
            .local_set(M);
        // a = fabs(x); if (a > m) m = a;
        for x in xs {
            sink.local_get(x)
                .f64_abs()
                .local_tee(A)
                .local_get(M)
                .f64_gt()
                .if_(BlockType::Empty)
                .local_get(A)
                .local_set(M)
                .end();
        }
        // if (!(m > 0.0) || !(fabs(x{k}) >= tol * m)) return -1;
        sink.local_get(M)
            .f64_const(0.0.into())
            .f64_gt()
            .i32_eqz()
            .local_get(xk)
            .f64_abs()
            .local_get(TOL)
            .local_get(M)
            .f64_mul()
            .f64_ge()
            .i32_eqz()
            .i32_or()
            .if_(BlockType::Empty)
            .i32_const(-1)
            .return_()
            .end()
            .end();
    }
    fn pivot(&mut self, k: usize) {
        let xk = self.x(k);
        self.sink()
            .local_get(xk)
            .f64_const(0.0.into())
            .f64_eq()
            .if_(BlockType::Empty)
            .i32_const(k as i32 + 1)
            .return_()
            .end()
            .local_get(DIAG)
            .local_get(xk)
            .f64_store(at(k));
    }
    fn store_l(&mut self, l: usize, i: usize, k: usize) {
        let (xi, xk) = (self.x(i), self.x(k));
        self.sink()
            .local_get(LX)
            .local_get(xi)
            .local_get(xk)
            .f64_div()
            .f64_store(at(l));
    }
    fn end_column(&mut self, _k: usize) {
        let limits = self.limits;
        let within = |floats: u32, code: usize, bytes: usize| {
            (REFACTOR_PARAMS.len() as u32 + floats) as usize <= limits.locals
                && body_size(floats, code + 3) <= bytes
        };
        // a function of columns within `lu_refactor_bytes`, a column alone within the limits
        let bytes = if self.column_start == 0 {
            limits.bytes
        } else {
            limits.bytes.min(limits.lu_refactor_bytes)
        };
        let floats = self.floats.max(self.column_floats);
        if within(floats, self.code.len(), bytes) {
            self.floats = floats;
            return;
        }
        // the column in a function of its own, the one before closed without it
        let column = self.code.split_off(self.column_start);
        if self.column_start == 0 || !within(self.column_floats, column.len(), limits.bytes) {
            self.failed = true;
            return;
        }
        let mut code = std::mem::replace(&mut self.code, column);
        InstructionSink::new(&mut code).i32_const(0);
        self.chunks.push(Chunk {
            code,
            floats: self.floats,
        });
        self.floats = self.column_floats;
        self.column_start = 0;
    }
    fn load(&mut self, _k: usize, _row: usize) {
        unreachable!("the refactorization has no solve")
    }
    fn divide(&mut self, _k: usize) {
        unreachable!("the refactorization has no solve")
    }
    fn subtract(&mut self, _i: usize, _factor: Factor, _q: usize, _k: usize) {
        unreachable!("the refactorization has no solve")
    }
    fn store(&mut self, _col: usize, _k: usize) {
        unreachable!("the refactorization has no solve")
    }
}

/// The code of the solve (without its final `end`), or `None` above `limits`.
fn solve_code(numeric: &Numeric, n: usize, limits: Limits) -> Option<Vec<u8>> {
    if SOLVE_PARAMS.len() + n > limits.locals {
        return None;
    }
    let mut sink = SolveSink(Vec::new());
    numeric.write_solve(&mut sink);
    (body_size(n as u32, sink.0.len()) <= limits.bytes).then_some(sink.0)
}

/// The [`KernelSink`] of the solve: `w{k}` in the local `W0 + k`.
struct SolveSink(Vec<u8>);

impl SolveSink {
    fn sink(&mut self) -> InstructionSink<'_> {
        InstructionSink::new(&mut self.0)
    }
}

impl KernelSink for SolveSink {
    fn column(&mut self, _k: usize, _rows: &[usize]) {
        unreachable!("the solve has no refactorization")
    }
    fn scatter(&mut self, _at: usize, _e: usize, _row: usize) {
        unreachable!("the solve has no refactorization")
    }
    fn scatter_outside(&mut self, _off: usize, _e: usize, _row: usize) {
        unreachable!("the solve has no refactorization")
    }
    fn store_u(&mut self, _q: usize, _j: usize) {
        unreachable!("the solve has no refactorization")
    }
    fn eliminate(&mut self, _i: usize, _l: usize, _j: usize) {
        unreachable!("the solve has no refactorization")
    }
    fn check(&mut self, _k: usize, _candidates: &[usize]) {
        unreachable!("the solve has no refactorization")
    }
    fn pivot(&mut self, _k: usize) {
        unreachable!("the solve has no refactorization")
    }
    fn store_l(&mut self, _l: usize, _i: usize, _k: usize) {
        unreachable!("the solve has no refactorization")
    }
    fn end_column(&mut self, _k: usize) {
        unreachable!("the solve has no refactorization")
    }
    fn load(&mut self, k: usize, row: usize) {
        self.sink()
            .local_get(0)
            .f64_load(at(row))
            .local_get(RINV)
            .f64_load(at(row))
            .f64_mul()
            .local_set(W0 + k as u32);
    }
    fn divide(&mut self, k: usize) {
        let w = W0 + k as u32;
        self.sink()
            .local_get(w)
            .local_get(DIAG)
            .f64_load(at(k))
            .f64_div()
            .local_set(w);
    }
    fn subtract(&mut self, i: usize, factor: Factor, q: usize, k: usize) {
        let array = match factor {
            Factor::L => LX,
            Factor::U => UX,
            Factor::Outside => OX,
        };
        let wi = W0 + i as u32;
        self.sink()
            .local_get(wi)
            .local_get(array)
            .f64_load(at(q))
            .local_get(W0 + k as u32)
            .f64_mul()
            .f64_sub()
            .local_set(wi);
    }
    fn store(&mut self, col: usize, k: usize) {
        self.sink()
            .local_get(0)
            .local_get(W0 + k as u32)
            .f64_store(at(col));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LU_REFACTOR_BYTES;

    /// A tridiagonal pattern of `n` columns with a coupling of the last state into the first.
    fn pattern(n: usize) -> SparsityPattern {
        let mut col_ptr = vec![0u32];
        let mut row_idx = Vec::new();
        for j in 0..n {
            let mut rows: Vec<u32> = [j.wrapping_sub(1), j, j + 1]
                .into_iter()
                .filter(|&r| r < n)
                .map(|r| r as u32)
                .collect();
            if j == n - 1 {
                rows.insert(0, 0);
            }
            rows.sort_unstable();
            rows.dedup();
            row_idx.extend(rows);
            col_ptr.push(row_idx.len() as u32);
        }
        SparsityPattern {
            n: n as u32,
            col_ptr,
            row_idx,
        }
    }

    #[test]
    fn the_refactorization_is_split_at_its_columns_above_the_limits() {
        let n = 300;
        let p = pattern(n);
        let mut amd = sbmlsim_sparse_lu::Amd::new();
        let numeric = Numeric::for_kernel(n, &p.col_ptr, &p.row_idx, &mut amd).unwrap();
        let whole = Limits {
            lu_refactor_bytes: usize::MAX,
            ..Limits::default()
        };
        let one = refactor_chunks(&numeric, n, whole).unwrap();
        assert_eq!(one.len(), 1);
        let tight = Limits {
            bytes: 2_000,
            ..Limits::default()
        };
        let chunks = refactor_chunks(&numeric, n, tight).unwrap();
        assert!(chunks.len() > 3, "{}", chunks.len());
        for chunk in &chunks {
            assert!(body_size(chunk.floats, chunk.code.len() + 1) <= tight.bytes);
        }
        // the same operations: the code of the columns only moves between the functions
        let total: usize = chunks.iter().map(|c| c.code.len()).sum();
        let i32_zero = 2;
        assert_eq!(
            total - i32_zero * chunks.len(),
            one[0].code.len() - i32_zero
        );
        // a column alone above the limits: no kernel
        let none = Limits {
            bytes: 20,
            ..Limits::default()
        };
        assert!(refactor_chunks(&numeric, n, none).is_none());
        assert!(LuKernel::build(n, 0, false, &p, none).is_none());
        assert!(
            LuKernel::build(SPARSE_THRESHOLD, 0, false, &pattern(6), Limits::default()).is_none()
        );
        assert!(LuKernel::build(n, 1, false, &p, Limits::default()).is_none());
        assert!(LuKernel::build(n, 0, true, &p, Limits::default()).is_none());
        assert!(LuKernel::build(n, 0, false, &p, Limits::default()).is_some());
    }

    /// The code of the columns of the refactorization in `chunks`, without the `i32.const 0`
    /// which ends each function.
    fn columns(chunks: &[Chunk]) -> Vec<u8> {
        chunks
            .iter()
            .flat_map(|c| c.code[..c.code.len() - 2].iter().copied())
            .collect()
    }

    #[test]
    fn the_refactorization_is_cut_at_lu_refactor_bytes() {
        assert_eq!(Limits::default().lu_refactor_bytes, LU_REFACTOR_BYTES);
        const { assert!(LU_REFACTOR_BYTES < crate::MAX_FUNCTION_BYTES / 10) };
        let n = 3_000;
        let p = pattern(n);
        let mut amd = sbmlsim_sparse_lu::Amd::new();
        let numeric = Numeric::for_kernel(n, &p.col_ptr, &p.row_idx, &mut amd).unwrap();
        let whole = Limits {
            lu_refactor_bytes: usize::MAX,
            ..Limits::default()
        };
        let one = refactor_chunks(&numeric, n, whole).unwrap();
        assert_eq!(one.len(), 1);
        assert!(body_size(one[0].floats, one[0].code.len() + 1) > 4 * LU_REFACTOR_BYTES);
        // the default limits: helpers of at most LU_REFACTOR_BYTES (no column alone is above
        // them), each but the last more than half full
        let chunks = refactor_chunks(&numeric, n, Limits::default()).unwrap();
        assert!(chunks.len() > 4, "{}", chunks.len());
        let sizes: Vec<usize> = chunks
            .iter()
            .map(|c| body_size(c.floats, c.code.len() + 1))
            .collect();
        assert!(sizes.iter().all(|&s| s <= LU_REFACTOR_BYTES), "{sizes:?}");
        assert!(
            sizes[..sizes.len() - 1]
                .iter()
                .all(|&s| s > LU_REFACTOR_BYTES / 2),
            "{sizes:?}"
        );
        // the same operations in the same order: the columns only move between the functions
        assert_eq!(columns(&chunks), columns(&one));
        // a column alone above lu_refactor_bytes is a function of its own within the limits
        let tiny = Limits {
            lu_refactor_bytes: 1,
            ..Limits::default()
        };
        let each = refactor_chunks(&numeric, n, tiny).unwrap();
        assert_eq!(each.len(), n);
        assert_eq!(columns(&each), columns(&one));
        assert!(LuKernel::build(n, 0, false, &p, tiny).is_some());
        // below the limits of a function lu_refactor_bytes is the cut, above them the limits
        let tight = Limits {
            bytes: 2_000,
            lu_refactor_bytes: 50_000,
            ..Limits::default()
        };
        let chunks = refactor_chunks(&numeric, n, tight).unwrap();
        assert!(
            chunks
                .iter()
                .all(|c| body_size(c.floats, c.code.len() + 1) <= tight.bytes)
        );
    }
}
