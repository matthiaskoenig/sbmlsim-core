//! The deterministic family of patterns on which the port of AMD was compared with the C of
//! AMD 3.3.4 (SuiteSparse v7.14.1) and whose permutations `tests/amd_fixture.txt` keeps: random
//! unsymmetric and symmetric patterns of 1 to 3000 rows at several densities, with and without
//! the diagonal, empty rows and columns, dense rows and columns (around the threshold of the
//! dense rows as well), grids, bands and chains, arrowheads, blocks, patterns with hubs,
//! complete matrices, every pattern of up to 3 rows (of 4 without the diagonal) and jumbled
//! patterns (rows unsorted and twice within a column).
//!
//! [`for_each`] hands every pattern to a closure with the name of its group, in a fixed order;
//! a group is a family and a size, the hash of a group runs over its patterns in that order.

#![allow(dead_code)]

/// splitmix64, the generator of the patterns.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Random {
        Random(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (`n > 0`).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// True with the probability `num / den`.
    pub fn chance(&mut self, num: u64, den: u64) -> bool {
        self.next() % den < num
    }

    pub fn permutation(&mut self, n: usize) -> Vec<usize> {
        let mut perm: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            perm.swap(i, self.below(i + 1));
        }
        perm
    }
}

/// An `n` by `n` CSC pattern of 32-bit indices.
pub struct Pattern {
    pub n: usize,
    pub colptr: Vec<i32>,
    pub rowind: Vec<i32>,
}

/// The sorted pattern of the entries `(row, col)`, duplicates merged.
fn csc(n: usize, entries: &mut [(usize, usize)]) -> Pattern {
    entries.sort_unstable_by_key(|&(row, col)| (col, row));
    let mut colptr = vec![0i32; n + 1];
    let mut rowind = Vec::with_capacity(entries.len());
    let mut previous = None;
    for &(row, col) in entries.iter() {
        if previous == Some((row, col)) {
            continue;
        }
        previous = Some((row, col));
        rowind.push(row as i32);
        colptr[col + 1] += 1;
    }
    for j in 0..n {
        colptr[j + 1] += colptr[j];
    }
    Pattern { n, colptr, rowind }
}

/// The diagonal of a pattern: none, every entry, or about every other one.
#[derive(Clone, Copy)]
enum Diagonal {
    None,
    Full,
    Half,
}

fn diagonal(n: usize, diag: Diagonal, rng: &mut Random, entries: &mut Vec<(usize, usize)>) {
    for i in 0..n {
        let on = match diag {
            Diagonal::None => false,
            Diagonal::Full => true,
            Diagonal::Half => rng.chance(1, 2),
        };
        if on {
            entries.push((i, i));
        }
    }
}

/// About `degree * n` random entries outside the diagonal (at most all of them), mirrored for
/// a symmetric pattern.
fn random_entries(
    n: usize,
    degree: f64,
    symmetric: bool,
    rng: &mut Random,
    entries: &mut Vec<(usize, usize)>,
) {
    if n < 2 {
        return;
    }
    let count = ((degree * n as f64) as usize).min(n * (n - 1));
    for _ in 0..count {
        let (row, col) = (rng.below(n), rng.below(n));
        if row != col {
            entries.push((row, col));
            if symmetric {
                entries.push((col, row));
            }
        }
    }
}

/// The pattern permuted symmetrically by a random permutation.
fn permuted(n: usize, entries: &[(usize, usize)], rng: &mut Random) -> Vec<(usize, usize)> {
    let perm = rng.permutation(n);
    entries.iter().map(|&(r, c)| (perm[r], perm[c])).collect()
}

/// The pattern with the rows of every column in a random order and about a tenth of its
/// entries twice: jumbled for AMD.
fn jumbled(p: &Pattern, rng: &mut Random) -> Pattern {
    let mut colptr = vec![0i32; p.n + 1];
    let mut rowind = Vec::with_capacity(p.rowind.len() * 11 / 10 + 1);
    for j in 0..p.n {
        let start = rowind.len();
        for &row in &p.rowind[p.colptr[j] as usize..p.colptr[j + 1] as usize] {
            rowind.push(row);
            if rng.chance(1, 10) {
                rowind.push(row);
            }
        }
        let column = &mut rowind[start..];
        for i in (1..column.len()).rev() {
            column.swap(i, rng.below(i + 1));
        }
        colptr[j + 1] = rowind.len() as i32;
    }
    Pattern {
        n: p.n,
        colptr,
        rowind,
    }
}

