//! The conservation laws of the CUDA target: the linear combinations `sum c_k y_k` of the states
//! of a model which are constant along every solution, for every value of the parameters of a
//! point.
//!
//! The laws come from the stoichiometry of the reactions over the states which hold the amount
//! of a species. The model representation ([`sbmlsim_ir`]) stores every species which reactions
//! change as its amount, with the rate `sum s_j v_j` over its reactions (times its conversion
//! factor); a species it stores as a concentration is the target of a rule. A rate is read as a
//! linear combination of terms (`+`, `-`, a product or a quotient with numbers), each term an
//! expression which none of these split, and two states share a term where their expressions
//! are the same tree; the stoichiometric matrix holds the coefficients of the terms in the
//! rates. The rates are those of the source, every parameter not per point a number, so a
//! stoichiometry or a conversion factor of a parameter not per point is a number and one of a
//! point parameter part of its term (no law then runs through the state, unless every state of
//! it shares that factor). The laws are the left null space of that matrix: `c^T f(y) = 0` holds
//! for every `y` and every point, since the rates are those combinations of the terms exactly.
//! States of rate rules (species, compartments and parameters) and the parameters are in no law.
//!
//! The basis: the minimal semipositive laws (every coefficient `>= 0`, a support which holds no
//! support of another such law), the smallest coefficient of each 1, in the order of their
//! supports (the ascending indices of their states, compared as sequences), taken in that order
//! where they add to the span until it is the left null space. Where the semipositive laws do
//! not span it (a law needs coefficients of both signs), or their enumeration grows beyond
//! [`MAX_ROWS`], the basis is the reduced row echelon form of the left null space, the leading
//! coefficient of each law 1. A coefficient within `1e-10` of an integer is that integer.

use std::collections::HashMap;

use sbmlsim_ir::{EntityKind, Expr, Model, Op, SpeciesValue};

/// A conservation law of the states of a [`CudaSource`](crate::CudaSource): `sum c_k y_k` over
/// its terms is constant along every solution, for every value of the parameters of a point.
#[derive(Debug, Clone, PartialEq)]
pub struct ConservationLaw {
    /// The terms `(k, c_k)`: the index `k` of a state in
    /// [`state_ids`](crate::CudaSource::state_ids), ascending, and its coefficient `c_k`, which
    /// is not zero.
    pub terms: Vec<(usize, f64)>,
}

/// The most rows the enumeration of the semipositive laws holds before the basis falls back to
/// the reduced row echelon form.
const MAX_ROWS: usize = 20_000;

/// The tolerance of a zero of the stoichiometric matrix with columns of largest magnitude 1 and
/// of the laws with coefficients of largest magnitude 1.
const TOLERANCE: f64 = 1e-9;

/// The conservation laws of the model `model` (the model of the source: its parameters not per
/// point numbers), see the module documentation.
pub(crate) fn conservation_laws(model: &Model) -> Vec<ConservationLaw> {
    let n_differential = model.states.len() - model.n_algebraic as usize;
    let mut terms = Terms::default();
    let mut states = Vec::new();
    let mut rows = Vec::new();
    for (k, state) in model.states[..n_differential].iter().enumerate() {
        let amount = matches!(
            state.kind,
            EntityKind::Species {
                value: SpeciesValue::Amount,
                ..
            }
        );
        if !amount || model.rate_rules.contains(&state.id) {
            continue;
        }
        let mut row = HashMap::new();
        terms.linear(&model.rates[k], 1.0, &mut row);
        // a rate of a coefficient which is no number (a literal NaN or infinity) is in no law
        if row.values().all(|c: &f64| c.is_finite()) {
            states.push(k);
            rows.push(row);
        }
    }
    let (m, n_terms) = (states.len(), terms.index.len());
    if m == 0 {
        return Vec::new();
    }
    // the stoichiometric matrix, each column of largest magnitude 1 (which keeps its left null
    // space)
    let mut matrix = vec![vec![0.0; n_terms]; m];
    for (i, row) in rows.iter().enumerate() {
        for (&j, &c) in row {
            matrix[i][j] = c;
        }
    }
    for j in 0..n_terms {
        let scale = (0..m).map(|i| matrix[i][j].abs()).fold(0.0, f64::max);
        if scale > 0.0 {
            matrix.iter_mut().for_each(|row| row[j] /= scale);
        }
    }
    let transposed: Vec<Vec<f64>> = (0..n_terms)
        .map(|j| (0..m).map(|i| matrix[i][j]).collect())
        .collect();
    let null_space = left_null_space(&transposed, m);
    if null_space.is_empty() {
        return Vec::new();
    }
    let basis = semipositive_basis(&matrix, null_space.len())
        .unwrap_or_else(|| reduced_row_echelon(null_space));
    basis
        .into_iter()
        .map(|law| ConservationLaw {
            terms: law
                .into_iter()
                .enumerate()
                .filter(|&(_, c)| c != 0.0)
                .map(|(i, c)| (states[i], c))
                .collect(),
        })
        .collect()
}

