//! The PNG of a figure: the SVG of the renderer, rasterized with resvg.
//!
//! The font database holds the bundled Inter (Regular and Bold, version 4.001, the font the
//! layout measures text with) and, since 0.31.1, subsets of Noto Sans Mono Regular and Bold
//! (the monospace text of a text element, `monospace`) and of Noto Sans Math (the arrows and the mathematical
//! operators Inter has not, such as the dot operator U+22C5 of a unit, which a text of Inter
//! takes from it as its fallback, after Inter), and nothing else, so the image does not depend
//! on the fonts of the machine; every generic family but `monospace` resolves to Inter.
//!
//! Since 0.50.0 the image is drawn in bands and encoded in pieces on the threads of the machine
//! (`raster`, `encode`), both of a fixed number of rows, so the PNG does not depend on the
//! number of threads: a figure of 10500 x 4500 pixels (300 dpi) took about 1.3 s on one thread
//! and takes about a tenth of it on twenty (`cargo run --release --features png --example
//! png_timing -- SPEC.json`, the time of each stage).

use crate::error::RenderError;
use crate::interact::FigurePlan;
use crate::spec::Figure;
use resvg::{tiny_skia, usvg};

mod encode;
mod raster;
use std::sync::OnceLock;

const REGULAR: &[u8] = include_bytes!("../fonts/Inter-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../fonts/Inter-Bold.ttf");
const MONO: &[u8] = include_bytes!("../fonts/NotoSansMono-Regular.ttf");
const MONO_BOLD: &[u8] = include_bytes!("../fonts/NotoSansMono-Bold.ttf");
const MATH: &[u8] = include_bytes!("../fonts/NotoSansMath-Regular.ttf");

/// The largest number of pixels of an image, 64 Mpx (`64 * 1024 * 1024`), whose pixmap of four
/// bytes per pixel is 256 MiB, so neither a dpi nor a figure grown by its legends can ask for
/// gigabytes. The size is the drawn size of the figure times `dpi / 72` on each side.
pub const MAX_PIXELS: f64 = 64.0 * 1024.0 * 1024.0;

/// The database of the bundled fonts.
fn database() -> usvg::fontdb::Database {
    let mut db = usvg::fontdb::Database::new();
    db.load_font_data(REGULAR.to_vec());
    db.load_font_data(BOLD.to_vec());
    // the fallback of a character Inter has not is the first face which has it, in this
    // order: the operators of Noto Sans Math before Noto Sans Mono
    db.load_font_data(MATH.to_vec());
    db.load_font_data(MONO.to_vec());
    db.load_font_data(MONO_BOLD.to_vec());
    let family = "Inter";
    db.set_sans_serif_family(family);
    db.set_serif_family(family);
    db.set_cursive_family(family);
    db.set_fantasy_family(family);
    db.set_monospace_family("Noto Sans Mono");
    db
}

/// The resolver of the fonts of usvg over the bundled fonts, built once.
fn fonts() -> &'static usvg::FontdbResolver {
    static FONTS: OnceLock<usvg::FontdbResolver> = OnceLock::new();
    FONTS.get_or_init(|| usvg::FontdbResolver::new(database))
}

fn error(message: impl Into<String>) -> RenderError {
    RenderError {
        message: message.into(),
    }
}

/// The variable of the environment which bounds the threads of a PNG when the caller gives
/// none, e.g. for a host which draws the figures of a pool of processes (since 0.50.0).
pub const PNG_THREADS_VARIABLE: &str = "SBMLSIM_CORE_PNG_THREADS";

/// The threads a PNG is drawn and encoded on: `threads` when it is positive, else the positive
/// number of [`PNG_THREADS_VARIABLE`], else every CPU the process may use. Which the tests of
/// the crate read (`png_thread_count`); no part of the API of the crate.
#[doc(hidden)]
pub fn png_thread_count(threads: usize) -> usize {
    resolve_threads(
        threads,
        std::env::var(PNG_THREADS_VARIABLE).ok().as_deref(),
        std::thread::available_parallelism().map_or(1, |n| n.get()),
    )
}

/// [`png_thread_count`] of the value of the variable and the CPUs of the process: the given
/// threads, else a positive number of the variable, else the CPUs; a variable which is no
/// positive number is no bound.
fn resolve_threads(threads: usize, variable: Option<&str>, cpus: usize) -> usize {
    if threads > 0 {
        return threads;
    }
    variable
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(cpus)
}

/// The time of each stage of the PNG of a figure, which the benchmark of the PNG reads; no part
/// of the API of the crate.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PngTimings {
    /// Parsing the SVG into the tree of usvg, its text shaped into paths.
    pub parse: std::time::Duration,
    /// Drawing the tree into the pixels.
    pub render: std::time::Duration,
    /// Encoding the pixels as a PNG.
    pub encode: std::time::Duration,
}

