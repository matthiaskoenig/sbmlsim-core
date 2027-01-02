//! Compile only the feed-forward part of the rate rules. Slots and output
//! positions are resolved once, before the integration loop.
use std::collections::{HashMap, HashSet};

use super::solve::{MAX_INPUTS, MAX_STATES};
use sbmlsim_abi::{SimulationRequest, Tolerance};
use sbmlsim_ir::{EntityKind, Expr, Model, Op, Symbol};

#[derive(Clone, Copy)]
enum Instruction {
    Copy(usize),
    Ln(usize),
    Sqrt(usize),
    Add(usize, usize),
    Sub(usize, usize),
    Mul(usize, usize),
    Div(usize, usize),
    Pow(usize, usize),
}

#[derive(Default)]
pub(super) struct Program(Vec<(usize, Instruction)>);

impl Program {
    #[inline]
    pub(super) fn run<const N: usize>(&self, slots: &mut [[f64; N]]) {
        use Instruction::*;
        for &(dst, op) in &self.0 {
            slots[dst] = match op {
                Copy(a) => slots[a],
                Ln(a) => slots[a].map(f64::ln),
                Sqrt(a) => slots[a].map(f64::sqrt),
                Add(a, b) => std::array::from_fn(|i| slots[a][i] + slots[b][i]),
                Sub(a, b) => std::array::from_fn(|i| slots[a][i] - slots[b][i]),
                Mul(a, b) => std::array::from_fn(|i| slots[a][i] * slots[b][i]),
                Div(a, b) => std::array::from_fn(|i| slots[a][i] / slots[b][i]),
                Pow(a, b) => std::array::from_fn(|i| slots[a][i].powf(slots[b][i])),
            };
        }
    }
}

pub(super) struct Graph {
    pub slots: Vec<f64>,
    pub inputs: Vec<usize>,
    pub states: Vec<(usize, usize, f64)>,
    pub columns: Vec<(usize, usize)>,
    pub drivers: Vec<(usize, String)>,
    pub init: Program,
    pub rhs: Program,
    pub read: Program,
}

struct Builder<'a> {
    model: &'a Model,
    changes: &'a [(String, f64)],
    indices: HashMap<Symbol, usize>,
    slots: Vec<f64>,
    drivers: Vec<(usize, String)>,
}

impl Builder<'_> {
    fn slot(&mut self, value: f64) -> usize {
        self.slots.push(value);
        self.slots.len() - 1
    }

    fn symbol(&mut self, s: Symbol) -> Option<usize> {
        if let Some(&k) = self.indices.get(&s) {
            return Some(k);
        }
        if !matches!(s, Symbol::State(_) | Symbol::Param(_)) {
            return None;
        }
        let entity = self.model.entity(s);
        if entity.kind != EntityKind::Parameter {
            return None;
        }
        let fixed = matches!(s, Symbol::Param(_))
            && !self.model.initial.iter().any(|a| a.target == s)
            && !self.model.assignment_rules.iter().any(|a| a.target == s);
        let value = self
            .changes
            .iter()
            .find(|(id, _)| id == &entity.id)
            .map_or(entity.default, |x| x.1);
        let k = self.slot(value);
        if !fixed {
            if self.model.selection(&entity.id)?.expr != Expr::Symbol(s) {
                return None;
            }
            self.drivers.push((k, entity.id.clone()));
        }
        self.indices.insert(s, k);
        Some(k)
    }

    fn expr(&mut self, expr: &Expr, program: &mut Program) -> Option<usize> {
        match expr {
            Expr::Number(x) => Some(self.slot(*x)),
            Expr::Symbol(s) => self.symbol(*s),
            Expr::Apply { op, args } if args.len() == 1 && matches!(op, Op::Ln | Op::Root) => {
                let src = self.expr(&args[0], program)?;
                let dst = self.slot(0.);
                program.0.push((
                    dst,
                    if *op == Op::Ln {
                        Instruction::Ln(src)
                    } else {
                        Instruction::Sqrt(src)
                    },
                ));
                Some(dst)
            }
            Expr::Apply { op, args } if args.len() >= 2 => {
                let mut a = self.expr(&args[0], program)?;
                for e in &args[1..] {
                    let b = self.expr(e, program)?;
                    let instruction = match op {
                        Op::Plus => Instruction::Add(a, b),
                        Op::Minus if args.len() == 2 => Instruction::Sub(a, b),
                        Op::Times => Instruction::Mul(a, b),
                        Op::Divide if args.len() == 2 => Instruction::Div(a, b),
                        Op::Power if args.len() == 2 => Instruction::Pow(a, b),
                        _ => return None,
                    };
                    a = self.slot(0.);
                    program.0.push((a, instruction));
                }
                Some(a)
            }
            _ => None,
        }
    }
}

fn reads(e: &Expr, changed: &HashSet<Symbol>) -> bool {
    let mut found = false;
    e.visit_symbols(&mut |s| found |= changed.contains(&s));
    found
}

