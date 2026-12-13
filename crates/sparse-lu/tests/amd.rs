//! The port of AMD against the permutations of the C of AMD 3.3.4 (SuiteSparse v7.14.1): the
//! hashes of every group of the family of patterns of `support/amd_patterns.rs` which the C
//! computed (`amd_fixture.txt`: the group, its patterns, the FNV-1a hash of their orderings,
//! the sums of the garbage collections and of the dense rows), the complete permutations of a
//! few patterns, and the checks of the input of `amd_order`.

mod support;

use std::collections::BTreeMap;

use sbmlsim_sparse_lu::{Amd, AmdStatus, Ordering};
use support::amd_patterns::{self, Group, Pattern};

/// The orderings of the C, one line per group.
const FIXTURE: &str = include_str!("amd_fixture.txt");

fn status_code(status: AmdStatus) -> i32 {
    match status {
        AmdStatus::Ok => 0,
        AmdStatus::OkButJumbled => 1,
        other => panic!("the ordering failed: {other:?}"),
    }
}

#[test]
fn every_group_has_the_permutations_of_the_c() {
    let mut amd = Amd::new();
    let mut groups: Vec<(String, Group)> = Vec::new();
    let mut perm = Vec::new();
    amd_patterns::for_each(|name, p| {
        perm.clear();
        perm.resize(p.n, -1);
        let info = amd.order_info(p.n, &p.colptr, &p.rowind, &mut perm);
        if groups.last().map(|(g, _)| g.as_str()) != Some(name) {
            groups.push((name.to_string(), Group::default()));
        }
        let group = &mut groups.last_mut().unwrap().1;
        group.cases += 1;
        group.hash.ordering(p.n, status_code(info.status), &perm);
        group.ncmpa += info.ncmpa as u64;
        group.ndense += info.ndense as u64;
    });

    let expected: Vec<&str> = FIXTURE.lines().filter(|l| !l.is_empty()).collect();
    let mismatches: Vec<String> = groups
        .iter()
        .zip(&expected)
        .filter_map(|((name, group), &line)| {
            let got = group.line(name);
            (got != line).then(|| format!("expected {line}\n     got {got}"))
        })
        .collect();
    assert!(
        mismatches.is_empty(),
        "{} of {} groups differ from the C:\n{}",
        mismatches.len(),
        groups.len(),
        mismatches.join("\n")
    );
    assert_eq!(groups.len(), expected.len(), "the number of groups");

    // the family exercises what it is meant to: garbage collections, dense rows, jumbled input
    let (mut cases, mut ncmpa, mut ndense) = (0, 0, 0);
    for (_, group) in &groups {
        cases += group.cases;
        ncmpa += group.ncmpa;
        ndense += group.ndense;
    }
    assert_eq!(cases, 12_458);
    assert!(ncmpa > 1000 && ndense > 1000, "{ncmpa} {ndense}");
}

/// The complete permutations of the C of a few patterns: the group, the position of the pattern
/// in it, the permutation.
const COMPLETE: &[(&str, usize, &[i32])] = &[
    (
        "dense/threshold/n=17",
        7,
        &[10, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 15, 16],
    ),
    (
        "grid/5-point/side=4",
        0,
        &[0, 4, 1, 3, 7, 15, 12, 13, 9, 14, 10, 2, 5, 8, 11, 6],
    ),
    (
        "grid/5-point/side=12",
        0,
        &[
            72, 73, 62, 50, 61, 39, 48, 36, 37, 26, 0, 12, 1, 13, 4, 3, 15, 2, 14, 24, 25, 6, 18,
            29, 28, 17, 16, 5, 27, 38, 49, 60, 68, 81, 80, 42, 55, 54, 31, 44, 57, 70, 59, 47, 46,
            33, 8, 11, 23, 10, 22, 9, 20, 21, 35, 34, 58, 45, 32, 43, 56, 69, 67, 52, 65, 64, 78,
            91, 90, 77, 125, 114, 104, 138, 140, 127, 139, 128, 117, 143, 142, 131, 130, 83, 107,
            94, 95, 106, 119, 118, 141, 129, 105, 116, 115, 126, 75, 88, 101, 86, 99, 112, 136,
            135, 123, 110, 96, 132, 133, 120, 121, 108, 97, 109, 134, 122, 111, 98, 100, 87, 124,
            137, 113, 76, 89, 102, 103, 7, 19, 30, 40, 41, 51, 63, 66, 71, 74, 79, 82, 84, 85, 92,
            93, 53,
        ],
    ),
    (
        "grid/9-point/side=5",
        1,
        &[
            7, 20, 14, 23, 9, 12, 24, 17, 10, 11, 18, 16, 15, 4, 19, 13, 3, 0, 1, 2, 5, 6, 8, 22,
            21,
        ],
    ),
    ("arrow/n=6", 0, &[5, 4, 3, 2, 1, 0]),
    (
        "hubs/n=50",
        0,
        &[
            2, 17, 7, 41, 28, 14, 33, 4, 34, 32, 46, 47, 19, 29, 13, 9, 27, 15, 20, 43, 35, 21, 16,
            5, 25, 12, 10, 45, 37, 23, 0, 49, 11, 24, 39, 44, 26, 1, 3, 6, 8, 18, 22, 30, 31, 36,
            38, 40, 42, 48,
        ],
    ),
    ("exhaustive/n=4/offdiagonal", 2000, &[1, 0, 2, 3]),
    ("jumbled/n=7", 0, &[2, 6, 0, 5, 1, 3, 4]),
];