/// The threshold of the dense rows of AMD with its default settings.
fn dense_threshold(n: usize) -> usize {
    ((10.0 * (n as f64).sqrt()) as usize).max(16).min(n)
}

const SMALL: std::ops::RangeInclusive<usize> = 1..=20;
const SIZES: &[usize] = &[
    24, 32, 40, 50, 64, 80, 100, 128, 160, 200, 256, 320, 400, 500, 640, 800, 1000, 1500, 2000,
    3000,
];

fn all_sizes() -> impl Iterator<Item = usize> {
    SMALL.chain(SIZES.iter().copied())
}

/// The number of random patterns per setting of a size.
fn replicas(n: usize) -> usize {
    if n <= 20 {
        4
    } else if n <= 200 {
        2
    } else {
        1
    }
}

/// Every pattern of the family with the name of its group, in a fixed order.
pub fn for_each(mut f: impl FnMut(&str, &Pattern)) {
    let mut seed = 0u64;
    let mut rng = move || {
        seed += 1;
        Random::new(seed.wrapping_mul(0x2545_f491_4f6c_dd1d))
    };

    // random patterns, unsymmetric and symmetric, at several densities and diagonals
    for symmetric in [false, true] {
        for n in all_sizes() {
            let group = format!(
                "random/{}/n={n}",
                if symmetric {
                    "symmetric"
                } else {
                    "unsymmetric"
                }
            );
            for degree in [0.5, 1.0, 2.0, 4.0, 8.0, 16.0] {
                for diag in [Diagonal::None, Diagonal::Full, Diagonal::Half] {
                    for _ in 0..replicas(n) {
                        let mut r = rng();
                        let mut entries = Vec::new();
                        diagonal(n, diag, &mut r, &mut entries);
                        random_entries(n, degree, symmetric, &mut r, &mut entries);
                        f(&group, &csc(n, &mut entries));
                    }
                }
            }
        }
    }

    // dense rows and columns over a sparse pattern, and rows around the dense threshold
    for kind in ["row", "column", "both", "threshold"] {
        for n in [17, 20, 30, 50, 100, 200, 400, 1000, 2000, 3000] {
            let group = format!("dense/{kind}/n={n}");
            let dense = dense_threshold(n);
            for k in [1usize, 2, 5, 16] {
                for degree in [1.0, 3.0] {
                    let mut r = rng();
                    let mut entries = Vec::new();
                    diagonal(n, Diagonal::Full, &mut r, &mut entries);
                    random_entries(n, degree, false, &mut r, &mut entries);
                    for d in 0..k.min(n) {
                        let at = r.below(n);
                        match kind {
                            "row" | "column" | "both" => {
                                // most of a row or column, some entries left out
                                for other in 0..n {
                                    if r.chance(9, 10) {
                                        if kind != "column" {
                                            entries.push((at, other));
                                        }
                                        if kind != "row" {
                                            entries.push((other, at));
                                        }
                                    }
                                }
                            }
                            _ => {
                                // dense - 1, dense and dense + 1 entries in the row and column
                                let size = (dense + d % 3).saturating_sub(1).min(n - 1);
                                for other in r.permutation(n).into_iter().take(size + 1) {
                                    if other != at {
                                        entries.push((at, other));
                                        entries.push((other, at));
                                    }
                                }
                            }
                        }
                    }
                    f(&group, &csc(n, &mut entries));
                }
            }
        }
    }

    // empty rows and columns
    for n in all_sizes() {
        let group = format!("empty/n={n}");
        // no entry, the diagonal alone
        f(&group, &csc(n, &mut Vec::new()));
        let mut entries = Vec::new();
        diagonal(n, Diagonal::Full, &mut rng(), &mut entries);
        f(&group, &csc(n, &mut entries));
        for percent in [10u64, 50, 90] {
            for which in ["rows", "columns", "both"] {
                for diag in [Diagonal::None, Diagonal::Full] {
                    let mut r = rng();
                    let mut entries = Vec::new();
                    diagonal(n, diag, &mut r, &mut entries);
                    random_entries(n, 3.0, false, &mut r, &mut entries);
                    let empty: Vec<bool> = (0..n).map(|_| r.chance(percent, 100)).collect();
                    entries.retain(|&(row, col)| {
                        !((which != "columns" && empty[row]) || (which != "rows" && empty[col]))
                    });
                    f(&group, &csc(n, &mut entries));
                }
            }
        }
    }

    // grids: 5-point and 9-point in 2D, 7-point in 3D, in the natural and a random order
    for kind in ["5-point", "9-point", "7-point"] {
        let sides: Vec<usize> = if kind == "7-point" {
            (1..=13).collect()
        } else {
            (1..=12).chain([15, 20, 30, 40, 50]).collect()
        };
        for side in sides {
            let group = format!("grid/{kind}/side={side}");
            let dims = if kind == "7-point" {
                [side, side, side]
            } else {
                [side, side, 1]
            };
            let n = dims[0] * dims[1] * dims[2];
            let index = |x: usize, y: usize, z: usize| x + dims[0] * (y + dims[1] * z);
            let mut entries = Vec::new();
            for z in 0..dims[2] {
                for y in 0..dims[1] {
                    for x in 0..dims[0] {
                        let at = index(x, y, z);
                        entries.push((at, at));
                        let mut link = |xx: usize, yy: usize, zz: usize| {
                            if xx < dims[0] && yy < dims[1] && zz < dims[2] {
                                entries.push((at, index(xx, yy, zz)));
                                entries.push((index(xx, yy, zz), at));
                            }
                        };
                        link(x + 1, y, z);
                        link(x, y + 1, z);
                        link(x, y, z + 1);
                        if kind == "9-point" {
                            link(x + 1, y + 1, z);
                            if x > 0 {
                                link(x - 1, y + 1, z);
                            }
                        }
                    }
                }
            }
            f(&group, &csc(n, &mut entries.clone()));
            let mut shuffled = permuted(n, &entries, &mut rng());
            f(&group, &csc(n, &mut shuffled));
        }
    }

    // bands and chains
    for n in all_sizes() {
        let group = format!("band/n={n}");
        for bandwidth in [1usize, 2, 3, 5, 10] {
            for kind in ["symmetric", "upper", "lower", "cyclic"] {
                let mut entries = Vec::new();
                for i in 0..n {
                    entries.push((i, i));
                    for b in 1..=bandwidth {
                        if i + b < n {
                            match kind {
                                "symmetric" => {
                                    entries.push((i, i + b));
                                    entries.push((i + b, i));
                                }
                                "upper" => entries.push((i, i + b)),
                                _ => entries.push((i + b, i)),
                            }
                        } else if kind == "cyclic" {
                            entries.push(((i + b) % n, i));
                        }
                    }
                }
                f(&group, &csc(n, &mut entries.clone()));
                if bandwidth <= 2 {
                    let mut shuffled = permuted(n, &entries, &mut rng());
                    f(&group, &csc(n, &mut shuffled));
                }
            }
        }
    }

    // arrowheads: full rows and columns first, last or in between, over the diagonal and over
    // a random pattern
    for n in all_sizes() {
        let group = format!("arrow/n={n}");
        for arrows in [1usize, 2, 5] {
            for place in ["first", "last", "random", "row"] {
                for degree in [0.0, 2.0] {
                    let mut r = rng();
                    let mut entries = Vec::new();
                    diagonal(n, Diagonal::Full, &mut r, &mut entries);
                    random_entries(n, degree, false, &mut r, &mut entries);
                    for a in 0..arrows.min(n) {
                        let at = match place {
                            "first" | "row" => a,
                            "last" => n - 1 - a,
                            _ => r.below(n),
                        };
                        for other in 0..n {
                            entries.push((at, other));
                            if place != "row" {
                                entries.push((other, at));
                            }
                        }
                    }
                    f(&group, &csc(n, &mut entries));
                }
            }
        }
    }

    // blocks: block diagonal (dense or sparse blocks of random sizes), block upper triangular
    for n in [10, 50, 200, 1000, 3000] {
        let group = format!("blocks/n={n}");
        for largest in [3usize, 10, 50] {
            for kind in ["dense", "sparse", "upper"] {
                let mut r = rng();
                let mut entries = Vec::new();
                let mut start = 0;
                while start < n {
                    let size = (1 + r.below(largest)).min(n - start);
                    for col in start..start + size {
                        for row in start..start + size {
                            if kind == "dense" || row == col || r.chance(3, size as u64 + 1) {
                                entries.push((row, col));
                            }
                        }
                        if kind == "upper" && start > 0 {
                            for _ in 0..2 {
                                entries.push((r.below(start), col));
                            }
                        }
                    }
                    start += size;
                }
                f(&group, &csc(n, &mut entries.clone()));
                let mut shuffled = permuted(n, &entries, &mut r);
                f(&group, &csc(n, &mut shuffled));
            }
        }
    }

    // hubs: a few rows and columns of many entries over a sparse pattern, as the Jacobian of a
    // network with species which take part in many reactions
    for n in [50, 100, 300, 500, 1000, 2000, 3000] {
        let group = format!("hubs/n={n}");
        for hubs in [1usize, 3, 10, 30] {
            for symmetric in [false, true] {
                let mut r = rng();
                let mut entries = Vec::new();
                diagonal(n, Diagonal::Full, &mut r, &mut entries);
                random_entries(n, 2.0, symmetric, &mut r, &mut entries);
                for h in 0..hubs {
                    let at = r.below(n);
                    // hubs of decreasing size, from about n / 2 down
                    let size = (n / (2 + h)).max(1);
                    for _ in 0..size {
                        let other = r.below(n);
                        entries.push((at, other));
                        if symmetric || r.chance(1, 2) {
                            entries.push((other, at));
                        }
                    }
                }
                f(&group, &csc(n, &mut entries));
            }
        }
    }

    // complete matrices, of which the large ones are dense as a whole
    for n in (1..=40).chain([60, 100, 101, 102, 103, 104, 150, 200]) {
        let mut entries = Vec::new();
        for col in 0..n {
            for row in 0..n {
                entries.push((row, col));
            }
        }
        f(&format!("complete/n={n}"), &csc(n, &mut entries));
    }

    // every pattern of 1 to 3 rows, and of 4 rows without the diagonal
    for n in 1..=3usize {
        let group = format!("exhaustive/n={n}");
        for bits in 0u32..1 << (n * n) {
            let mut entries: Vec<(usize, usize)> = (0..n * n)
                .filter(|&b| bits & (1 << b) != 0)
                .map(|b| (b % n, b / n))
                .collect();
            f(&group, &csc(n, &mut entries));
        }
    }
    {
        let n = 4usize;
        let offdiagonal: Vec<(usize, usize)> = (0..n * n)
            .map(|b| (b % n, b / n))
            .filter(|&(row, col)| row != col)
            .collect();
        for bits in 0u32..1 << offdiagonal.len() {
            let mut entries: Vec<(usize, usize)> = offdiagonal
                .iter()
                .enumerate()
                .filter(|&(b, _)| bits & (1 << b) != 0)
                .map(|(_, &e)| e)
                .collect();
            f("exhaustive/n=4/offdiagonal", &csc(n, &mut entries));
        }
    }

    // jumbled patterns: rows unsorted and twice within a column (AMD sorts them first)
    for n in (1..=20).chain([50, 200, 1000, 3000]) {
        let group = format!("jumbled/n={n}");
        for degree in [1.0, 4.0] {
            for symmetric in [false, true] {
                for diag in [Diagonal::None, Diagonal::Full] {
                    let mut r = rng();
                    let mut entries = Vec::new();
                    diagonal(n, diag, &mut r, &mut entries);
                    random_entries(n, degree, symmetric, &mut r, &mut entries);
                    let sorted = csc(n, &mut entries);
                    f(&group, &jumbled(&sorted, &mut r));
                    // every column in descending order, no duplicate
                    let mut reversed = Pattern {
                        n,
                        colptr: sorted.colptr.clone(),
                        rowind: sorted.rowind.clone(),
                    };
                    for j in 0..n {
                        reversed.rowind[sorted.colptr[j] as usize..sorted.colptr[j + 1] as usize]
                            .reverse();
                    }
                    f(&group, &reversed);
                }
            }
        }
    }
}

/// FNV-1a over 64 bits.
pub struct Fnv(pub u64);

impl Default for Fnv {
    fn default() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    pub fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    /// One ordering: the order, the status (0 ok, 1 jumbled) and the permutation, as
    /// little-endian 32-bit integers.
    pub fn ordering(&mut self, n: usize, status: i32, perm: &[i32]) {
        self.write(&(n as u32).to_le_bytes());
        self.write(&status.to_le_bytes());
        for &p in perm {
            self.write(&p.to_le_bytes());
        }
    }
}

/// The statistics of a group: its patterns, the hash of their orderings, and the sums of the
/// garbage collections and of the dense rows.
#[derive(Default)]
pub struct Group {
    pub cases: usize,
    pub hash: Fnv,
    pub ncmpa: u64,
    pub ndense: u64,
}

impl Group {
    /// The line of the group in `tests/amd_fixture.txt`.
    pub fn line(&self, name: &str) -> String {
        format!(
            "{name} {} {:016x} {} {}",
            self.cases, self.hash.0, self.ncmpa, self.ndense
        )
    }
}
