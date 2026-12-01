//! The data of a plot as matplotlib's `best` legend placement sees it (since 0.33.0; the area
//! of ink under a frame before): the lines and the boxes of its artists in the pixels of its
//! panel, from which the badness of a frame is counted as matplotlib counts it
//! (`Legend._find_best_position`).
//!
//! matplotlib collects the vertices of the path of every `Line2D` (a curve, with markers alone
//! too, the caps of its error bars, a rule, the lines of a box), the path of every other
//! patch and of every `PolyCollection` (a band, an area, a violin, a polygon, an arrow), the
//! bounding box of every `Rectangle` (a bar, a bin of a histogram) and of every text, and the
//! offsets of other collections (none of the kinds of the spec: a heatmap and the contours have
//! none). The badness of a frame is the number of vertices strictly inside it, of the boxes
//! which overlap it, and of the lines with a segment which meets it. A vertex the axes cannot
//! show (NaN) counts nothing and breaks its line. The sums run in the order of the elements, so
//! the same figure gives the same placement natively and in wasm.

use crate::layout::Rect;
use crate::render::Prepared;
use crate::render::axis::ResolvedAxis;
use crate::render::rich::{self, TextLook};
use crate::render::stats_marks::{BAR_WIDTH, VIOLIN_WIDTH, box_body, box_width, spacing, tops};
use crate::spec::{
    ArrowHead, Coordinates, ElementKind, Fonts, LineType, Orientation, Plot, VerticalAnchor,
    YAxisRef,
};

/// The data of a panel in its pixels, from its upper left corner.
#[derive(Debug, Default)]
pub(crate) struct Ink {
    /// The paths of lines and patches: their vertices, a NaN vertex a break.
    lines: Vec<Vec<(f64, f64)>>,
    /// The boxes of rectangles and texts: left, top, right, bottom.
    boxes: Vec<(f64, f64, f64, f64)>,
    /// What matplotlib's badness does not see, which [`Ink::covers`] does (since 0.50.0): the
    /// lines of the error bars.
    whiskers: Vec<Vec<(f64, f64)>>,
    /// The filled areas: bands, areas, violins, polygons and the bodies of boxes, closed rings.
    rings: Vec<Vec<(f64, f64)>>,
    /// The boxes of the colours of heatmaps, contours and images and of the heads of arrows.
    fields: Vec<(f64, f64, f64, f64)>,
    /// The positions in `lines` of the curves without a line, whose markers alone are drawn:
    /// their vertices are data, the segments between them are not.
    undrawn: Vec<usize>,
    /// The reach of a mark beyond its vertices in pixels: half the widest line, marker or
    /// cap of the plot.
    reach: f64,
}

impl Ink {
    /// The data of a plot in its panel of `width` by `height` pixels.
    pub(crate) fn of_plot(
        plot: &Plot,
        prep: &Prepared,
        fonts: &Fonts,
        (width, height): (f64, f64),
    ) -> Self {
        let mut ink = Ink::default();
        for e in plot
            .elements
            .iter()
            .filter(|e| e.coordinates == Coordinates::Data)
        {
            let ya = match (e.axis, &prep.y2a) {
                (YAxisRef::Y2, Some(a)) => a,
                _ => &prep.ya,
            };
            let first = ink.lines.len();
            ink.element(&e.kind, fonts, (&prep.xa, ya), (width, height));
            let lineless = e
                .style
                .line
                .is_some_and(|l| l.kind == LineType::None || l.width <= 0.0);
            if matches!(e.kind, ElementKind::Curve { .. }) && lineless {
                ink.undrawn.push(first);
            }
            ink.reach = ink.reach.max(reach(e));
        }
        ink
    }

