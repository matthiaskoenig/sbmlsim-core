//! The renderer: a figure of the spec in, one SVG string out.
//!
//! A plot is one Charton chart (decision (a) of the spike): the crate resolves the axes
//! ([`axis`]), prepares the layers of the elements ([`marks`]) and lets Charton lay out the
//! panel and draw the axes and the marks through the writer of [`crate::svg`], which groups the
//! layers of every element. A plot is prepared first ([`prepare`]: its axes resolved, the
//! depth of everything around its panel measured), then the figure lays its plots out
//! ([`crate::layout`]) and every plot is drawn with its panel where the layout puts it
//! ([`render_plot`]); the elements of a right y axis are drawn by an overlay chart over the
//! same panel and the axis by the crate ([`right_axis`]), the legends by the crate ([`legend`]).

pub(crate) mod annot;
pub(crate) mod axis;
pub(crate) mod contour;
pub(crate) mod cut;
pub(crate) mod heatmap;
pub(crate) mod legend;
pub(crate) mod marks;
pub(crate) mod polygons;
pub(crate) mod rich;
pub(crate) mod right_axis;
pub(crate) mod stats_marks;
pub(crate) mod top_axis;

use std::fmt::Write as _;

use charton::prelude::*;

use crate::layout::{self, LegendOwner, PAD, Rect};
use crate::spec::{AxisScale, ColorBarPlacement, Element, Figure, Fonts, Plot, YAxisRef};
use crate::svg::{
    self, AxisHooks, ElementTag, FONT_FAMILY, GROUPS_SLOT, GridLines, ID_PLACEHOLDER,
    MULTIPLIER_GAP, PanelProbe, PlotHooks, PlotWriter, Stack, escape, text_lines, theme,
};
use crate::text::{extra_lines, label_extent, label_height, label_width, widest_line};
use axis::{ResolvedAxis, TickRoom, axis_title};
use heatmap::ColorBarLayout;
use right_axis::RightAxis;

/// The anchors of the colour ramp of sbmlsim-web (`RAMP` of `plot.ts`): viridis over its first
/// 85 %, from which the colours of the series are read.
const RAMP: [[f64; 3]; 6] = [
    [68.0, 1.0, 84.0],
    [72.0, 40.0, 120.0],
    [62.0, 73.0, 137.0],
    [49.0, 103.0, 142.0],
    [38.0, 130.0, 142.0],
    [30.0, 156.0, 137.0],
];

/// The colour of the series at `index` of `count`, `seriesColour` of sbmlsim-web: the colour the
/// renderer gives the element `index` of the `count` cycled elements of a plot without a colour.
///
/// The share `index / (count - 1)` is read between the two anchors of the ramp around it, mixed
/// in sRGB as the `color-mix` of the web app with its percentage rounded to two decimals, and
/// written as `#rrggbb`.
#[must_use]
pub fn series_color(index: usize, count: usize) -> String {
    let share = if count > 1 {
        index as f64 / (count - 1) as f64
    } else {
        0.0
    };
    let at = share.clamp(0.0, 1.0) * (RAMP.len() - 1) as f64;
    let first = (at.floor() as usize).min(RAMP.len() - 2);
    let part = at - first as f64;
    let rgb = if part <= 0.0 {
        RAMP[first]
    } else if part >= 1.0 {
        RAMP[first + 1]
    } else {
        let keep = ((1.0 - part) * 10000.0).round() / 10000.0;
        let (a, b) = (RAMP[first], RAMP[first + 1]);
        [0, 1, 2].map(|k| a[k] * keep + b[k] * (1.0 - keep))
    };
    let byte = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        byte(rgb[0]),
        byte(rgb[1]),
        byte(rgb[2])
    )
}

/// The colour of every element of a plot: its own, else the next of the cycle by its position
/// among the cycled elements without a colour, else the text colour.
fn element_colors(elements: &[Element]) -> Vec<String> {
    let count = elements
        .iter()
        .filter(|e| e.style.color.is_none() && marks::cycled(e))
        .count();
    let mut next = 0;
    elements
        .iter()
        .map(|e| match &e.style.color {
            Some(c) => c.clone(),
            None if marks::cycled(e) => {
                next += 1;
                series_color(next - 1, count)
            }
            None => marks::UNCYCLED.to_string(),
        })
        .collect()
}

/// One plot drawn into its canvas.
pub(crate) struct PlotSvg {
    /// The drawing, in the coordinates of its canvas.
    pub body: String,
    /// Its definitions (clip paths, gradients).
    pub defs: String,
}

/// The length of a tick mark in pixels.
pub(crate) const TICK_LENGTH: f64 = 5.0;
/// The gap between a tick mark and its label in pixels.
pub(crate) const TICK_LABEL_PADDING: f64 = 3.0;
/// The gap between the tick labels and the title of an axis in pixels (Charton's default).
pub(crate) const TITLE_GAP: f64 = 10.0;
/// The pixels Charton adds past the tick labels of an axis it lays out, the left and the
/// bottom one, to the band it reserves (its `EDGE_BUFFER`): the band of a tick label is its
/// tick mark, the padding, the label unrotated and this buffer.
pub(crate) const CHARTON_EDGE: f64 = 4.0;

/// The shares of the ticks of an axis along it, for its grid lines: of the major ticks of a
/// log axis (since 0.33.0), as matplotlib's grid.
fn grid_shares(axis: &ResolvedAxis) -> Vec<f64> {
    if let Some(marks) = axis.mark_shares() {
        return marks
            .into_iter()
            .filter(|(_, major)| *major)
            .map(|(t, _)| t)
            .collect();
    }
    axis.tick_coordinates()
        .iter()
        .map(|(u, _)| axis.share(*u))
        .collect()
}

/// The ticks of an axis as coordinates with their labels.
type TickLabels = Vec<(f64, String)>;

/// The labels of the ticks of an axis as Charton gets them: empty when they are hidden.
///
/// An axis without tick labels and tick marks has no ticks for Charton (since 0.33.0), so it
/// reserves no room for them: the thin rows of a grid of such axes keep their panels.
fn tick_labels(a: &ResolvedAxis, axis: &crate::spec::Axis) -> TickLabels {
    if !axis.ticks_visible && !axis.marks_visible() {
        return Vec::new();
    }
    let visible = axis.ticks_visible;
    a.tick_coordinates()
        .into_iter()
        .map(|(u, l)| (u, if visible { l } else { String::new() }))
        .collect()
}

/// The room a multiplier of the tick labels of a y axis takes above the panel: its line and
/// [`MULTIPLIER_GAP`].
pub(crate) fn multiplier_room(fonts: &Fonts) -> f64 {
    fonts.y_tick() + MULTIPLIER_GAP
}

