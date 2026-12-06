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
//! # Exact arithmetic
//!
//! Every number of a rate is a finite double, so an exact rational, and so is every coefficient
//! of the matrix (products and quotients of them): the matrix, its elimination and the laws are
//! rationals and integers of arbitrary size, without a tolerance. A coefficient of `1e-12` is
//! not zero, so `A -> B` at a rate `1e-12 A` next to `A -> C` at `A` conserves `A + B + C` and
//! not `B`. Every law is checked to give `c^T S = 0` exactly before it is returned. Only then is
//! each coefficient converted to the double nearest it (round to nearest, ties to even), so the
//! coefficients of a law are those of an exact law to within half an ulp each; a law with a
//! coefficient a double cannot hold (an overflow to infinity or an underflow to zero) is left
//! out. A number which is no finite double (a literal NaN or infinity) in the linear part of a
//! rate keeps its state out of every law.
//!
//! # The basis
//!
//! The minimal semipositive laws (every coefficient `>= 0`, a support which holds no support of
//! another such law), the smallest coefficient of each 1, in the order of their supports (the
//! ascending indices of their states, compared as sequences), taken in that order where they add
//! to the span until it is the left null space. Where the semipositive laws do not span it (a
//! law needs coefficients of both signs), or their enumeration grows beyond [`MAX_ROWS`], the
//! basis is the reduced row echelon form of the left null space, the leading coefficient of each
//! law 1.
//!
//! The cost: the left null space is one elimination of the matrix (its columns one after the
//! other, each row combined with the pivot of a column at most once per column). The
//! semipositive laws are the extreme rays of the cone `c >= 0, c^T S = 0`, enumerated by the
//! double description (Schuster et al.), whose rows can grow exponentially with the number of
//! columns in the worst case (each column multiplies the positive by the negative rows); minimal
//! supports keep them few for networks of reactions, and [`MAX_ROWS`] bounds the rows, past
//! which the basis is the echelon form. On the 987 models of the SBML Test Suite the target
//! takes, the slowest source, its laws included, takes 0.03 s in a debug build.

use std::collections::HashMap;

use num_bigint::BigInt;
use num_integer::Integer;
use num_rational::BigRational;
use num_traits::{One, Signed, ToPrimitive, Zero};
use sbmlsim_ir::{EntityKind, Expr, Model, Op, SpeciesValue};

/// A conservation law of the states of a [`CudaSource`](crate::CudaSource): `sum c_k y_k` over
/// its terms is constant along every solution, for every value of the parameters of a point.
#[derive(Debug, Clone, PartialEq)]
pub struct ConservationLaw {
    /// The terms `(k, c_k)`: the index `k` of a state in
    /// [`state_ids`](crate::CudaSource::state_ids), ascending, and its coefficient `c_k`, which
    /// is not zero: the double nearest the exact coefficient of the law.
    pub terms: Vec<(usize, f64)>,
}

/// The most rows the enumeration of the semipositive laws holds before the basis falls back to
/// the reduced row echelon form.
const MAX_ROWS: usize = 10_000;

