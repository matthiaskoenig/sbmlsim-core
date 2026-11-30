//! The pixels of the tree of usvg of a figure, as resvg draws them, with the layers of the
//! figure drawn on the threads of the machine (since 0.50.0).
//!
//! resvg draws an isolated group (a clip path, an opacity) on a layer of its own and composites
//! the layer onto the pixmap; a plot clips its marks so, and the marks of the plots are most of
//! the work of a figure of many plots. The tree is drawn here with resvg's own steps (its
//! `render.rs`, `clip.rs`, `path.rs` and `image.rs`): the layers of the groups which no other
//! layer holds are drawn first, side by side on the threads of the machine, each into its own
//! pixmap exactly as resvg draws it, and then everything is drawn onto the pixmap in the order
//! of the tree, a layer composited in strips of rows on the threads, which gives the pixels of
//! one composite (see [`composite_in_strips`]). Nothing depends on when or where it was drawn,
//! so the image is resvg's image bit for bit, whatever the number of threads; the tests compare
//! every fixture with `resvg::render`. The background of a figure, opaque white over the white
//! pixmap, is not drawn, which changes no pixel. A path of a pattern, an image other than a PNG
//! and a group of a mask, a filter or a clip path of clipped groups, which a figure never has,
//! are drawn by resvg's `render_node`, moved by the corner of the node, which a rounding of a
//! float may move by a fraction of a pixel.

use super::{error, in_threads};
use crate::error::RenderError;
use resvg::{tiny_skia, usvg};

/// A layer of an isolated group: its pixels and where they go.
type Layer = (tiny_skia::Pixmap, tiny_skia::IntRect);

/// The opaque RGB pixels of the tree at `scale` on white, `width * height * 3` bytes, the
/// layers of the figure drawn on at most `threads` threads (see the module).
pub(super) fn render_rgb(
    tree: &usvg::Tree,
    scale: f32,
    (width, height): (u32, u32),
    threads: usize,
) -> Result<Vec<u8>, RenderError> {
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    let max_bbox = max_bbox(width, height);
    let mut jobs = Vec::new();
    collect(tree.root(), transform, &mut jobs);
    let layers = in_threads(
        jobs,
        |(group, ts)| Ok(render_layer(group, ts, max_bbox)),
        threads,
    )?;
    let mut pixmap =
        tiny_skia::Pixmap::new(width, height).ok_or_else(|| error("no pixmap of that size"))?;
    pixmap.fill(tiny_skia::Color::WHITE);
    let mut ready = layers.into_iter();
    let mut drawer = Drawer {
        max_bbox,
        ready: Some(&mut ready),
        threads,
        white: true,
        failure: None,
    };
    drawer.group(tree.root(), transform, &mut pixmap.as_mut());
    if let Some(e) = drawer.failure {
        return Err(e);
    }
    let mut rgb = vec![0u8; width as usize * height as usize * 3];
    // every pixel is opaque, drawn over white, so its premultiplied colour is its colour
    let rows = STRIP_ROWS * width as usize;
    let pieces: Vec<(&mut [u8], &[u8])> = rgb
        .chunks_mut(rows * 3)
        .zip(pixmap.data().chunks(rows * 4))
        .collect();
    in_threads(
        pieces,
        |(to, from)| {
            for (t, f) in to
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .zip(from.as_chunks::<4>().0)
            {
                t.copy_from_slice(&f[..3]);
            }
            Ok(())
        },
        threads,
    )?;
    Ok(rgb)
}

/// Whether a path is only filled, in opaque white.
fn opaque_white_fill(path: &usvg::Path) -> bool {
    path.stroke().is_none()
        && path.fill().is_some_and(|f| {
            f.opacity() == usvg::Opacity::ONE
                && matches!(f.paint(), usvg::Paint::Color(c) if (c.red, c.green, c.blue) == (255, 255, 255))
        })
}