/// The labels Charton is given for tick labels: the widest line of each without its
/// superscripts, which it measures and places, with the label the writer writes.
fn given_labels(
    labels: &[(f64, String)],
    size: f64,
    weight: crate::spec::FontWeight,
) -> Vec<(String, String)> {
    labels
        .iter()
        .map(|(_, l)| (widest_line(l, size, weight), l.clone()))
        .collect()
}

/// How one axis is laid out: its hooks for the writer and its depth.
#[derive(Debug, Clone)]
struct AxisLayout {
    hooks: AxisHooks,
    /// The pixels from the spine to the far side of the title (or of the tick labels without a
    /// title), measured in Inter.
    depth: f64,
}

/// Lays out an axis over its tick labels: the bottom axis when `bottom`, else the left one.
///
/// The crate measures the rotated labels with the Inter table of the tick weight; Charton gets
/// them unrotated and no title, and the writer rotates the labels and draws the title at the
/// Inter depth, the lines of a title of several lines stacked outwards.
fn axis_layout(
    axis: &crate::spec::Axis,
    resolved: &ResolvedAxis,
    labels: &[(f64, String)],
    fonts: &Fonts,
    bottom: bool,
) -> AxisLayout {
    let multiplier = resolved.multiplier.as_deref();
    // the colours of the labels, by the index of their ticks
    let label_colors = match &axis.tick_label_color {
        Some(colors) => resolved
            .tick_coordinates_indexed()
            .into_iter()
            .map(|(k, _, _)| {
                // a category is its position, which a cut axis does not start at
                let index = match resolved.transform {
                    axis::Transform::Category => resolved.ticks[k].0 as usize,
                    _ => k,
                };
                colors.of(index).map(str::to_string)
            })
            .collect(),
        None => Vec::new(),
    };
    let angle = axis.tick_rotation;
    let tick = if bottom { fonts.tick } else { fonts.y_tick() };
    // the weight of the tick labels and the size of the title of the axis (since 0.34.0)
    let (weight, title_size) = (axis.tick_weight_of(fonts), axis.label_size_of(fonts));
    // the room of the tick labels, a label of its width on one line (since 0.66.0)
    let room = axis
        .tick_label_room
        .map(|w| label_extent(w, tick, angle, bottom));
    let inter = labels
        .iter()
        .map(|(_, l)| {
            label_extent(
                label_width(l, tick, weight),
                label_height(l, tick),
                angle,
                bottom,
            )
        })
        .fold(room.unwrap_or(0.0), f64::max);
    let name = axis_title(axis);
    let title_room = if axis.label_visible && !name.is_empty() {
        TITLE_GAP + title_size + extra_lines(&name, title_size)
    } else {
        0.0
    };
    let title_text = (axis.label_visible && !name.is_empty()).then_some(name);
    // hidden tick labels take no room, hidden tick marks neither (since 0.33.0), unless the
    // axis keeps the room of its tick labels (since 0.66.0)
    let labels_depth = match (axis.marks_visible(), axis.ticks_visible || room.is_some()) {
        (_, true) => TICK_LENGTH + TICK_LABEL_PADDING + inter,
        (true, false) => TICK_LENGTH,
        (false, false) => 0.0,
    };
    // the multiplier of the bottom axis goes below its tick labels at its right end, and the
    // title below its line (since 0.79.0), so a title as wide as a narrow axis never runs into
    // it (that of a left axis above the panel, see `prepare`)
    let multiplier = multiplier
        .filter(|_| axis.ticks_visible)
        .map(str::to_string);
    let title_room = match &multiplier {
        Some(_) if bottom && title_room > 0.0 => title_room + tick + MULTIPLIER_GAP,
        Some(_) if bottom => TITLE_GAP + tick,
        _ => title_room,
    };
    AxisLayout {
        hooks: AxisHooks {
            labels_hidden: !axis.ticks_visible,
            marks_hidden: !axis.marks_visible(),
            line_hidden: !axis.line_visible,
            tick_size: tick,
            tick_weight: weight,
            label_angle: -angle,
            title: title_text,
            title_size,
            labels_depth,
            labels: given_labels(labels, tick, weight),
            multiplier,
            label_colors,
            marks: resolved.mark_shares(),
            reversed: resolved.reverse,
        },
        depth: labels_depth + title_room,
    }
}

/// Pixels on the four sides of a panel.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Sides {
    /// Above.
    pub top: f64,
    /// Right.
    pub right: f64,
    /// Below.
    pub bottom: f64,
    /// Left.
    pub left: f64,
}

/// A plot before it is placed: its axes resolved over its data, and the room everything
/// around its panel takes.
pub(crate) struct Prepared {
    /// The panel size (width, height) the plot was prepared for.
    pub panel: (f64, f64),
    /// The x axis.
    pub xa: ResolvedAxis,
    /// The left y axis.
    pub ya: ResolvedAxis,
    /// The right y axis.
    pub y2a: Option<ResolvedAxis>,
    x_labels: TickLabels,
    y_labels: TickLabels,
    xl: AxisLayout,
    yl: AxisLayout,
    right: Option<RightAxis>,
    /// The top axis (since 0.33.0).
    top: Option<top_axis::TopAxis>,
    /// The colour bars laid out.
    pub bars: Vec<ColorBarLayout>,
    /// The room of the bar of the plot above its row, 0 without one (since 0.31.0).
    pub top_bar: f64,
    /// The room of the bar of the plot below its row, 0 without one (since 0.34.0).
    pub bottom_bar: f64,
    grid: GridLines,
    /// The colour of every element.
    pub colors: Vec<String>,
    /// Charton's bands around the panel of the chart with margins of 0: what it reserves for
    /// its axes and the plot title.
    bands: Sides,
    /// The room around the panel: the axes measured in Inter (at least Charton's bands), the
    /// plot title, the right axis, the colour bar and the last tick label of the x axis.
    pub depth: Sides,
}