impl Graph {
    pub fn compile(
        m: &Model,
        r: &SimulationRequest,
        varying: &[String],
        columns: &[String],
    ) -> Option<Self> {
        if varying.is_empty()
            || !m.events.is_empty()
            || !m.draws.is_empty()
            || m.n_algebraic != 0
            || !m.driven.is_empty()
            || !m.rate_of.is_empty()
        {
            return None;
        }
        let parameters = varying
            .iter()
            .map(|name| m.symbol(name))
            .collect::<Option<Vec<_>>>()?;
        let mut active: HashSet<_> = parameters.iter().copied().collect();
        if active.len() != parameters.len()
            || parameters.iter().any(|&s| {
                !matches!(s, Symbol::Param(_))
                    || !m.entity(s).settable
                    || m.entity(s).kind != EntityKind::Parameter
                    || m.initial.iter().any(|a| a.target == s)
            })
        {
            return None;
        }
        // Close over initialization as well as derivatives. A path back to a
        // species, compartment or other non-rule state disqualifies the split.
        loop {
            let before = active.len();
            for a in m.initial.iter().chain(&m.assignment_rules) {
                if reads(&a.expr, &active) {
                    active.insert(a.target);
                }
            }
            for (i, e) in m.rates.iter().enumerate() {
                if reads(e, &active) {
                    active.insert(Symbol::State(i as u32));
                }
            }
            if before == active.len() {
                break;
            }
        }
        if active
            .iter()
            .any(|&s| m.entity(s).kind != EntityKind::Parameter)
            || m.initial.iter().any(|a| {
                active.contains(&a.target)
                    && matches!(a.target, Symbol::Param(_))
                    && !m.assignment_rules.iter().any(|b| b.target == a.target)
            })
            || r.preinit.iter().any(|(id, _)| {
                m.symbol(id)
                    .is_some_and(|s| active.contains(&s) && !parameters.contains(&s))
            })
        {
            return None;
        }
        let mut b = Builder {
            model: m,
            changes: &r.preinit,
            slots: vec![],
            drivers: vec![],
            indices: HashMap::new(),
        };
        for &s in &active {
            let k = b.slot(m.entity(s).default);
            b.indices.insert(s, k);
        }
        let inputs = parameters.iter().map(|s| b.indices[s]).collect();
        let mut init = Program::default();
        for a in &m.initial {
            if active.contains(&a.target) && matches!(a.target, Symbol::State(_)) {
                let src = b.expr(&a.expr, &mut init)?;
                if reads(&a.expr, &active)
                    && a.expr
                        .symbols()
                        .iter()
                        .any(|s| active.contains(s) && !parameters.contains(s))
                {
                    return None;
                }
                init.0.push((b.indices[&a.target], Instruction::Copy(src)));
            }
        }
        if !b.drivers.is_empty() {
            return None;
        }
        let mut needed = HashSet::new();
        for (i, e) in m.rates.iter().enumerate() {
            if active.contains(&Symbol::State(i as u32)) {
                needed.extend(e.symbols());
            }
        }
        for a in m.assignment_rules.iter().rev() {
            if active.contains(&a.target) && needed.contains(&a.target) {
                needed.extend(a.expr.symbols());
            }
        }
        let mut rhs = Program::default();
        let mut read = Program::default();
        for a in &m.assignment_rules {
            if !active.contains(&a.target) {
                continue;
            }
            let dst = b.indices[&a.target];
            let src = b.expr(&a.expr, &mut read)?;
            read.0.push((dst, Instruction::Copy(src)));
            if needed.contains(&a.target) {
                let src = b.expr(&a.expr, &mut rhs)?;
                rhs.0.push((dst, Instruction::Copy(src)));
            }
        }
        let mut states = Vec::new();
        for (i, e) in m.rates.iter().enumerate() {
            let s = Symbol::State(i as u32);
            if !active.contains(&s) {
                continue;
            }
            let tol = match &r.settings.absolute_tolerance {
                Tolerance::PerState(t) => *t.get(i)?,
                Tolerance::Scalar(t) => *t,
            };
            let rate = b.expr(e, &mut rhs)?;
            states.push((b.indices[&s], rate, tol));
        }
        if states.is_empty() || states.len() > MAX_STATES || b.drivers.is_empty() {
            return None;
        }
        let mut updates = vec![];
        for (i, id) in columns.iter().enumerate().skip(1) {
            if id == "time" {
                continue;
            }
            let e = &m.selection(id)?.expr;
            if reads(e, &active) {
                updates.push((i, b.expr(e, &mut read)?));
            }
        }
        if updates.is_empty() || b.drivers.len() > MAX_INPUTS {
            return None;
        }
        // Changes must not write a replay slot. In particular
        // no form can feed the downstream state back into the body model.
        let protected = |id: &str| {
            m.selection(id)
                .is_none_or(|sel| sel.expr.symbols().iter().any(|s| b.indices.contains_key(s)))
        };
        for change in &r.changes {
            if change
                .values
                .iter()
                .chain(&change.increments)
                .any(|(id, _)| protected(id))
                || change
                    .forms
                    .iter()
                    .any(|f| protected(&f.target) || f.terms.iter().any(|(id, _)| protected(id)))
            {
                return None;
            }
        }
        Some(Self {
            slots: b.slots,
            inputs,
            states,
            columns: updates,
            drivers: b.drivers,
            init,
            rhs,
            read,
        })
    }
}