/// The terms of the rates: every expression which is no linear combination, by its tree.
#[derive(Default)]
struct Terms {
    /// The index of a term by the text of its tree (`Debug`, the bits of its numbers alike).
    index: HashMap<String, usize>,
}

impl Terms {
    /// Adds `scale` times the expression `e` to the coefficients `row` of the terms.
    fn linear(&mut self, e: &Expr, scale: f64, row: &mut HashMap<usize, f64>) {
        match e {
            Expr::Number(x) => self.add(&Expr::Number(1.0), scale * x, row),
            Expr::Apply { op: Op::Plus, args } => {
                args.iter().for_each(|a| self.linear(a, scale, row));
            }
            Expr::Apply {
                op: Op::Minus,
                args,
            } if args.len() == 1 => self.linear(&args[0], -scale, row),
            Expr::Apply {
                op: Op::Minus,
                args,
            } if args.len() == 2 => {
                self.linear(&args[0], scale, row);
                self.linear(&args[1], -scale, row);
            }
            Expr::Apply {
                op: Op::Times,
                args,
            } => {
                let (mut coefficient, mut factors) = (1.0, Vec::new());
                factors_of(args, &mut coefficient, &mut factors);
                match factors.len() {
                    0 => self.add(&Expr::Number(1.0), scale * coefficient, row),
                    1 => self.linear(factors[0], scale * coefficient, row),
                    _ => {
                        let product =
                            Expr::apply(Op::Times, factors.into_iter().cloned().collect());
                        self.add(&product, scale * coefficient, row);
                    }
                }
            }
            Expr::Apply {
                op: Op::Divide,
                args,
            } if args.len() == 2 => match args[1] {
                Expr::Number(x) if x != 0.0 => self.linear(&args[0], scale / x, row),
                _ => self.add(e, scale, row),
            },
            _ => self.add(e, scale, row),
        }
    }

    /// Adds `coefficient` times the term `e` to `row`.
    fn add(&mut self, e: &Expr, coefficient: f64, row: &mut HashMap<usize, f64>) {
        if coefficient == 0.0 {
            return;
        }
        let next = self.index.len();
        let j = *self.index.entry(format!("{e:?}")).or_insert(next);
        let entry = row.entry(j).or_insert(0.0);
        *entry += coefficient;
        if *entry == 0.0 {
            row.remove(&j);
        }
    }
}

/// The factors of the product of `args`, nested products and negations flattened: the product
/// of the numbers into `coefficient`, the others into `factors`, in their order.
fn factors_of<'a>(args: &'a [Expr], coefficient: &mut f64, factors: &mut Vec<&'a Expr>) {
    for a in args {
        match a {
            Expr::Number(x) => *coefficient *= x,
            Expr::Apply {
                op: Op::Times,
                args,
            } => factors_of(args, coefficient, factors),
            Expr::Apply {
                op: Op::Minus,
                args,
            } if args.len() == 1 => {
                *coefficient = -*coefficient;
                factors_of(args, coefficient, factors);
            }
            _ => factors.push(a),
        }
    }
}

