//! The symbolic sparse LU of the CUDA target: the factorization without pivoting of a matrix
//! of the pattern of the Jacobian (`gamma I - J` of a Rosenbrock stage), planned once per
//! model and emitted as straight-line C.
//!
//! [`min_degree_order`] orders the states by minimum degree on the symmetrised graph of the
//! pattern, and [`SymbolicLu::new`] takes the pattern in that order, `P A P^T`, the diagonal
//! always present, and adds the fill of the elimination: the slots of `L` (below the diagonal,
//! the unit diagonal not stored) and `U` (on and above it), numbered row by row with the columns
//! ascending. The order is the minimum degree ordering without its refinements (no
//! supervariables, no approximate degrees): the exact degree of every state at every step, which
//! is cheap at the sizes of a model (George and Liu, *The evolution of the minimum degree
//! ordering algorithm*, SIAM Review 31, 1989).
//!
//! [`SymbolicLu::emit_factor`] and [`SymbolicLu::emit_solve`] write the factorization and the
//! solve as C statements over an array `A` of the [`nnz`](SymbolicLu::nnz) slots and a vector
//! `b` of the states, every value `REAL`. The factor leaves the reciprocal of every pivot on the
//! diagonal of `U`, so that the solve multiplies and never divides; the solve takes and gives
//! `b` in the order of the states, the permutation folded into its indices. The reference
//! ([`SymbolicLu::factor_reference`], [`SymbolicLu::solve_reference`]) computes the same in
//! Rust, operation for operation, for the tests.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

use sbmlsim_abi::SparsityPattern;

use crate::emit::number;

/// The order of elimination of the states of `pattern` by minimum degree: the graph of the
/// pattern made symmetric (an entry `(i, j)` joins `i` and `j`, the diagonal ignored), each step
/// the state with the fewest neighbours among those not yet eliminated, ties to the lowest
/// index, whose elimination joins all its neighbours to each other. Entry `k` is the state
/// eliminated `k`th.
///
/// # Panics
///
/// For a pattern which is not a CSC pattern of `n` states.
pub fn min_degree_order(pattern: &SparsityPattern) -> Vec<u32> {
    let n = pattern.n as usize;
    assert!(pattern.is_csc_of(n), "not a CSC pattern of {n} states");
    let mut neighbours: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); n];
    for j in 0..n {
        for &i in pattern.rows(j) {
            if i as usize != j {
                neighbours[i as usize].insert(j as u32);
                neighbours[j].insert(i);
            }
        }
    }
    let mut alive = vec![true; n];
    let mut order = Vec::with_capacity(n);
    for _ in 0..n {
        // the eliminated states are removed from the neighbours, so the degree is the size;
        // `min_by_key` keeps the first of equal keys, the lowest index
        let k = (0..n)
            .filter(|&v| alive[v])
            .min_by_key(|&v| neighbours[v].len())
            .expect("a state is left");
        alive[k] = false;
        let joined = std::mem::take(&mut neighbours[k]);
        for &a in &joined {
            let set = &mut neighbours[a as usize];
            set.remove(&(k as u32));
            set.extend(joined.iter().filter(|&&b| b != a));
        }
        order.push(k as u32);
    }
    order
}

/// The symbolic LU of a pattern in an order of elimination: the pattern of `L` and `U` of
/// `P A P^T`, its fill included, and the slot of every entry.
///
/// Row and column `k` of the permuted matrix are the state `order[k]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolicLu {
    /// The dimension of the matrix.
    pub n: usize,
    /// The order of elimination: the state of every row and column of the permuted matrix.
    pub order: Vec<u32>,
    /// The columns of the entries of every row of the permuted matrix, ascending: of `L` below
    /// the diagonal, of `U` on and above it.
    pub rows: Vec<Vec<u32>>,
    /// The slot of every entry `(row, column)` of the permuted matrix in the array of values,
    /// numbered row by row, the columns ascending.
    pub slot: HashMap<(u32, u32), u32>,
    /// The number of slots.
    pub nnz: usize,
}

