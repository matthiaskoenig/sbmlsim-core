//! The compiled kernels of the sparse solver of a model as native code: the operations of
//! [`Numeric::write_refactor`] and [`Numeric::write_solve`] of `sbmlsim-sparse-lu` in their
//! order, as the C target writes them (`Numeric::kernel_source`, see `lu_kernel.rs`), so the
//! kernels give the bits of the generic code of the solver.

use std::collections::HashMap;

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{AliasRegionData, InstBuilder, MemFlagsData, Value, types};
use cranelift_frontend::FunctionBuilder;
use sbmlsim_sparse_lu::{Factor, KernelSink, Numeric};

use super::expr::F64;

/// The arrays of the kernels, each in an alias region of its own (they do not overlap, as the
/// `restrict` of the C states).
#[derive(Clone, Copy)]
enum Array {
    V,
    Rinv,
    Lx,
    Ux,
    Diag,
    Ox,
    B,
}

struct Sink<'a, 'b> {
    b: &'b mut FunctionBuilder<'a>,
    arrays: HashMap<u8, (Value, MemFlagsData)>,
    tol: Option<Value>,
    check: Option<Value>,
    /// The locals `x{r}` of the column, or `w{k}` of the solve.
    x: HashMap<usize, Value>,
}

impl Sink<'_, '_> {
    fn base(&self, array: Array) -> (Value, MemFlagsData) {
        self.arrays[&(array as u8)]
    }

    fn load(&mut self, array: Array, i: usize) -> Value {
        let (base, flags) = self.base(array);
        self.b.ins().load(F64, flags, base, 8 * i as i32)
    }

    fn store(&mut self, array: Array, i: usize, v: Value) {
        let (base, flags) = self.base(array);
        self.b.ins().store(flags, v, base, 8 * i as i32);
    }

    fn get(&self, r: usize) -> Value {
        self.x[&r]
    }

    /// `return code` when `condition`, else on.
    fn return_if(&mut self, condition: Value, code: i64) {
        let exit = self.b.create_block();
        let on = self.b.create_block();
        self.b.ins().brif(condition, exit, &[], on, &[]);
        self.b.seal_block(exit);
        self.b.seal_block(on);
        self.b.switch_to_block(exit);
        let code = self.b.ins().iconst(types::I32, code);
        self.b.ins().return_(&[code]);
        self.b.switch_to_block(on);
    }

    /// `v[e] * rinv[row]`.
    fn scaled(&mut self, e: usize, row: usize) -> Value {
        let v = self.load(Array::V, e);
        let r = self.load(Array::Rinv, row);
        self.b.ins().fmul(v, r)
    }
}

