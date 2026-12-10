//! The golden specs of every builder: every input of `tests/inputs` (`<plot>__<case>.json`)
//! gives the spec of `tests/golden` byte for byte, twice the same, and the spec renders to SVG.
//!
//! `FITPLOTS_BLESS=1 cargo test -p sbmlsim-fitplots --test golden` writes the golden specs
//! anew; the diff of a change is then reviewed like code. The same files are the fixtures of the
//! tests of python (`python/tests/test_fitplots.py`) and of JavaScript (`js/test/fitplots.test.mjs`),
//! which check that both give these specs.

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

/// The cases of `tests/inputs`: the plot, the case and the input text, sorted.
fn cases() -> Vec<(String, String, String)> {
    let mut cases: Vec<_> = fs::read_dir(root().join("inputs"))
        .expect("tests/inputs")
        .map(|e| e.expect("an entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|p| {
            let stem = p.file_stem().unwrap().to_str().unwrap().to_owned();
            let (plot, case) = stem.split_once("__").expect("<plot>__<case>.json");
            (
                plot.to_owned(),
                case.to_owned(),
                fs::read_to_string(&p).expect("an input"),
            )
        })
        .collect();
    cases.sort();
    cases
}

/// The spec as the golden file holds it: the JSON of the spec, indented by two spaces.
fn golden_text(spec: &str) -> String {
    let value: serde_json::Value = serde_json::from_str(spec).expect("a spec is JSON");
    let mut text = serde_json::to_string_pretty(&value).expect("JSON");
    text.push('\n');
    text
}

#[test]
fn every_plot_has_cases() {
    let cases = cases();
    for plot in sbmlsim_fitplots::PLOTS {
        assert!(
            cases.iter().any(|(p, _, _)| p == plot),
            "no input of {plot} in tests/inputs"
        );
    }
    for (plot, case, _) in &cases {
        assert!(
            sbmlsim_fitplots::PLOTS.contains(&plot.as_str()),
            "the input {plot}__{case} is of no plot"
        );
    }
}

#[test]
fn specs_are_golden_deterministic_and_render() {
    let bless = std::env::var_os("FITPLOTS_BLESS").is_some();
    let mut failures = Vec::new();
    for (plot, case, input) in cases() {
        let name = format!("{plot}__{case}");
        let spec = sbmlsim_fitplots::build(&plot, &input).unwrap_or_else(|e| panic!("{name}: {e}"));
        let again = sbmlsim_fitplots::build(&plot, &input).expect("the same input");
        assert_eq!(spec, again, "{name}: the spec differs between two builds");
        let figure = sbmlsim_plot::parse(&spec).unwrap_or_else(|e| panic!("{name}: {e}"));
        let svg = sbmlsim_plot::render_svg(&figure);
        assert!(svg.starts_with("<svg"), "{name}: no SVG");
        assert!(!svg.contains("NaN"), "{name}: the SVG has a NaN");
        let text = golden_text(&spec);
        let path = root().join("golden").join(format!("{name}.json"));
        if bless {
            fs::write(&path, &text).expect("the golden spec is written");
        } else {
            match fs::read_to_string(&path) {
                Ok(golden) if golden == text => {}
                Ok(_) => failures.push(format!("{name}: differs from {}", path.display())),
                Err(_) => failures.push(format!("{name}: no golden spec {}", path.display())),
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{}\n(FITPLOTS_BLESS=1 writes them anew)",
        failures.join("\n")
    );
}

#[test]
fn every_golden_spec_has_an_input() {
    let inputs: Vec<String> = cases()
        .into_iter()
        .map(|(p, c, _)| format!("{p}__{c}.json"))
        .collect();
    for entry in fs::read_dir(root().join("golden")).expect("tests/golden") {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(
            inputs.contains(&name),
            "the golden spec {name} has no input"
        );
    }
}

/// The figures of the page `docs/fitplots.md` are the SVG of the case `boehm` of every plot,
/// so the page shows what the builders draw.
#[test]
fn the_figures_of_the_docs_are_those_of_the_builders() {
    let bless = std::env::var_os("FITPLOTS_BLESS").is_some();
    let images = root().join("../../../docs/images/fitplots");
    let mut failures = Vec::new();
    for plot in sbmlsim_fitplots::PLOTS {
        let input = fs::read_to_string(root().join("inputs").join(format!("{plot}__boehm.json")))
            .unwrap_or_else(|e| panic!("{plot}__boehm.json: {e}"));
        let figure = sbmlsim_fitplots::figure(plot, &input).expect("a figure");
        let svg = sbmlsim_plot::render_svg(&figure);
        let path = images.join(format!("{plot}.svg"));
        if bless {
            fs::create_dir_all(&images).expect("docs/images/fitplots");
            fs::write(&path, &svg).expect("the figure is written");
        } else if fs::read_to_string(&path).ok().as_deref() != Some(svg.as_str()) {
            failures.push(format!("{} differs", path.display()));
        }
    }
    assert!(
        failures.is_empty(),
        "{}\n(FITPLOTS_BLESS=1 writes them anew)",
        failures.join("\n")
    );
}