/// resvg's bound of a layer: four times the canvas around it (its `max_filter_bbox`).
fn max_bbox(width: u32, height: u32) -> tiny_skia::IntRect {
    tiny_skia::IntRect::from_xywh(
        i32::try_from(width).unwrap_or(i32::MAX).saturating_mul(-2),
        i32::try_from(height).unwrap_or(i32::MAX).saturating_mul(-2),
        width.saturating_mul(5),
        height.saturating_mul(5),
    )
    .unwrap_or_else(|| {
        tiny_skia::IntRect::from_ltrb(i32::MIN / 2, i32::MIN / 2, i32::MAX / 2, i32::MAX / 2)
            .expect("a rectangle")
    })
}

/// The groups drawn on a layer of their own which no other layer holds, in the order of the
/// tree, each with its transform (of its parent with its own), as [`Drawer::node`] reaches them.
fn collect<'a>(
    group: &'a usvg::Group,
    transform: tiny_skia::Transform,
    out: &mut Vec<(&'a usvg::Group, tiny_skia::Transform)>,
) {
    for node in group.children() {
        let inner = match node {
            usvg::Node::Group(g) => g,
            usvg::Node::Text(t) => t.flattened(),
            usvg::Node::Path(_) | usvg::Node::Image(_) => continue,
        };
        let ts = transform.pre_concat(inner.transform());
        if !inner.should_isolate() {
            collect(inner, ts, out);
        } else if layered(inner) {
            out.push((inner, ts));
        }
    }
}

/// Draws the nodes of a tree: the layers of [`collect`] taken from `ready` in their order,
/// every other one drawn where it is.
struct Drawer<'r> {
    /// resvg's bound of a layer (see [`max_bbox`]).
    max_bbox: tiny_skia::IntRect,
    /// The layers drawn before, of the pixmap of the figure; `None` inside a layer.
    ready: Option<&'r mut dyn Iterator<Item = Option<Layer>>>,
    /// The threads a layer is composited onto the pixmap of the figure on.
    threads: usize,
    /// Whether the pixmap is still all white, nothing drawn onto it.
    white: bool,
    /// The first failure of a composite in strips (a strip whose thread panicked), which fails
    /// the image instead of leaving a layer out of a strip.
    failure: Option<RenderError>,
}

impl Drawer<'_> {
    /// Draws the children of a group, `transform` the transform of the group.
    fn group(
        &mut self,
        group: &usvg::Group,
        transform: tiny_skia::Transform,
        pixmap: &mut tiny_skia::PixmapMut,
    ) {
        for node in group.children() {
            self.node(node, transform, pixmap);
        }
    }

    /// Draws a node as resvg does (its `render_node`), `transform` the transform of its parent.
    fn node(
        &mut self,
        node: &usvg::Node,
        transform: tiny_skia::Transform,
        pixmap: &mut tiny_skia::PixmapMut,
    ) {
        let group = match node {
            usvg::Node::Group(g) => g,
            usvg::Node::Text(t) => t.flattened(),
            usvg::Node::Path(path) => {
                // the background of the figure, opaque white over the white pixmap, changes no
                // pixel: a white source over a white pixel is white at every coverage
                if !(self.white && opaque_white_fill(path)) {
                    self.white = false;
                    draw_path(node, path, transform, pixmap);
                }
                return;
            }
            usvg::Node::Image(image) => {
                self.white = false;
                return draw_image(node, image, transform, pixmap);
            }
        };
        self.white = false;
        // resvg's `render_group`
        let inner = transform.pre_concat(group.transform());
        if !group.should_isolate() {
            self.group(group, inner, pixmap);
        } else if layered(group) {
            let layer = match self.ready.as_mut() {
                Some(ready) => ready.next().flatten(),
                None => render_layer(group, inner, self.max_bbox),
            };
            if let Some((layer, ibbox)) = layer
                && let Err(e) = composite_in_strips(group, &layer, ibbox, pixmap, self.threads)
            {
                self.failure.get_or_insert(e);
            }
        } else {
            resvg_node(node, transform, pixmap);
        }
    }
}

