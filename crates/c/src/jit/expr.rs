//! The body of a function of the JIT: the expressions of the model representation as
//! Cranelift IR, operation for operation those of the C target (`emit.rs`, its template
//! `MATH`), with the functions of mathlib, so the code computes the bits of the C.

use std::collections::HashMap;

use cranelift_codegen::ir::condcodes::FloatCC;
use cranelift_codegen::ir::{
    FuncRef, InstBuilder, MemFlagsData, StackSlot, StackSlotData, StackSlotKind, Value, types,
};
use cranelift_frontend::FunctionBuilder;
use cranelift_jit::JITModule;
use cranelift_module::{FuncId, Module};
use sbmlsim_ir::eval::{HALF_PI, QUOTIENT_HIGH, QUOTIENT_INVALID, QUOTIENT_LOW, is_boolean};
use sbmlsim_ir::optimize::{Program, Statement};
use sbmlsim_ir::{Expr, Model, Op, Symbol};

use crate::CError;
use crate::emit::EventSink;

pub(super) const F64: types::Type = types::F64;

/// The functions of mathlib the code calls, by their symbol, with their arity. Each is the
/// function of the C target of the same name (`sbmlsim_mathlib_<name>`).
pub(super) const MATH: [(&str, usize); 26] = [
    ("math_exp", 1),
    ("math_log", 1),
    ("math_pow", 2),
    ("math_sin", 1),
    ("math_cos", 1),
    ("math_tan", 1),
    ("math_asin", 1),
    ("math_acos", 1),
    ("math_atan", 1),
    ("math_sinh", 1),
    ("math_cosh", 1),
    ("math_tanh", 1),
    ("math_log1p", 1),
    ("math_expm1", 1),
    ("math_fmod", 2),
    ("math_factorial", 1),
    ("math_normal_ppf", 1),
    ("math_normal_cdf", 1),
    // the functions of the draws of distrib without a closed form (`sbmlsim_ir::Special`),
    // which the C target has not
    ("math_gamma_p", 2),
    ("math_gamma_q", 2),
    ("math_gamma_p_inv", 2),
    ("math_gamma_q_inv", 2),
    ("math_poisson_cdf", 2),
    ("math_poisson_ppf", 2),
    ("math_binomial_cdf", 3),
    ("math_binomial_ppf", 3),
];

/// The address of the function of mathlib of the symbol `name` of [`MATH`].
pub(super) fn math_address(name: &str) -> *const u8 {
    use sbmlsim_mathlib as m;
    match name {
        "math_exp" => m::math_exp as *const u8,
        "math_log" => m::math_log as *const u8,
        "math_pow" => m::math_pow as *const u8,
        "math_sin" => m::math_sin as *const u8,
        "math_cos" => m::math_cos as *const u8,
        "math_tan" => m::math_tan as *const u8,
        "math_asin" => m::math_asin as *const u8,
        "math_acos" => m::math_acos as *const u8,
        "math_atan" => m::math_atan as *const u8,
        "math_sinh" => m::math_sinh as *const u8,
        "math_cosh" => m::math_cosh as *const u8,
        "math_tanh" => m::math_tanh as *const u8,
        "math_log1p" => m::math_log1p as *const u8,
        "math_expm1" => m::math_expm1 as *const u8,
        "math_fmod" => m::math_fmod as *const u8,
        "math_factorial" => m::math_factorial as *const u8,
        "math_normal_ppf" => m::math_normal_ppf as *const u8,
        "math_normal_cdf" => m::math_normal_cdf as *const u8,
        _ => sbmlsim_ir::Special::ALL
            .into_iter()
            .find(|special| special.name() == name)
            .map(sbmlsim_ir::Special::address)
            .unwrap_or_else(|| unreachable!("{name} is no function of mathlib the JIT calls")),
    }
}

/// How a function reads and writes the memory of `y` and `p`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    /// The function only reads `y` and `p` and writes its own output (the vectors of one call
    /// do not overlap, as the `restrict` of the C states): a load may move and merge.
    Pure,
    /// The function writes `y` or `p`: every load and store stays where it is.
    Mutating,
}

const LANES: usize = 32;

