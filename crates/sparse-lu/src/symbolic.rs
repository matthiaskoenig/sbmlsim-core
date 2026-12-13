//! The symbolic analysis of a pattern: the maximum transversal, the block upper triangular form
//! and the fill-reducing ordering of every diagonal block.

use std::sync::atomic::{AtomicU64, Ordering as Atomic};

use crate::{Error, NONE, Ordering};

/// The identity of the next analysis, which tells a factorization whether it holds the copy of
/// the pattern and the permutations of an analysis already (an identity, no part of a result).
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The analysis of a CSC pattern, which every factorization of matrices of that pattern uses.
///
/// The permuted matrix `C(a, b) = A(rowperm[a], colperm[b])` is block upper triangular with
/// the diagonal blocks `blocks[k]..blocks[k + 1]` and a diagonal free of structural zeros
/// where the matrix is structurally nonsingular. The pivoting of [`crate::Numeric::factor`]
/// permutes the rows within a block only.
#[derive(Debug, Clone)]
pub struct Symbolic {
    /// The identity of the analysis, unique in the process.
    pub(crate) id: u64,
    /// The order of the matrix.
    pub(crate) n: usize,
    /// The pattern the analysis was made for: the `n + 1` column pointers and the row indices.
    pub(crate) colptr: Vec<u32>,
    pub(crate) rowind: Vec<u32>,
    /// The original column of every position.
    pub(crate) colperm: Vec<u32>,
    /// The original row of every position, before the pivoting.
    pub(crate) rowperm: Vec<u32>,
    /// The position of every original row, before the pivoting (the inverse of `rowperm`).
    pub(crate) rowpos: Vec<u32>,
    /// The first position of every diagonal block and `n`.
    pub(crate) blocks: Vec<u32>,
    /// The size of the largest matching of rows and columns.
    structural_rank: usize,
    /// The entries of the pattern within the diagonal blocks.
    block_entries: usize,
}

impl Symbolic {
    /// Analyzes the `n` by `n` CSC pattern of the column pointers `colptr` (`n + 1` of them,
    /// ascending from 0) and the row indices `rowind` (at least `colptr[n]`, each below `n`,
    /// no row twice in a column, in any order within a column), with `ordering` for every
    /// diagonal block of more than two rows.
    ///
    /// A structurally singular pattern is analyzed as well, the rows and columns without a
    /// match paired in order, and its factorization finds the matrix singular.
    pub fn analyze(
        n: usize,
        colptr: &[i32],
        rowind: &[i32],
        ordering: &mut dyn Ordering,
    ) -> Result<Symbolic, Error> {
        let (colptr, rowind) = validated(n, colptr, rowind)?;
        let (row_of_col, structural_rank) = transversal(n, &colptr, &rowind);
        // the column matched to every row: the graph of the components has the edges of the
        // column of a row to the rows of that column
        let mut col_of_row = vec![NONE; n];
        for (col, &row) in row_of_col.iter().enumerate() {
            col_of_row[row as usize] = col as u32;
        }
        let (mut order, blocks) = components(n, &colptr, &rowind, &col_of_row);

        // the fill-reducing ordering of every block of more than two rows, symmetric, so the
        // matched entries stay on the diagonal
        let mut block_of = vec![0u32; n];
        for k in 0..blocks.len() - 1 {
            for &row in &order[blocks[k] as usize..blocks[k + 1] as usize] {
                block_of[row as usize] = k as u32;
            }
        }
        let mut local = vec![NONE; n];
        let mut block_entries = 0usize;
        let (mut bp, mut bi, mut perm, mut permuted) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for k in 0..blocks.len() - 1 {
            let (start, end) = (blocks[k] as usize, blocks[k + 1] as usize);
            let size = end - start;
            for (at, &row) in order[start..end].iter().enumerate() {
                local[row as usize] = at as u32;
            }
            bp.clear();
            bi.clear();
            bp.push(0i32);
            for &row in &order[start..end] {
                let col = col_of_row[row as usize] as usize;
                let first = bi.len();
                for &r in &rowind[colptr[col] as usize..colptr[col + 1] as usize] {
                    if block_of[r as usize] == k as u32 {
                        bi.push(local[r as usize] as i32);
                    }
                }
                bi[first..].sort_unstable();
                bp.push(bi.len() as i32);
            }
            block_entries += bi.len();
            if size <= 2 {
                continue;
            }
            perm.clear();
            perm.resize(size, -1i32);
            if !ordering.order(size, &bp, &bi, &mut perm) {
                return Err(Error::Ordering);
            }
            // a permutation of the block, else the ordering failed
            let mut seen = vec![false; size];
            for &old in &perm {
                let old = usize::try_from(old).map_err(|_| Error::Ordering)?;
                if old >= size || seen[old] {
                    return Err(Error::Ordering);
                }
                seen[old] = true;
            }
            permuted.clear();
            permuted.extend(perm.iter().map(|&old| order[start + old as usize]));
            order[start..end].copy_from_slice(&permuted);
        }

        let mut rowpos = vec![0u32; n];
        let mut colperm = vec![0u32; n];
        for (at, &row) in order.iter().enumerate() {
            rowpos[row as usize] = at as u32;
            colperm[at] = col_of_row[row as usize];
        }
        Ok(Symbolic {
            id: NEXT_ID.fetch_add(1, Atomic::Relaxed),
            n,
            colptr,
            rowind,
            colperm,
            rowperm: order,
            rowpos,
            blocks,
            structural_rank,
            block_entries,
        })
    }