    /// Whether a frame covers data (since 0.50.0): a vertex of a line, of a marker or of a
    /// patch, a segment of a line or of an error bar, a box of a bar or a text, a filled area
    /// or the colours of a heatmap, a contour or an image under the frame grown by the reach of
    /// the marks, so a frame which covers nothing leaves every mark whole.
    pub(crate) fn covers(&self, r: &Rect) -> bool {
        let g = Rect {
            x: r.x - self.reach,
            y: r.y - self.reach,
            width: r.width + 2.0 * self.reach,
            height: r.height + 2.0 * self.reach,
        };
        let (x0, y0, x1, y1) = (g.x, g.y, g.right(), g.bottom());
        let ok = |p: &(f64, f64)| p.0.is_finite() && p.1.is_finite();
        let inside = |p: &(f64, f64)| x0 <= p.0 && p.0 <= x1 && y0 <= p.1 && p.1 <= y1;
        let line = |l: &Vec<(f64, f64)>| {
            l.iter().any(|p| ok(p) && inside(p))
                || l.windows(2)
                    .any(|w| ok(&w[0]) && ok(&w[1]) && segment_meets(w[0], w[1], &g))
        };
        let boxed = |b: &(f64, f64, f64, f64)| !(b.2 < x0 || b.0 > x1 || b.3 < y0 || b.1 > y1);
        let centre = (g.x + g.width / 2.0, g.y + g.height / 2.0);
        let vertex = |l: &Vec<(f64, f64)>| l.iter().any(|p| ok(p) && inside(p));
        self.lines.iter().enumerate().any(|(k, l)| {
            if self.undrawn.contains(&k) {
                vertex(l)
            } else {
                line(l)
            }
        }) || self.whiskers.iter().any(line)
            || self
                .rings
                .iter()
                .any(|ring| line(ring) || contains(ring, centre))
            || self.boxes.iter().any(boxed)
            || self.fields.iter().any(boxed)
    }

    /// The badness of a frame, as matplotlib's: the vertices inside it, the boxes overlapping
    /// it and the lines meeting it, but for the undrawn segments of a curve of markers alone.
    pub(crate) fn badness(&self, r: &Rect) -> usize {
        let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
        let inside = |p: &(f64, f64)| x0 < p.0 && p.0 < x1 && y0 < p.1 && p.1 < y1;
        let vertices: usize = self
            .lines
            .iter()
            .map(|l| l.iter().filter(|p| inside(p)).count())
            .sum();
        let boxes = self
            .boxes
            .iter()
            .filter(|b| !(b.2 <= x0 || b.0 >= x1 || b.3 <= y0 || b.1 >= y1))
            .count();
        let ok = |p: &(f64, f64)| p.0.is_finite() && p.1.is_finite();
        // the segments of a curve without a line are not drawn and count nothing (since 0.50.0;
        // matplotlib counts the path of a `Line2D` whatever its line style)
        let crossed = self
            .lines
            .iter()
            .enumerate()
            .filter(|(k, l)| {
                !self.undrawn.contains(k)
                    && l.windows(2)
                        .any(|w| ok(&w[0]) && ok(&w[1]) && segment_meets(w[0], w[1], r))
            })
            .count();
        vertices + boxes + crossed
    }