/// One call across the JIT boundary per group of independent activations.
/// Keep mathlib's precise scalar operations, including for nonfinite inputs.
pub(super) unsafe extern "C" fn tanh_batch(data: *mut f64, len: u32) {
    // SAFETY: emit_tanh writes the first len doubles in a private, aligned
    // stack slot of LANES doubles and reloads them only after the call.
    let values = unsafe { std::slice::from_raw_parts_mut(data, len as usize) };
    for x in values {
        *x = sbmlsim_mathlib::f::math_tanh(*x);
    }
}

fn tanh_input(statement: &Statement) -> Option<(Symbol, &Expr)> {
    let Statement::Let(target, Expr::Apply { op: Op::Tanh, args }) = statement else {
        return None;
    };
    Some((*target, &args[0]))
}

/// The body of a function being built: the builder, the arguments `t`, `y` and `p`, and the
/// lets of the program, which shadow the memory of their symbols.
pub(super) struct Body<'f, 'a> {
    pub(super) b: &'f mut FunctionBuilder<'a>,
    module: &'f mut JITModule,
    math_ids: &'f HashMap<&'static str, FuncId>,
    math: HashMap<&'static str, FuncRef>,
    t: Option<Value>,
    y: Option<Value>,
    p: Option<Value>,
    n_params: u32,
    lets: HashMap<Symbol, Value>,
    activation_slot: Option<StackSlot>,
    saved: Vec<HashMap<Symbol, Value>>,
    load: MemFlagsData,
    /// The flags of a store into `y` or `p` (a [`Access::Mutating`] function).
    store_memory: MemFlagsData,
    /// The flags of a store into the output of the function.
    pub(super) store_output: MemFlagsData,
}