/// Prepares a plot whose panel is expected to be `panel` (width, height) pixels: resolves its
/// axes with a tick count for that size and measures its depths.
pub(crate) fn prepare(figure: &Figure, plot: &Plot, panel: (f64, f64)) -> Prepared {
    let fonts = &figure.fonts;
    let (panel_width, panel_height) = panel;
    // the axes, a linear one as the categories of a heatmap
    let (x_axis, y_axis) = heatmap::plot_axes(plot);
    let (x_axis, y_axis) = (x_axis.as_ref(), y_axis.as_ref());
    // the values of the series beyond the ends the spec gives the x axis are not drawn, so
    // they are no values of the axes either
    let ends = cut::XEnds::of(x_axis);
    let log = |a: Option<&crate::spec::Axis>| a.is_some_and(|a| a.scale == AxisScale::Log);
    let (mut ext, mut ext2) = (marks::Extent::default(), marks::Extent::default());
    for e in &plot.elements {
        match e.axis {
            YAxisRef::Y => marks::extent(e, &mut ext, ends.map(|x| (x, log(Some(y_axis))))),
            YAxisRef::Y2 => marks::extent(e, &mut ext2, ends.map(|x| (x, log(plot.y2.as_ref())))),
        }
    }
    ext.xs.extend_from_slice(&ext2.xs);
    ext.x_sticky.extend_from_slice(&ext2.x_sticky);
    let bars: Vec<ColorBarLayout> = plot
        .color_bars()
        .iter()
        .map(|b| {
            let along = match b.placement {
                ColorBarPlacement::Right | ColorBarPlacement::Panel => panel_height,
                ColorBarPlacement::Inset | ColorBarPlacement::Strip => panel_width,
                ColorBarPlacement::Top | ColorBarPlacement::Bottom => figure.width,
            };
            heatmap::colorbar_layout(b, fonts, along)
        })
        .collect();
    let (x_room, y_room) = (TickRoom::x(fonts.tick), TickRoom::y(fonts.y_tick()));
    let xa = axis::resolve(
        x_axis,
        &ext.xs,
        (None, false),
        &ext.x_sticky,
        panel_width,
        x_room,
    );
    let ya = axis::resolve(
        y_axis,
        &ext.ys,
        (Some(&ext.y_errors), ext.floorable()),
        &ext.y_sticky,
        panel_height,
        y_room,
    );
    // an aspect widens the limits of one axis for this panel
    let (xa, ya) = match plot.aspect {
        Some(aspect) => axis::with_aspect(
            (x_axis, y_axis),
            (xa, ya),
            aspect.ratio(),
            panel,
            (x_room, y_room),
        ),
        None => (xa, ya),
    };
    let y2a = plot.y2.as_ref().map(|a| {
        axis::resolve(
            a,
            &ext2.ys,
            (Some(&ext2.y_errors), ext2.floorable()),
            &ext2.y_sticky,
            panel_height,
            y_room,
        )
    });
    let right = plot
        .y2
        .as_ref()
        .zip(y2a.as_ref())
        .map(|(a, r)| right_axis::layout(a, r, fonts));
    let top = plot
        .x2
        .as_ref()
        .map(|a| top_axis::layout(a, &xa, panel_width, fonts));
    let x_labels = tick_labels(&xa, x_axis);
    let y_labels = tick_labels(&ya, y_axis);
    let mut xl = axis_layout(x_axis, &xa, &x_labels, fonts, true);
    let mut yl = axis_layout(y_axis, &ya, &y_labels, fonts, false);
    // a frame replaces the lines of the axes (since 0.33.0)
    if plot.frame.is_some() {
        xl.hooks.line_hidden = true;
        yl.hooks.line_hidden = true;
    }
    // the last tick label of an unrotated x axis reaches half its width past the panel, and
    // so does the room of its tick labels (since 0.66.0)
    let overhang = match x_labels.last() {
        Some((_, l)) if x_axis.tick_rotation == 0.0 => {
            label_width(l, fonts.tick, x_axis.tick_weight_of(fonts)) / 2.0
        }
        _ => 0.0,
    };
    let overhang = match x_axis.tick_label_room {
        Some(w) if x_axis.tick_rotation == 0.0 => overhang.max(w / 2.0),
        _ => overhang,
    };
    let grid = GridLines {
        x: if x_axis.grid {
            grid_shares(&xa)
        } else {
            Vec::new()
        },
        y: if y_axis.grid {
            grid_shares(&ya)
        } else {
            Vec::new()
        },
    };
    // Charton's bands: a chart of the scaffold alone with margins of 0 in a canvas larger than
    // the panel, through a backend which only records the panel
    let (w, h) = (panel_width.max(1.0) + 400.0, panel_height.max(1.0) + 400.0);
    let bands = match marks::build(&[], &[], fonts, (&xa, &ya), panel, YAxisRef::Y) {
        Ok(layers) => {
            let mut chart = frame(
                layers.chart,
                figure,
                plot,
                (&xa, &ya),
                (x_labels.clone(), y_labels.clone()),
                (w.ceil(), h.ceil()),
                Sides::default(),
            );
            let mut probe = PanelProbe::default();
            match (chart.render(&mut probe), probe.panel) {
                (Ok(()), Some(p)) => Sides {
                    top: p.y,
                    right: w.ceil() - p.x - p.width,
                    bottom: h.ceil() - p.y - p.height,
                    left: p.x,
                },
                _ => Sides::default(),
            }
        }
        Err(_) => Sides::default(),
    };
    let right_room = right.as_ref().map_or(0.0, |r| r.depth)
        + bars
            .iter()
            .filter(|b| b.placement == ColorBarPlacement::Right)
            .map(|b| b.room)
            .sum::<f64>();
    // a bar above the row takes room above the room of the plots of the row
    let row_bar = |placement: ColorBarPlacement| {
        bars.iter()
            .filter(|b| b.placement == placement)
            .map(|b| b.room)
            .fold(0.0, f64::max)
    };
    let (top_bar, bottom_bar) = (
        row_bar(ColorBarPlacement::Top),
        row_bar(ColorBarPlacement::Bottom),
    );
    // a plot title of several lines stacks its lines up from the line Charton places, into
    // room above the band Charton reserves for one line
    let title_lines = plot
        .title
        .as_deref()
        .map_or(0.0, |t| extra_lines(t, fonts.plot_title_size()));
    // the multiplier of a y axis goes above the panel
    let multiplied =
        yl.hooks.multiplier.is_some() || right.as_ref().is_some_and(|r| r.multiplier.is_some());
    let multiplier_top = if multiplied {
        multiplier_room(fonts)
    } else {
        0.0
    };
    // the room of the tick labels of the left and the bottom axis also keeps the band Charton
    // reserves for a label of its width, as for the labels it is given (since 0.66.1): the
    // label unrotated, so its width left of the panel and a line of the tick font below it
    let charton_band = |extent: f64| TICK_LENGTH + TICK_LABEL_PADDING + extent + CHARTON_EDGE;
    let left = match y_axis.tick_label_room {
        Some(r) => bands.left.max(charton_band(r)),
        None => bands.left,
    };
    let bottom = match x_axis.tick_label_room {
        Some(_) => bands.bottom.max(charton_band(fonts.tick)),
        None => bands.bottom,
    };
    let depth = Sides {
        top: bands.top + title_lines + multiplier_top + top.as_ref().map_or(0.0, |t| t.depth),
        right: bands.right.max(overhang).max(right_room),
        bottom: bottom.max(xl.depth),
        left: left.max(yl.depth),
    };
    // a plot of a bar in its panel draws nothing else, the room of the bar right of it
    // (since 0.33.0)
    let depth = match bars
        .iter()
        .find(|b| b.placement == ColorBarPlacement::Panel)
    {
        Some(b) => Sides {
            right: b.room,
            ..Sides::default()
        },
        None => depth,
    };
    Prepared {
        panel,
        colors: element_colors(&plot.elements),
        xa,
        ya,
        y2a,
        x_labels,
        y_labels,
        xl,
        yl,
        right,
        top,
        bars,
        top_bar,
        bottom_bar,
        grid,
        bands,
        depth,
    }
}