/// A sparse vector of integers: its entries which are not zero, `(index, value)`, the indices
/// ascending.
type Sparse = Vec<(usize, BigInt)>;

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
        if terms.linear(&model.rates[k], &BigRational::one(), &mut row) {
            states.push(k);
            rows.push(row);
        }
    }
    if states.is_empty() {
        return Vec::new();
    }
    let matrix = integer_matrix(&rows, terms.index.len());
    let null_space = left_null_space(&matrix);
    if null_space.is_empty() {
        return Vec::new();
    }
    let m = states.len();
    let laws = semipositive_basis(&matrix, m, null_space.len())
        .unwrap_or_else(|| reduced_row_echelon(&null_space, m));
    laws.into_iter()
        .filter_map(|law| {
            assert!(
                holds(&law, &matrix),
                "a conservation law of the exact elimination has c^T S != 0"
            );
            let terms: Vec<(usize, f64)> = law
                .iter()
                .enumerate()
                .filter(|(_, c)| !c.is_zero())
                .map(|(i, c)| (states[i], c.to_f64().unwrap_or(f64::NAN)))
                .collect();
            // a coefficient beyond the range of a double: no law of doubles
            let representable = terms.iter().all(|&(_, c)| c.is_finite() && c != 0.0);
            representable.then_some(ConservationLaw { terms })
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
    /// Adds `scale` times the expression `e` to the coefficients `row` of the terms; `false`
    /// where its linear part holds a number which is no finite double.
    fn linear(
        &mut self,
        e: &Expr,
        scale: &BigRational,
        row: &mut HashMap<usize, BigRational>,
    ) -> bool {
        match e {
            Expr::Number(x) => match BigRational::from_float(*x) {
                Some(x) => {
                    self.add(&Expr::Number(1.0), scale * x, row);
                    true
                }
                None => false,
            },
            Expr::Apply { op: Op::Plus, args } => args.iter().all(|a| self.linear(a, scale, row)),
            Expr::Apply {
                op: Op::Minus,
                args,
            } if args.len() == 1 => self.linear(&args[0], &-scale, row),
            Expr::Apply {
                op: Op::Minus,
                args,
            } if args.len() == 2 => {
                self.linear(&args[0], scale, row) && self.linear(&args[1], &-scale, row)
            }
            Expr::Apply {
                op: Op::Times,
                args,
            } => {
                let (mut coefficient, mut factors) = (BigRational::one(), Vec::new());
                if !factors_of(args, &mut coefficient, &mut factors) {
                    return false;
                }
                let scale = scale * coefficient;
                match factors.len() {
                    0 => self.add(&Expr::Number(1.0), scale, row),
                    1 => return self.linear(factors[0], &scale, row),
                    _ => {
                        let product =
                            Expr::apply(Op::Times, factors.into_iter().cloned().collect());
                        self.add(&product, scale, row);
                    }
                }
                true
            }
            Expr::Apply {
                op: Op::Divide,
                args,
            } if args.len() == 2 => match &args[1] {
                Expr::Number(x) if *x != 0.0 && x.is_finite() => {
                    let x = BigRational::from_float(*x).expect("a finite double");
                    self.linear(&args[0], &(scale / x), row)
                }
                _ => {
                    self.add(e, scale.clone(), row);
                    true
                }
            },
            _ => {
                self.add(e, scale.clone(), row);
                true
            }
        }
    }

    /// Adds `coefficient` times the term `e` to `row`.
    fn add(&mut self, e: &Expr, coefficient: BigRational, row: &mut HashMap<usize, BigRational>) {
        if coefficient.is_zero() {
            return;
        }
        let next = self.index.len();
        let j = *self.index.entry(format!("{e:?}")).or_insert(next);
        let entry = row.entry(j).or_insert_with(BigRational::zero);
        *entry += coefficient;
        if entry.is_zero() {
            row.remove(&j);
        }
    }
}

/// The factors of the product of `args`, nested products and negations flattened: the product
/// of the numbers into `coefficient`, the others into `factors`, in their order; `false` where a
/// number is no finite double.
fn factors_of<'a>(
    args: &'a [Expr],
    coefficient: &mut BigRational,
    factors: &mut Vec<&'a Expr>,
) -> bool {
    for a in args {
        match a {
            Expr::Number(x) => match BigRational::from_float(*x) {
                Some(x) => *coefficient *= x,
                None => return false,
            },
            Expr::Apply {
                op: Op::Times,
                args,
            } => {
                if !factors_of(args, coefficient, factors) {
                    return false;
                }
            }
            Expr::Apply {
                op: Op::Minus,
                args,
            } if args.len() == 1 => {
                *coefficient = -coefficient.clone();
                if !factors_of(args, coefficient, factors) {
                    return false;
                }
            }
            _ => factors.push(a),
        }
    }
    true
}

