//! TEMPORARY: the port of AMD against the C amd_order on the Jacobian patterns of real models
//! (the files listed in AMD_MODELS), on the whole pattern of the solver and on every diagonal
//! block Symbolic::analyze orders.

use sbmlsim_csolvers::ffi::amd_order;
use sbmlsim_sparse_lu::{Amd, Ordering, Symbolic};

fn c_order(n: usize, colptr: &[i32], rowind: &[i32]) -> (i32, Vec<i32>) {
    let mut perm = vec![-7i32; n];
    let status = unsafe {
        amd_order(
            n as i32,
            colptr.as_ptr(),
            rowind.as_ptr(),
            perm.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (status, perm)
}

struct Dual {
    amd: Amd,
    blocks: usize,
    largest: usize,
}

impl Ordering for Dual {
    fn order(&mut self, n: usize, colptr: &[i32], rowind: &[i32], perm: &mut [i32]) -> bool {
        let (status, cperm) = c_order(n, colptr, rowind);
        let ok = self.amd.order(n, colptr, rowind, perm);
        assert_eq!(ok, status == 0 || status == 1);
        assert_eq!(&perm[..n], &cperm[..], "block of {n}");
        self.blocks += 1;
        self.largest = self.largest.max(n);
        ok
    }
}

#[test]
#[ignore = "temporary evidence"]
fn models() {
    let list = std::fs::read_to_string(std::env::var("AMD_MODELS").unwrap()).unwrap();
    let mut amd = Amd::new();
    let mut dual = Dual {
        amd: Amd::new(),
        blocks: 0,
        largest: 0,
    };
    let (mut models, mut full, mut largest, mut entries) = (0usize, 0usize, 0usize, 0usize);
    let mut sizes = Vec::new();
    for path in list.lines().filter(|l| !l.is_empty()) {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let built = std::panic::catch_unwind(|| {
            let doc = sbmlsim_sbml::read(&text).ok()?;
            let model = sbmlsim_ir::build(&doc).ok()?;
            Some(sbmlsim_ir::derive::pattern(&model))
        });
        let Ok(Some(pattern)) = built else {
            continue;
        };
        let n = pattern.n as usize;
        models += 1;
        if n < 3 || pattern.col_ptr.len() != n + 1 {
            continue;
        }
        // the pattern of the solver, the diagonal added, rows sorted
        let mut colptr = vec![0i32];
        let mut rowind = Vec::new();
        for j in 0..n {
            let start = rowind.len();
            let rows =
                &pattern.row_idx[pattern.col_ptr[j] as usize..pattern.col_ptr[j + 1] as usize];
            if !rows.contains(&(j as u32)) {
                rowind.push(j as i32);
            }
            rowind.extend(rows.iter().map(|&r| r as i32));
            rowind[start..].sort_unstable();
            colptr.push(rowind.len() as i32);
        }
        let (status, cperm) = c_order(n, &colptr, &rowind);
        let mut perm = vec![-9; n];
        let info = amd.order_info(n, &colptr, &rowind, &mut perm);
        assert!(status == 0, "{path}");
        assert_eq!(perm, cperm, "{path}");
        let _ = info;
        full += 1;
        largest = largest.max(n);
        entries += rowind.len();
        sizes.push(n);
        Symbolic::analyze(n, &colptr, &rowind, &mut dual).unwrap();
    }
    sizes.sort_unstable();
    let above = |m: usize| sizes.iter().filter(|&&s| s > m).count();
    eprintln!(
        "models read {models}, patterns compared {full} (n >= 3, entries {entries}), largest n {largest}, n > 20: {}, n > 100: {}, n > 500: {}; diagonal blocks of more than two rows compared {} (largest {})",
        above(20),
        above(100),
        above(500),
        dual.blocks,
        dual.largest
    );
}

fn solver_pattern(path: &str) -> (usize, Vec<i32>, Vec<i32>) {
    let text = std::fs::read_to_string(path).unwrap();
    let doc = sbmlsim_sbml::read(&text).unwrap();
    let model = sbmlsim_ir::build(&doc).unwrap();
    let pattern = sbmlsim_ir::derive::pattern(&model);
    let n = pattern.n as usize;
    let mut colptr = vec![0i32];
    let mut rowind = Vec::new();
    for j in 0..n {
        let rows = &pattern.row_idx[pattern.col_ptr[j] as usize..pattern.col_ptr[j + 1] as usize];
        if !rows.contains(&(j as u32)) {
            rowind.push(j as i32);
        }
        rowind.extend(rows.iter().map(|&r| r as i32));
        colptr.push(rowind.len() as i32);
    }
    (n, colptr, rowind)
}

fn time(label: &str, n: usize, colptr: &[i32], rowind: &[i32]) {
    use std::time::Instant;
    let reps = 200;
    let mut measure = |ordering: &mut dyn Ordering| {
        let mut times = Vec::new();
        for _ in 0..reps {
            let t = Instant::now();
            let s = Symbolic::analyze(n, colptr, rowind, ordering).unwrap();
            times.push(t.elapsed().as_secs_f64() * 1e6);
            std::hint::black_box(s);
        }
        times.sort_by(f64::total_cmp);
        (times[0], times[reps / 2])
    };
    let mut c_amd = sbmlsim_csolvers::sparse::Amd;
    let mut r_amd = Amd::new();
    let mut natural = sbmlsim_sparse_lu::Natural;
    // interleave: C, Rust, C, Rust
    let c1 = measure(&mut c_amd);
    let r1 = measure(&mut r_amd);
    let c2 = measure(&mut c_amd);
    let r2 = measure(&mut r_amd);
    let nat = measure(&mut natural);
    // the ordering alone on the whole pattern
    let mut perm = vec![0i32; n];
    let mut sorted_rowind = rowind.to_vec();
    for j in 0..n {
        sorted_rowind[colptr[j] as usize..colptr[j + 1] as usize].sort_unstable();
    }
    let mut alone = |ordering: &mut dyn Ordering| {
        let mut times = Vec::new();
        for _ in 0..reps {
            let t = Instant::now();
            assert!(ordering.order(n, colptr, &sorted_rowind, &mut perm));
            times.push(t.elapsed().as_secs_f64() * 1e6);
        }
        times.sort_by(f64::total_cmp);
        (times[0], times[reps / 2])
    };
    let ca = alone(&mut c_amd);
    let ra = alone(&mut r_amd);
    eprintln!(
        "{label}: n {n}, entries {}: analyze min/median us: C {:.1}/{:.1} {:.1}/{:.1}, Rust {:.1}/{:.1} {:.1}/{:.1}, Natural {:.1}/{:.1}; amd_order alone on the whole pattern: C {:.1}/{:.1}, Rust {:.1}/{:.1}",
        colptr[n], c1.0, c1.1, c2.0, c2.1, r1.0, r1.1, r2.0, r2.1, nat.0, nat.1, ca.0, ca.1, ra.0, ra.1
    );
}

#[test]
#[ignore = "temporary timing"]
fn timing() {
    for path in std::env::var("AMD_TIMING").unwrap().split(',') {
        let (n, colptr, rowind) = solver_pattern(path);
        time(path.rsplit('/').next().unwrap(), n, &colptr, &rowind);
    }
    // random unsymmetric patterns with the diagonal, about 4 and 10 entries per column
    for (n, per) in [(900usize, 4usize), (900, 10), (3000, 10)] {
        let mut state = 12345u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut colptr = vec![0i32];
        let mut rowind = Vec::new();
        for j in 0..n {
            let mut rows = vec![j as i32];
            for _ in 0..per - 1 {
                rows.push((next() % n as u64) as i32);
            }
            rows.sort_unstable();
            rows.dedup();
            rowind.extend(rows);
            colptr.push(rowind.len() as i32);
        }
        time(&format!("random n={n} per={per}"), n, &colptr, &rowind);
    }
}