/// Draws an image as resvg does (its `image::render_raster`): a PNG, the only image a figure
/// holds, over the rectangle of its pixels; another image is drawn by resvg.
fn draw_image(
    node: &usvg::Node,
    image: &usvg::Image,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    if !image.is_visible() {
        return;
    }
    let usvg::ImageKind::PNG(data) = image.kind() else {
        return resvg_node(node, transform, pixmap);
    };
    let Ok(raster) = tiny_skia::Pixmap::decode_png(data) else {
        return;
    };
    let Some(rect) = tiny_skia::Size::from_wh(raster.width() as f32, raster.height() as f32)
        .and_then(|s| s.to_rect(0.0, 0.0))
    else {
        return;
    };
    let quality = match image.rendering_mode() {
        usvg::ImageRendering::OptimizeQuality | usvg::ImageRendering::HighQuality => {
            tiny_skia::FilterQuality::Bicubic
        }
        usvg::ImageRendering::OptimizeSpeed
        | usvg::ImageRendering::CrispEdges
        | usvg::ImageRendering::Pixelated => tiny_skia::FilterQuality::Nearest,
        usvg::ImageRendering::Smooth => tiny_skia::FilterQuality::Bilinear,
    };
    let paint = tiny_skia::Paint {
        shader: tiny_skia::Pattern::new(
            raster.as_ref(),
            tiny_skia::SpreadMode::Pad,
            quality,
            1.0,
            tiny_skia::Transform::default(),
        ),
        ..tiny_skia::Paint::default()
    };
    pixmap.fill_rect(rect, &paint, transform, None);
}

/// A node drawn by resvg, which draws a node at the corner of its bounding box: the transform is
/// moved by that corner first. A node without such a box, a horizontal or vertical line whose
/// paint is a pattern, which the renderer never writes, is not drawn.
fn resvg_node(
    node: &usvg::Node,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    if let Some(b) = node.abs_layer_bounding_box() {
        resvg::render_node(node, transform.pre_translate(b.x(), b.y()), pixmap);
    }
}

/// The paint of a fill or a stroke as resvg makes it (its `path.rs`): a colour or a gradient,
/// `None` for a pattern, which resvg draws.
fn paint_of(paint: &usvg::Paint, opacity: usvg::Opacity) -> Option<tiny_skia::Paint<'static>> {
    let gradient = |g: &usvg::BaseGradient| {
        let mode = match g.spread_method() {
            usvg::SpreadMethod::Pad => tiny_skia::SpreadMode::Pad,
            usvg::SpreadMethod::Reflect => tiny_skia::SpreadMode::Reflect,
            usvg::SpreadMethod::Repeat => tiny_skia::SpreadMode::Repeat,
        };
        let stops = g
            .stops()
            .iter()
            .map(|stop| {
                let c = stop.color();
                let alpha = (stop.opacity() * opacity).to_u8();
                let color = tiny_skia::Color::from_rgba8(c.red, c.green, c.blue, alpha);
                tiny_skia::GradientStop::new(stop.offset().get(), color)
            })
            .collect::<Vec<_>>();
        (mode, stops)
    };
    let mut out = tiny_skia::Paint::default();
    match paint {
        usvg::Paint::Color(c) => out.set_color_rgba8(c.red, c.green, c.blue, opacity.to_u8()),
        usvg::Paint::LinearGradient(g) => {
            let (mode, stops) = gradient(g);
            out.shader = tiny_skia::LinearGradient::new(
                (g.x1(), g.y1()).into(),
                (g.x2(), g.y2()).into(),
                stops,
                mode,
                g.transform(),
            )?;
        }
        usvg::Paint::RadialGradient(g) => {
            let (mode, stops) = gradient(g);
            out.shader = tiny_skia::RadialGradient::new(
                (g.fx(), g.fy()).into(),
                g.fr().get(),
                (g.cx(), g.cy()).into(),
                g.r().get(),
                stops,
                mode,
                g.transform(),
            )?;
        }
        usvg::Paint::Pattern(_) => return None,
    }
    Some(out)
}

