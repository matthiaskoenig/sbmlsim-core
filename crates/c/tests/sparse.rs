//! The symbolic sparse LU of the CUDA target (`sparse.rs`): the minimum degree ordering, the
//! fill of the elimination against a dense elimination, the factors of the Rust reference
//! against the matrix they factor, and the emitted C, compiled with the C compiler of the
//! machine, against the reference.
//!
//! The patterns are the Jacobian of the cell model of `testdata/models` and a seeded random
//! sparse matrix with a dominant diagonal.

mod common;

use std::collections::BTreeSet;

use common::{Random, cell_model};
use sbmlsim_abi::SparsityPattern;
use sbmlsim_c::{Library, SymbolicLu, min_degree_order};

/// The CSC pattern of `n x n` with the entries `(row, column)`.
fn pattern_of(n: usize, entries: &[(u32, u32)]) -> SparsityPattern {
    let set: BTreeSet<(u32, u32)> = entries.iter().map(|&(i, j)| (j, i)).collect();
    let mut col_ptr = vec![0u32; n + 1];
    let mut row_idx = Vec::with_capacity(set.len());
    for &(j, i) in &set {
        col_ptr[j as usize + 1] += 1;
        row_idx.push(i);
    }
    for j in 0..n {
        col_ptr[j + 1] += col_ptr[j];
    }
    SparsityPattern {
        n: n as u32,
        col_ptr,
        row_idx,
    }
}

/// The pattern of the Jacobian of the cell model.
fn cell_pattern() -> SparsityPattern {
    let doc = sbmlsim_sbml::read(&cell_model()).unwrap();
    let model = sbmlsim_ir::build(&doc).unwrap();
    sbmlsim_ir::derive::jacobian(&model).pattern().clone()
}

/// A seeded random `50 x 50` pattern, about one entry in twelve, the diagonal included.
fn random_pattern() -> SparsityPattern {
    let n = 50;
    let mut random = Random(11);
    let mut entries = Vec::new();
    for i in 0..n {
        for j in 0..n {
            if i == j || random.uniform() < 1.0 / 12.0 {
                entries.push((i, j));
            }
        }
    }
    pattern_of(n as usize, &entries)
}

/// The patterns of the tests, named.
fn patterns() -> Vec<(&'static str, SparsityPattern)> {
    vec![("cell model", cell_pattern()), ("random", random_pattern())]
}

/// A dense matrix with the values of `pattern` drawn from `[-1, 1]`, and a diagonal which
/// dominates its row, so the elimination without pivoting is stable.
fn values_of(pattern: &SparsityPattern, seed: u64) -> Vec<Vec<f64>> {
    let n = pattern.n as usize;
    let mut random = Random(seed);
    let mut a = vec![vec![0.0; n]; n];
    let entries = (0..n).flat_map(|j| pattern.rows(j).iter().map(move |&i| (i as usize, j)));
    for (i, j) in entries {
        a[i][j] = random.between(-1.0, 1.0);
    }
    for (i, row) in a.iter_mut().enumerate() {
        row[i] = 1.0 + row.iter().map(|x| x.abs()).sum::<f64>();
    }
    a
}

/// The slots of the LU with the values of the dense `a` permuted, `P A P^T`, the fill zero.
fn slots_of(lu: &SymbolicLu, a: &[Vec<f64>]) -> Vec<f64> {
    let mut values = vec![0.0; lu.nnz];
    for (&(i, j), &s) in &lu.slot {
        values[s as usize] = a[lu.order[i as usize] as usize][lu.order[j as usize] as usize];
    }
    values
}

