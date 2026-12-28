//! `THIRD_PARTY.md` is the notice of the library this crate builds: its license texts are the
//! files of the submodule `sundials`, byte for byte, and its version is the one of its sources (natively:
//! the tests for wasm32-wasip1 run without access to the files).

#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn the_license_texts_are_the_files_of_the_submodule() {
    let notices = read("THIRD_PARTY.md");
    for path in [
        "crates/csolvers/sundials/LICENSE",
        "crates/csolvers/sundials/NOTICE",
    ] {
        let heading = format!("`{path}`\n\n```text\n");
        let at = notices
            .find(&heading)
            .unwrap_or_else(|| panic!("no section of {path}"));
        let text = &notices[at + heading.len()..];
        let text = &text[..text.find("\n```\n").unwrap()];
        assert_eq!(text, read(path).trim_end_matches('\n'), "{path}");
    }
}

#[test]
fn the_versions_are_the_ones_of_the_sources() {
    let notices = read("THIRD_PARTY.md");
    // `set(PACKAGE_VERSION_MAJOR "7")` and so on in the CMakeLists of SUNDIALS
    let cmake = read("crates/csolvers/sundials/CMakeLists.txt");
    let part = |name: &str| {
        let key = format!("set(PACKAGE_VERSION_{name} \"");
        let line = cmake.lines().find(|l| l.starts_with(&key)).unwrap();
        line[key.len()..line.len() - 2].to_string()
    };
    let sundials = format!("{}.{}.{}", part("MAJOR"), part("MINOR"), part("PATCH"));
    let row = |library: &str, version: &str| {
        let row = format!("| {library} | {version} |");
        assert!(
            notices.lines().any(|line| line.starts_with(&row)),
            "{library} {version}"
        );
    };
    row(
        "SUNDIALS (CVODES, IDA and their vectors, matrices and linear solvers)",
        &sundials,
    );
}