/// Draws a path as resvg does (its `path::render`): its fill and its stroke in its paint order;
/// a path of a pattern is drawn by resvg.
fn draw_path(
    node: &usvg::Node,
    path: &usvg::Path,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    if !path.is_visible() {
        return;
    }
    let patterned = |p: &usvg::Paint| matches!(p, usvg::Paint::Pattern(_));
    if path.fill().is_some_and(|f| patterned(f.paint()))
        || path.stroke().is_some_and(|s| patterned(s.paint()))
    {
        return resvg_node(node, transform, pixmap);
    }
    let anti_alias = path.rendering_mode().use_shape_antialiasing();
    let fill = |pixmap: &mut tiny_skia::PixmapMut| {
        let Some(fill) = path.fill() else { return };
        let bounds = path.data().bounds();
        if bounds.width() == 0.0 || bounds.height() == 0.0 {
            return;
        }
        let rule = match fill.rule() {
            usvg::FillRule::NonZero => tiny_skia::FillRule::Winding,
            usvg::FillRule::EvenOdd => tiny_skia::FillRule::EvenOdd,
        };
        if let Some(mut paint) = paint_of(fill.paint(), fill.opacity()) {
            paint.anti_alias = anti_alias;
            pixmap.fill_path(path.data(), &paint, rule, transform, None);
        }
    };
    let stroke = |pixmap: &mut tiny_skia::PixmapMut| {
        let Some(stroke) = path.stroke() else { return };
        if let Some(mut paint) = paint_of(stroke.paint(), stroke.opacity()) {
            paint.anti_alias = anti_alias;
            pixmap.stroke_path(path.data(), &paint, &stroke.to_tiny_skia(), transform, None);
        }
    };
    if path.paint_order() == usvg::PaintOrder::FillAndStroke {
        fill(pixmap);
        stroke(pixmap);
    } else {
        stroke(pixmap);
        fill(pixmap);
    }
}

/// Whether an isolated group is drawn on a layer here: no mask and no filter, and a clip path,
/// if any, of paths and texts in plain groups, the clip paths a figure has.
fn layered(group: &usvg::Group) -> bool {
    fn plain_clip(g: &usvg::Group) -> bool {
        g.children().iter().all(|n| match n {
            usvg::Node::Path(_) => true,
            usvg::Node::Group(g) => g.clip_path().is_none() && plain_clip(g),
            usvg::Node::Text(t) => plain_clip(t.flattened()),
            usvg::Node::Image(_) => true,
        })
    }
    fn plain(c: &usvg::ClipPath) -> bool {
        plain_clip(c.root()) && c.clip_path().is_none_or(plain)
    }
    group.mask().is_none() && group.filters().is_empty() && group.clip_path().is_none_or(plain)
}

/// The layer of an isolated group as resvg's `render_layer` draws it: its layer bounding box
/// under `transform` (of its parent with its own) rounded out by 2 pixels, bounded by
/// `max_bbox`, its children drawn onto it and its clip path applied.
fn render_layer(
    group: &usvg::Group,
    transform: tiny_skia::Transform,
    max_bbox: tiny_skia::IntRect,
) -> Option<Layer> {
    let bbox = group.layer_bounding_box()?.transform(transform)?;
    let ibbox = tiny_skia::IntRect::from_xywh(
        (bbox.x().floor() as i32).checked_sub(2)?,
        (bbox.y().floor() as i32).checked_sub(2)?,
        (bbox.width().ceil() as u32).checked_add(4)?,
        (bbox.height().ceil() as u32).checked_add(4)?,
    )?;
    let ibbox = tiny_skia::IntRect::from_ltrb(
        ibbox.left().max(max_bbox.left()),
        ibbox.top().max(max_bbox.top()),
        ibbox.right().min(max_bbox.right()),
        ibbox.bottom().min(max_bbox.bottom()),
    )?;
    let shift = {
        let (mut dx, mut dy) = (bbox.x(), bbox.y());
        // the subpixel position of the layer, as resvg computes it
        dx -= bbox.x() - ibbox.x() as f32;
        dy -= bbox.y() - ibbox.y() as f32;
        tiny_skia::Transform::from_translate(-dx, -dy)
    };
    let transform = shift.pre_concat(transform);
    let mut layer = tiny_skia::Pixmap::new(ibbox.width(), ibbox.height())?;
    let mut inside = Drawer {
        max_bbox,
        ready: None,
        threads: 1,
        white: false,
        failure: None,
    };
    inside.group(group, transform, &mut layer.as_mut());
    if let Some(clip) = group.clip_path() {
        apply_clip(clip, transform, &mut layer);
    }
    Some((layer, ibbox))
}