impl<'f, 'a> Body<'f, 'a> {
    /// The body of a function of `access` whose arguments are `t`, `y` and `p` (those it has).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        b: &'f mut FunctionBuilder<'a>,
        module: &'f mut JITModule,
        math_ids: &'f HashMap<&'static str, FuncId>,
        access: Access,
        n_params: u32,
        t: Option<Value>,
        y: Option<Value>,
        p: Option<Value>,
    ) -> Body<'f, 'a> {
        let (load, store_memory, store_output) = match access {
            Access::Pure => {
                let inputs =
                    b.func
                        .dfg
                        .alias_regions
                        .insert(cranelift_codegen::ir::AliasRegionData {
                            user_id: 1,
                            description: "y and p".into(),
                        });
                let outputs =
                    b.func
                        .dfg
                        .alias_regions
                        .insert(cranelift_codegen::ir::AliasRegionData {
                            user_id: 2,
                            description: "output".into(),
                        });
                (
                    MemFlagsData::trusted()
                        .with_readonly(true)
                        .with_can_move(true)
                        .with_alias_region(Some(inputs)),
                    MemFlagsData::trusted().with_alias_region(Some(inputs)),
                    MemFlagsData::trusted().with_alias_region(Some(outputs)),
                )
            }
            Access::Mutating => (
                MemFlagsData::trusted(),
                MemFlagsData::trusted(),
                MemFlagsData::trusted(),
            ),
        };
        Body {
            b,
            module,
            math_ids,
            math: HashMap::new(),
            t,
            y,
            p,
            n_params,
            lets: HashMap::new(),
            activation_slot: None,
            saved: Vec::new(),
            load,
            store_memory,
            store_output,
        }
    }

    /// A block of the code begins: the lets defined in it end with it.
    pub(super) fn open(&mut self) {
        self.saved.push(self.lets.clone());
    }

    /// The block ends.
    pub(super) fn close(&mut self) {
        self.lets = self.saved.pop().expect("an open block");
    }

    /// The statements of `program`, the output `k` written by `output`.
    pub(super) fn program(
        &mut self,
        program: &Program,
        mut output: impl FnMut(&mut Self, u32, &Expr) -> Result<(), CError>,
    ) -> Result<(), CError> {
        let mut k = 0;
        let mut statements = program.statements.as_slice();
        while let Some((statement, rest)) = statements.split_first() {
            if tanh_input(statement).is_some() {
                let lanes = self.emit_tanh(statements)?;
                if lanes > 0 {
                    statements = &statements[lanes..];
                    continue;
                }
            }
            statements = rest;
            match statement {
                Statement::Let(symbol, e) => {
                    let v = self.value(e)?;
                    self.lets.insert(*symbol, v);
                }
                Statement::Output(e) => {
                    output(self, k, e)?;
                    k += 1;
                }
            }
        }
        Ok(())
    }

    /// Batch adjacent tanh assignments without crossing a data dependency.
    fn emit_tanh(&mut self, statements: &[Statement]) -> Result<usize, CError> {
        let mut targets = Vec::new();
        for statement in statements.iter().take(LANES) {
            let Some((target, input)) = tanh_input(statement) else {
                break;
            };
            let mut depends = false;
            input.visit_symbols(&mut |s| depends |= targets.contains(&s));
            if depends {
                break;
            }
            targets.push(target);
        }
        let n = targets.len();
        if n < 3 {
            return Ok(0);
        }
        let slot = *self.activation_slot.get_or_insert_with(|| {
            self.b.create_sized_stack_slot(StackSlotData::new(
                StackSlotKind::ExplicitSlot,
                LANES as u32 * 8,
                3,
            ))
        });
        let ty = self.module.target_config().pointer_type();
        for (i, statement) in statements[..n].iter().enumerate() {
            let (_, input) = tanh_input(statement).unwrap();
            let x = self.value(input)?;
            self.b.ins().stack_store(ty, x, slot, 8 * i as i32);
        }
        let data = self.b.ins().stack_addr(ty, slot, 0);
        let count = self.b.ins().iconst(types::I32, n as i64);
        let f = self.math_function("tanh_batch");
        self.b.ins().call(f, &[data, count]);
        for (i, target) in targets.into_iter().enumerate() {
            let result = self.b.ins().stack_load(ty, F64, slot, 8 * i as i32);
            self.lets.insert(target, result);
        }
        Ok(n)
    }

    /// A let (in particular, an assignment rule) shadows its backing memory.
    pub(super) fn direct_selection(&self, e: &Expr) -> Option<Symbol> {
        match e {
            Expr::Symbol(s) if !self.lets.contains_key(s) => Some(*s),
            _ => None,
        }
    }

    /// The memory of a state, a parameter or a constant: its base and offset.
    fn address(&self, s: Symbol) -> (Value, i32) {
        let (base, index) = match s {
            Symbol::State(i) => (self.y, i),
            Symbol::Param(i) => (self.p, i),
            Symbol::Constant(k) => (self.p, self.n_params + k),
            Symbol::Time | Symbol::Derivative(_) | Symbol::Common(_) => {
                unreachable!("{s:?} is no entity of the memory")
            }
        };
        let base = base.unwrap_or_else(|| panic!("{s:?} in a function without its vector"));
        (base, 8 * index as i32)
    }

    /// The value of `e` into the memory of `s`.
    pub(super) fn store_symbol(&mut self, s: Symbol, e: &Expr) -> Result<(), CError> {
        let v = self.value(e)?;
        self.store_value_at(s, v);
        Ok(())
    }

    pub(super) fn store_value_at(&mut self, s: Symbol, v: Value) {
        let (base, offset) = self.address(s);
        let flags = self.store_memory;
        self.b.ins().store(flags, v, base, offset);
    }

    /// The value of `e` into `out[k]` of the output `out`.
    pub(super) fn store_output(&mut self, out: Value, k: u32, e: &Expr) -> Result<(), CError> {
        let v = self.value(e)?;
        let flags = self.store_output;
        self.b.ins().store(flags, v, out, 8 * k as i32);
        Ok(())
    }

    /// The value of a symbol: its let, else the time or its memory.
    fn read(&mut self, s: Symbol) -> Value {
        if let Some(v) = self.lets.get(&s) {
            return *v;
        }
        match s {
            Symbol::Time => self.t.expect("the time in a function without it"),
            Symbol::Derivative(_) | Symbol::Common(_) => unreachable!("{s:?} read before its let"),
            _ => {
                let (base, offset) = self.address(s);
                let flags = self.load;
                self.b.ins().load(F64, flags, base, offset)
            }
        }
    }

    pub(super) fn num(&mut self, x: f64) -> Value {
        self.b.ins().f64const(x)
    }

    fn math_function(&mut self, name: &'static str) -> FuncRef {
        match self.math.get(name) {
            Some(f) => *f,
            None => {
                let f = self
                    .module
                    .declare_func_in_func(self.math_ids[name], self.b.func);
                self.math.insert(name, f);
                f
            }
        }
    }

    fn call(&mut self, name: &'static str, args: &[Value]) -> Value {
        let f = self.math_function(name);
        let inst = self.b.ins().call(f, args);
        self.b.inst_results(inst)[0]
    }

    /// The call of a function of the draws of distrib.
    fn special(&mut self, special: sbmlsim_ir::Special, args: &[Expr]) -> Result<Value, CError> {
        let values = args
            .iter()
            .map(|a| self.value(a))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(self.call(special.name(), &values))
    }

    fn call1(&mut self, name: &'static str, e: &Expr) -> Result<Value, CError> {
        let x = self.value(e)?;
        Ok(self.call(name, &[x]))
    }

    fn recip(&mut self, x: Value) -> Value {
        let one = self.num(1.0);
        self.b.ins().fdiv(one, x)
    }

    /// `sqrt` of `<math.h>`, exact.
    fn sqrt(&mut self, x: Value) -> Value {
        self.b.ins().sqrt(x)
    }

    /// `a > b ? a : b` (`sbmlsim_math_max`) and `a < b ? a : b` (`sbmlsim_math_min`).
    fn pick(&mut self, cc: FloatCC, a: Value, b: Value) -> Value {
        let c = self.b.ins().fcmp(cc, a, b);
        self.b.ins().select(c, a, b)
    }

    /// The left fold of `f` over `args` (at least one).
    fn fold(
        &mut self,
        args: &[Expr],
        f: impl Fn(&mut Self, Value, Value) -> Value,
    ) -> Result<Value, CError> {
        let mut acc = self.value(&args[0])?;
        for a in &args[1..] {
            let v = self.value(a)?;
            acc = f(self, acc, v);
        }
        Ok(acc)
    }

    /// An expression as a double.
    pub(super) fn value(&mut self, e: &Expr) -> Result<Value, CError> {
        Ok(match e {
            Expr::Number(x) => self.num(*x),
            Expr::Bool(v) => self.num(if *v { 1.0 } else { 0.0 }),
            Expr::Symbol(s) => self.read(*s),
            Expr::Apply { op, .. } if is_boolean(*op) => {
                let c = self.boolean(e)?;
                let (one, zero) = (self.num(1.0), self.num(0.0));
                self.b.ins().select(c, one, zero)
            }
            Expr::Apply { op, args } => self.apply(*op, args)?,
            Expr::Piecewise { pieces, otherwise } => {
                self.piecewise(pieces, otherwise.as_deref())?
            }
        })
    }

    /// The first value of `pieces` whose condition is true, else `otherwise` (NaN without):
    /// pieces of cheap values and conditions as selects, others as the lazy chain of the C.
    fn piecewise(
        &mut self,
        pieces: &[(Expr, Expr)],
        otherwise: Option<&Expr>,
    ) -> Result<Value, CError> {
        let cheap = pieces.iter().all(|(v, c)| cheap(v) && cheap(c)) && otherwise.is_none_or(cheap);
        if cheap {
            // from the last piece to the first, so the first true condition wins
            let mut acc = match otherwise {
                Some(o) => self.value(o)?,
                None => self.num(f64::NAN),
            };
            for (value, condition) in pieces.iter().rev() {
                let c = self.boolean(condition)?;
                let v = self.value(value)?;
                acc = self.b.ins().select(c, v, acc);
            }
            return Ok(acc);
        }
        let merge = self.b.create_block();
        self.b.append_block_param(merge, F64);
        for (value, condition) in pieces {
            let c = self.boolean(condition)?;
            let then = self.b.create_block();
            let next = self.b.create_block();
            self.b.ins().brif(c, then, &[], next, &[]);
            self.b.seal_block(then);
            self.b.seal_block(next);
            self.b.switch_to_block(then);
            self.open();
            let v = self.value(value)?;
            self.close();
            self.b.ins().jump(merge, &[v.into()]);
            self.b.switch_to_block(next);
        }
        self.open();
        let v = match otherwise {
            Some(o) => self.value(o)?,
            None => self.num(f64::NAN),
        };
        self.close();
        self.b.ins().jump(merge, &[v.into()]);
        self.b.seal_block(merge);
        self.b.switch_to_block(merge);
        Ok(self.b.block_params(merge)[0])
    }

    /// An expression as a boolean, an `i8` of 0 or 1.
    pub(super) fn boolean(&mut self, e: &Expr) -> Result<Value, CError> {
        Ok(match e {
            Expr::Bool(v) => self.b.ins().iconst(types::I8, *v as i64),
            Expr::Apply { op, args } if is_boolean(*op) => match op {
                Op::And | Op::Or | Op::Xor => {
                    if args.is_empty() {
                        return Ok(self.b.ins().iconst(types::I8, (*op == Op::And) as i64));
                    }
                    let mut acc = self.boolean(&args[0])?;
                    for a in &args[1..] {
                        let v = self.boolean(a)?;
                        acc = match op {
                            Op::And => self.b.ins().band(acc, v),
                            Op::Or => self.b.ins().bor(acc, v),
                            _ => self.b.ins().bxor(acc, v),
                        };
                    }
                    acc
                }
                Op::Not => {
                    let v = self.boolean(&args[0])?;
                    self.b.ins().bxor_imm_u(v, 1)
                }
                Op::Implies => {
                    let a = self.boolean(&args[0])?;
                    let b = self.boolean(&args[1])?;
                    let not_a = self.b.ins().bxor_imm_u(a, 1);
                    self.b.ins().bor(not_a, b)
                }
                _ => self.relation(*op, args)?,
            },
            _ => {
                let v = self.value(e)?;
                let magnitude = self.b.ins().fabs(v);
                let zero = self.num(0.0);
                self.b.ins().fcmp(FloatCC::GreaterThan, magnitude, zero)
            }
        })
    }

    /// The relation of `sbmlsim_math_eq` and the others, a chain over more than two arguments.
    fn relation(&mut self, op: Op, args: &[Expr]) -> Result<Value, CError> {
        // the negated ordered comparisons of the C: true when an argument is NaN, but `neq`
        let cc = match op {
            Op::Eq => FloatCC::UnorderedOrEqual,
            Op::Neq => FloatCC::NotEqual,
            Op::Gt => FloatCC::UnorderedOrGreaterThan,
            Op::Lt => FloatCC::UnorderedOrLessThan,
            Op::Geq => FloatCC::UnorderedOrGreaterThanOrEqual,
            Op::Leq => FloatCC::UnorderedOrLessThanOrEqual,
            _ => unreachable!("{op:?} is no relation"),
        };
        if args.len() < 2 {
            return Ok(self.b.ins().iconst(types::I8, 1));
        }
        let values = args
            .iter()
            .map(|a| self.value(a))
            .collect::<Result<Vec<_>, _>>()?;
        let mut acc = None;
        for w in values.windows(2) {
            let c = self.b.ins().fcmp(cc, w[0], w[1]);
            acc = Some(match acc {
                None => c,
                Some(a) => self.b.ins().band(a, c),
            });
        }
        Ok(acc.expect("two arguments"))
    }

    /// An arithmetic operator or a function.
    fn apply(&mut self, op: Op, args: &[Expr]) -> Result<Value, CError> {
        // before the operators, so that the frame of this function, which recurses through
        // every nested expression, holds nothing of the call
        if let Op::Special(special) = op {
            return self.special(special, args);
        }
        Ok(match op {
            Op::Delay | Op::HistoryQuery => {
                return Err(CError::JitUnsupported {
                    feature: "a model which reads its history (delay)".to_string(),
                });
            }
            Op::Plus | Op::Times => match args {
                [] => self.num(if op == Op::Plus { 0.0 } else { 1.0 }),
                [a] => self.value(a)?,
                _ => self.fold(args, |l, a, b| {
                    if op == Op::Plus {
                        l.b.ins().fadd(a, b)
                    } else {
                        l.b.ins().fmul(a, b)
                    }
                })?,
            },
            Op::Minus if args.len() == 1 => {
                let zero = self.num(0.0);
                let x = self.value(&args[0])?;
                self.b.ins().fsub(zero, x)
            }
            Op::Minus | Op::Divide => {
                let a = self.value(&args[0])?;
                let b = self.value(&args[1])?;
                if op == Op::Minus {
                    self.b.ins().fsub(a, b)
                } else {
                    self.b.ins().fdiv(a, b)
                }
            }
            Op::Power => {
                let a = self.value(&args[0])?;
                let b = self.value(&args[1])?;
                self.call("math_pow", &[a, b])
            }
            Op::Root if args.len() == 1 => {
                let x = self.value(&args[0])?;
                let half = self.num(0.5);
                self.call("math_pow", &[x, half])
            }
            Op::Root => {
                let x = self.value(&args[1])?;
                let n = self.value(&args[0])?;
                let r = self.recip(n);
                self.call("math_pow", &[x, r])
            }
            Op::Abs => {
                let x = self.value(&args[0])?;
                self.b.ins().fabs(x)
            }
            Op::Floor => {
                let x = self.value(&args[0])?;
                self.b.ins().floor(x)
            }
            Op::Ceiling => {
                let x = self.value(&args[0])?;
                self.b.ins().ceil(x)
            }
            Op::Log if args.len() == 1 => {
                let x = self.call1("math_log", &args[0])?;
                let ten = self.num(10.0);
                let d = self.call("math_log", &[ten]);
                self.b.ins().fdiv(x, d)
            }
            Op::Log => {
                let x = self.call1("math_log", &args[1])?;
                let d = self.call1("math_log", &args[0])?;
                self.b.ins().fdiv(x, d)
            }
            Op::Exp => self.call1("math_exp", &args[0])?,
            Op::Ln => self.call1("math_log", &args[0])?,
            Op::Factorial => self.call1("math_factorial", &args[0])?,
            Op::Special(_) => unreachable!("returned above"),
            Op::NormalPpf => self.call1("math_normal_ppf", &args[0])?,
            Op::NormalCdf => self.call1("math_normal_cdf", &args[0])?,
            Op::Log1p => self.call1("math_log1p", &args[0])?,
            Op::Expm1 => self.call1("math_expm1", &args[0])?,
            Op::Sin => self.call1("math_sin", &args[0])?,
            Op::Cos => self.call1("math_cos", &args[0])?,
            Op::Tan => self.call1("math_tan", &args[0])?,
            Op::Sinh => self.call1("math_sinh", &args[0])?,
            Op::Cosh => self.call1("math_cosh", &args[0])?,
            Op::Tanh => self.call1("math_tanh", &args[0])?,
            Op::Arcsin => self.call1("math_asin", &args[0])?,
            Op::Arccos => self.call1("math_acos", &args[0])?,
            Op::Arctan => self.call1("math_atan", &args[0])?,
            Op::Sec | Op::Csc | Op::Cot | Op::Sech | Op::Csch => {
                let function = match op {
                    Op::Sec => "math_cos",
                    Op::Csc => "math_sin",
                    Op::Cot => "math_tan",
                    Op::Sech => "math_cosh",
                    _ => "math_sinh",
                };
                let v = self.call1(function, &args[0])?;
                self.recip(v)
            }
            Op::Coth => {
                // sbmlsim_math_coth: cosh(x) / sinh(x)
                let x = self.value(&args[0])?;
                let c = self.call("math_cosh", &[x]);
                let s = self.call("math_sinh", &[x]);
                self.b.ins().fdiv(c, s)
            }
            Op::Arcsec | Op::Arccsc => {
                let x = self.value(&args[0])?;
                let r = self.recip(x);
                self.call(
                    if op == Op::Arcsec {
                        "math_acos"
                    } else {
                        "math_asin"
                    },
                    &[r],
                )
            }
            Op::Arccot => {
                // sbmlsim_math_arccot: x == 0 ? pi / 2 : atan(1 / x), its atan only for x != 0
                let x = self.value(&args[0])?;
                let zero = self.num(0.0);
                let is_zero = self.b.ins().fcmp(FloatCC::Equal, x, zero);
                let merge = self.b.create_block();
                self.b.append_block_param(merge, F64);
                let other = self.b.create_block();
                let half_pi = self.num(HALF_PI);
                self.b
                    .ins()
                    .brif(is_zero, merge, &[half_pi.into()], other, &[]);
                self.b.seal_block(other);
                self.b.switch_to_block(other);
                let r = self.recip(x);
                let a = self.call("math_atan", &[r]);
                self.b.ins().jump(merge, &[a.into()]);
                self.b.seal_block(merge);
                self.b.switch_to_block(merge);
                self.b.block_params(merge)[0]
            }
            Op::Arcsinh | Op::Arccosh => {
                // log(x + sqrt(x * x +- 1))
                let x = self.value(&args[0])?;
                let xx = self.b.ins().fmul(x, x);
                let one = self.num(1.0);
                let inner = if op == Op::Arcsinh {
                    self.b.ins().fadd(xx, one)
                } else {
                    self.b.ins().fsub(xx, one)
                };
                let root = self.sqrt(inner);
                let sum = self.b.ins().fadd(x, root);
                self.call("math_log", &[sum])
            }
            Op::Arctanh => {
                let r = self.value(&args[0])?;
                self.half_log_ratio(r)
            }
            Op::Arccoth => {
                let x = self.value(&args[0])?;
                let r = self.recip(x);
                self.half_log_ratio(r)
            }
            Op::Arcsech => {
                // r = 1 / x; log(r + sqrt(r - 1) * sqrt(r + 1))
                let x = self.value(&args[0])?;
                let r = self.recip(x);
                let one = self.num(1.0);
                let below = self.b.ins().fsub(r, one);
                let above = self.b.ins().fadd(r, one);
                let a = self.sqrt(below);
                let b = self.sqrt(above);
                let product = self.b.ins().fmul(a, b);
                let sum = self.b.ins().fadd(r, product);
                self.call("math_log", &[sum])
            }
            Op::Arccsch => {
                // log(1 / x + sqrt(1 / (x * x) + 1))
                let x = self.value(&args[0])?;
                let r = self.recip(x);
                let xx = self.b.ins().fmul(x, x);
                let rr = self.recip(xx);
                let one = self.num(1.0);
                let inner = self.b.ins().fadd(rr, one);
                let root = self.sqrt(inner);
                let sum = self.b.ins().fadd(r, root);
                self.call("math_log", &[sum])
            }
            Op::XorSign => match args {
                [] => self.num(-1.0),
                _ => self.fold(args, |l, a, b| {
                    // sbmlsim_math_xorsign
                    let zero = l.num(0.0);
                    let minus_b = l.b.ins().fsub(zero, b);
                    let left = l.pick(FloatCC::LessThan, a, minus_b);
                    let minus_a = l.b.ins().fsub(zero, a);
                    let right = l.pick(FloatCC::LessThan, minus_a, b);
                    l.pick(FloatCC::GreaterThan, left, right)
                })?,
            },
            Op::Max | Op::Min => match args {
                [] => self.num(if op == Op::Max {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }),
                [a] => self.value(a)?,
                _ => {
                    let cc = if op == Op::Max {
                        FloatCC::GreaterThan
                    } else {
                        FloatCC::LessThan
                    };
                    self.fold(args, |l, a, b| l.pick(cc, a, b))?
                }
            },
            Op::Rem => {
                let a = self.value(&args[0])?;
                let b = self.value(&args[1])?;
                self.call("math_fmod", &[a, b])
            }
            Op::Quotient => {
                // sbmlsim_math_quotient: the truncation through an int32_t inside its range
                let a = self.value(&args[0])?;
                let b = self.value(&args[1])?;
                let q = self.b.ins().fdiv(a, b);
                let (low, high) = (self.num(QUOTIENT_LOW), self.num(QUOTIENT_HIGH));
                let above = self.b.ins().fcmp(FloatCC::GreaterThan, q, low);
                let below = self.b.ins().fcmp(FloatCC::LessThan, q, high);
                let inside = self.b.ins().band(above, below);
                let i = self.b.ins().fcvt_to_sint_sat(types::I32, q);
                let truncated = self.b.ins().fcvt_from_sint(F64, i);
                let invalid = self.num(QUOTIENT_INVALID);
                self.b.ins().select(inside, truncated, invalid)
            }
            _ => unreachable!("{op:?} is boolean"),
        })
    }

    /// `sbmlsim_math_half_log_ratio`: `(log(1 + r) - log(1 - r)) * 0.5`.
    fn half_log_ratio(&mut self, r: Value) -> Value {
        let one = self.num(1.0);
        let above = self.b.ins().fadd(one, r);
        let below = self.b.ins().fsub(one, r);
        let a = self.call("math_log", &[above]);
        let b = self.call("math_log", &[below]);
        let difference = self.b.ins().fsub(a, b);
        let half = self.num(0.5);
        self.b.ins().fmul(difference, half)
    }

    /// The assignment rules of `model` into lets, as [`crate::emit::Body::assign_locals`].
    fn assign_locals(&mut self, model: &Model) -> Result<(), CError> {
        self.lets.clear();
        for a in &model.assignment_rules {
            let v = self.value(&a.expr)?;
            self.lets.insert(a.target, v);
        }
        Ok(())
    }
}