    /// Adds the data of an element.
    fn element(
        &mut self,
        kind: &ElementKind,
        fonts: &Fonts,
        (xa, ya): (&ResolvedAxis, &ResolvedAxis),
        (w, h): (f64, f64),
    ) {
        let pu = move |u: f64, v: f64| (w * xa.share(u), h * (1.0 - ya.share(v)));
        let at = move |x: f64, y: f64| pu(xa.u(x), ya.u(y));
        match kind {
            ElementKind::Curve {
                x,
                y,
                xerr,
                yerr,
                error_cap,
                ..
            } => {
                self.lines
                    .push(x.iter().zip(y).map(|(a, b)| at(*a, *b)).collect());
                for (err, along_x) in [(xerr, true), (yerr, false)] {
                    let Some(err) = err else { continue };
                    for (i, (a, b)) in x.iter().zip(y).enumerate() {
                        let (el, eh) = err.at(i);
                        let ends = if along_x {
                            [at(a - el, *b), at(a + eh, *b)]
                        } else {
                            [at(*a, b - el), at(*a, b + eh)]
                        };
                        self.whiskers.push(ends.to_vec());
                    }
                }
                // the caps of the error bars are lines of markers at the ends
                if *error_cap > 0.0 {
                    for (err, along_x) in [(xerr, true), (yerr, false)] {
                        let Some(err) = err else { continue };
                        let (mut lo, mut hi) = (Vec::new(), Vec::new());
                        for (i, (a, b)) in x.iter().zip(y).enumerate() {
                            let (el, eh) = err.at(i);
                            let end = |e: f64, sign: f64| {
                                if along_x {
                                    at(a + sign * e, *b)
                                } else {
                                    at(*a, b + sign * e)
                                }
                            };
                            lo.push(end(el, -1.0));
                            hi.push(end(eh, 1.0));
                        }
                        self.lines.push(lo);
                        self.lines.push(hi);
                    }
                }
            }
            ElementKind::Band {
                x,
                low,
                high,
                median,
                ..
            } => {
                self.lines.push(between(x, low, high, &at));
                self.rings.extend(filled(x, low, high, &at));
                if let Some(m) = median {
                    self.lines
                        .push(x.iter().zip(m).map(|(a, b)| at(*a, *b)).collect());
                }
            }
            ElementKind::Area { x, from, to } => {
                self.lines.push(between(x, from, to, &at));
                self.rings.extend(filled(x, from, to, &at));
            }
            ElementKind::Bar {
                x,
                height,
                horizontal,
                width,
                base,
                ..
            } => {
                let bw = width.unwrap_or(BAR_WIDTH * spacing(x));
                let tops = tops(height, base.as_deref());
                for (k, p) in x.iter().enumerate() {
                    let b = base.as_ref().map_or(0.0, |b| b[k]);
                    let (a, c) = if *horizontal {
                        (at(b, p - bw / 2.0), at(tops[k], p + bw / 2.0))
                    } else {
                        (at(p - bw / 2.0, b), at(p + bw / 2.0, tops[k]))
                    };
                    self.rect(a, c);
                }
            }
            ElementKind::Histogram {
                edges,
                counts,
                base,
                ..
            } => {
                let tops = tops(counts, base.as_deref());
                for (k, e) in edges.windows(2).enumerate() {
                    if counts[k] == 0.0 {
                        continue;
                    }
                    let b = base.as_ref().map_or(0.0, |b| b[k]);
                    self.rect(at(e[0], b), at(e[1], tops[k]));
                }
            }
            ElementKind::Box {
                positions,
                stats,
                width,
                ..
            } => {
                let bw = box_width(positions, *width);
                for (p, s) in positions.iter().zip(stats) {
                    let (l, c, r) = (xa.u(p - bw / 2.0), xa.u(*p), xa.u(p + bw / 2.0));
                    let (cl, cr) = (xa.u(p - bw / 4.0), xa.u(p + bw / 4.0));
                    let (q1, q3) = box_body(ya, s.q1, s.q3);
                    let [lw, med, hw] = [s.low_whisker, s.median, s.high_whisker].map(|v| ya.u(v));
                    let body = vec![pu(l, q1), pu(r, q1), pu(r, q3), pu(l, q3), pu(l, q1)];
                    self.rings.push(body.clone());
                    self.lines.push(body);
                    self.lines.push(vec![pu(c, q1), pu(c, lw)]);
                    self.lines.push(vec![pu(c, q3), pu(c, hw)]);
                    self.lines.push(vec![pu(cl, lw), pu(cr, lw)]);
                    self.lines.push(vec![pu(cl, hw), pu(cr, hw)]);
                    self.lines.push(vec![pu(l, med), pu(r, med)]);
                    self.lines
                        .push(s.outliers.iter().map(|o| pu(c, ya.u(*o))).collect());
                }
            }
            ElementKind::Violin {
                positions,
                densities,
            } => {
                let half = VIOLIN_WIDTH * spacing(positions) / 2.0;
                for (p, d) in positions.iter().zip(densities) {
                    let widest = d.density.iter().copied().fold(0.0, f64::max);
                    if widest <= 0.0 {
                        continue;
                    }
                    let side = |sign: f64, v: f64, dd: f64| at(p + sign * half * dd / widest, v);
                    let mut ring: Vec<(f64, f64)> = d
                        .values
                        .iter()
                        .zip(&d.density)
                        .map(|(v, dd)| side(1.0, *v, *dd))
                        .collect();
                    ring.extend(
                        d.values
                            .iter()
                            .zip(&d.density)
                            .rev()
                            .map(|(v, dd)| side(-1.0, *v, *dd)),
                    );
                    self.rings.push(ring.clone());
                    self.lines.push(ring);
                }
            }
            ElementKind::Rule { orientation, value } => match orientation {
                Orientation::Horizontal => {
                    let y = h * (1.0 - ya.share(ya.u(*value)));
                    self.lines.push(vec![(0.0, y), (w, y)]);
                }
                Orientation::Vertical => {
                    let x = w * xa.share(xa.u(*value));
                    self.lines.push(vec![(x, 0.0), (x, h)]);
                }
            },
            ElementKind::Polygons { rings, .. } => {
                for ring in rings.iter().flatten() {
                    let mut l: Vec<(f64, f64)> = ring.iter().map(|[x, y]| at(*x, *y)).collect();
                    if let Some(first) = l.first().copied() {
                        l.push(first);
                    }
                    self.rings.push(l.clone());
                    self.lines.push(l);
                }
            }
            ElementKind::Polygon { paths } => {
                for ring in paths {
                    let mut l: Vec<(f64, f64)> = ring.iter().map(|[x, y]| at(*x, *y)).collect();
                    if let Some(first) = l.first().copied() {
                        l.push(first);
                    }
                    self.rings.push(l.clone());
                    self.lines.push(l);
                }
            }
            ElementKind::Arrow {
                x,
                y,
                x_from,
                y_from,
                head,
                head_length,
                head_width,
                body,
                ..
            } => {
                let (tail, tip) = (at(*x_from, *y_from), at(*x, *y));
                self.lines.push(vec![tail, tip]);
                // what matplotlib's badness does not see: the head and the body
                let (length, width) = match body {
                    Some(w) => (
                        head_length.unwrap_or(3.0 * w),
                        head_width.unwrap_or(3.0 * w),
                    ),
                    None if *head == ArrowHead::None => (0.0, 0.0),
                    None => (
                        head_length.unwrap_or(0.4 * fonts.tick),
                        head_width.unwrap_or(0.4 * fonts.tick),
                    ),
                };
                let r = length.max(width / 2.0);
                if r > 0.0 {
                    self.field((tip.0 - r, tip.1 - r), (tip.0 + r, tip.1 + r));
                }
                if let Some(w) = body {
                    let (dx, dy) = (tip.0 - tail.0, tip.1 - tail.1);
                    let l = dx.hypot(dy);
                    if l > 0.0 && l.is_finite() {
                        let (nx, ny) = (-dy / l * w / 2.0, dx / l * w / 2.0);
                        let corner = |p: (f64, f64), s: f64| (p.0 + s * nx, p.1 + s * ny);
                        let ring = vec![
                            corner(tail, 1.0),
                            corner(tip, 1.0),
                            corner(tip, -1.0),
                            corner(tail, -1.0),
                            corner(tail, 1.0),
                        ];
                        self.rings.push(ring);
                    }
                }
            }
            ElementKind::Text {
                x: Some(x),
                y: Some(y),
                text,
                anchor,
                size,
                weight,
                family,
                rotation,
                baseline,
                ..
            } => {
                let p = at(*x, *y);
                if !(p.0.is_finite() && p.1.is_finite()) {
                    return;
                }
                let look = TextLook {
                    size: size.unwrap_or(fonts.tick),
                    weight: *weight,
                    family: *family,
                    color: String::new(),
                    opacity: 1.0,
                    anchor: *anchor,
                    baseline: baseline.unwrap_or(VerticalAnchor::Center),
                    rotation: *rotation,
                };
                let block = rich::block_size(text, look.size, *weight, *family);
                let (bx, by, bw, bh) = rich::place(p, block, &look, 0.0).bounds;
                self.boxes.push((bx, by, bx + bw, by + bh));
            }
            // the colours of a field, which matplotlib's badness does not see
            ElementKind::Heatmap { .. } => self.fields.push((0.0, 0.0, w, h)),
            ElementKind::Contour { x, y, .. } => {
                let span = |v: &[f64]| {
                    v.iter()
                        .filter(|v| v.is_finite())
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                            (a.min(*v), b.max(*v))
                        })
                };
                let ((xl, xh), (yl, yh)) = (span(x), span(y));
                self.field(at(xl, yl), at(xh, yh));
            }
            ElementKind::Image { extent, .. } => {
                self.field(at(extent[0], extent[2]), at(extent[1], extent[3]));
            }
            ElementKind::Text { .. } => {}
        }
    }

    /// Adds the box of the colours of a field between two corners, in any order.
    fn field(&mut self, a: (f64, f64), b: (f64, f64)) {
        if [a.0, a.1, b.0, b.1].iter().all(|v| v.is_finite()) {
            self.fields
                .push((a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)));
        }
    }

    /// Adds the box of a rectangle between two corners, in any order.
    fn rect(&mut self, a: (f64, f64), b: (f64, f64)) {
        if [a.0, a.1, b.0, b.1].iter().all(|v| v.is_finite()) {
            self.boxes
                .push((a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)));
        }
    }
}