/// The stoichiometric matrix of integers, a sparse row per state: every column of `rows` (the
/// coefficients of the terms in the rates) times the positive rational which makes it integers
/// without a common divisor, which keeps its left null space.
fn integer_matrix(rows: &[HashMap<usize, BigRational>], n_terms: usize) -> Vec<Sparse> {
    let mut columns: Vec<Vec<(usize, &BigRational)>> = vec![Vec::new(); n_terms];
    for (i, row) in rows.iter().enumerate() {
        for (&j, c) in row {
            columns[j].push((i, c));
        }
    }
    let mut matrix: Vec<Sparse> = vec![Vec::new(); rows.len()];
    for (j, column) in columns.iter_mut().enumerate() {
        column.sort_by_key(|&(i, _)| i);
        let lcm = column
            .iter()
            .fold(BigInt::one(), |l, (_, c)| l.lcm(c.denom()));
        let integers: Vec<(usize, BigInt)> = column
            .iter()
            .map(|(i, c)| (*i, c.numer() * (&lcm / c.denom())))
            .collect();
        let gcd = integers.iter().fold(BigInt::zero(), |g, (_, x)| g.gcd(x));
        for (i, x) in integers {
            matrix[i].push((j, x / &gcd));
        }
    }
    matrix
}

/// The entry `j` of `x`.
fn entry(x: &Sparse, j: usize) -> Option<&BigInt> {
    x.binary_search_by_key(&j, |&(k, _)| k)
        .ok()
        .map(|p| &x[p].1)
}

/// `a x + b y`, without its zeros.
fn combine(a: &BigInt, x: &Sparse, b: &BigInt, y: &Sparse) -> Sparse {
    let mut out = Vec::with_capacity(x.len() + y.len());
    let (mut p, mut q) = (0, 0);
    while p < x.len() || q < y.len() {
        let (k, value) = match (x.get(p), y.get(q)) {
            (Some((i, u)), Some((j, _))) if i < j => {
                p += 1;
                (*i, a * u)
            }
            (Some((i, _)), Some((j, v))) if j < i => {
                q += 1;
                (*j, b * v)
            }
            (Some((i, u)), Some((_, v))) => {
                p += 1;
                q += 1;
                (*i, a * u + b * v)
            }
            (Some((i, u)), None) => {
                p += 1;
                (*i, a * u)
            }
            (None, Some((j, v))) => {
                q += 1;
                (*j, b * v)
            }
            (None, None) => unreachable!("an entry left"),
        };
        if !value.is_zero() {
            out.push((k, value));
        }
    }
    out
}

/// `x` divided by the greatest common divisor of its entries.
fn primitive(x: Sparse) -> Sparse {
    let gcd = x.iter().fold(BigInt::zero(), |g, (_, v)| g.gcd(v));
    x.into_iter().map(|(k, v)| (k, v / &gcd)).collect()
}

/// A row of an elimination: the coefficients of the states (a law) and the combination of the
/// rows of the stoichiometric matrix they give, `law^T S`.
#[derive(Clone)]
struct Row {
    law: Sparse,
    combination: Sparse,
}

impl Row {
    /// The unit law of the state `i`, the row `i` of the matrix.
    fn unit(i: usize, matrix: &[Sparse]) -> Row {
        Row {
            law: vec![(i, BigInt::one())],
            combination: matrix[i].clone(),
        }
    }

    /// `a x + b y`, divided by the greatest common divisor of its entries.
    fn combine(a: &BigInt, x: &Row, b: &BigInt, y: &Row) -> Row {
        let law = combine(a, &x.law, b, &y.law);
        let combination = combine(a, &x.combination, b, &y.combination);
        let gcd = law
            .iter()
            .chain(&combination)
            .fold(BigInt::zero(), |g, (_, v)| g.gcd(v));
        let divide = |v: Sparse| v.into_iter().map(|(k, x)| (k, x / &gcd)).collect();
        Row {
            law: divide(law),
            combination: divide(combination),
        }
    }
}