impl SymbolicLu {
    /// The symbolic LU of `pattern` eliminated in `order` (as [`min_degree_order`] gives it):
    /// the entries of the permuted pattern and the diagonal, and for every pivot `k` in turn,
    /// every row `i > k` with an entry in column `k` gains the columns above `k` of row `k`.
    ///
    /// # Panics
    ///
    /// For a pattern which is not a CSC pattern of `n` states, or an order which is not a
    /// permutation of the states.
    pub fn new(pattern: &SparsityPattern, order: &[u32]) -> SymbolicLu {
        let n = pattern.n as usize;
        assert!(pattern.is_csc_of(n), "not a CSC pattern of {n} states");
        let permutation = format!("the order is not a permutation of {n} states");
        assert_eq!(order.len(), n, "{permutation}");
        let mut position = vec![u32::MAX; n];
        for (new, &old) in order.iter().enumerate() {
            assert!(
                (old as usize) < n && position[old as usize] == u32::MAX,
                "{permutation}"
            );
            position[old as usize] = new as u32;
        }
        let mut rows: Vec<BTreeSet<u32>> = (0..n).map(|i| BTreeSet::from([i as u32])).collect();
        for j in 0..n {
            for &i in pattern.rows(j) {
                rows[position[i as usize] as usize].insert(position[j]);
            }
        }
        for k in 0..n {
            let upper: Vec<u32> = rows[k].range(k as u32 + 1..).copied().collect();
            for row in &mut rows[k + 1..] {
                if row.contains(&(k as u32)) {
                    row.extend(&upper);
                }
            }
        }
        let rows: Vec<Vec<u32>> = rows
            .into_iter()
            .map(|row| row.into_iter().collect())
            .collect();
        let mut slot = HashMap::new();
        for (i, row) in rows.iter().enumerate() {
            for &j in row {
                let next = slot.len() as u32;
                slot.insert((i as u32, j), next);
            }
        }
        let nnz = slot.len();
        SymbolicLu {
            n,
            order: order.to_vec(),
            rows,
            slot,
            nnz,
        }
    }

    /// The slot of the entry `(i, j)` of the permuted matrix.
    fn at(&self, i: usize, j: u32) -> usize {
        self.slot[&(i as u32, j)] as usize
    }

    /// The columns of the entries of row `i` below the diagonal, of `L`.
    fn lower(&self, i: usize) -> &[u32] {
        let row = &self.rows[i];
        &row[..row.partition_point(|&j| (j as usize) < i)]
    }

    /// The columns of the entries of row `i` above the diagonal, of `U`.
    fn upper(&self, i: usize) -> &[u32] {
        let row = &self.rows[i];
        &row[row.partition_point(|&j| (j as usize) <= i)..]
    }

    /// The rows of the entries of every column below the diagonal, of `L`, ascending.
    fn columns(&self) -> Vec<Vec<u32>> {
        let mut columns = vec![Vec::new(); self.n];
        for i in 0..self.n {
            for &k in self.lower(i) {
                columns[k as usize].push(i as u32);
            }
        }
        columns
    }

    /// Factors the values of the slots in place, as [`emit_factor`](Self::emit_factor)'s C
    /// does: for every pivot `k`, its reciprocal on the diagonal, then every row `i > k` with an
    /// entry in column `k` scaled by it, `l = A[i,k] *= A[k,k]`, and `A[i,j] -= l A[k,j]` for
    /// the columns `j > k` of row `k`. No pivoting.
    ///
    /// # Panics
    ///
    /// For values of another number than [`nnz`](Self::nnz).
    pub fn factor_reference(&self, values: &mut [f64]) {
        assert_eq!(values.len(), self.nnz, "the values are not the slots");
        for (k, below) in self.columns().iter().enumerate() {
            let kk = self.at(k, k as u32);
            values[kk] = 1.0 / values[kk];
            for &i in below {
                let ik = self.at(i as usize, k as u32);
                values[ik] *= values[kk];
                for &j in self.upper(k) {
                    let ij = self.at(i as usize, j);
                    values[ij] -= values[ik] * values[self.at(k, j)];
                }
            }
        }
    }

