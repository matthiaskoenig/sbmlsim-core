//! The pixels of the tree of usvg of a figure: resvg's rendering of a node, with its layers cut
//! to the pixmap, in bands of the image on the threads of the machine (since 0.50.0).
//!
//! resvg draws an isolated group (a clip path, an opacity) on a layer of the size of the group,
//! whatever the size of the pixmap, so a band of the image would cost about the whole image. The
//! groups are drawn here: a layer is cut to the pixmap, a clip path of one axis-aligned rectangle,
//! which clips the marks of every plot, weights the pixels of the layer by their share of the
//! rectangle instead of a mask, and the layer is drawn onto the pixmap without the pattern
//! pipeline of tiny-skia. The paths are drawn as resvg draws them (its `path.rs`), with a colour
//! or a gradient; a path of a pattern, an image and a group of a mask, a filter or a blend mode
//! are drawn by resvg.

use super::{error, in_threads};
use crate::error::RenderError;
use resvg::{tiny_skia, usvg};

/// The rows of a band of the image (see [`render_rows`]).
const BAND_ROWS: u32 = 256;

/// The opaque RGB pixels of the tree at `scale` on white, `width * height * 3` bytes.
///
/// The image is drawn in bands of [`BAND_ROWS`] rows, which the threads of the machine take one
/// after the other; a band is the image translated up by its first row on a pixmap of its rows,
/// and its layers (an isolated group: a clip path, an opacity) are cut to its rows, so a band
/// costs about its share of the image. The bands do not depend on the number of threads, so
/// the image is the same on every machine.
pub(super) fn render_rows(
    tree: &usvg::Tree,
    scale: f32,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, RenderError> {
    let row_bytes = width as usize * 3;
    let mut rgb = vec![0u8; row_bytes * height as usize];
    let bands: Vec<(u32, &mut [u8])> = rgb
        .chunks_mut(row_bytes * BAND_ROWS as usize)
        .enumerate()
        .map(|(k, out)| (k as u32 * BAND_ROWS, out))
        .collect();
    let render_band = |first: u32, out: &mut [u8]| -> Result<(), RenderError> {
        let rows = (out.len() / row_bytes) as u32;
        let mut pixmap =
            tiny_skia::Pixmap::new(width, rows).ok_or_else(|| error("no pixmap of that size"))?;
        pixmap.fill(tiny_skia::Color::WHITE);
        let transform =
            tiny_skia::Transform::from_scale(scale, scale).post_translate(0.0, -(first as f32));
        draw_group(tree.root(), transform, &mut pixmap.as_mut());
        // every pixel is opaque, drawn over white, so its premultiplied colour is its colour
        for (to, from) in out
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(pixmap.data().as_chunks::<4>().0)
        {
            to.copy_from_slice(&from[..3]);
        }
        Ok(())
    };
    in_threads(bands, |(first, out)| render_band(first, out))?;
    Ok(rgb)
}

/// Draws the children of a group, `transform` the transform of the group (of its parent with
/// its own).
fn draw_group(
    group: &usvg::Group,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    for node in group.children() {
        draw_node(node, transform, pixmap);
    }
}

/// Draws a node as resvg does (its `render_node`), `transform` the transform of its parent.
fn draw_node(
    node: &usvg::Node,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    match node {
        usvg::Node::Group(group) => draw_grouped(node, group, transform, pixmap),
        usvg::Node::Text(text) => draw_grouped(node, text.flattened(), transform, pixmap),
        usvg::Node::Path(path) => draw_path(node, path, transform, pixmap),
        usvg::Node::Image(_) => resvg_node(node, transform, pixmap),
    }
}

/// Draws a group of a node (resvg's `render_group`): its children, or, isolated, its layer cut
/// to the pixmap, or by resvg.
fn draw_grouped(
    node: &usvg::Node,
    group: &usvg::Group,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    let inner = transform.pre_concat(group.transform());
    if !group.should_isolate() {
        draw_group(group, inner, pixmap);
    } else if layered(group) {
        draw_layer(group, inner, pixmap);
    } else {
        resvg_node(node, transform, pixmap);
    }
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

/// Whether an isolated group is drawn on a layer of its own: a group of an opacity and a clip
/// path of paths, which the renderer writes, and no mask, filter or blend mode.
fn layered(group: &usvg::Group) -> bool {
    fn plain_clip(g: &usvg::Group) -> bool {
        g.children().iter().all(|n| match n {
            usvg::Node::Path(_) => true,
            usvg::Node::Group(g) => !g.should_isolate() && plain_clip(g),
            usvg::Node::Text(t) => plain_clip(t.flattened()),
            usvg::Node::Image(_) => false,
        })
    }
    group.mask().is_none()
        && group.filters().is_empty()
        && group.blend_mode() == usvg::BlendMode::Normal
        && group
            .clip_path()
            .is_none_or(|c| c.clip_path().is_none() && plain_clip(c.root()))
}

/// Draws an isolated group on a layer (resvg's `render_group`): its layer bounding box rounded
/// out by 2 pixels and cut to the pixmap, its children drawn onto it, its clip path applied as a
/// mask and the layer drawn onto the pixmap at its opacity.
fn draw_layer(
    group: &usvg::Group,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    let Some(bbox) = group
        .layer_bounding_box()
        .and_then(|b| b.transform(transform))
    else {
        return;
    };
    let (w, h) = (pixmap.width() as i64, pixmap.height() as i64);
    let left = (bbox.x().floor() as i64 - 2).max(0);
    let top = (bbox.y().floor() as i64 - 2).max(0);
    let right = (bbox.right().ceil() as i64 + 2).min(w);
    let bottom = (bbox.bottom().ceil() as i64 + 2).min(h);
    if right <= left || bottom <= top {
        return;
    }
    let (lw, lh) = ((right - left) as u32, (bottom - top) as u32);
    let Some(mut layer) = tiny_skia::Pixmap::new(lw, lh) else {
        return;
    };
    let shifted = transform.post_translate(-(left as f32), -(top as f32));
    draw_group(group, shifted, &mut layer.as_mut());
    let mut window = None;
    if let Some(clip) = group.clip_path() {
        let at = shifted.pre_concat(clip.transform());
        window = rect_clip(clip, at);
        if window.is_none() {
            let mut mask = tiny_skia::Mask::new(lw, lh).expect("the size of the layer");
            fill_clip(clip.root(), at, &mut mask);
            layer.apply_mask(&mask);
        }
    }
    composite(
        pixmap,
        &layer,
        (left as usize, top as usize),
        group.opacity().get(),
        window,
    );
}

/// The rectangle of a clip path of one axis-aligned rectangle under an axis-aligned transform,
/// in pixels, with whether its edges are anti-aliased; `None` for every other clip path. A plot
/// clips its marks so.
fn rect_clip(clip: &usvg::ClipPath, transform: tiny_skia::Transform) -> Option<Window> {
    if clip.clip_path().is_some() || transform.kx != 0.0 || transform.ky != 0.0 {
        return None;
    }
    let [usvg::Node::Path(path)] = clip.root().children() else {
        return None;
    };
    if !path.is_visible() || path.fill().is_none() {
        return None;
    }
    let data = path.data();
    let b = data.bounds();
    let corner = |p: &tiny_skia::Point| {
        (p.x == b.left() || p.x == b.right()) && (p.y == b.top() || p.y == b.bottom())
    };
    let straight = data.segments().all(|v| {
        matches!(
            v,
            tiny_skia::PathSegment::MoveTo(_)
                | tiny_skia::PathSegment::LineTo(_)
                | tiny_skia::PathSegment::Close
        )
    });
    if !straight || !data.points().iter().all(corner) || data.points().len() < 4 {
        return None;
    }
    let r = b.transform(transform)?;
    Some(Window {
        left: r.left(),
        top: r.top(),
        right: r.right(),
        bottom: r.bottom(),
        anti_alias: path.rendering_mode().use_shape_antialiasing(),
    })
}

/// A rectangle of pixels which clips a layer, its edges fractional.
#[derive(Clone, Copy)]
struct Window {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    anti_alias: bool,
}

impl Window {
    /// The share of the pixels `[i, i + 1)` inside `[low, high)`: the overlap with
    /// anti-aliasing, else whether the centre of the pixel is inside.
    fn share(low: f32, high: f32, i: usize, anti_alias: bool) -> f32 {
        let (a, b) = (i as f32, i as f32 + 1.0);
        if anti_alias {
            (b.min(high) - a.max(low)).clamp(0.0, 1.0)
        } else if a + 0.5 >= low && a + 0.5 < high {
            1.0
        } else {
            0.0
        }
    }
}

/// A product of two bytes divided by 255, rounded to the nearest integer.
#[inline(always)]
fn div255(x: u32) -> u32 {
    (x + 128 + ((x + 128) >> 8)) >> 8
}

/// Draws a layer of premultiplied pixels onto the pixmap at `at` (source over), each pixel
/// weighted by the opacity and by its share of the window.
fn composite(
    pixmap: &mut tiny_skia::PixmapMut,
    layer: &tiny_skia::Pixmap,
    at: (usize, usize),
    opacity: f32,
    window: Option<Window>,
) {
    let width = pixmap.width() as usize;
    let (lw, lh) = (layer.width() as usize, layer.height() as usize);
    let src = layer.data();
    let dst = pixmap.data_mut();
    for y in 0..lh {
        let wy = window.map_or(1.0, |w| Window::share(w.top, w.bottom, y, w.anti_alias));
        if wy == 0.0 {
            continue;
        }
        let row = &src[y * lw * 4..(y + 1) * lw * 4];
        let out = &mut dst[((at.1 + y) * width + at.0) * 4..((at.1 + y) * width + at.0 + lw) * 4];
        for (x, (s, d)) in row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(out.as_chunks_mut::<4>().0)
            .enumerate()
        {
            let sa = s[3];
            if sa == 0 {
                continue;
            }
            let weight = opacity
                * wy
                * window.map_or(1.0, |w| Window::share(w.left, w.right, x, w.anti_alias));
            if weight >= 1.0 {
                if sa == 255 {
                    d.copy_from_slice(s);
                } else {
                    let keep = 255 - u32::from(sa);
                    for k in 0..4 {
                        d[k] = (u32::from(s[k]) + div255(u32::from(d[k]) * keep)) as u8;
                    }
                }
            } else if weight > 0.0 {
                let w = (weight * 255.0 + 0.5) as u32;
                let keep = 255 - div255(u32::from(sa) * w);
                for k in 0..4 {
                    d[k] = (div255(u32::from(s[k]) * w) + div255(u32::from(d[k]) * keep)).min(255)
                        as u8;
                }
            }
        }
    }
}

/// Fills the paths of a clip path into a mask (resvg's `clip::apply` of a clip path of paths).
fn fill_clip(group: &usvg::Group, transform: tiny_skia::Transform, mask: &mut tiny_skia::Mask) {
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
                let anti_alias = path.rendering_mode().use_shape_antialiasing();
                mask.fill_path(path.data(), rule, anti_alias, transform);
            }
            usvg::Node::Group(g) => fill_clip(g, transform.pre_concat(g.transform()), mask),
            usvg::Node::Text(t) => fill_clip(t.flattened(), transform, mask),
            _ => {}
        }
    }
}