/// How far the marks of an element reach beyond their vertices in pixels: half its line, its
/// marker with its edge, and the lines and caps of its error bars.
fn reach(e: &crate::spec::Element) -> f64 {
    let style = &e.style;
    let line = style.line.as_ref().map_or(0.0, |l| l.width / 2.0);
    let marker = if style.marker.kind == crate::spec::MarkerType::None {
        0.0
    } else {
        (style.marker.size + style.marker.edge_width) / 2.0
    };
    let errors = match &e.kind {
        ElementKind::Curve {
            error_cap,
            error_width,
            ..
        } => (error_cap / 2.0).max(error_width.unwrap_or(1.0) / 2.0),
        _ => 0.0,
    };
    line.max(marker).max(errors)
}

/// The filled areas between two series over x as closed rings, one per run of points where x
/// and both series are shown, as the area is drawn: a gap, a value the axes cannot show, ends a
/// ring.
fn filled(
    x: &[f64],
    lower: &[f64],
    upper: &[f64],
    at: &impl Fn(f64, f64) -> (f64, f64),
) -> Vec<Vec<(f64, f64)>> {
    // the points of a run on the upper and on the lower series
    type Run = Vec<((f64, f64), (f64, f64))>;
    let ok = |p: (f64, f64)| p.0.is_finite() && p.1.is_finite();
    let mut rings = Vec::new();
    let mut run: Run = Vec::new();
    let mut close = |run: &mut Run| {
        if run.len() >= 2 {
            let mut ring: Vec<(f64, f64)> = run.iter().map(|(u, _)| *u).collect();
            ring.extend(run.iter().rev().map(|(_, l)| *l));
            ring.push(ring[0]);
            rings.push(ring);
        }
        run.clear();
    };
    for ((a, l), u) in x.iter().zip(lower).zip(upper) {
        let (pu, pl) = (at(*a, *u), at(*a, *l));
        if ok(pu) && ok(pl) {
            run.push((pu, pl));
        } else {
            close(&mut run);
        }
    }
    close(&mut run);
    rings
}