/// The options of usvg: Inter as the default family.
fn options() -> usvg::Options {
    usvg::Options {
        font_family: "Inter".to_string(),
        ..usvg::Options::default()
    }
}

/// The resolvers of usvg: the bundled fonts, and the PNG of a data URI as the only image.
fn resolvers() -> usvg::Resolvers<'static> {
    usvg::Resolvers {
        // the images of image elements (since 0.34.0): a PNG of a data URI, nothing else, and
        // never a file
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|mime, data, _, _| {
                (mime == "image/png").then(|| usvg::ImageKind::PNG(data))
            }),
            resolve_string: Box::new(|_, _, _| None),
        },
        font: fonts(),
    }
}

/// The size in pixels of the image of a tree at `dpi`, refused when empty or above
/// [`MAX_PIXELS`].
fn image_size(tree: &usvg::Tree, dpi: f64) -> Result<(u32, u32), RenderError> {
    let size = tree.size();
    let width = (f64::from(size.width()) * dpi / 72.0).round();
    let height = (f64::from(size.height()) * dpi / 72.0).round();
    if width < 1.0 || height < 1.0 {
        return Err(error(format!(
            "the image would be {width} by {height} pixels"
        )));
    }
    if width * height > MAX_PIXELS {
        return Err(error(format!(
            "the image would be {width} by {height} pixels at dpi {dpi}, more than the {} \
             pixels (64 Mpx) of an image",
            MAX_PIXELS as u64
        )));
    }
    Ok((width as u32, height as u32))
}

/// The ink a PNG draws `currentColor` in (since 0.55.0), the colour of the text of the light
/// theme: a PNG is placed in no page whose colour it could take.
const INK: &str = crate::svg::theme::FG;

/// Parses the SVG of a figure for its PNG at `dpi`.
///
/// A PNG is placed in no page whose colour of the text `currentColor` could take (since
/// 0.55.0): an SVG which draws in `currentColor` gets the ink of the light theme as the `color`
/// of its root, so the PNG draws those elements as the text of a figure of the light theme.
fn parse_svg(svg: &str, dpi: f64) -> Result<usvg::Tree, RenderError> {
    if !(dpi.is_finite() && dpi > 0.0) {
        return Err(error(format!("dpi must be a positive number, got {dpi}")));
    }
    let inked;
    let svg = if svg.contains(crate::colors::CURRENT_COLOR) {
        inked = svg.replacen("<svg ", &format!("<svg color=\"{}\" ", INK), 1);
        inked.as_str()
    } else {
        svg
    };
    usvg::Tree::from_str(svg, &options(), &resolvers()).map_err(|e| error(e.to_string()))
}

/// Rasterizes the SVG of a figure at `dpi` (72 is one pixel per unit of the figure) on at most
/// `threads` threads (0: see [`png_thread_count`]).
pub(crate) fn rasterize(svg: &str, dpi: f64, threads: usize) -> Result<Vec<u8>, RenderError> {
    png_stages(svg, dpi, threads).map(|(png, _)| png)
}

/// [`rasterize`] with the time of each of its stages, which the benchmark of the PNG reads
/// (`cargo run --release --features png --example png_timing`); no part of the API of the
/// crate.
#[doc(hidden)]
pub fn png_stages(
    svg: &str,
    dpi: f64,
    threads: usize,
) -> Result<(Vec<u8>, PngTimings), RenderError> {
    let threads = png_thread_count(threads);
    let mut timings = PngTimings::default();
    let start = std::time::Instant::now();
    let tree = parse_svg(svg, dpi)?;
    timings.parse = start.elapsed();
    let size = image_size(&tree, dpi)?;
    let start = std::time::Instant::now();
    let rgb = raster::render_rgb(&tree, (dpi / 72.0) as f32, size, threads)?;
    timings.render = start.elapsed();
    let start = std::time::Instant::now();
    let png = encode::encode(size.0, size.1, &rgb, threads)?;
    timings.encode = start.elapsed();
    Ok((png, timings))
}

/// The opaque RGB pixels of the SVG of a figure at `dpi` as resvg itself draws them on one
/// thread (`resvg::render`), which the tests and the benchmark compare the pixels of the PNG
/// with; no part of the API of the crate.
#[doc(hidden)]
pub fn resvg_pixels(svg: &str, dpi: f64) -> Result<(u32, u32, Vec<u8>), RenderError> {
    let tree = parse_svg(svg, dpi)?;
    let (width, height) = image_size(&tree, dpi)?;
    let mut pixmap =
        tiny_skia::Pixmap::new(width, height).ok_or_else(|| error("no pixmap of that size"))?;
    pixmap.fill(tiny_skia::Color::WHITE);
    let scale = (dpi / 72.0) as f32;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let rgb = pixmap
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    Ok((width, height, rgb))
}