/// The rows of `matrix` (of `columns` columns) in reduced row echelon form, by Gauss-Jordan
/// elimination with partial pivoting, and the column of the pivot of every row; an entry within
/// [`TOLERANCE`] times the largest of the matrix is zero.
fn rref(mut matrix: Vec<Vec<f64>>, columns: usize) -> (Vec<Vec<f64>>, Vec<usize>) {
    let largest = matrix.iter().flatten().map(|x| x.abs()).fold(0.0, f64::max);
    let tolerance = TOLERANCE * largest;
    let mut pivots = Vec::new();
    let mut r = 0;
    for j in 0..columns {
        if r == matrix.len() {
            break;
        }
        let Some(p) = (r..matrix.len())
            .filter(|&i| matrix[i][j].abs() > tolerance)
            .max_by(|&a, &b| matrix[a][j].abs().total_cmp(&matrix[b][j].abs()))
        else {
            continue;
        };
        matrix.swap(r, p);
        let pivot = matrix[r][j];
        matrix[r].iter_mut().for_each(|x| *x /= pivot);
        matrix[r][j] = 1.0;
        for i in 0..matrix.len() {
            let factor = matrix[i][j];
            if i == r || factor == 0.0 {
                continue;
            }
            for k in 0..columns {
                let x = matrix[i][k] - factor * matrix[r][k];
                matrix[i][k] = if x.abs() <= tolerance { 0.0 } else { x };
            }
            matrix[i][j] = 0.0;
        }
        pivots.push(j);
        r += 1;
    }
    matrix.truncate(r);
    (matrix, pivots)
}

/// A basis of the null space of `transposed` (the transposed stoichiometric matrix, `m`
/// columns): the left null space of the stoichiometric matrix, a vector per free column of the
/// reduced row echelon form.
fn left_null_space(transposed: &[Vec<f64>], m: usize) -> Vec<Vec<f64>> {
    let (reduced, pivots) = rref(transposed.to_vec(), m);
    let mut is_pivot = vec![false; m];
    pivots.iter().for_each(|&j| is_pivot[j] = true);
    (0..m)
        .filter(|&f| !is_pivot[f])
        .map(|f| {
            let mut v = vec![0.0; m];
            v[f] = 1.0;
            for (row, &j) in reduced.iter().zip(&pivots) {
                v[j] = -row[f];
            }
            v
        })
        .collect()
}

/// The reduced row echelon form of the laws `laws`, a coefficient near an integer that integer.
fn reduced_row_echelon(laws: Vec<Vec<f64>>) -> Vec<Vec<f64>> {
    let m = laws[0].len();
    let (mut reduced, _) = rref(laws, m);
    reduced.iter_mut().for_each(|law| snap(law));
    reduced
}

/// A row of the enumeration of the semipositive laws: the coefficients of the states and the
/// combination of the columns of the stoichiometric matrix they give.
#[derive(Clone)]
struct Row {
    law: Vec<f64>,
    combination: Vec<f64>,
    /// The states of a non-zero coefficient, a bit each.
    support: Vec<u64>,
}

impl Row {
    fn new(law: Vec<f64>, combination: Vec<f64>) -> Row {
        let mut support = vec![0u64; law.len().div_ceil(64)];
        for (i, &c) in law.iter().enumerate() {
            if c != 0.0 {
                support[i / 64] |= 1 << (i % 64);
            }
        }
        Row {
            law,
            combination,
            support,
        }
    }

    /// Whether the support holds that of `other`.
    fn contains(&self, other: &Row) -> bool {
        self.support
            .iter()
            .zip(&other.support)
            .all(|(a, b)| a & b == *b)
    }

    fn support_size(&self) -> u32 {
        self.support.iter().map(|w| w.count_ones()).sum()
    }
}