/// A basis of the left null space of `matrix` (a sparse row per state), as integers: Gaussian
/// elimination of its columns on the rows `(e_i, S_i)`, each column eliminated with a pivot of
/// the fewest entries (ties to the first), which leaves the pivot out; the rows left have
/// `law^T S = 0` and are independent.
fn left_null_space(matrix: &[Sparse]) -> Vec<Sparse> {
    let mut rows: Vec<Row> = (0..matrix.len()).map(|i| Row::unit(i, matrix)).collect();
    let n_terms = matrix
        .iter()
        .filter_map(|r| r.last().map(|&(j, _)| j + 1))
        .max()
        .unwrap_or(0);
    for j in 0..n_terms {
        let Some(pivot) = (0..rows.len())
            .filter(|&i| entry(&rows[i].combination, j).is_some())
            .min_by_key(|&i| (rows[i].law.len() + rows[i].combination.len(), i))
        else {
            continue;
        };
        let p = rows.remove(pivot);
        let pj = entry(&p.combination, j).expect("the pivot").clone();
        for r in &mut rows {
            if let Some(rj) = entry(&r.combination, j) {
                let b = -rj;
                *r = Row::combine(&pj, r, &b, &p);
            }
        }
    }
    rows.into_iter().map(|r| r.law).collect()
}

/// `law` dense over `m` states, as rationals.
fn dense(law: &Sparse, m: usize) -> Vec<BigRational> {
    let mut v = vec![BigRational::zero(); m];
    for (i, x) in law {
        v[*i] = BigRational::from_integer(x.clone());
    }
    v
}

/// Whether `law^T S = 0` holds exactly for the matrix `matrix`.
fn holds(law: &[BigRational], matrix: &[Sparse]) -> bool {
    let mut sums: HashMap<usize, BigRational> = HashMap::new();
    for (c, row) in law.iter().zip(matrix) {
        if c.is_zero() {
            continue;
        }
        for (j, x) in row {
            *sums.entry(*j).or_insert_with(BigRational::zero) += c * x;
        }
    }
    sums.values().all(Zero::is_zero)
}

/// The reduced row echelon form of the laws `laws` (independent, over `m` states), by
/// Gauss-Jordan elimination in rationals: the leading coefficient of each law 1, zero in the
/// leading column of every other law.
fn reduced_row_echelon(laws: &[Sparse], m: usize) -> Vec<Vec<BigRational>> {
    let mut rows: Vec<Vec<BigRational>> = laws.iter().map(|l| dense(l, m)).collect();
    let mut r = 0;
    for j in 0..m {
        if r == rows.len() {
            break;
        }
        let Some(p) = (r..rows.len()).find(|&i| !rows[i][j].is_zero()) else {
            continue;
        };
        rows.swap(r, p);
        let pivot = rows[r][j].clone();
        rows[r].iter_mut().for_each(|x| *x /= &pivot);
        let leading = rows[r].clone();
        for (i, row) in rows.iter_mut().enumerate() {
            if i == r || row[j].is_zero() {
                continue;
            }
            let factor = row[j].clone();
            row.iter_mut()
                .zip(&leading)
                .for_each(|(x, y)| *x -= &factor * y);
        }
        r += 1;
    }
    debug_assert_eq!(r, rows.len(), "the laws are independent");
    rows
}

/// The states of a law, a bit each.
fn support(law: &Sparse, words: usize) -> Vec<u64> {
    let mut bits = vec![0u64; words];
    for (i, _) in law {
        bits[i / 64] |= 1 << (i % 64);
    }
    bits
}

/// Whether the support `a` holds the support `b`.
fn contains(a: &[u64], b: &[u64]) -> bool {
    a.iter().zip(b).all(|(x, y)| x & y == *y)
}

