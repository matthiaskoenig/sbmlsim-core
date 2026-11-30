//! The benchmark of the PNG of a figure: the time of each stage of its PNG at a dpi.
//!
//! `cargo run --release --features png --example png_timing -- SPEC.json [--dpi 300] [--runs 5] [--out OUT.png]`
//!
//! Prints the median over the runs of the time of the SVG of the figure, of parsing it into the
//! tree of usvg (the text shaped into paths), of rendering the tree into the pixmap and of
//! encoding the pixmap, with the size of the image and of the PNG. A file `*.svg` is an SVG of
//! the renderer, rasterized as it is.

use std::time::{Duration, Instant};

fn median(mut v: Vec<Duration>) -> f64 {
    v.sort();
    v[v.len() / 2].as_secs_f64() * 1000.0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let Some(path) = args.first().filter(|a| !a.starts_with("--")) else {
        eprintln!("usage: png_timing SPEC.json [--dpi 300] [--runs 5] [--out OUT.png]");
        std::process::exit(2);
    };
    let dpi: f64 = value("--dpi").map_or(300.0, |d| d.parse().expect("a dpi"));
    let runs: usize = value("--runs").map_or(5, |n| n.parse().expect("a number of runs"));
    let text = std::fs::read_to_string(path).expect("read the spec");
    let figure = (!path.ends_with(".svg")).then(|| {
        sbmlsim_plot::parse(&text).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1)
        })
    });
    let (mut svg_t, mut parse, mut render, mut encode, mut total) =
        (vec![], vec![], vec![], vec![], vec![]);
    let mut png = Vec::new();
    for _ in 0..runs {
        let start = Instant::now();
        let svg = match &figure {
            Some(f) => sbmlsim_plot::render_svg(f),
            None => text.clone(),
        };
        svg_t.push(start.elapsed());
        let (bytes, t) = sbmlsim_plot::png_stages(&svg, dpi).expect("the png");
        total.push(start.elapsed());
        parse.push(t.parse);
        render.push(t.render);
        encode.push(t.encode);
        png = bytes;
    }
    let size = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    println!(
        "{path}: {} x {} px at dpi {dpi}, {} bytes; median of {runs} runs in ms: svg {:.1}, \
         parse {:.1}, render {:.1}, encode {:.1}, total {:.1}",
        size(16),
        size(20),
        png.len(),
        median(svg_t),
        median(parse),
        median(render),
        median(encode),
        median(total)
    );
    if let Some(out) = value("--out") {
        std::fs::write(out, &png).expect("write the png");
    }
}