/// The results of a function of every job, in the order of the jobs, computed on at most
/// `threads` threads, each taking the next job when it is done with one. A job which fails or
/// panics fails the whole, every thread joined first.
pub(crate) fn in_threads<T: Send, R: Send>(
    jobs: Vec<T>,
    f: impl Fn(T) -> Result<R, RenderError> + Sync,
    threads: usize,
) -> Result<Vec<R>, RenderError> {
    let n = jobs.len();
    let threads = threads.max(1).min(n);
    if threads <= 1 {
        return jobs.into_iter().map(f).collect();
    }
    let queue = std::sync::Mutex::new(jobs.into_iter().enumerate().rev().collect::<Vec<_>>());
    let results: Vec<std::sync::Mutex<Option<R>>> =
        (0..n).map(|_| std::sync::Mutex::new(None)).collect();
    let outcomes: Vec<Result<(), RenderError>> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| -> Result<(), RenderError> {
                    loop {
                        let next = queue.lock().map_or(None, |mut q| q.pop());
                        let Some((k, job)) = next else { return Ok(()) };
                        let r = f(job)?;
                        if let Ok(mut slot) = results[k].lock() {
                            *slot = Some(r);
                        }
                    }
                })
            })
            .collect();
        // every thread is joined, so a second panic is an error too and not a panic of the scope
        workers
            .into_iter()
            .map(|w| {
                w.join()
                    .unwrap_or_else(|_| Err(error("a thread of the PNG panicked")))
            })
            .collect()
    });
    outcomes.into_iter().collect::<Result<(), RenderError>>()?;
    results
        .into_iter()
        .map(|slot| {
            slot.into_inner()
                .ok()
                .flatten()
                .ok_or_else(|| error("a piece of the PNG is missing"))
        })
        .collect()
}

/// The PNG of a figure at `dpi`, of `width * dpi / 72` by `height * dpi / 72` pixels on white,
/// where `width` and `height` are the drawn size of the figure ([`crate::Geometry`]), which
/// legends outside a plot make larger than the size of the spec. An image of more than
/// [`MAX_PIXELS`] pixels is refused. The PNG is drawn and encoded on every CPU of the process,
/// or on the threads [`PNG_THREADS_VARIABLE`] gives; [`render_png_threads`] takes a number.
pub fn render_png(figure: &Figure, dpi: f64) -> Result<Vec<u8>, RenderError> {
    render_png_threads(figure, dpi, 0)
}

/// [`render_png`] on at most `threads` threads, 0 for the default of [`render_png`] (since
/// 0.50.0). The PNG is the same whatever the number of threads.
pub fn render_png_threads(
    figure: &Figure,
    dpi: f64,
    threads: usize,
) -> Result<Vec<u8>, RenderError> {
    FigurePlan::new(figure).render_png_threads(figure, dpi, threads)
}

impl FigurePlan {
    /// The PNG of the figure drawn on this plan, see [`render_png`].
    pub fn render_png(&self, figure: &Figure, dpi: f64) -> Result<Vec<u8>, RenderError> {
        self.render_png_threads(figure, dpi, 0)
    }

    /// The PNG of the figure drawn on this plan on at most `threads` threads, see
    /// [`render_png_threads`].
    pub fn render_png_threads(
        &self,
        figure: &Figure,
        dpi: f64,
        threads: usize,
    ) -> Result<Vec<u8>, RenderError> {
        rasterize(&self.render_svg(figure), dpi, threads)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_threads_of_a_png() {
        // given threads win, then a positive number of the variable, then the CPUs
        assert_eq!(resolve_threads(3, Some("5"), 8), 3);
        assert_eq!(resolve_threads(0, Some("5"), 8), 5);
        assert_eq!(resolve_threads(0, Some(" 2 "), 8), 2);
        assert_eq!(resolve_threads(0, None, 8), 8);
        for ignored in ["0", "-1", "abc", ""] {
            assert_eq!(resolve_threads(0, Some(ignored), 8), 8, "{ignored:?}");
        }
    }

    #[test]
    fn the_database_holds_the_bundled_fonts_only() {
        assert_eq!(database().len(), 5);
        let families: Vec<String> = database()
            .faces()
            .map(|f| f.families[0].0.clone())
            .collect();
        assert_eq!(
            families,
            [
                "Inter",
                "Inter",
                "Noto Sans Math",
                "Noto Sans Mono",
                "Noto Sans Mono"
            ]
        );
    }
}