/// The tags of the element groups of a plot: a chart writes the groups of the elements of its
/// y axis `here`.
fn element_tags(plot: &Plot, here: YAxisRef) -> Vec<ElementTag> {
    plot.elements
        .iter()
        .map(|e| ElementTag {
            id: e.id.clone(),
            kind: kind_name(e),
            legend: e.legend_group().map(str::to_string),
            here: e.axis == here,
        })
        .collect()
}

/// The part of an element a group of the drawing holds (since 0.51.0): the element, the median
/// of a band drawn at its own `z`, which is a group of the band of its own, or the error bars of
/// a curve, which are drawn over the fills and beneath the lines and markers of their `z` (since
/// 0.60.0, see [`draw_order`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Part {
    /// The error bars of a curve (since 0.60.0).
    Errors,
    /// The element (all of it, but the median of a band drawn at its own `z` and the error bars
    /// of a curve).
    Element,
    /// The median of a band drawn at its own `z`.
    Median,
}

/// A group of the drawing, in the order of [`draw_order`]: an element by its position in the plot and the part of it.
pub(crate) type Slot = (usize, Part);

/// The `median_z` of a band with a median, the `z` its median is drawn at when it is not drawn
/// with the area (since 0.51.0); `None` for a band without a median, which draws none.
fn median_z(e: &Element) -> Option<f64> {
    match &e.kind {
        crate::spec::ElementKind::Band {
            median: Some(_),
            median_z,
            ..
        } => *median_z,
        _ => None,
    }
}

/// Whether an element draws error bars as a part of their own, [`Part::Errors`] (since 0.60.0):
/// a curve with errors of x or of y in the values of its axes. A curve drawn by the crate itself
/// (in fractions of the panel or not clipped, [`annot::raw_marks`]) draws its error bars with
/// its markers.
pub(crate) fn has_errors(e: &Element) -> bool {
    matches!(
        &e.kind,
        crate::spec::ElementKind::Curve { xerr, yerr, .. } if xerr.is_some() || yerr.is_some()
    ) && !annot::raw_marks(e)
}

/// The groups of the elements of a plot in their order: every element, before a curve with
/// error bars those error bars (since 0.60.0), and after a band whose median is drawn at its own
/// `z` that median (since 0.51.0).
fn slots(plot: &Plot, axis: Option<YAxisRef>) -> impl Iterator<Item = Slot> + '_ {
    plot.elements
        .iter()
        .enumerate()
        .filter(move |(_, e)| axis.is_none_or(|a| e.axis == a))
        .flat_map(|(i, e)| {
            has_errors(e)
                .then_some((i, Part::Errors))
                .into_iter()
                .chain(std::iter::once((i, Part::Element)))
                .chain(median_z(e).map(|_| (i, Part::Median)))
        })
}

/// Whether an element is a fill (since 0.60.0): a bar, an area, a band, a heatmap, a histogram,
/// a polygon, polygons, a violin, a box, an image or a filled contour, which a plot draws beneath
/// the error bars, lines and markers of its `z`, as matplotlib draws its patches (`zorder` 1)
/// beneath its lines (2). A curve, a rule, a text, an arrow and the lines of a contour are none.
fn is_fill(e: &Element) -> bool {
    use crate::spec::ElementKind as K;
    match &e.kind {
        K::Curve { .. } | K::Rule { .. } | K::Text { .. } | K::Arrow { .. } => false,
        K::Contour { filled, .. } => *filled,
        _ => true,
    }
}

/// Whether a part is the error bars of a curve outside of a `group` (since 0.60.0), which are
/// drawn in a layer of their own; those of a curve of a group are drawn with the group.
fn loose_errors(plot: &Plot, (i, part): Slot) -> bool {
    part == Part::Errors && plot.elements[i].group.is_none()
}

/// The layer of a part of an element within a `z` with error bars (since 0.60.0): 0 the fills,
/// 1 the error bars of the curves outside of a `group`, 2 the lines and markers and every other
/// part; the median of a band at its own `z` is a line. Every part of an element of a `group`
/// has the layer of the first element of its group, so the group is drawn as one.
fn layer(plot: &Plot, slot: Slot) -> u8 {
    let (i, part) = slot;
    if let Some(g) = plot.elements[i].group.as_deref() {
        let first = plot
            .elements
            .iter()
            .position(|e| e.group.as_deref() == Some(g))
            .unwrap_or(i);
        return if is_fill(&plot.elements[first]) { 0 } else { 2 };
    }
    if loose_errors(plot, slot) {
        1
    } else if part == Part::Element && is_fill(&plot.elements[i]) {
        0
    } else {
        2
    }
}

/// The elements of a plot in the order they are drawn (since 0.34.0): by their `z` (0 by
/// default, -1 for an image, which goes under the other elements as matplotlib's image of
/// `zorder` 0), those of the left and the right y axis together, on a tie the elements of the
/// left axis before those of the right one, each in their order. The median of a band with a
/// `median_z` is drawn at that `z` as an element of its own, on a tie in the order of the spec,
/// after its own band (since 0.51.0).
///
/// Within a `z` with the error bars of a curve outside of a `group` the parts are drawn in three
/// layers (since 0.60.0), as matplotlib draws its patches (`zorder` 1), the error bars of
/// `errorbar` (2) and its line and markers (2.1): first the fills ([`is_fill`]), then the error
/// bars of every curve, then the lines and markers and every other element, each layer in the
/// order above. So no fill covers an error bar and no error bar covers a line or a marker of its
/// `z`, whatever the order of the elements; the error bars of a curve of a lower `z` stay
/// beneath and those of a higher `z` over. A `z` without such error bars is drawn in the order
/// of before, so a figure without error bars, e.g. a drawing, draws its bytes of before. A
/// `group` is drawn as one, see [`grouped`].
pub(crate) fn draw_order(plot: &Plot) -> Vec<Slot> {
    let key = |(i, part): Slot| {
        let e = &plot.elements[i];
        match part {
            Part::Median => median_z(e).unwrap_or(0.0),
            Part::Errors | Part::Element => e.z.unwrap_or(match e.kind {
                crate::spec::ElementKind::Image { .. } => -1.0,
                _ => 0.0,
            }),
        }
    };
    let mut order: Vec<Slot> = slots(plot, None).collect();
    // the `z` (by their bits) whose parts are drawn in layers
    let layered: std::collections::BTreeSet<u64> = order
        .iter()
        .filter(|s| loose_errors(plot, **s))
        .map(|s| key(*s).to_bits())
        .collect();
    let layer_of = |s: Slot| {
        if layered.contains(&key(s).to_bits()) {
            layer(plot, s)
        } else {
            0
        }
    };
    order.sort_by(|a, b| {
        let (ea, eb) = (&plot.elements[a.0], &plot.elements[b.0]);
        key(*a)
            .total_cmp(&key(*b))
            .then(layer_of(*a).cmp(&layer_of(*b)))
            .then((ea.axis == YAxisRef::Y2).cmp(&(eb.axis == YAxisRef::Y2)))
            .then(a.cmp(b))
    });
    grouped(plot, order)
}