#[test]
fn lu_reproduces_the_matrix() {
    for (name, pattern) in patterns() {
        let n = pattern.n as usize;
        let lu = SymbolicLu::new(&pattern, &min_degree_order(&pattern));
        let a = values_of(&pattern, 3);
        let mut values = slots_of(&lu, &a);
        lu.factor_reference(&mut values);
        // L unit lower, U upper with the reciprocal of its pivots on the diagonal of the slots
        let at = |i: usize, j: usize| {
            lu.slot
                .get(&(i as u32, j as u32))
                .map_or(0.0, |&s| values[s as usize])
        };
        let l = |i: usize, k: usize| if i == k { 1.0 } else { at(i, k) };
        let u = |k: usize, j: usize| if k == j { 1.0 / at(k, k) } else { at(k, j) };
        for i in 0..n {
            for j in 0..n {
                let product: f64 = (0..=i.min(j)).map(|k| l(i, k) * u(k, j)).sum();
                let expected = a[lu.order[i] as usize][lu.order[j] as usize];
                assert!(
                    (product - expected).abs()
                        <= 1e-12 * a[lu.order[i] as usize][lu.order[i] as usize],
                    "{name}: (L U)[{i}][{j}] = {product}, P A P^T = {expected}"
                );
            }
        }
    }
}

#[test]
fn solve_inverts_the_matrix() {
    for (name, pattern) in patterns() {
        let n = pattern.n as usize;
        let lu = SymbolicLu::new(&pattern, &min_degree_order(&pattern));
        let a = values_of(&pattern, 5);
        let mut values = slots_of(&lu, &a);
        lu.factor_reference(&mut values);
        let mut random = Random(9);
        let x: Vec<f64> = (0..n).map(|_| random.between(-1.0, 1.0)).collect();
        let mut b: Vec<f64> = a
            .iter()
            .map(|row| row.iter().zip(&x).map(|(r, x)| r * x).sum())
            .collect();
        lu.solve_reference(&values, &mut b);
        for i in 0..n {
            assert!(
                (b[i] - x[i]).abs() <= 1e-12,
                "{name}: x[{i}] = {}, solved {}",
                x[i],
                b[i]
            );
        }
    }
}

#[test]
fn fill_matches_dense_elimination() {
    for (name, pattern) in patterns() {
        let n = pattern.n as usize;
        let order = min_degree_order(&pattern);
        let lu = SymbolicLu::new(&pattern, &order);
        // generic values: an entry of the dense elimination is zero only by its structure
        let a = values_of(&pattern, 7);
        let mut dense: Vec<Vec<f64>> = (0..n)
            .map(|i| {
                (0..n)
                    .map(|j| a[order[i] as usize][order[j] as usize])
                    .collect()
            })
            .collect();
        for k in 0..n {
            for i in k + 1..n {
                dense[i][k] /= dense[k][k];
                for j in k + 1..n {
                    dense[i][j] -= dense[i][k] * dense[k][j];
                }
            }
        }
        let non_zeros: BTreeSet<(u32, u32)> = (0..n)
            .flat_map(|i| (0..n).map(move |j| (i, j)))
            .filter(|&(i, j)| dense[i][j] != 0.0)
            .map(|(i, j)| (i as u32, j as u32))
            .collect();
        let slots: BTreeSet<(u32, u32)> = lu.slot.keys().copied().collect();
        assert_eq!(slots, non_zeros, "{name}");
        assert_eq!(lu.nnz, slots.len(), "{name}");
        // the slots numbered row by row, the columns ascending
        let mut numbered: Vec<((u32, u32), u32)> = lu.slot.iter().map(|(&k, &s)| (k, s)).collect();
        numbered.sort();
        assert!(
            numbered
                .iter()
                .enumerate()
                .all(|(s, &(_, slot))| slot as usize == s),
            "{name}"
        );
        for (i, row) in lu.rows.iter().enumerate() {
            let expected: Vec<u32> = slots
                .iter()
                .filter(|e| e.0 as usize == i)
                .map(|e| e.1)
                .collect();
            assert_eq!(row, &expected, "{name}: row {i}");
        }
    }
}