impl KernelSink for Sink<'_, '_> {
    fn column(&mut self, _k: usize, rows: &[usize]) {
        self.x.clear();
        for &r in rows {
            let zero = self.b.ins().f64const(0.0);
            self.x.insert(r, zero);
        }
    }
    fn scatter(&mut self, at: usize, e: usize, row: usize) {
        let v = self.scaled(e, row);
        self.x.insert(at, v);
    }
    fn scatter_outside(&mut self, off: usize, e: usize, row: usize) {
        let v = self.scaled(e, row);
        self.store(Array::Ox, off, v);
    }
    fn store_u(&mut self, q: usize, j: usize) {
        let v = self.get(j);
        self.store(Array::Ux, q, v);
    }
    fn eliminate(&mut self, i: usize, l: usize, j: usize) {
        let factor = self.load(Array::Lx, l);
        let xj = self.get(j);
        let product = self.b.ins().fmul(factor, xj);
        let xi = self.get(i);
        let v = self.b.ins().fsub(xi, product);
        self.x.insert(i, v);
    }
    fn check(&mut self, k: usize, candidates: &[usize]) {
        // if (check) { m = max of fabs(x{c}) from 0 (a > m); if (!(m > 0) || !(fabs(x{k}) >=
        // tol * m)) return -1; }
        let check = self.check.expect("the check of the refactorization");
        let tol = self.tol.expect("the threshold of the refactorization");
        let checking = self.b.create_block();
        let done = self.b.create_block();
        let flag = self.b.ins().icmp_imm_u(IntCC::NotEqual, check, 0);
        self.b.ins().brif(flag, checking, &[], done, &[]);
        self.b.seal_block(checking);
        self.b.switch_to_block(checking);
        let mut m = self.b.ins().f64const(0.0);
        for &c in candidates {
            let xc = self.get(c);
            let a = self.b.ins().fabs(xc);
            let larger = self.b.ins().fcmp(FloatCC::GreaterThan, a, m);
            m = self.b.ins().select(larger, a, m);
        }
        let zero = self.b.ins().f64const(0.0);
        let no_magnitude = self
            .b
            .ins()
            .fcmp(FloatCC::UnorderedOrLessThanOrEqual, m, zero);
        let xk = self.get(k);
        let pivot = self.b.ins().fabs(xk);
        let bound = self.b.ins().fmul(tol, m);
        let small = self
            .b
            .ins()
            .fcmp(FloatCC::UnorderedOrLessThan, pivot, bound);
        let fail = self.b.ins().bor(no_magnitude, small);
        let exit = self.b.create_block();
        self.b.ins().brif(fail, exit, &[], done, &[]);
        self.b.seal_block(exit);
        self.b.seal_block(done);
        self.b.switch_to_block(exit);
        let code = self.b.ins().iconst(types::I32, -1);
        self.b.ins().return_(&[code]);
        self.b.switch_to_block(done);
    }
    fn pivot(&mut self, k: usize) {
        let xk = self.get(k);
        let zero = self.b.ins().f64const(0.0);
        let is_zero = self.b.ins().fcmp(FloatCC::Equal, xk, zero);
        self.return_if(is_zero, k as i64 + 1);
        self.store(Array::Diag, k, xk);
    }
    fn store_l(&mut self, l: usize, i: usize, k: usize) {
        let (xi, xk) = (self.get(i), self.get(k));
        let v = self.b.ins().fdiv(xi, xk);
        self.store(Array::Lx, l, v);
    }
    fn end_column(&mut self, _k: usize) {
        self.x.clear();
    }
    fn load(&mut self, k: usize, row: usize) {
        let b = Sink::load(self, Array::B, row);
        let r = Sink::load(self, Array::Rinv, row);
        let v = self.b.ins().fmul(b, r);
        self.x.insert(k, v);
    }
    fn divide(&mut self, k: usize) {
        let d = Sink::load(self, Array::Diag, k);
        let wk = self.get(k);
        let v = self.b.ins().fdiv(wk, d);
        self.x.insert(k, v);
    }
    fn subtract(&mut self, i: usize, factor: Factor, q: usize, k: usize) {
        let array = match factor {
            Factor::L => Array::Lx,
            Factor::U => Array::Ux,
            Factor::Outside => Array::Ox,
        };
        let f = Sink::load(self, array, q);
        let wk = self.get(k);
        let product = self.b.ins().fmul(f, wk);
        let wi = self.get(i);
        let v = self.b.ins().fsub(wi, product);
        self.x.insert(i, v);
    }
    fn store(&mut self, col: usize, k: usize) {
        let wk = self.get(k);
        Sink::store(self, Array::B, col, wk);
    }
}

/// The alias regions of `arrays` in the function of `b`, with their bases.
fn regions(
    b: &mut FunctionBuilder<'_>,
    arrays: &[(Array, Value)],
) -> HashMap<u8, (Value, MemFlagsData)> {
    arrays
        .iter()
        .map(|&(array, base)| {
            let region = b.func.dfg.alias_regions.insert(AliasRegionData {
                user_id: 10 + array as u32,
                description: "an array of the sparse LU".into(),
            });
            let mut flags = MemFlagsData::trusted().with_alias_region(Some(region));
            if matches!(array, Array::V | Array::Rinv) {
                flags = flags.with_readonly(true).with_can_move(true);
            }
            (array as u8, (base, flags))
        })
        .collect()
}

/// The body of the refactorization `(v, rinv, lx, ux, diag, ox, tol, check) -> i32` of
/// `numeric` into the entry block of `b`, whose parameters are those.
pub(super) fn refactor(b: &mut FunctionBuilder<'_>, params: &[Value], numeric: &Numeric) {
    let arrays = regions(
        b,
        &[
            (Array::V, params[0]),
            (Array::Rinv, params[1]),
            (Array::Lx, params[2]),
            (Array::Ux, params[3]),
            (Array::Diag, params[4]),
            (Array::Ox, params[5]),
        ],
    );
    let mut sink = Sink {
        b,
        arrays,
        tol: Some(params[6]),
        check: Some(params[7]),
        x: HashMap::new(),
    };
    numeric.write_refactor(&mut sink);
    let zero = sink.b.ins().iconst(types::I32, 0);
    sink.b.ins().return_(&[zero]);
}

/// The body of the solve `(b, rinv, lx, ux, diag, ox)` of `numeric` into the entry block of
/// `b`, whose parameters are those.
pub(super) fn solve(b: &mut FunctionBuilder<'_>, params: &[Value], numeric: &Numeric) {
    let arrays = regions(
        b,
        &[
            (Array::B, params[0]),
            (Array::Rinv, params[1]),
            (Array::Lx, params[2]),
            (Array::Ux, params[3]),
            (Array::Diag, params[4]),
            (Array::Ox, params[5]),
        ],
    );
    let mut sink = Sink {
        b,
        arrays,
        tol: None,
        check: None,
        x: HashMap::new(),
    };
    numeric.write_solve(&mut sink);
    sink.b.ins().return_(&[]);
}