/// The order of the drawing with the elements of a group together (since 0.55.0): every group
/// at the place of its first part in `order` which is no error bars, its parts there in their
/// order, the error bars of its curves first (since 0.60.0), so a group is drawn as one: its
/// error bars do not take it beneath the elements before it, and no element is drawn between
/// its error bars and its markers. In a `z` drawn in layers the group is in the layer of its
/// first element (see [`layer`]).
fn grouped(plot: &Plot, order: Vec<Slot>) -> Vec<Slot> {
    let group = |(i, _): Slot| plot.elements[i].group.as_deref();
    if order.iter().all(|s| group(*s).is_none()) {
        return order;
    }
    let mut members: std::collections::BTreeMap<&str, Vec<Slot>> = Default::default();
    for s in &order {
        if let Some(g) = group(*s) {
            members.entry(g).or_default().push(*s);
        }
    }
    for parts in members.values_mut() {
        // stable: the error bars first, each part in its order
        parts.sort_by_key(|s| s.1 != Part::Errors);
    }
    let mut out = Vec::with_capacity(order.len());
    for s in order {
        match group(s) {
            Some(g) if s.1 != Part::Errors => {
                if let Some(parts) = members.remove(g) {
                    out.extend(parts);
                }
            }
            Some(_) => {}
            None => out.push(s),
        }
    }
    out
}

/// Whether a plot has an element of a group (since 0.55.0).
fn has_groups(plot: &Plot) -> bool {
    plot.elements.iter().any(|e| e.group.is_some())
}

/// The groups of the elements of a plot in the order of the drawing, those of an element of a
/// group in one `<g class="sbmlsim-group" data-element="<group>">` (since 0.55.0), which
/// [`draw_order`] puts together.
fn assemble(plot: &Plot, groups: Vec<(Slot, String)>) -> String {
    let mut all = String::new();
    let mut open: Option<&str> = None;
    for ((i, _), g) in groups {
        let group = plot.elements[i].group.as_deref();
        if group != open {
            if open.is_some() {
                all.push_str("</g>");
            }
            if let Some(id) = group {
                all.push_str("<g class=\"sbmlsim-group\" data-element=\"");
                escape(&mut all, id);
                all.push_str("\">");
            }
            open = group;
        }
        all.push_str(&g);
    }
    if open.is_some() {
        all.push_str("</g>");
    }
    all
}

/// Whether the elements of a plot are drawn in another order than the one of the charts, the
/// elements of the left axis and then those of the right one, each in their order.
fn reordered(plot: &Plot, order: &[Slot]) -> bool {
    let charts = slots(plot, Some(YAxisRef::Y)).chain(slots(plot, Some(YAxisRef::Y2)));
    !charts.eq(order.iter().copied())
}

/// A Charton chart whose integer canvas starts at `canvas` and the margins which put its panel
/// at `panel` (both in pixels of the figure), given the bands Charton reserves around it.
fn margins_for(canvas: Rect, panel: Rect, bands: Sides) -> ((f64, f64), Sides) {
    let size = (canvas.width.ceil().max(1.0), canvas.height.ceil().max(1.0));
    let (x, y) = (panel.x - canvas.x, panel.y - canvas.y);
    let margins = Sides {
        top: (y - bands.top).max(0.0),
        right: (size.0 - x - panel.width - bands.right).max(0.0),
        bottom: (size.1 - y - panel.height - bands.bottom).max(0.0),
        left: (x - bands.left).max(0.0),
    };
    (size, margins)
}

