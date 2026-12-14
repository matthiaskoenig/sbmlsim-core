//! Draws the figure of every input of `tests/inputs` as SVG and PNG, to look at:
//! `cargo run -p sbmlsim-fitplots --example shots -- <directory> [<prefix>]`, only the inputs
//! whose name starts with `<prefix>` with one.

use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .expect("the directory of the figures"),
    );
    let prefix = std::env::args().nth(2).unwrap_or_default();
    fs::create_dir_all(&out).expect("the directory is created");
    let inputs = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/inputs");
    let mut paths: Vec<_> = fs::read_dir(&inputs)
        .expect("tests/inputs")
        .map(|e| e.expect("an entry").path())
        .collect();
    paths.sort();
    for path in paths {
        let stem = path.file_stem().unwrap().to_str().unwrap().to_owned();
        if !stem.starts_with(&prefix) {
            continue;
        }
        let plot = stem.split_once("__").expect("<plot>__<case>").0;
        let input = fs::read_to_string(&path).expect("an input");
        let spec = sbmlsim_fitplots::build(plot, &input).unwrap_or_else(|e| panic!("{stem}: {e}"));
        let figure = sbmlsim_plot::parse(&spec).expect("a figure");
        fs::write(
            out.join(format!("{stem}.svg")),
            sbmlsim_plot::render_svg(&figure),
        )
        .unwrap();
        let png = sbmlsim_plot::render_png(&figure, 144.0).expect("a PNG");
        fs::write(out.join(format!("{stem}.png")), png).unwrap();
        println!("{stem}");
    }
}