/// The minimal semipositive laws of `matrix` (the stoichiometric matrix, `m` states its rows)
/// as a basis of its left null space of dimension `dimension`, see the module documentation;
/// `None` where they do not span it or their enumeration exceeds [`MAX_ROWS`].
///
/// The enumeration of the extreme rays of the cone `c >= 0, c^T S = 0` (the double description
/// of the invariants of a Petri net, Schuster et al.): from the unit vectors, a column at a time,
/// the rows of a zero entry stay and every pair of a positive and a negative entry combines into
/// a row of a zero entry; a row whose support holds the support of another is no extreme ray
/// and goes, of rows of the same support one stays.
fn semipositive_basis(
    matrix: &[Sparse],
    m: usize,
    dimension: usize,
) -> Option<Vec<Vec<BigRational>>> {
    let words = m.div_ceil(64);
    let mut rows: Vec<Row> = (0..m).map(|i| Row::unit(i, matrix)).collect();
    let mut remaining: Vec<usize> = {
        let mut columns: Vec<usize> = matrix.iter().flatten().map(|&(j, _)| j).collect();
        columns.sort_unstable();
        columns.dedup();
        columns
    };
    let sign = |r: &Row, j: usize| {
        entry(&r.combination, j).map_or(0, |x| x.signum().to_i32().expect("a sign"))
    };
    while !remaining.is_empty() {
        // the column of the fewest combinations next
        let (position, _) = remaining
            .iter()
            .enumerate()
            .map(|(position, &j)| {
                let positive = rows.iter().filter(|r| sign(r, j) > 0).count();
                let negative = rows.iter().filter(|r| sign(r, j) < 0).count();
                (position, positive * negative)
            })
            .min_by_key(|&(position, pairs)| (pairs, position))
            .expect("a remaining column");
        let j = remaining.remove(position);
        let mut next: Vec<Row> = rows.iter().filter(|r| sign(r, j) == 0).cloned().collect();
        for p in rows.iter().filter(|r| sign(r, j) > 0) {
            for q in rows.iter().filter(|r| sign(r, j) < 0) {
                let a = -entry(&q.combination, j).expect("a negative entry");
                let b = entry(&p.combination, j).expect("a positive entry");
                next.push(Row::combine(&a, p, b, q));
            }
            if next.len() > MAX_ROWS {
                return None;
            }
        }
        // the extreme rays: the minimal supports, one row of each
        let mut supports: Vec<(Vec<u64>, Row)> = next
            .into_iter()
            .map(|r| (support(&r.law, words), r))
            .collect();
        supports.sort_by_key(|(s, _)| s.iter().map(|w| w.count_ones()).sum::<u32>());
        let mut kept: Vec<(Vec<u64>, Row)> = Vec::new();
        for (s, r) in supports {
            if !kept.iter().any(|(k, _)| contains(&s, k)) {
                kept.push((s, r));
            }
        }
        rows = kept.into_iter().map(|(_, r)| r).collect();
    }
    let mut laws: Vec<Sparse> = rows.into_iter().map(|r| r.law).collect();
    laws.sort_by(|a, b| a.iter().map(|&(i, _)| i).cmp(b.iter().map(|&(i, _)| i)));
    // those which add to the span, in this order, each with its smallest coefficient 1: each
    // reduced against those before it without fractions (`r_p v - v_p r`, zero at the pivot `p`
    // of `r`, which is zero at the pivots before), a law left with an entry adds to the span
    let mut basis = Vec::new();
    let mut reduced: Vec<(usize, Sparse)> = Vec::new();
    for law in laws {
        if basis.len() == dimension {
            break;
        }
        let mut v = law.clone();
        for (pivot, r) in &reduced {
            if let Some(vp) = entry(&v, *pivot) {
                let (a, b) = (entry(r, *pivot).expect("the pivot").clone(), -vp);
                v = primitive(combine(&a, &v, &b, r));
            }
        }
        let Some(&(pivot, _)) = v.first() else {
            continue;
        };
        reduced.push((pivot, v));
        let smallest = law
            .iter()
            .map(|(_, x)| x)
            .min()
            .expect("a law of a state")
            .clone();
        basis.push(
            dense(&law, m)
                .into_iter()
                .map(|x| x / BigRational::from_integer(smallest.clone()))
                .collect(),
        );
    }
    (basis.len() == dimension).then_some(basis)
}