/// Draws one plot into its canvas, the rectangle of the figure its nested `<svg>` covers, with
/// its panel at `panel` (both in pixels of the figure); the ids it writes start with `prefix`.
pub(crate) fn render_plot(
    figure: &Figure,
    plot: &Plot,
    prep: &Prepared,
    canvas: Rect,
    panel: Rect,
    prefix: String,
    spans: &[Option<(f64, f64)>],
) -> PlotSvg {
    let fonts = &figure.fonts;
    // a plot of a bar in its panel draws the bar alone (since 0.33.0)
    if let Some(k) = prep
        .bars
        .iter()
        .position(|b| b.placement == ColorBarPlacement::Panel)
    {
        let local = Rect {
            x: panel.x - canvas.x,
            y: panel.y - canvas.y,
            ..panel
        };
        let bar = &plot.color_bars()[k];
        let layout = prep.bars[k].with_thickness(bar.thickness.unwrap_or(local.width));
        let (mut body, mut defs) = (String::new(), String::new());
        heatmap::draw_colorbar(&mut body, &mut defs, &prefix, k, bar, &layout, fonts, local);
        return PlotSvg { body, defs };
    }
    let (size, margins) = margins_for(canvas, panel, prep.bands);
    let local = Rect {
        x: panel.x - canvas.x,
        y: panel.y - canvas.y,
        ..panel
    };
    // the groups of the elements in the order of their `z` (since 0.34.0)
    let order = draw_order(plot);
    let capture = reordered(plot, &order) || has_groups(plot);
    let hooks = PlotHooks {
        layers: Vec::new(),
        elements: element_tags(plot, YAxisRef::Y),
        x: prep.xl.hooks.clone(),
        y: prep.yl.hooks.clone(),
        title_weight: fonts.label_weight,
        plot_title_weight: fonts.plot_title_weight(),
        title_gap: TITLE_GAP,
        grid: prep.grid.clone(),
        inset: plot.inset.is_some(),
        own_title: prep.top.is_some(),
        capture,
        mark_room: 0.0,
    };
    let built = marks::build(
        &plot.elements,
        &prep.colors,
        fonts,
        (&prep.xa, &prep.ya),
        (panel.width, panel.height),
        YAxisRef::Y,
    )
    .map(|layers| {
        let chart = frame(
            layers.chart,
            figure,
            plot,
            (&prep.xa, &prep.ya),
            (prep.x_labels.clone(), prep.y_labels.clone()),
            size,
            margins,
        );
        (chart, layers.info, layers.mark_room)
    });
    let (chart, (layers, mark_room), failed) = match built {
        Ok((chart, layers, room)) => (Some(chart), (layers, room), None),
        Err(e) => (None, (Vec::new(), 0.0), Some(e)),
    };
    let hooks = PlotHooks {
        layers,
        mark_room,
        ..hooks
    };
    let mut writer = PlotWriter::new(prefix.clone(), &hooks);
    let failed = match chart {
        Some(mut chart) => chart.render(&mut writer).err(),
        None => failed,
    };
    writer.finish();
    // the panel as Charton drew it, which the overlay of the right axis covers
    let drawn = writer.panel.map_or(local, |r| Rect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    });
    let mut body = writer.body;
    let mut defs = writer.defs;
    let mut groups = writer.groups;
    let mut bar_from = drawn.width;
    if let (Some(y2), Some(y2a), Some(right)) = (&plot.y2, &prep.y2a, &prep.right) {
        groups.extend(overlay(
            figure,
            plot,
            prep,
            (y2, y2a),
            size,
            drawn,
            &prefix,
            (&mut body, &mut defs, capture),
        ));
        right_axis::draw(&mut body, y2, y2a, right, fonts, drawn);
        bar_from += right.depth;
    }
    if capture {
        // the groups of both charts in the plot group of the primary one, in their order
        let rank = |i: Slot| order.iter().position(|o| *o == i).unwrap_or(usize::MAX);
        groups.sort_by_key(|(i, _)| rank(*i));
        let all = assemble(plot, groups);
        match body.find(GROUPS_SLOT) {
            Some(at) => body.replace_range(at..at + GROUPS_SLOT.len(), &all),
            None => body.push_str(&all),
        }
    }
    // the colour bars stacked right of the panel and the right axis in their order, and the
    // insets in the panel; a bar above the row is drawn by the figure
    for (k, (b, layout)) in plot.color_bars().iter().zip(&prep.bars).enumerate() {
        let at = match layout.placement {
            // a bar over several rows spans their panels (since 0.33.0)
            ColorBarPlacement::Right => {
                let (y, height) = match spans.get(k).copied().flatten() {
                    Some((top, h)) => (top - canvas.y, h),
                    None => (drawn.y, drawn.height),
                };
                Rect {
                    x: drawn.x + bar_from,
                    y,
                    width: 0.0,
                    height,
                }
            }
            ColorBarPlacement::Inset => {
                heatmap::inset_bar(layout, layout.inset_rect(b, drawn, fonts), fonts)
            }
            ColorBarPlacement::Strip => layout.strip_rect(b, drawn),
            ColorBarPlacement::Top | ColorBarPlacement::Bottom | ColorBarPlacement::Panel => {
                continue;
            }
        };
        heatmap::draw_colorbar(&mut body, &mut defs, &prefix, k, b, layout, fonts, at);
        if layout.placement == ColorBarPlacement::Right {
            bar_from += layout.room;
        }
    }
    // the top axis and the title of the plot above it (since 0.33.0)
    if let (Some(x2), Some(top)) = (&plot.x2, &prep.top) {
        top_axis::draw(&mut body, x2, top, fonts, drawn);
        if let Some(title) = plot.title.as_deref().filter(|t| !t.is_empty()) {
            let (tx, ty) = (drawn.x + drawn.width / 2.0, drawn.y - top.depth - TITLE_GAP);
            body.push_str("<g class=\"charton-title\"><text");
            svg::attr_num(&mut body, "x", tx);
            svg::attr_num(&mut body, "y", ty);
            svg::attr_num(&mut body, "font-size", fonts.plot_title_size());
            svg::attr_weight(&mut body, fonts.plot_title_weight());
            let _ = write!(
                body,
                " fill=\"{}\" text-anchor=\"middle\" dominant-baseline=\"text-after-edge\">",
                theme::FG
            );
            text_lines(
                &mut body,
                title,
                (tx, ty),
                fonts.plot_title_size(),
                Stack::Up,
                "text-after-edge",
            );
            body.push_str("</text></g>");
        }
    }
    // the frame of the panel over the marks (since 0.33.0), as matplotlib's spines
    if let Some(fr) = &plot.frame
        && fr.width > 0.0
    {
        body.push_str("<rect class=\"sbmlsim-frame\"");
        for (name, v) in [
            ("x", drawn.x),
            ("y", drawn.y),
            ("width", drawn.width),
            ("height", drawn.height),
        ] {
            svg::attr_num(&mut body, name, v);
        }
        body.push_str(" fill=\"none\"");
        svg::attr_css(
            &mut body,
            "stroke",
            fr.color.as_deref().unwrap_or(theme::FG_SOFT),
        );
        svg::attr_num(&mut body, "stroke-width", fr.width);
        body.push_str("/>");
    }
    if let Some(e) = failed {
        error_text(&mut body, canvas, &e.to_string());
    }
    PlotSvg { body, defs }
}