    /// Whether the analysis was made for this pattern (the same `n`, column pointers and row
    /// indices, in the same order).
    pub fn matches(&self, n: usize, colptr: &[i32], rowind: &[i32]) -> bool {
        if n != self.n || colptr.len() < n + 1 {
            return false;
        }
        let colptr = &colptr[..n + 1];
        let Some(nnz) = colptr.last().and_then(|&nnz| usize::try_from(nnz).ok()) else {
            return false;
        };
        nnz == self.rowind.len()
            && rowind.len() >= nnz
            && colptr
                .iter()
                .zip(&self.colptr)
                .all(|(&a, &b)| a as u32 == b)
            && rowind[..nnz]
                .iter()
                .zip(&self.rowind)
                .all(|(&a, &b)| a as u32 == b)
    }

    /// The order of the matrix.
    pub fn n(&self) -> usize {
        self.n
    }

    /// The number of entries of the pattern.
    pub fn nnz(&self) -> usize {
        self.rowind.len()
    }

    /// The number of diagonal blocks of the block triangular form.
    pub fn blocks(&self) -> usize {
        self.blocks.len() - 1
    }

    /// The number of diagonal blocks of one row.
    pub fn singletons(&self) -> usize {
        self.blocks.windows(2).filter(|w| w[1] - w[0] == 1).count()
    }

    /// The order of the largest diagonal block.
    pub fn largest_block(&self) -> usize {
        self.blocks
            .windows(2)
            .map(|w| (w[1] - w[0]) as usize)
            .max()
            .unwrap_or(0)
    }

    /// The entries of the pattern within the diagonal blocks (the others are applied in the
    /// block back substitution).
    pub fn block_entries(&self) -> usize {
        self.block_entries
    }

    /// The size of the largest matching of rows and columns: `n` unless the pattern is
    /// structurally singular.
    pub fn structural_rank(&self) -> usize {
        self.structural_rank
    }

    /// The original row of every position of the permuted matrix, before the pivoting.
    pub fn row_permutation(&self) -> &[u32] {
        &self.rowperm
    }

    /// The original column of every position of the permuted matrix.
    pub fn column_permutation(&self) -> &[u32] {
        &self.colperm
    }

    /// The first position of every diagonal block, and `n`.
    pub fn block_starts(&self) -> &[u32] {
        &self.blocks
    }
}