/// Whether a closed ring contains a point (the even-odd rule); vertices which are not finite
/// break nothing and count nothing.
fn contains(ring: &[(f64, f64)], (px, py): (f64, f64)) -> bool {
    let mut inside = false;
    for w in ring.windows(2) {
        let ((x1, y1), (x2, y2)) = (w[0], w[1]);
        if !(x1.is_finite() && y1.is_finite() && x2.is_finite() && y2.is_finite()) {
            continue;
        }
        if (y1 > py) != (y2 > py) && px < x1 + (py - y1) * (x2 - x1) / (y2 - y1) {
            inside = !inside;
        }
    }
    inside
}

/// The closed path between two series over x, along `upper` and back along `lower`, as
/// matplotlib's path of `fill_between`.
fn between(
    x: &[f64],
    lower: &[f64],
    upper: &[f64],
    at: &impl Fn(f64, f64) -> (f64, f64),
) -> Vec<(f64, f64)> {
    let mut path: Vec<(f64, f64)> = x.iter().zip(upper).map(|(a, u)| at(*a, *u)).collect();
    path.extend(x.iter().zip(lower).rev().map(|(a, l)| at(*a, *l)));
    if let Some(first) = path.first().copied() {
        path.push(first);
    }
    path
}

/// Whether the segment from `a` to `b` meets the rectangle `r` (matplotlib's
/// `segment_intersects_rectangle`, a test of separating axes).
fn segment_meets(a: (f64, f64), b: (f64, f64), r: &Rect) -> bool {
    let (cx, cy) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
    let (w, h) = (r.width, r.height);
    let ((x1, y1), (x2, y2)) = (a, b);
    (x1 + x2 - 2.0 * cx).abs() < (x1 - x2).abs() + w
        && (y1 + y2 - 2.0 * cy).abs() < (y1 - y2).abs() + h
        && 2.0 * ((x1 - cx) * (y1 - y2) - (y1 - cy) * (x1 - x2)).abs()
            < w * (y1 - y2).abs() + h * (x1 - x2).abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn badness_counts_as_matplotlib() {
        let ink = Ink {
            // a line with two vertices in the frame, one crossing it, one beside it
            lines: vec![
                vec![(1.0, 1.0), (2.0, 2.0), (20.0, 2.0)],
                vec![(-5.0, 5.0), (15.0, 5.0)],
                vec![(30.0, 30.0), (40.0, 40.0)],
            ],
            // a box overlapping the frame and one touching its edge
            boxes: vec![(8.0, 8.0, 12.0, 12.0), (10.0, 0.0, 12.0, 4.0)],
            ..Ink::default()
        };
        // 2 vertices, 1 box and 2 lines
        assert_eq!(ink.badness(&rect(0.0, 0.0, 10.0, 10.0)), 5);
        assert_eq!(ink.badness(&rect(50.0, 50.0, 5.0, 5.0)), 0);
    }

    #[test]
    fn a_frame_covers_what_badness_misses() {
        let r = rect(0.0, 0.0, 10.0, 10.0);
        // a marker beside the frame within its reach, an error bar through it and a band
        // around it
        let marker = Ink {
            lines: vec![vec![(11.0, 5.0)]],
            reach: 3.0,
            ..Ink::default()
        };
        assert_eq!(marker.badness(&r), 0);
        assert!(marker.covers(&r));
        assert!(
            !Ink {
                reach: 0.5,
                ..marker
            }
            .covers(&r)
        );
        let whisker = Ink {
            whiskers: vec![vec![(5.0, -20.0), (5.0, 30.0)]],
            ..Ink::default()
        };
        assert!(whisker.covers(&r));
        let band = Ink {
            rings: vec![vec![
                (-50.0, -50.0),
                (50.0, -50.0),
                (50.0, 50.0),
                (-50.0, 50.0),
                (-50.0, -50.0),
            ]],
            ..Ink::default()
        };
        assert_eq!(band.badness(&r), 0);
        assert!(band.covers(&r));
        assert!(!band.covers(&rect(60.0, 60.0, 10.0, 10.0)));
        let field = Ink {
            fields: vec![(0.0, 0.0, 100.0, 100.0)],
            ..Ink::default()
        };
        assert!(field.covers(&r));
    }

    #[test]
    fn the_segments_of_an_undrawn_line_are_no_data() {
        // markers at two corners and the segment between them through the frame
        let r = rect(40.0, 40.0, 20.0, 20.0);
        let drawn = Ink {
            lines: vec![vec![(0.0, 0.0), (100.0, 100.0)]],
            ..Ink::default()
        };
        assert!(drawn.covers(&r));
        let markers = Ink {
            undrawn: vec![0],
            ..drawn
        };
        assert!(!markers.covers(&r));
        assert!(markers.covers(&rect(90.0, 90.0, 20.0, 20.0)));
    }

    #[test]
    fn a_band_with_a_gap_is_two_areas() {
        let at = |x: f64, y: f64| (x * 10.0, 100.0 - y * 10.0);
        let rings = filled(
            &[0.0, 1.0, 2.0, 3.0, 4.0],
            &[0.0, 0.0, f64::NAN, 0.0, 0.0],
            &[5.0, 5.0, 5.0, 5.0, 5.0],
            &at,
        );
        assert_eq!(rings.len(), 2);
        let ink = Ink {
            rings,
            ..Ink::default()
        };
        // inside the first area, inside the second, and in the gap between them
        assert!(ink.covers(&rect(2.0, 70.0, 2.0, 2.0)));
        assert!(ink.covers(&rect(32.0, 70.0, 2.0, 2.0)));
        assert!(!ink.covers(&rect(15.0, 70.0, 10.0, 2.0)));
    }

    #[test]
    fn a_segment_beside_a_frame_misses_it() {
        let r = rect(0.0, 0.0, 10.0, 10.0);
        assert!(segment_meets((-5.0, 5.0), (15.0, 5.0), &r));
        assert!(segment_meets((2.0, 2.0), (3.0, 3.0), &r));
        assert!(!segment_meets((11.0, 0.0), (20.0, 9.0), &r));
    }
}