/// Draws the elements of the right y axis of a plot: a chart of the same canvas whose panel is
/// `panel`, the panel of the primary chart, without axes, grid and background (decision (b) of
/// the spike). Its writer writes the groups of these elements, the primary one leaves them out;
/// with `capture` it keeps them apart and gives them back, for the plot to order them with
/// those of the primary chart (since 0.34.0).
#[allow(clippy::too_many_arguments)]
fn overlay(
    figure: &Figure,
    plot: &Plot,
    prep: &Prepared,
    (y2, y2a): (&crate::spec::Axis, &ResolvedAxis),
    size: (f64, f64),
    panel: Rect,
    prefix: &str,
    (body, defs, capture): (&mut String, &mut String, bool),
) -> Vec<(Slot, String)> {
    let fonts = &figure.fonts;
    let hooks = PlotHooks {
        capture,
        layers: Vec::new(),
        elements: element_tags(plot, YAxisRef::Y2),
        grid: GridLines {
            x: Vec::new(),
            y: if y2.grid {
                grid_shares(y2a)
            } else {
                Vec::new()
            },
        },
        ..PlotHooks::default()
    };
    let zero = Expansion {
        mult: (0.0, 0.0),
        add: (0.0, 0.0),
    };
    let (x0, x1) = prep.xa.domain();
    let (y0, y1) = y2a.domain();
    let (w, h) = size;
    let built = marks::build(
        &plot.elements,
        &prep.colors,
        fonts,
        (&prep.xa, y2a),
        (panel.width, panel.height),
        YAxisRef::Y2,
    )
    .map(|layers| {
        let chart = layers
            .chart
            .with_size(w as u32, h as u32)
            .with_margins(
                panel.y / h,
                (w - panel.x - panel.width) / w,
                (h - panel.y - panel.height) / h,
                panel.x / w,
            )
            .with_x_domain(x0, x1)
            .with_x_expand(zero)
            .with_y_domain(y0, y1)
            .with_y_expand(zero)
            .configure_theme(|t| {
                t.with_show_axes(false)
                    .with_min_panel_size(1.0)
                    .with_grid(false)
                    .with_show_legend(false)
                    .with_background_color("none")
            });
        (chart, layers.info, layers.mark_room)
    });
    let (chart, layers, mark_room) = match built {
        Ok((chart, layers, room)) => (Some(chart), layers, room),
        Err(_) => (None, Vec::new(), 0.0),
    };
    let hooks = PlotHooks {
        layers,
        mark_room,
        ..hooks
    };
    let mut writer = PlotWriter::new(format!("{prefix}-o"), &hooks);
    if let Some(mut chart) = chart {
        let _ = chart.render(&mut writer);
    }
    writer.finish();
    body.push_str(&writer.body.replacen(GROUPS_SLOT, "", 1));
    defs.push_str(&writer.defs);
    writer.groups
}

/// Writes the message of a plot Charton could not draw.
fn error_text(body: &mut String, canvas: Rect, message: &str) {
    let _ = write!(
        body,
        "<text class=\"sbmlsim-error\" x=\"{}\" y=\"{}\" font-size=\"12\" fill=\"{}\">",
        PAD,
        canvas.height / 2.0,
        theme::FG
    );
    escape(body, message);
    body.push_str("</text>");
}

/// The name of the kind of an element, its class `sbmlsim-<kind>`.
fn kind_name(e: &Element) -> &'static str {
    use crate::spec::ElementKind::*;
    match e.kind {
        Curve { .. } => "curve",
        Band { .. } => "band",
        Area { .. } => "area",
        Bar { .. } => "bar",
        Box { .. } => "box",
        Violin { .. } => "violin",
        Histogram { .. } => "histogram",
        Heatmap { .. } => "heatmap",
        Text { .. } => "text",
        Rule { .. } => "rule",
        Polygon { .. } => "polygon",
        Polygons { .. } => "polygons",
        Arrow { .. } => "arrow",
        Contour { .. } => "contour",
        Image { .. } => "image",
    }
}

/// The Charton chart of the layers of a plot, of the canvas `size` with the margins `m`.
///
/// Charton gets the tick labels unrotated and no axis titles (see `axis_layout`); the writer
/// rotates the labels and draws the titles.
fn frame(
    chart: LayeredChart,
    figure: &Figure,
    plot: &Plot,
    (xa, ya): (&ResolvedAxis, &ResolvedAxis),
    (x_labels, y_labels): (TickLabels, TickLabels),
    (w, h): (f64, f64),
    m: Sides,
) -> LayeredChart {
    let fonts = &figure.fonts;
    let zero = Expansion {
        mult: (0.0, 0.0),
        add: (0.0, 0.0),
    };
    let (x0, x1) = xa.domain();
    let (y0, y1) = ya.domain();
    let (fg, soft) = (theme::FG, theme::FG_SOFT);
    let (tick, label, plot_title) = (fonts.tick, fonts.label, fonts.plot_title_size());
    let mut chart = chart
        .with_size(w as u32, h as u32)
        .with_margins(m.top / h, m.right / w, m.bottom / h, m.left / w)
        .with_x_domain(x0, x1)
        .with_x_expand(zero)
        .with_y_domain(y0, y1)
        .with_y_expand(zero)
        .with_x_ticks(proxies(x_labels, fonts.tick, plot.x.tick_weight_of(fonts)))
        .with_y_ticks(proxies(
            y_labels,
            fonts.y_tick(),
            plot.y.tick_weight_of(fonts),
        ))
        .with_x_label("")
        .with_y_label("")
        .configure_theme(move |t| {
            // the layout gives every panel its size, which Charton keeps however small
            // (its least panel of 100 pixels overlapped the plots of thin rows before 0.33.0)
            t.with_show_legend(false)
                .with_min_panel_size(1.0)
                .with_grid(false)
                .with_background_color(theme::BACKGROUND)
                .with_label_size(label)
                .with_label_color(fg)
                .with_tick_label_size(tick)
                .with_tick_label_color(soft)
                .with_axes_color(soft)
                .with_tick_color(soft)
                .with_axis_width(1.0)
                .with_tick_width(1.0)
                .with_tick_length(TICK_LENGTH)
                .with_tick_label_padding(TICK_LABEL_PADDING)
                .with_title_size(plot_title)
                .with_title_color(fg)
                .with_x_tick_label_angle(0.0)
                .with_y_tick_label_angle(0.0)
        });
    if let Some(t) = &plot.title {
        chart = chart.with_title(t.clone());
    }
    chart
}

/// The tick labels as Charton is given them: the widest line of each without its superscripts.
fn proxies(labels: TickLabels, size: f64, weight: crate::spec::FontWeight) -> TickLabels {
    labels
        .into_iter()
        .map(|(u, l)| (u, widest_line(&l, size, weight)))
        .collect()
}

