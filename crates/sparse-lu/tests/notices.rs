//! The notice of AMD, of which `src/amd.rs` is a port: `LICENSE-AMD` is the license of AMD
//! (`AMD/Doc/License.txt` of SuiteSparse v7.14.1), `THIRD_PARTY.md` has its text, and the port
//! carries the copyright notice at its head (natively: the tests for wasm32-wasip1 run without
//! access to the files).
#![cfg(not(target_family = "wasm"))]

use std::path::PathBuf;

fn read(path: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn the_license_of_amd_is_in_the_notices() {
    let notices = read("THIRD_PARTY.md");
    let path = "crates/sparse-lu/LICENSE-AMD";
    let heading = format!("`{path}`\n\n```text\n");
    let at = notices
        .find(&heading)
        .unwrap_or_else(|| panic!("no section of {path}"));
    let text = &notices[at + heading.len()..];
    let text = &text[..text.find("\n```\n").unwrap()];
    assert_eq!(text, read(path).trim_end_matches('\n'));
    assert!(notices.contains("| AMD (SuiteSparse) | 3.3.4 |"));
}

#[test]
fn the_port_carries_the_notice_of_amd() {
    let port = read("crates/sparse-lu/src/amd.rs");
    let head = &port[..port.find("//!").unwrap()];
    for line in [
        "AMD 3.3.4 of SuiteSparse",
        "AMD, Copyright (c) 1996-2022, Timothy A. Davis, Patrick R. Amestoy, and Iain S. Duff.",
        "SPDX-License-Identifier: BSD-3-Clause",
        "Redistributions in binary form must reproduce the above copyright notice",
        "THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS \"AS IS\"",
    ] {
        assert!(head.contains(line), "{line}");
    }
    let manifest = read("crates/sparse-lu/Cargo.toml");
    assert!(manifest.contains("license = \"MIT AND BSD-3-Clause\""));
}