/// Draws a layer onto the pixmap at its opacity and blend mode, as resvg's `render_group` does.
fn composite(
    group: &usvg::Group,
    layer: &tiny_skia::Pixmap,
    ibbox: tiny_skia::IntRect,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    let paint = tiny_skia::Paint {
        shader: tiny_skia::Pattern::new(
            layer.as_ref(),
            tiny_skia::SpreadMode::Pad,
            tiny_skia::FilterQuality::Bilinear,
            group.opacity().get(),
            tiny_skia::Transform::from_translate(ibbox.x() as f32, ibbox.y() as f32),
        ),
        blend_mode: blend_mode(group.blend_mode()),
        anti_alias: true,
        ..tiny_skia::Paint::default()
    };
    let path = tiny_skia::PathBuilder::from_rect(ibbox.to_rect());
    pixmap.fill_path(
        &path,
        &paint,
        tiny_skia::FillRule::Winding,
        tiny_skia::Transform::identity(),
        None,
    );
}

/// The rows of a strip of the pixmap a layer is composited onto on its own.
const STRIP_ROWS: usize = 128;

/// [`composite`] in strips of [`STRIP_ROWS`] rows of the pixmap on at most `threads` threads.
///
/// The layer is drawn onto each strip as onto the pixmap, its position and its rectangle moved
/// up by the first row of the strip: the rectangle of a layer lies on whole pixels and the layer
/// is drawn at an integer offset, so every pixel takes the same pixel of the layer and the same
/// coverage, and the strips give the pixels of [`composite`] bit for bit (as tiny-skia itself
/// draws a pixmap wider or taller than 8191 pixels in tiles). A strip whose thread panics fails
/// the composite.
fn composite_in_strips(
    group: &usvg::Group,
    layer: &tiny_skia::Pixmap,
    ibbox: tiny_skia::IntRect,
    pixmap: &mut tiny_skia::PixmapMut,
    threads: usize,
) -> Result<(), RenderError> {
    let (width, height) = (pixmap.width(), pixmap.height() as i64);
    let top = i64::from(ibbox.top()).clamp(0, height) as usize;
    let bottom = (i64::from(ibbox.top()) + i64::from(ibbox.height())).clamp(0, height) as usize;
    if threads <= 1 || bottom - top <= STRIP_ROWS {
        composite(group, layer, ibbox, pixmap);
        return Ok(());
    }
    let row = width as usize * 4;
    let strips: Vec<(usize, &mut [u8])> = pixmap.data_mut()[top * row..bottom * row]
        .chunks_mut(STRIP_ROWS * row)
        .enumerate()
        .map(|(k, rows)| (top + k * STRIP_ROWS, rows))
        .collect();
    in_threads(
        strips,
        |(first, rows)| {
            #[cfg(test)]
            if tests::PANIC_IN_STRIP.load(std::sync::atomic::Ordering::SeqCst) {
                panic!("a strip panics, as the test asks");
            }
            let n = (rows.len() / row) as u32;
            if let Some(mut strip) = tiny_skia::PixmapMut::from_bytes(rows, width, n)
                && let Some(moved) = tiny_skia::IntRect::from_xywh(
                    ibbox.x(),
                    ibbox.y() - first as i32,
                    ibbox.width(),
                    ibbox.height(),
                )
            {
                composite(group, layer, moved, &mut strip);
            }
            Ok(())
        },
        threads,
    )
    .map(|_| ())
}