/// Whether an expression is cheap and calls nothing: a piecewise of such pieces is a select,
/// which computes every piece.
fn cheap(e: &Expr) -> bool {
    match e {
        Expr::Number(_) | Expr::Bool(_) | Expr::Symbol(_) => true,
        Expr::Apply { op, args } => {
            matches!(
                op,
                Op::Plus
                    | Op::Minus
                    | Op::Times
                    | Op::Abs
                    | Op::Max
                    | Op::Min
                    | Op::Eq
                    | Op::Neq
                    | Op::Gt
                    | Op::Lt
                    | Op::Geq
                    | Op::Leq
                    | Op::And
                    | Op::Or
                    | Op::Not
            ) && args.len() <= 4
                && args.iter().all(cheap)
        }
        Expr::Piecewise { .. } => false,
    }
}

/// `event_apply` of one event ([`crate::emit::event_apply`]) into a [`Body`] whose `p` and `y`
/// are those of the function and whose `values` are the values of the assignments.
pub(super) struct EventBody<'b, 'f, 'a> {
    pub(super) body: &'b mut Body<'f, 'a>,
    pub(super) values: Value,
    /// The first error of an expression, which the trait cannot return.
    pub(super) error: Option<CError>,
}

impl EventBody<'_, '_, '_> {
    fn value_of(&mut self, j: usize) -> Value {
        let flags = MemFlagsData::trusted();
        self.body
            .b
            .ins()
            .load(F64, flags, self.values, 8 * j as i32)
    }

    /// `if (a != b) then() else otherwise()`, both storing, with the C's comparison (true for
    /// a NaN).
    fn branch(
        &mut self,
        a: Value,
        b: Value,
        then: impl FnOnce(&mut Self),
        otherwise: impl FnOnce(&mut Self),
    ) {
        let changed = self.body.b.ins().fcmp(FloatCC::NotEqual, a, b);
        let yes = self.body.b.create_block();
        let no = self.body.b.create_block();
        let done = self.body.b.create_block();
        self.body.b.ins().brif(changed, yes, &[], no, &[]);
        self.body.b.seal_block(yes);
        self.body.b.seal_block(no);
        self.body.b.switch_to_block(yes);
        then(self);
        self.body.b.ins().jump(done, &[]);
        self.body.b.switch_to_block(no);
        otherwise(self);
        self.body.b.ins().jump(done, &[]);
        self.body.b.seal_block(done);
        self.body.b.switch_to_block(done);
    }
}