/// The pattern as unsigned indices after checking it.
fn validated(n: usize, colptr: &[i32], rowind: &[i32]) -> Result<(Vec<u32>, Vec<u32>), Error> {
    if n >= i32::MAX as usize {
        return Err(Error::Invalid("the order exceeds the 32-bit indices"));
    }
    if colptr.len() < n + 1 {
        return Err(Error::Invalid("fewer than n + 1 column pointers"));
    }
    let colptr = &colptr[..n + 1];
    if colptr[0] != 0 {
        return Err(Error::Invalid("the first column pointer is not 0"));
    }
    if colptr.windows(2).any(|w| w[1] < w[0]) {
        return Err(Error::Invalid("the column pointers descend"));
    }
    let nnz = colptr[n] as usize;
    if rowind.len() < nnz {
        return Err(Error::Invalid("fewer row indices than entries"));
    }
    let mut mark = vec![NONE; n];
    for col in 0..n {
        for &row in &rowind[colptr[col] as usize..colptr[col + 1] as usize] {
            let row = usize::try_from(row)
                .ok()
                .filter(|&row| row < n)
                .ok_or(Error::Invalid("a row index outside the matrix"))?;
            if mark[row] == col as u32 {
                return Err(Error::Invalid("a row twice in a column"));
            }
            mark[row] = col as u32;
        }
    }
    Ok((
        colptr.iter().map(|&p| p as u32).collect(),
        rowind[..nnz].iter().map(|&r| r as u32).collect(),
    ))
}

/// The maximum transversal: the row matched to every column, so that the columns permuted by
/// it have entries on the diagonal, and the number of matched pairs.
///
/// Every diagonal entry is matched first, so a pattern with a full diagonal (`I - gamma J`)
/// keeps its order. Every column left over then searches an augmenting path depth first
/// (Duff 1981, MC21): from the column, a row without a match ends the path (each column scans
/// its rows for one once over the whole search, the cheap assignment), else the path continues
/// with the column matched to one of its rows not yet visited in this search; along the path
/// found every column takes the row through which the path left it. Rows and columns which
/// stay unmatched (a structurally singular pattern) are paired in order.
fn transversal(n: usize, colptr: &[u32], rowind: &[u32]) -> (Vec<u32>, usize) {
    let mut row_of_col = vec![NONE; n];
    let mut col_of_row = vec![NONE; n];
    for col in 0..n {
        let rows = &rowind[colptr[col] as usize..colptr[col + 1] as usize];
        if rows.contains(&(col as u32)) {
            row_of_col[col] = col as u32;
            col_of_row[col] = col as u32;
        }
    }
    let mut cheap: Vec<u32> = colptr[..n].to_vec();
    let mut next: Vec<u32> = vec![0; n];
    let mut visited = vec![NONE; n];
    let mut path: Vec<u32> = Vec::new();
    for start in 0..n {
        if row_of_col[start] != NONE {
            continue;
        }
        path.clear();
        path.push(start as u32);
        visited[start] = start as u32;
        next[start] = colptr[start];
        let mut free = NONE;
        while let Some(&col) = path.last() {
            let col = col as usize;
            let end = colptr[col + 1];
            // the cheap assignment: a row of the column without a match
            while cheap[col] < end {
                let row = rowind[cheap[col] as usize];
                cheap[col] += 1;
                if col_of_row[row as usize] == NONE {
                    free = row;
                    break;
                }
            }
            if free != NONE {
                break;
            }
            // else the column matched to the next row not visited in this search
            let mut deeper = NONE;
            while next[col] < end {
                let row = rowind[next[col] as usize];
                next[col] += 1;
                let other = col_of_row[row as usize];
                if other != NONE && visited[other as usize] != start as u32 {
                    deeper = other;
                    break;
                }
            }
            if deeper == NONE {
                path.pop();
            } else {
                visited[deeper as usize] = start as u32;
                next[deeper as usize] = colptr[deeper as usize];
                path.push(deeper);
            }
        }
        if free == NONE {
            continue;
        }
        // every column of the path takes the row the next column held, the last one the free row
        let mut row = free;
        for &col in path.iter().rev() {
            let held = row_of_col[col as usize];
            row_of_col[col as usize] = row;
            col_of_row[row as usize] = col;
            row = held;
        }
    }
    let rank = row_of_col.iter().filter(|&&row| row != NONE).count();
    if rank < n {
        let mut free_rows = (0..n as u32).filter(|&row| col_of_row[row as usize] == NONE);
        for slot in row_of_col.iter_mut().filter(|row| **row == NONE) {
            *slot = free_rows.next().expect("as many free rows as free columns");
        }
    }
    (row_of_col, rank)
}