/// FNV-1a of a text, for the id prefix of a figure.
fn fnv1a(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Renders a figure as SVG.
///
/// Every element of every plot is one group `<g data-element="<id>">`, with `data-legend` when
/// the element is in a legend group. The colours and font sizes are the light theme as
/// presentation attributes, with Charton's semantic classes on the axes and marks, so a host
/// page restyles the figure with a stylesheet. The same figure gives the same bytes natively
/// and in wasm.
pub fn render_svg(figure: &Figure) -> String {
    render_planned(figure, &layout::plan(figure))
}

/// Renders a figure as SVG on its plan, [`layout::plan`] of the same figure: a caller which also
/// needs the geometry of the figure plans it once and passes the plan to both.
pub(crate) fn render_planned(figure: &Figure, plan: &layout::Plan) -> String {
    // the name of the figure is its title as it is given, not as it is wrapped
    let name = figure
        .title
        .clone()
        .or_else(|| figure.plots.first().and_then(|p| p.title.clone()));
    // the figure with its titles wrapped at their boxes, as it was laid out (since 0.61.0)
    let wrapped = plan.titles.as_ref().map(|t| t.apply(figure));
    let figure = wrapped.as_ref().unwrap_or(figure);
    let fonts = &figure.fonts;
    let lay = &plan.layout;
    let mut defs = String::new();
    let mut plots = String::new();
    for (i, plot) in figure.plots.iter().enumerate() {
        let canvas = plan.canvases[i];
        // the bars of the plot over several rows: from the top of its panel to the bottom of
        // the panels of the last of them
        let spans: Vec<Option<(f64, f64)>> = plot
            .color_bars()
            .iter()
            .map(|b| {
                let rows = b.rows.filter(|r| *r > 1)?;
                let top = lay.plots[i].rect.y;
                let bottom = figure
                    .plots
                    .iter()
                    .zip(&lay.plots)
                    .filter(|(q, _)| {
                        q.inset.is_none()
                            && q.row + q.row_span > plot.row
                            && q.row + q.row_span - 1 < plot.row + rows
                    })
                    .map(|(_, r)| r.rect.bottom())
                    .fold(lay.plots[i].rect.bottom(), f64::max);
                Some((top, bottom - top))
            })
            .collect();
        let p = render_plot(
            figure,
            plot,
            &plan.prepared[i],
            canvas,
            lay.plots[i].rect,
            format!("{ID_PLACEHOLDER}-p{i}"),
            &spans,
        );
        defs.push_str(&p.defs);
        plots.push_str("<svg class=\"sbmlsim-plot\" data-plot=\"");
        escape(&mut plots, &plot.id);
        plots.push('"');
        for (name, v) in [
            ("x", canvas.x),
            ("y", canvas.y),
            ("width", canvas.width.ceil()),
            ("height", canvas.height.ceil()),
        ] {
            svg::attr_num(&mut plots, name, v);
        }
        plots.push_str(" overflow=\"visible\">");
        plots.push_str(&p.body);
        plots.push_str("</svg>");
    }
    // the colour bars above the rows (since 0.31.0) and below them (since 0.34.0)
    for (i, k, at) in &plan.row_bars {
        let plot = &figure.plots[*i];
        heatmap::draw_colorbar(
            &mut plots,
            &mut defs,
            &format!("{ID_PLACEHOLDER}-p{i}"),
            *k,
            &plot.color_bars()[*k],
            &plan.prepared[*i].bars[*k],
            fonts,
            *at,
        );
    }
    // the titles of the rows (since 0.33.0)
    for (band, title) in &plan.row_titles {
        let size = fonts.plot_title_size();
        let at = (band.x + band.width / 2.0, band.y + band.height / 2.0);
        plots.push_str("<g class=\"sbmlsim-row-title\"><text");
        svg::attr_num(&mut plots, "x", at.0);
        svg::attr_num(&mut plots, "y", at.1);
        svg::attr_num(&mut plots, "font-size", size);
        svg::attr_weight(&mut plots, fonts.plot_title_weight());
        let _ = write!(
            plots,
            " text-anchor=\"middle\" dominant-baseline=\"middle\" fill=\"{}\">",
            theme::FG
        );
        text_lines(&mut plots, title, at, size, Stack::Centred, "middle");
        plots.push_str("</text></g>");
    }
    let mut legends = String::new();
    for ((b, entries), shape) in lay.legends.iter().zip(&plan.entries).zip(&plan.shapes) {
        let row;
        let owner = match &b.owner {
            LegendOwner::Plot(id) => ("data-plot", id.as_str()),
            LegendOwner::Row(r) => {
                row = r.to_string();
                ("data-row", row.as_str())
            }
            LegendOwner::Figure => ("data-figure", "legend"),
        };
        legend::draw(&mut legends, owner, b.rect, entries, shape);
    }

    let mut out = String::with_capacity(plots.len() + defs.len() + legends.len() + 1024);
    out.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\"");
    svg_size(&mut out, lay.width, lay.height);
    out.push_str(" class=\"sbmlsim-figure\" role=\"img\" font-family=\"");
    escape(&mut out, FONT_FAMILY);
    out.push_str("\">");
    if let Some(name) = &name {
        out.push_str("<title>");
        escape(&mut out, name);
        out.push_str("</title>");
    }
    if !defs.is_empty() {
        out.push_str("<defs>");
        out.push_str(&defs);
        out.push_str("</defs>");
    }
    // a drawing has no paper (since 0.55.0)
    if !figure.drawing {
        out.push_str("<g class=\"charton-background\"><rect x=\"0\" y=\"0\"");
        svg_rect_size(&mut out, lay.width, lay.height);
        let _ = write!(out, " fill=\"{}\"/></g>", theme::BACKGROUND);
    }
    // nor a title, which lies outside of its panels
    if let (Some(title), Some(band), false) = (&figure.title, lay.title, figure.drawing) {
        out.push_str("<g class=\"sbmlsim-figure-title\"><text");
        svg::attr_num(&mut out, "x", band.x + band.width / 2.0);
        svg::attr_num(&mut out, "y", band.y + band.height / 2.0);
        svg::attr_num(&mut out, "font-size", fonts.title);
        svg::attr_weight(&mut out, fonts.title_weight);
        let _ = write!(
            out,
            " text-anchor=\"middle\" dominant-baseline=\"middle\" fill=\"{}\">",
            theme::FG
        );
        let at = (band.x + band.width / 2.0, band.y + band.height / 2.0);
        text_lines(&mut out, title, at, fonts.title, Stack::Centred, "middle");
        out.push_str("</text></g>");
    }
    out.push_str(&plots);
    out.push_str(&legends);
    out.push_str("</svg>");

    // the ids of the figure: a hash of the drawing, so two figures of a page differ
    let prefix = format!("sbmlsim-{:012x}", fnv1a(&out) & 0xffff_ffff_ffff);
    out.replace(ID_PLACEHOLDER, &prefix)
}

/// Writes ` width`, ` height` and ` viewBox` of the figure.
fn svg_size(out: &mut String, w: f64, h: f64) {
    svg_rect_size(out, w, h);
    out.push_str(" viewBox=\"0 0 ");
    svg::num(out, w);
    out.push(' ');
    svg::num(out, h);
    out.push('"');
}

/// Writes ` width` and ` height`.
fn svg_rect_size(out: &mut String, w: f64, h: f64) {
    out.push_str(" width=\"");
    svg::num(out, w);
    out.push_str("\" height=\"");
    svg::num(out, h);
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_of_the_web_app() {
        assert_eq!(series_color(0, 1), "#440154");
        assert_eq!(series_color(0, 2), "#440154");
        assert_eq!(series_color(1, 2), "#1e9c89");
        // the middle of six anchors: half of the third and the fourth
        assert_eq!(series_color(1, 3), "#38588c");
    }
}