    /// Solves `A x = b` in place with the factored values of the slots, as
    /// [`emit_solve`](Self::emit_solve)'s C does: `rhs` is `b` in the order of the states and
    /// becomes `x`. The forward substitution with `L`, row by row, then the backward one with
    /// `U`, the sums of every row left to right, multiplied by the reciprocal of the pivot.
    ///
    /// # Panics
    ///
    /// For values of another number than [`nnz`](Self::nnz) or `rhs` of another than
    /// [`n`](Self::n).
    pub fn solve_reference(&self, values: &[f64], rhs: &mut [f64]) {
        assert_eq!(values.len(), self.nnz, "the values are not the slots");
        assert_eq!(
            rhs.len(),
            self.n,
            "the right hand side is not of the states"
        );
        let sum = |i: usize, columns: &[u32], rhs: &[f64]| {
            columns
                .iter()
                .map(|&j| values[self.at(i, j)] * rhs[self.order[j as usize] as usize])
                .reduce(|s, t| s + t)
        };
        for i in 0..self.n {
            if let Some(s) = sum(i, self.lower(i), rhs) {
                rhs[self.order[i] as usize] -= s;
            }
        }
        for i in (0..self.n).rev() {
            let oi = self.order[i] as usize;
            if let Some(s) = sum(i, self.upper(i), rhs) {
                rhs[oi] -= s;
            }
            rhs[oi] *= values[self.at(i, i as u32)];
        }
    }

    /// The factorization as straight-line C statements, one per line, indented as the body of
    /// a function: in place on `REAL A[nnz]`, the values of the slots, without pivoting (see
    /// [`factor_reference`](Self::factor_reference)).
    pub fn emit_factor(&self) -> String {
        let mut code = String::new();
        let one = format!("((REAL){})", number(1.0));
        for (k, below) in self.columns().iter().enumerate() {
            let kk = self.at(k, k as u32);
            writeln!(code, "    A[{kk}] = {one} / A[{kk}];").unwrap();
            for &i in below {
                let ik = self.at(i as usize, k as u32);
                writeln!(code, "    A[{ik}] *= A[{kk}];").unwrap();
                for &j in self.upper(k) {
                    let (ij, kj) = (self.at(i as usize, j), self.at(k, j));
                    writeln!(code, "    A[{ij}] -= A[{ik}] * A[{kj}];").unwrap();
                }
            }
        }
        code
    }

    /// The solve of `A x = b` as straight-line C statements, one per line, indented as the
    /// body of a function: with the factored `const REAL A[nnz]`, in place on `REAL b[n]`, in
    /// the order of the states (see [`solve_reference`](Self::solve_reference)).
    pub fn emit_solve(&self) -> String {
        let mut code = String::new();
        let sum = |i: usize, columns: &[u32]| {
            columns
                .iter()
                .map(|&j| format!("A[{}] * b[{}]", self.at(i, j), self.order[j as usize]))
                .collect::<Vec<_>>()
                .join(" + ")
        };
        for i in 0..self.n {
            if !self.lower(i).is_empty() {
                let oi = self.order[i];
                writeln!(code, "    b[{oi}] -= {};", sum(i, self.lower(i))).unwrap();
            }
        }
        for i in (0..self.n).rev() {
            let (oi, ii) = (self.order[i], self.at(i, i as u32));
            if self.upper(i).is_empty() {
                writeln!(code, "    b[{oi}] *= A[{ii}];").unwrap();
            } else {
                let s = sum(i, self.upper(i));
                writeln!(code, "    b[{oi}] = (b[{oi}] - ({s})) * A[{ii}];").unwrap();
            }
        }
        code
    }
}
