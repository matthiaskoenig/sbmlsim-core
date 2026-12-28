//! The notices of the code of others which the crate carries: `exp`, `log` and `pow` of ARM
//! optimized-routines (`src/arm`) and the functions of libm written as C (`src/libm_c.rs`), the
//! code of fdlibm. Their texts are files of the crate, so the crate of crates.io has them, and
//! `THIRD_PARTY.md` has the same texts (natively: the tests for wasm run without access to the
//! files).
#![cfg(not(target_family = "wasm"))]

use std::path::PathBuf;

fn read(path: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn the_license_texts_are_in_the_notices() {
    let notices = read("THIRD_PARTY.md");
    for (heading, path) in [
        (
            "### ARM optimized-routines: `LICENSE` (its MIT License part) at commit ",
            "crates/mathlib/LICENSE-optimized-routines",
        ),
        (
            "### fdlibm (Sun Microsystems): the notice of the sources of libm ",
            "crates/mathlib/LICENSE-fdlibm",
        ),
        (
            "### libm: `LICENSE.txt` (its MIT License part) of the crate libm ",
            "crates/mathlib/LICENSE-libm",
        ),
    ] {
        let at = notices
            .find(heading)
            .unwrap_or_else(|| panic!("no section {heading}"));
        let open = "\n\n```text\n";
        let text = &notices[at..];
        let text = &text[text.find(open).unwrap() + open.len()..];
        let text = &text[..text.find("\n```\n").unwrap()];
        assert_eq!(text, read(path).trim_end_matches('\n'), "{path}");
    }
}

#[test]
fn the_manifest_packages_the_license_texts() {
    let manifest = read("crates/mathlib/Cargo.toml");
    assert!(manifest.contains("\"/LICENSE-*\""));
}