/// The blend mode of tiny-skia of a group (resvg's `convert_blend_mode`).
fn blend_mode(mode: usvg::BlendMode) -> tiny_skia::BlendMode {
    use tiny_skia::BlendMode as T;
    use usvg::BlendMode as U;
    match mode {
        U::Normal => T::SourceOver,
        U::Multiply => T::Multiply,
        U::Screen => T::Screen,
        U::Overlay => T::Overlay,
        U::Darken => T::Darken,
        U::Lighten => T::Lighten,
        U::ColorDodge => T::ColorDodge,
        U::ColorBurn => T::ColorBurn,
        U::HardLight => T::HardLight,
        U::SoftLight => T::SoftLight,
        U::Difference => T::Difference,
        U::Exclusion => T::Exclusion,
        U::Hue => T::Hue,
        U::Saturation => T::Saturation,
        U::Color => T::Color,
        U::Luminosity => T::Luminosity,
        U::PlusLighter => T::Plus,
    }
}

/// Applies a clip path to a layer as resvg's `clip::apply` does: its paths cleared out of a
/// black pixmap, whose alpha, inverted, masks the layer, and the clip path of the clip path.
fn apply_clip(
    clip: &usvg::ClipPath,
    transform: tiny_skia::Transform,
    layer: &mut tiny_skia::Pixmap,
) {
    let Some(mut black) = tiny_skia::Pixmap::new(layer.width(), layer.height()) else {
        return;
    };
    black.fill(tiny_skia::Color::BLACK);
    clear_paths(
        clip.root(),
        transform.pre_concat(clip.transform()),
        &mut black.as_mut(),
    );
    if let Some(inner) = clip.clip_path() {
        apply_clip(inner, transform, layer);
    }
    let mut mask = tiny_skia::Mask::from_pixmap(black.as_ref(), tiny_skia::MaskType::Alpha);
    mask.invert();
    layer.apply_mask(&mask);
}

/// Clears the fills of the paths of a clip path out of a pixmap (resvg's `clip::draw_children`
/// with the blend mode `Clear`, which draws no colour, so the paint is the default one).
fn clear_paths(
    group: &usvg::Group,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    for node in group.children() {
        match node {
            usvg::Node::Path(path) if path.is_visible() => {
                let Some(fill) = path.fill() else { continue };
                let bounds = path.data().bounds();
                if bounds.width() == 0.0 || bounds.height() == 0.0 {
                    continue;
                }
                let rule = match fill.rule() {
                    usvg::FillRule::NonZero => tiny_skia::FillRule::Winding,
                    usvg::FillRule::EvenOdd => tiny_skia::FillRule::EvenOdd,
                };
                let paint = tiny_skia::Paint {
                    anti_alias: path.rendering_mode().use_shape_antialiasing(),
                    blend_mode: tiny_skia::BlendMode::Clear,
                    ..tiny_skia::Paint::default()
                };
                pixmap.fill_path(path.data(), &paint, rule, transform, None);
            }
            usvg::Node::Text(t) => clear_paths(t.flattened(), transform, pixmap),
            usvg::Node::Group(g) => clear_paths(g, transform.pre_concat(g.transform()), pixmap),
            _ => {}
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Makes every strip of a composite panic, for the test of its failure.
    pub(crate) static PANIC_IN_STRIP: AtomicBool = AtomicBool::new(false);

    #[test]
    fn a_strip_which_panics_fails_the_image() {
        // a plot clipped to its panel, a layer of 400 rows composited in four strips
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="400">
            <defs><clipPath id="c"><rect x="10" y="10" width="180" height="380"/></clipPath></defs>
            <g clip-path="url(#c)"><path d="M0 0L200 400" stroke="#000000" stroke-width="3"/></g>
            </svg>"##;
        let tree = super::super::parse_svg(svg, 72.0).unwrap();
        assert!(render_rgb(&tree, 1.0, (200, 400), 2).is_ok());
        PANIC_IN_STRIP.store(true, Ordering::SeqCst);
        let failed = render_rgb(&tree, 1.0, (200, 400), 2);
        PANIC_IN_STRIP.store(false, Ordering::SeqCst);
        let e = failed.expect_err("a strip panicked");
        assert!(e.message.contains("panicked"), "{e}");
    }
}
