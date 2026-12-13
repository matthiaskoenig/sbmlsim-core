//! TEMPORARY: the port of AMD in sbmlsim-sparse-lu against the C amd_order, on the family of
//! patterns of sbmlsim-sparse-lu; writes the fixture with AMD_FIXTURE_OUT.

#[path = "../../sparse-lu/tests/support/amd_patterns.rs"]
mod patterns;

use std::collections::BTreeMap;

use patterns::{Group, Pattern};
use sbmlsim_csolvers::ffi::amd_order;
use sbmlsim_sparse_lu::{Amd, AmdStatus};

fn c_order(p: &Pattern) -> (i32, Vec<i32>, f64, f64) {
    let mut perm = vec![-7i32; p.n];
    let mut info = [0.0f64; 20];
    let status = unsafe {
        amd_order(
            p.n as i32,
            p.colptr.as_ptr(),
            p.rowind.as_ptr(),
            perm.as_mut_ptr(),
            std::ptr::null_mut(),
            info.as_mut_ptr(),
        )
    };
    (status, perm, info[6], info[8])
}

#[test]
fn port_equals_c() {
    let mut amd = Amd::new();
    let mut groups: Vec<(String, Group)> = Vec::new();
    let mut cases = 0usize;
    let mut by_size: BTreeMap<&str, usize> = BTreeMap::new();
    let (mut max_n, mut max_nnz, mut entries) = (0usize, 0usize, 0usize);
    let (mut with_gc, mut with_dense, mut jumbled) = (0usize, 0usize, 0usize);
    let mut full = Vec::new();
    let mut at: BTreeMap<String, usize> = BTreeMap::new();
    patterns::for_each(|name, p| {
        let (status, perm, ndense, ncmpa) = c_order(p);
        assert!(status == 0 || status == 1, "{name}: C status {status}");
        let mut rperm = vec![-9i32; p.n];
        let info = amd.order_info(p.n, &p.colptr, &p.rowind, &mut rperm);
        let rstatus = match info.status {
            AmdStatus::Ok => 0,
            AmdStatus::OkButJumbled => 1,
            s => panic!("{name}: Rust status {s:?}"),
        };
        assert_eq!(rstatus, status, "{name}: status");
        assert_eq!(rperm, perm, "{name} n={}: permutation", p.n);
        assert_eq!(info.ndense as f64, ndense, "{name}: ndense");
        assert_eq!(info.ncmpa as f64, ncmpa, "{name}: ncmpa");
        if groups.last().map(|(g, _)| g.as_str()) != Some(name) {
            groups.push((name.to_string(), Group::default()));
        }
        let g = &mut groups.last_mut().unwrap().1;
        g.cases += 1;
        g.hash.ordering(p.n, status, &perm);
        g.ncmpa += ncmpa as u64;
        g.ndense += ndense as u64;
        cases += 1;
        let nnz = p.colptr[p.n] as usize;
        entries += nnz;
        max_n = max_n.max(p.n);
        max_nnz = max_nnz.max(nnz);
        with_gc += (ncmpa > 0.0) as usize;
        with_dense += (ndense > 0.0) as usize;
        jumbled += (status == 1) as usize;
        let bucket = match p.n {
            0..=20 => "1-20",
            21..=100 => "21-100",
            101..=500 => "101-500",
            501..=1000 => "501-1000",
            _ => "1001-3000+",
        };
        *by_size.entry(bucket).or_default() += 1;
        let k = at.entry(name.to_string()).or_default();
        let index = *k;
        *k += 1;
        if [
            ("grid/5-point/side=4", 0),
            ("grid/9-point/side=5", 1),
            ("arrow/n=6", 0),
            ("jumbled/n=7", 0),
            ("dense/threshold/n=17", 7),
            ("hubs/n=50", 0),
            ("exhaustive/n=4/offdiagonal", 2000),
            ("grid/5-point/side=12", 0),
        ]
        .contains(&(name, index))
        {
            full.push(format!("    (\"{name}\", {index}, &{perm:?}),"));
        }
    });
    eprintln!(
        "cases {cases} groups {} entries {entries} max_n {max_n} max_nnz {max_nnz} with_gc {with_gc} with_dense {with_dense} jumbled {jumbled}",
        groups.len()
    );
    eprintln!("by size {by_size:?}");
    let mut total_gc = 0;
    for (_, g) in &groups {
        total_gc += g.ncmpa;
    }
    eprintln!("total garbage collections {total_gc}");
    if let Ok(path) = std::env::var("AMD_FIXTURE_OUT") {
        let mut text = String::new();
        for (name, g) in &groups {
            text.push_str(&g.line(name));
            text.push('\n');
        }
        std::fs::write(path, text).unwrap();
    }
    if let Ok(path) = std::env::var("AMD_FULL_OUT") {
        std::fs::write(path, full.join("\n")).unwrap();
    }
}