impl EventSink for EventBody<'_, '_, '_> {
    type Local = Value;
    fn assign_locals(&mut self, model: &Model) {
        if let Err(e) = self.body.assign_locals(model) {
            self.error.get_or_insert(e);
        }
    }
    fn forget_rules(&mut self) {
        self.body.lets.clear();
    }
    fn keep_symbol(&mut self, s: Symbol) -> Value {
        self.body.read(s)
    }
    fn store_value(&mut self, target: Symbol, j: usize) {
        let v = self.value_of(j);
        self.body.store_value_at(target, v);
    }
    fn store_scaled(&mut self, target: Symbol, j: usize, now: &Value) {
        let v = self.value_of(j);
        let scaled = self.body.b.ins().fmul(v, *now);
        self.body.store_value_at(target, scaled);
    }
    fn store_rescaled(&mut self, target: Symbol, j: usize, now: &Value, to: &Value) {
        let (now, to) = (*now, *to);
        self.branch(
            now,
            to,
            |e| {
                let v = e.value_of(j);
                let scaled = e.body.b.ins().fmul(v, now);
                let rescaled = e.body.b.ins().fdiv(scaled, to);
                e.body.store_value_at(target, rescaled);
            },
            |e| {
                let v = e.value_of(j);
                e.body.store_value_at(target, v);
            },
        );
    }
    fn rescale(&mut self, target: Symbol, from: &Value, to: &Value) {
        let (from, to) = (*from, *to);
        self.branch(
            from,
            to,
            |e| {
                let (base, offset) = e.body.address(target);
                let flags = e.body.load;
                let v = e.body.b.ins().load(F64, flags, base, offset);
                let scaled = e.body.b.ins().fmul(v, from);
                let rescaled = e.body.b.ins().fdiv(scaled, to);
                e.body.store_value_at(target, rescaled);
            },
            |_| {},
        );
    }
}