/// The minimal semipositive laws of `matrix` (the stoichiometric matrix, the states its rows)
/// as a basis of its left null space of dimension `dimension`, see the module documentation;
/// `None` where they do not span it or their enumeration exceeds [`MAX_ROWS`].
///
/// The enumeration of the extreme rays of the cone `c >= 0, c^T S = 0` (the double description
/// of the invariants of a Petri net, Schuster et al.): from the unit vectors, a column at a time,
/// the rows of a zero entry stay and every pair of a positive and a negative entry combines into
/// a row of a zero entry; a row whose support holds the support of another is no extreme ray
/// and goes, of rows of the same support one stays.
fn semipositive_basis(matrix: &[Vec<f64>], dimension: usize) -> Option<Vec<Vec<f64>>> {
    let m = matrix.len();
    let n_terms = matrix.first().map_or(0, Vec::len);
    let mut rows: Vec<Row> = (0..m)
        .map(|i| {
            let mut law = vec![0.0; m];
            law[i] = 1.0;
            Row::new(law, matrix[i].clone())
        })
        .collect();
    let mut remaining: Vec<usize> = (0..n_terms).collect();
    while !remaining.is_empty() {
        // the column of the fewest combinations next
        let (position, _) = remaining
            .iter()
            .enumerate()
            .map(|(position, &j)| {
                let positive = rows.iter().filter(|r| r.combination[j] > TOLERANCE).count();
                let negative = rows
                    .iter()
                    .filter(|r| r.combination[j] < -TOLERANCE)
                    .count();
                (position, positive * negative)
            })
            .min_by_key(|&(position, pairs)| (pairs, position))
            .expect("a remaining column");
        let j = remaining.remove(position);
        let sign = |r: &Row| {
            let x = r.combination[j];
            if x > TOLERANCE {
                1
            } else if x < -TOLERANCE {
                -1
            } else {
                0
            }
        };
        let mut next: Vec<Row> = Vec::new();
        for r in rows.iter().filter(|r| sign(r) == 0) {
            let mut r = r.clone();
            r.combination[j] = 0.0;
            next.push(r);
        }
        for p in rows.iter().filter(|r| sign(r) > 0) {
            for q in rows.iter().filter(|r| sign(r) < 0) {
                let (a, b) = (-q.combination[j], p.combination[j]);
                let mut law: Vec<f64> = p
                    .law
                    .iter()
                    .zip(&q.law)
                    .map(|(x, y)| a * x + b * y)
                    .collect();
                let largest = law.iter().fold(0.0, |s: f64, x| s.max(x.abs()));
                law.iter_mut().for_each(|x| *x /= largest);
                let combination = p
                    .combination
                    .iter()
                    .zip(&q.combination)
                    .enumerate()
                    .map(|(k, (x, y))| {
                        let z = (a * x + b * y) / largest;
                        if k == j || z.abs() <= TOLERANCE {
                            0.0
                        } else {
                            z
                        }
                    })
                    .collect();
                next.push(Row::new(law, combination));
            }
            if next.len() > MAX_ROWS {
                return None;
            }
        }
        // the extreme rays: the minimal supports, one row of each
        next.sort_by_key(Row::support_size);
        let mut kept: Vec<Row> = Vec::new();
        for r in next {
            if !kept.iter().any(|k| r.contains(k)) {
                kept.push(r);
            }
        }
        rows = kept;
    }
    let mut laws: Vec<Vec<f64>> = rows
        .into_iter()
        .map(|r| {
            let smallest = r
                .law
                .iter()
                .filter(|&&c| c != 0.0)
                .fold(f64::INFINITY, |s, &c| s.min(c));
            let mut law: Vec<f64> = r.law.iter().map(|c| c / smallest).collect();
            snap(&mut law);
            law
        })
        .collect();
    let support = |law: &Vec<f64>| -> Vec<usize> {
        law.iter()
            .enumerate()
            .filter(|&(_, &c)| c != 0.0)
            .map(|(i, _)| i)
            .collect()
    };
    laws.sort_by_key(support);
    // those which add to the span, in this order
    let mut basis = Vec::new();
    let mut reduced: Vec<(usize, Vec<f64>)> = Vec::new();
    for law in laws {
        let mut v = law.clone();
        for (pivot, r) in &reduced {
            let factor = v[*pivot];
            if factor != 0.0 {
                v.iter_mut().zip(r).for_each(|(x, y)| *x -= factor * y);
            }
        }
        let largest = v.iter().fold(0.0, |s: f64, x| s.max(x.abs()));
        let scale = law.iter().fold(0.0, |s: f64, x| s.max(x.abs()));
        if largest <= TOLERANCE * scale {
            continue;
        }
        let pivot = (0..m)
            .max_by(|&a, &b| v[a].abs().total_cmp(&v[b].abs()))
            .expect("a state");
        let p = v[pivot];
        v.iter_mut().for_each(|x| *x /= p);
        reduced.push((pivot, v));
        basis.push(law);
    }
    (basis.len() == dimension).then_some(basis)
}

/// A coefficient within `1e-10` of an integer, that integer; one within [`TOLERANCE`] of zero,
/// zero.
fn snap(law: &mut [f64]) {
    for c in law {
        let r = c.round();
        if (*c - r).abs() <= 1e-10 * r.abs().max(1.0) {
            *c = r;
        }
        if c.abs() <= TOLERANCE {
            *c = 0.0;
        }
    }
}