/// The complete permutations of the C of a few patterns of the family, by their group and
/// their position in it.
#[test]
fn complete_permutations_of_the_c() {
    let wanted: BTreeMap<(&str, usize), &[i32]> =
        COMPLETE.iter().map(|&(g, k, p)| ((g, k), p)).collect();
    let mut amd = Amd::new();
    let mut at: BTreeMap<String, usize> = BTreeMap::new();
    let mut checked = 0;
    amd_patterns::for_each(|name, p: &Pattern| {
        let k = at.entry(name.to_string()).or_default();
        let index = *k;
        *k += 1;
        if let Some(&expected) = wanted.get(&(name, index)) {
            let mut perm = vec![-1; p.n];
            assert!(amd.order(p.n, &p.colptr, &p.rowind, &mut perm));
            assert_eq!(perm, expected, "{name} #{index}");
            checked += 1;
        }
    });
    assert_eq!(checked, COMPLETE.len());
}

/// The checks of the input of `amd_order`.
#[test]
fn invalid_input() {
    let mut amd = Amd::new();
    let mut perm = [0i32; 3];
    let status = |amd: &mut Amd, n, colptr: &[i32], rowind: &[i32], perm: &mut [i32]| {
        amd.order_info(n, colptr, rowind, perm).status
    };
    // nothing to order
    assert_eq!(status(&mut amd, 0, &[], &[], &mut []), AmdStatus::Ok);
    // too short
    assert_eq!(
        status(&mut amd, 3, &[0, 1, 2], &[0, 1], &mut perm),
        AmdStatus::Invalid
    );
    assert_eq!(
        status(&mut amd, 3, &[0, 1, 2, 3], &[0, 1], &mut perm),
        AmdStatus::Invalid
    );
    assert_eq!(
        status(&mut amd, 3, &[0, 1, 2, 3], &[0, 1, 2], &mut perm[..2]),
        AmdStatus::Invalid
    );
    // a first pointer other than 0, descending pointers, a row out of range
    assert_eq!(
        status(&mut amd, 3, &[1, 1, 2, 3], &[0, 1, 2], &mut perm),
        AmdStatus::Invalid
    );
    assert_eq!(
        status(&mut amd, 3, &[0, 2, 1, 3], &[0, 1, 2], &mut perm),
        AmdStatus::Invalid
    );
    assert_eq!(
        status(&mut amd, 3, &[0, 9, 2, 3], &[0, 1, 2], &mut perm),
        AmdStatus::Invalid
    );
    assert_eq!(
        status(&mut amd, 3, &[0, 1, 2, 3], &[0, 3, 2], &mut perm),
        AmdStatus::Invalid
    );
    assert_eq!(
        status(&mut amd, 3, &[0, 1, 2, 3], &[0, -1, 2], &mut perm),
        AmdStatus::Invalid
    );
    assert_eq!(
        status(&mut amd, 3, &[0, 1, 2, -1], &[0, 1, 2], &mut perm),
        AmdStatus::Invalid
    );
    // unsorted and duplicate rows: ordered, and reported
    assert_eq!(
        status(&mut amd, 3, &[0, 2, 3, 4], &[1, 0, 1, 2], &mut perm),
        AmdStatus::OkButJumbled
    );
    assert_eq!(
        status(&mut amd, 3, &[0, 2, 3, 4], &[0, 0, 1, 2], &mut perm),
        AmdStatus::OkButJumbled
    );
    assert_eq!(
        status(&mut amd, 3, &[0, 2, 3, 4], &[0, 1, 1, 2], &mut perm),
        AmdStatus::Ok
    );
    // nz beyond `Int_MAX / sizeof (Int)`
    assert_eq!(
        status(&mut amd, 1, &[0, i32::MAX / 4], &[], &mut perm),
        AmdStatus::OutOfMemory
    );
}