#[test]
fn min_degree_breaks_ties_by_index() {
    // a star: the leaves 1 to 4 of degree 1 first, by index, then the centre 0 and the last
    // leaf 4, both of degree 1 then, the lower index first
    let star = pattern_of(
        5,
        &[
            (0, 1),
            (1, 0),
            (0, 2),
            (2, 0),
            (0, 3),
            (3, 0),
            (0, 4),
            (4, 0),
        ],
    );
    assert_eq!(min_degree_order(&star), vec![1, 2, 3, 0, 4]);
    // entries of one triangle only: the graph is symmetrised, so 0 has degree 2 and goes last
    let upper = pattern_of(3, &[(0, 0), (1, 1), (2, 2), (0, 1), (0, 2)]);
    assert_eq!(min_degree_order(&upper), vec![1, 0, 2]);
    // a path: its end 0 first, which leaves 1 an end tied with the other end 4, the lower
    // index first, and so on along the path
    let path = pattern_of(5, &[(0, 1), (1, 2), (2, 3), (3, 4)]);
    assert_eq!(min_degree_order(&path), vec![0, 1, 2, 3, 4]);
    // the cycle 0-3-1-2-4-0, every node of degree 2: eliminating 0 joins 3 and 4, which keep
    // degree 2, so 1 is next (without the fill, 3 would be, of degree 1)
    let cycle = pattern_of(5, &[(0, 3), (0, 4), (1, 3), (1, 2), (2, 4)]);
    assert_eq!(min_degree_order(&cycle), vec![0, 1, 2, 3, 4]);
}

#[test]
fn identity_ordering_keeps_the_pattern() {
    // a pattern which fills nothing in its own order: the slots are its entries and the
    // diagonal
    let pattern = pattern_of(4, &[(0, 1), (1, 0), (2, 3), (3, 1)]);
    let lu = SymbolicLu::new(&pattern, &[0, 1, 2, 3]);
    assert_eq!(
        lu.rows,
        vec![vec![0, 1], vec![0, 1], vec![2, 3], vec![1, 3]]
    );
    assert_eq!(lu.nnz, 8);
}

/// The C of the factor and the solve of `lu` as the functions `factor(A)` and `solve(A, b)`
/// over `REAL` doubles.
fn c_source(lu: &SymbolicLu) -> String {
    format!(
        "#define REAL double\n\
         void factor(REAL *A) {{\n{}}}\n\
         void solve(const REAL *A, REAL *b) {{\n{}}}\n",
        lu.emit_factor(),
        lu.emit_solve()
    )
}

#[test]
fn emitted_c_matches_the_reference() {
    type Factor = unsafe extern "C" fn(*mut f64);
    type Solve = unsafe extern "C" fn(*const f64, *mut f64);
    for (name, pattern) in patterns() {
        let n = pattern.n as usize;
        let lu = SymbolicLu::new(&pattern, &min_degree_order(&pattern));
        let library = Library::build(&c_source(&lu)).unwrap();
        // SAFETY: the signatures of `c_source`; the library outlives the calls
        let (factor, solve) = unsafe {
            (
                library.symbol::<Factor>("factor").unwrap(),
                library.symbol::<Solve>("solve").unwrap(),
            )
        };
        let a = values_of(&pattern, 13);
        let mut reference = slots_of(&lu, &a);
        let mut emitted = reference.clone();
        lu.factor_reference(&mut reference);
        // SAFETY: `emitted` has the `nnz` slots the factor writes
        unsafe { factor(emitted.as_mut_ptr()) };
        assert_eq!(emitted, reference, "{name}: factor");
        let mut random = Random(17);
        let mut b: Vec<f64> = (0..n).map(|_| random.between(-1.0, 1.0)).collect();
        let mut c = b.clone();
        lu.solve_reference(&reference, &mut b);
        // SAFETY: `emitted` has the `nnz` slots and `c` the `n` entries the solve reads
        unsafe { solve(emitted.as_ptr(), c.as_mut_ptr()) };
        assert_eq!(c, b, "{name}: solve");
    }
}

#[test]
fn emitted_c_is_real_only() {
    let pattern = random_pattern();
    let lu = SymbolicLu::new(&pattern, &min_degree_order(&pattern));
    let code = lu.emit_factor() + &lu.emit_solve();
    assert!(!code.contains("double") && !code.contains("float"));
    assert!(code.contains("((REAL)1e0) / A["));
}
