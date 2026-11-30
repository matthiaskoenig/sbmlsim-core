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
use resvg::usvg;

mod encode;
mod raster;
use std::sync::{Arc, OnceLock};

const REGULAR: &[u8] = include_bytes!("../fonts/Inter-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../fonts/Inter-Bold.ttf");
const MONO: &[u8] = include_bytes!("../fonts/NotoSansMono-Regular.ttf");
const MONO_BOLD: &[u8] = include_bytes!("../fonts/NotoSansMono-Bold.ttf");
const MATH: &[u8] = include_bytes!("../fonts/NotoSansMath-Regular.ttf");

/// The largest number of pixels of an image, 64 Mpx (`64 * 1024 * 1024`), whose pixmap of four
/// bytes per pixel is 256 MiB, so neither a dpi nor a figure grown by its legends can ask for
/// gigabytes. The size is the drawn size of the figure times `dpi / 72` on each side.
pub const MAX_PIXELS: f64 = 64.0 * 1024.0 * 1024.0;

/// The database of the bundled fonts, built once.
fn fonts() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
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
        Arc::new(db)
    })
    .clone()
}

fn error(message: impl Into<String>) -> RenderError {
    RenderError {
        message: message.into(),
    }
}

/// The time of each stage of the PNG of a figure (see [`png_stages`]).
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PngTimings {
    /// Parsing the SVG into the tree of usvg, its text shaped into paths.
    pub parse: std::time::Duration,
    /// Rendering the tree into the pixmap.
    pub render: std::time::Duration,
    /// Encoding the pixmap as a PNG.
    pub encode: std::time::Duration,
}

/// Rasterizes the SVG of a figure at `dpi` (72 is one pixel per unit of the figure).
pub(crate) fn rasterize(svg: &str, dpi: f64) -> Result<Vec<u8>, RenderError> {
    png_stages(svg, dpi).map(|(png, _)| png)
}

/// [`rasterize`] with the time of each of its stages, which the benchmark of the PNG reads
/// (`cargo run --release --features png --example png_timing`).
#[doc(hidden)]
pub fn png_stages(svg: &str, dpi: f64) -> Result<(Vec<u8>, PngTimings), RenderError> {
    if !(dpi.is_finite() && dpi > 0.0) {
        return Err(error(format!("dpi must be a positive number, got {dpi}")));
    }
    let options = usvg::Options {
        fontdb: fonts(),
        font_family: "Inter".to_string(),
        // the images of image elements (since 0.34.0): a PNG of a data URI, nothing else, and
        // never a file
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|mime, data, _| {
                (mime == "image/png").then(|| usvg::ImageKind::PNG(data))
            }),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    };
    let mut timings = PngTimings::default();
    let start = std::time::Instant::now();
    let tree = usvg::Tree::from_str(svg, &options).map_err(|e| error(e.to_string()))?;
    timings.parse = start.elapsed();
    let scale = (dpi / 72.0) as f32;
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
    let (width, height) = (width as u32, height as u32);
    let start = std::time::Instant::now();
    let rows = raster::render_rows(&tree, scale, width, height)?;
    timings.render = start.elapsed();
    let start = std::time::Instant::now();
    let png = encode::encode(width, height, &rows)?;
    timings.encode = start.elapsed();
    Ok((png, timings))
}

/// The results of a function of every job, in the order of the jobs, computed on the threads of
/// the machine, each taking the next job when it is done with one.
pub(crate) fn in_threads<T: Send, R: Send>(
    jobs: Vec<T>,
    f: impl Fn(T) -> Result<R, RenderError> + Sync,
) -> Result<Vec<R>, RenderError> {
    let n = jobs.len();
    let threads = std::thread::available_parallelism()
        .map_or(1, |t| t.get())
        .min(n);
    if threads <= 1 {
        return jobs.into_iter().map(f).collect();
    }
    let queue = std::sync::Mutex::new(jobs.into_iter().enumerate().collect::<Vec<_>>());
    let results: Vec<std::sync::Mutex<Option<R>>> =
        (0..n).map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|s| {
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
        workers.into_iter().try_for_each(|w| {
            w.join()
                .unwrap_or_else(|_| Err(error("a thread of the PNG panicked")))
        })
    })?;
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
/// [`MAX_PIXELS`] pixels is refused.
pub fn render_png(figure: &Figure, dpi: f64) -> Result<Vec<u8>, RenderError> {
    FigurePlan::new(figure).render_png(figure, dpi)
}

impl FigurePlan {
    /// The PNG of the figure drawn on this plan, see [`render_png`].
    pub fn render_png(&self, figure: &Figure, dpi: f64) -> Result<Vec<u8>, RenderError> {
        rasterize(&self.render_svg(figure), dpi)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_database_holds_the_bundled_fonts_only() {
        assert_eq!(fonts().len(), 5);
        let families: Vec<String> = fonts().faces().map(|f| f.families[0].0.clone()).collect();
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