/// The strongly connected components of the graph of the matched matrix (Tarjan 1972,
/// without recursion): every row is a node, with the edges to the rows of the column matched
/// to it. Tarjan's algorithm completes a component after every component reachable from it,
/// and an edge from `k` to `i` is an entry in row `i` of the column of `k`, which a block
/// upper triangular form needs in a block at or before the one of `k`: the components in the
/// order of their completion are its diagonal blocks. Gives the rows in that order and the
/// first position of every block, with `n` at the end.
fn components(
    n: usize,
    colptr: &[u32],
    rowind: &[u32],
    col_of_row: &[u32],
) -> (Vec<u32>, Vec<u32>) {
    let mut index = vec![NONE; n];
    let mut low = vec![0u32; n];
    let mut on_stack = vec![false; n];
    let mut stack: Vec<u32> = Vec::with_capacity(n);
    // the nodes of the depth-first search with the next of their edges
    let mut calls: Vec<(u32, u32)> = Vec::new();
    let mut order: Vec<u32> = Vec::with_capacity(n);
    let mut blocks: Vec<u32> = vec![0];
    let mut counter = 0u32;
    let edges = |node: u32| {
        let col = col_of_row[node as usize] as usize;
        (colptr[col], colptr[col + 1])
    };
    for root in 0..n as u32 {
        if index[root as usize] != NONE {
            continue;
        }
        index[root as usize] = counter;
        low[root as usize] = counter;
        counter += 1;
        stack.push(root);
        on_stack[root as usize] = true;
        calls.push((root, edges(root).0));
        while let Some(&mut (node, ref mut edge)) = calls.last_mut() {
            let end = edges(node).1;
            if *edge < end {
                let to = rowind[*edge as usize];
                *edge += 1;
                if index[to as usize] == NONE {
                    index[to as usize] = counter;
                    low[to as usize] = counter;
                    counter += 1;
                    stack.push(to);
                    on_stack[to as usize] = true;
                    calls.push((to, edges(to).0));
                } else if on_stack[to as usize] {
                    low[node as usize] = low[node as usize].min(index[to as usize]);
                }
                continue;
            }
            calls.pop();
            if let Some(&(parent, _)) = calls.last() {
                low[parent as usize] = low[parent as usize].min(low[node as usize]);
            }
            if low[node as usize] == index[node as usize] {
                let first = order.len();
                loop {
                    let member = stack
                        .pop()
                        .expect("the root of a component is on the stack");
                    on_stack[member as usize] = false;
                    order.push(member);
                    if member == node {
                        break;
                    }
                }
                // the rows of a component in their original order, which the ordering of the
                // block starts from
                order[first..].sort_unstable();
                blocks.push(order.len() as u32);
            }
        }
    }
    (order, blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Natural;

    /// The CSC pattern of the entries `(row, col)` of an `n` by `n` matrix.
    fn csc(n: usize, entries: &[(usize, usize)]) -> (Vec<i32>, Vec<i32>) {
        let mut colptr = vec![0i32; n + 1];
        let mut sorted = entries.to_vec();
        sorted.sort_by_key(|&(r, c)| (c, r));
        let rowind = sorted.iter().map(|&(r, _)| r as i32).collect();
        for &(_, c) in &sorted {
            colptr[c + 1] += 1;
        }
        for c in 0..n {
            colptr[c + 1] += colptr[c];
        }
        (colptr, rowind)
    }

    #[test]
    fn a_full_diagonal_keeps_its_matching() {
        let (p, i) = csc(3, &[(0, 0), (1, 0), (1, 1), (2, 2), (0, 2)]);
        let (cols, rank) = transversal(
            3,
            &validated(3, &p, &i).unwrap().0,
            &validated(3, &p, &i).unwrap().1,
        );
        assert_eq!(cols, vec![0, 1, 2]);
        assert_eq!(rank, 3);
    }

    #[test]
    fn the_transversal_finds_augmenting_paths() {
        // a permutation matrix of a cycle with one extra entry: no diagonal entry at all
        let (p, i) = csc(4, &[(1, 0), (2, 1), (3, 2), (0, 3), (2, 0)]);
        let (cp, ri) = validated(4, &p, &i).unwrap();
        let (rows, rank) = transversal(4, &cp, &ri);
        assert_eq!(rank, 4);
        for (col, &row) in rows.iter().enumerate() {
            let entries = &ri[cp[col] as usize..cp[col + 1] as usize];
            assert!(entries.contains(&row), "column {col} matched to row {row}");
        }
        // the zero diagonal of a DAE: rows 0..2 differential, 2 algebraic whose column has no
        // diagonal entry, the matching needs a path through the diagonal of another column
        let (p, i) = csc(3, &[(0, 0), (2, 0), (1, 1), (0, 2), (1, 2)]);
        let (cp, ri) = validated(3, &p, &i).unwrap();
        let (rows, rank) = transversal(3, &cp, &ri);
        assert_eq!(rank, 3);
        assert_eq!(rows, vec![2, 1, 0]);
    }

    #[test]
    fn a_structurally_singular_pattern_has_a_lower_rank() {
        // two columns with entries in row 0 only
        let (p, i) = csc(3, &[(0, 0), (0, 1), (1, 2), (2, 2)]);
        let symbolic = Symbolic::analyze(3, &p, &i, &mut Natural).unwrap();
        assert_eq!(symbolic.structural_rank(), 2);
        let mut cols = symbolic.colperm.clone();
        cols.sort_unstable();
        assert_eq!(cols, vec![0, 1, 2]);
    }

    #[test]
    fn the_blocks_are_upper_triangular() {
        // a lower triangular matrix: every row its own block, in reverse order
        let (p, i) = csc(3, &[(0, 0), (1, 0), (2, 0), (1, 1), (2, 1), (2, 2)]);
        let s = Symbolic::analyze(3, &p, &i, &mut Natural).unwrap();
        assert_eq!(s.blocks(), 3);
        assert_eq!(s.singletons(), 3);
        assert_eq!(s.rowperm, vec![2, 1, 0]);
        assert_eq!(s.colperm, vec![2, 1, 0]);
        // a cycle 0 -> 1 -> 0 and row 2 depending on both
        let (p, i) = csc(3, &[(0, 0), (1, 0), (0, 1), (1, 1), (2, 2), (2, 0)]);
        let s = Symbolic::analyze(3, &p, &i, &mut Natural).unwrap();
        assert_eq!(s.blocks, vec![0, 1, 3]);
        assert_eq!(s.rowperm[0], 2);
        assert_eq!(s.largest_block(), 2);
    }

    #[test]
    fn invalid_patterns_are_refused() {
        let mut ordering = Natural;
        assert!(Symbolic::analyze(2, &[0, 1], &[0], &mut ordering).is_err());
        assert!(Symbolic::analyze(2, &[1, 1, 2], &[0, 1], &mut ordering).is_err());
        assert!(Symbolic::analyze(2, &[0, 2, 1], &[0, 1], &mut ordering).is_err());
        assert!(Symbolic::analyze(2, &[0, 1, 2], &[0, 2], &mut ordering).is_err());
        assert!(Symbolic::analyze(2, &[0, 2, 3], &[0, 0, 1], &mut ordering).is_err());
        assert!(Symbolic::analyze(2, &[0, 1, 2], &[0, -1], &mut ordering).is_err());
        assert!(Symbolic::analyze(2, &[0, 1, 3], &[0, 1], &mut ordering).is_err());
        assert!(Symbolic::analyze(0, &[0], &[], &mut ordering).is_ok());
    }

    #[test]
    fn matches_compares_the_pattern() {
        let (p, i) = csc(3, &[(0, 0), (1, 1), (2, 2), (0, 2)]);
        let s = Symbolic::analyze(3, &p, &i, &mut Natural).unwrap();
        assert!(s.matches(3, &p, &i));
        let mut longer = i.clone();
        longer.push(7);
        assert!(s.matches(3, &p, &longer));
        let (q, j) = csc(3, &[(0, 0), (1, 1), (2, 2), (1, 2)]);
        assert!(!s.matches(3, &q, &j));
        assert!(!s.matches(2, &p, &i));
    }
}
