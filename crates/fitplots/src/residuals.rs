//! The residuals of the best fit: their distribution per observable and the cost per observable
//! or experiment (`plot_residual_boxplot` and `plot_cost_bar` of the fit report of sbmlsim).

use sbmlsim_plot::{
    Anchor, AxisScale, BoxStats, ElementKind, Fill, LineType, MarkerType, Orientation, Style,
};

use crate::Built;
use crate::build::{
    BLACK, BLUE, GREY, NOTE_COLOR, WHITE, area, axis, below, category_axis, curve,
    edged_marker_style, element, extent, figure, format_g, label_rotation, line_style, padded,
    plot, quantile, rule, text, title_of, width_of,
};
use crate::input::{Evaluation, Group};
use crate::points::Points;
use crate::runs::empty;

/// The residuals of every group, the finite ones.
fn residuals(points: &Points) -> Vec<Vec<f64>> {
    let mut by_group = vec![Vec::new(); points.groups.len()];
    for p in &points.points {
        let r = p.residual(points.weighted);
        if r.is_finite() {
            by_group[p.group].push(r);
        }
    }
    by_group
}

/// The statistics of a box of values: the quartiles and the whiskers at the furthest values
/// within 1.5 interquartile ranges of the box (matplotlib's `boxplot`); no outliers, since the
/// points of the box are drawn over it, those beyond the whiskers included.
fn box_stats(values: &[f64]) -> BoxStats {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let (q1, median, q3) = (
        quantile(&sorted, 0.25),
        quantile(&sorted, 0.5),
        quantile(&sorted, 0.75),
    );
    let reach = 1.5 * (q3 - q1);
    let inside: Vec<f64> = sorted
        .iter()
        .copied()
        .filter(|v| *v >= q1 - reach && *v <= q3 + reach)
        .collect();
    // values equal to within rounding interpolate to quartiles a rounding apart from the values
    // themselves, so the statistics are put in their order, as matplotlib's `boxplot_stats`
    // ends a whisker at the box at least
    let median = median.max(q1);
    let q3 = q3.max(median);
    let low_whisker = inside.first().copied().unwrap_or(q1).min(q1);
    let high_whisker = inside.last().copied().unwrap_or(q3).max(q3);
    BoxStats {
        low_whisker,
        q1,
        median,
        q3,
        high_whisker,
        outliers: Vec::new(),
    }
}

/// The offset of the point `i` of a group across its box, in `[-0.5, 0.5)`: the fractional
/// parts of multiples of the golden ratio, spread evenly and the same on every run.
fn jitter(i: usize) -> f64 {
    let golden = 0.618_033_988_749_894_9;
    (i as f64 * golden).fract() - 0.5
}

/// The label of a group axis: the given one, else what the groups are of.
fn group_label(e: &Evaluation, by: Group) -> &str {
    e.group_label.as_deref().unwrap_or(match by {
        Group::Observable => "Observable",
        Group::Experiment => "Experiment",
    })
}

/// The residuals per observable (or experiment) as box plots with their points.
///
/// The standardized residual `(y - f(x)) / SD` (`y - f(x)` without the sigmas), signed, so a
/// box off zero is a bias of the fit; of the natural logarithms `ln y - ln f(x)` for a
/// log-normal or log-laplace noise, as PEtab takes it. The shading gives the central 95% noise interval.
/// A Laplace noise has SD equal to √2 times its PEtab scale. A group without a finite residual (its simulations failed) is marked `n/a`.
pub fn residual_boxplot(e: &Evaluation) -> Built {
    let points = Points::of(e)?;
    let groups = &points.groups;
    let n = groups.len();
    let mut by_group = vec![Vec::new(); n];
    let mut bounds = vec![Vec::new(); n];
    let mut covered = 0;
    for q in &points.points {
        let factor = if points.weighted {
            q.noise.sd_factor()
        } else {
            1.0
        };
        let r = q.residual(points.weighted) / factor;
        if r.is_finite() {
            by_group[q.group].push(r);
            if points.weighted && e.prediction_intervals.unwrap_or(true) {
                let bound = q.noise.critical() / factor;
                bounds[q.group].push(bound);
                covered += usize::from(r.abs() <= bound);
            }
        }
    }
    let width = width_of(e.width, (120.0 + 70.0 * n as f64).max(420.0))?;
    let room = (width - 100.0) / n.max(1) as f64;
    let rotation = label_rotation(groups, room, 60.0 + room / 2.0);
    let title = title_of(&e.title, "Residuals");
    let height = 330.0 + below(groups, rotation) + if title.is_some() { 30.0 } else { 0.0 };
    let label = points.residual_label(false);
    let mut x = category_axis(Some(group_label(e, points.by)), groups.clone());
    x.tick_rotation = rotation;
    if n == 0 {
        x = axis(Some(group_label(e, points.by)));
    }
    let mut y = axis(Some(label));
    y.grid = true;
    let all: Vec<f64> = by_group.iter().flatten().copied().collect();
    let mut shown = all.clone();
    shown.push(0.0);
    for &h in bounds.iter().flatten() {
        shown.extend([-h, h]);
    }
    let (lo, hi) = extent(&shown).map_or((-1.0, 1.0), |(lo, hi)| padded(lo, hi, 0.06));
    y.min = Some(lo);
    y.max = Some(hi);
    let mut p = plot("residuals", 0, 0, x, y);
    p.legend = false;
    p.elements.push(rule(
        "zero".to_owned(),
        Orientation::Horizontal,
        0.0,
        line_style(GREY, LineType::Solid, 1.0),
    ));
    for (k, limits) in bounds.iter().enumerate() {
        let Some(&h) = limits.first() else { continue };
        if limits.iter().all(|v| *v == h) {
            p.elements.push(area(
                format!("interval_{k}"),
                vec![k as f64 - 0.45, k as f64 + 0.45],
                vec![-h; 2],
                vec![h; 2],
                "#008880",
                0.14,
            ));
        } else {
            // Different distributions in one box need row-specific limits.
            let mut intervals = crate::points::Intervals::default();
            for (i, &h) in limits.iter().enumerate() {
                let x = k as f64 + 0.32 * jitter(i);
                intervals.push((x, -h), (x, h));
            }
            intervals.draw(&mut p, k);
        }
    }
    if bounds.iter().any(|b| !b.is_empty()) {
        p.title = Some(format!(
            "95% prediction interval: {covered}/{} inside",
            all.len()
        ));
    }
    for (k, values) in by_group.iter().enumerate() {
        let color = crate::build::category_color(k, n);
        if values.is_empty() {
            p.elements.push(text(
                format!("na_{k}"),
                k as f64,
                0.0,
                "n/a",
                Anchor::Middle,
                NOTE_COLOR,
            ));
            continue;
        }
        let mut b = element(
            format!("box_{k}"),
            ElementKind::Box {
                positions: vec![k as f64],
                stats: vec![box_stats(values)],
                width: Some(0.55),
                median_color: Some(BLACK.to_owned()),
                whisker_opacity: None,
                median_opacity: None,
            },
        );
        b.style = Style {
            color: Some(color.clone()),
            fill: Some(Fill {
                color: Some(color.clone()),
                opacity: 0.3,
            }),
            ..line_style(&color, LineType::Solid, 1.2)
        };
        p.elements.push(b);
        let xs: Vec<f64> = (0..values.len())
            .map(|i| k as f64 + 0.32 * jitter(i))
            .collect();
        let mut style = edged_marker_style(&color, MarkerType::Circle, 4.5, 0.5);
        style.opacity = 0.7;
        p.elements
            .push(curve(format!("points_{k}"), xs, values.clone(), style));
    }
    if n == 0 {
        empty(&mut p, "note", "no measurements");
    }
    let mut f = figure(width, height, 1, 1);
    f.title = title;
    f.plots.push(p);
    Ok(f)
}

/// The cost per observable (or experiment): the sum of the squared residuals of its
/// measurements (`χ²`, weighted by the sigmas), with its share of the total, and the number of
/// its measurements next to it (the costs and weights of the curves of the fit report).
pub fn cost_bar(e: &Evaluation) -> Built {
    let points = Points::of(e)?;
    let groups = &points.groups;
    let n = groups.len();
    let by_group = residuals(&points);
    let costs: Vec<f64> = by_group
        .iter()
        .map(|r| {
            if r.is_empty() {
                f64::NAN
            } else {
                r.iter().map(|v| v * v).sum()
            }
        })
        .collect();
    // every measurement of a group, a failed simulation included
    let mut counts = vec![0.0; n];
    for p in &points.points {
        counts[p.group] += 1.0;
    }
    let total: f64 = costs.iter().filter(|c| c.is_finite()).sum();
    let finite: Vec<f64> = costs.iter().copied().filter(|c| c.is_finite()).collect();
    // a bar on a logarithmic axis has no length to read, so the axis is logarithmic only where
    // the costs span more than two decades, which a linear axis cannot show
    let log = !finite.is_empty()
        && finite.iter().all(|c| *c > 0.0)
        && extent(&finite).is_some_and(|(lo, hi)| hi / lo > 100.0);
    let title = title_of(
        &e.title,
        match points.by {
            Group::Observable => "Cost per observable",
            Group::Experiment => "Cost per experiment",
        },
    );
    let longest = crate::build::widest(groups);
    let width = width_of(e.width, (600.0 + longest).max(640.0))?;
    let height = (110.0 + 30.0 * n as f64).max(280.0) + if title.is_some() { 30.0 } else { 0.0 };
    let mut f = figure(width, height, 1, 3);
    f.title = title;
    f.grid.wspace = 0.12;

    let label = points.residual_label(true);
    let mut cost_axis = axis(Some(label));
    cost_axis.grid = true;
    let high = extent(&finite).map_or(1.0, |(_, hi)| hi.max(f64::MIN_POSITIVE));
    if log {
        cost_axis.scale = AxisScale::Log;
        let low = extent(&finite).map_or(1.0, |(lo, _)| lo);
        cost_axis.min = Some(low / 3.0);
        // and room right of the longest bar for its share, see `widen_for_texts`
        cost_axis.max = Some(high * 1.5);
    } else {
        cost_axis.min = Some(0.0);
        cost_axis.max = Some(if high > 0.0 { high * 1.05 } else { 1.0 });
    }
    let rows = |visible: bool| {
        let mut a = category_axis(None, groups.clone());
        a.reverse = true;
        a.ticks_visible = visible;
        a
    };
    if n == 0 {
        let mut p = plot(
            "costs",
            0,
            0,
            axis(Some(label)),
            axis(Some(group_label(e, points.by))),
        );
        p.column_span = 3;
        empty(&mut p, "note", "no measurements");
        f.plots.push(p);
        return Ok(f);
    }
    let positions: Vec<f64> = (0..n).map(|k| k as f64).collect();
    let mut costs_plot = plot("costs", 0, 0, cost_axis, rows(true));
    costs_plot.column_span = 2;
    costs_plot.legend = false;
    let shown: Vec<f64> = costs
        .iter()
        .map(|c| {
            if log && (c.is_nan() || *c <= 0.0) {
                f64::NAN
            } else {
                *c
            }
        })
        .collect();
    costs_plot
        .elements
        .push(bars("cost", positions.clone(), shown.clone(), BLUE));
    // where a row without a cost says so: at the left of the axis
    let start = if log {
        costs_plot.x.min.unwrap_or(1.0) * 1.25
    } else {
        0.02 * high
    };
    for (k, cost) in shown.iter().enumerate() {
        let (x, content, color) = if cost.is_finite() {
            let share = if total > 0.0 {
                100.0 * cost / total
            } else {
                0.0
            };
            let at = if log { cost * 1.25 } else { cost + 0.02 * high };
            (at, format!("{} ({share:.0}%)", format_g(*cost, 3)), BLACK)
        } else {
            (start, "n/a".to_owned(), NOTE_COLOR)
        };
        let mut t = text(
            format!("share_{k}"),
            x,
            k as f64,
            &content,
            Anchor::Start,
            color,
        );
        if let ElementKind::Text { size, .. } = &mut t.kind {
            *size = Some(10.0);
        }
        costs_plot.elements.push(t);
    }
    let mut count_axis = axis(Some("Measurements"));
    count_axis.grid = true;
    count_axis.min = Some(0.0);
    let most = counts.iter().copied().fold(0.0, f64::max);
    count_axis.max = Some((most * 1.1).max(1.0));
    let mut counts_plot = plot("counts", 0, 2, count_axis, rows(false));
    counts_plot.legend = false;
    counts_plot
        .elements
        .push(bars("count", positions, counts, GREY));
    f.plots.push(costs_plot);
    f.plots.push(counts_plot);
    // a share fits inside its bar where the bar is long enough, the longest one at least, so
    // no share ends at the end of the axis; the upper end of the axis is then where every
    // other share ends inside the panel, from the width of the panel as the renderer lays it
    // out; again, as the end changes the ticks and the lengths of the bars
    let least_end = f.plots[0].x.max.unwrap_or(1.0);
    for _ in 0..4 {
        place_shares(&mut f, &shown);
        widen_for_texts(&mut f, &shown, least_end);
    }
    place_shares(&mut f, &shown);
    Ok(f)
}

/// The gap in pixels between a share and the end of its bar.
const SHARE_GAP: f64 = 6.0;

/// Puts the share of every bar of the first plot inside its bar, at its end in white, where it
/// fits there at the width of the panel the renderer gives it, and right of the bar where not.
fn place_shares(f: &mut sbmlsim_plot::Figure, costs: &[f64]) {
    let geometry = sbmlsim_plot::geometry(f);
    let width = geometry.plots[0].rect.width;
    let plot = &mut f.plots[0];
    let log = plot.x.scale == AxisScale::Log;
    let (Some(min), Some(max)) = (plot.x.min, plot.x.max) else {
        return;
    };
    let t = |v: f64| if log { libm::log10(v) } else { v };
    let back = |v: f64| if log { libm::pow(10.0, v) } else { v };
    let per_pixel = (t(max) - t(min)) / width;
    for (k, cost) in costs.iter().enumerate() {
        if !cost.is_finite() {
            continue;
        }
        let Some(e) = plot
            .elements
            .iter_mut()
            .find(|e| e.id == format!("share_{k}"))
        else {
            continue;
        };
        let ElementKind::Text {
            x: Some(x),
            text,
            size,
            anchor,
            ..
        } = &mut e.kind
        else {
            continue;
        };
        let length = (t(*cost) - t(min)) / per_pixel;
        let needed = sbmlsim_plot::text_width(text, size.unwrap_or(10.0)) + 2.0 * SHARE_GAP;
        let (at, side, color) = if length >= needed {
            (back(t(*cost) - SHARE_GAP * per_pixel), Anchor::End, WHITE)
        } else {
            (back(t(*cost) + SHARE_GAP * per_pixel), Anchor::Start, BLACK)
        };
        *x = at;
        *anchor = side;
        e.style.color = Some(color.to_owned());
    }
}

/// The largest share of its panel a text right of its bar takes, with its gaps: the bars keep at
/// least the rest of the panel. A text beyond is given without its percentage, and beyond that
/// still, at a width too narrow for its text, the axis is raised no further.
const MOST_TEXT_SHARE: f64 = 0.6;

/// Raises the upper end of the x axis of the first plot from `least_end` so that each text right
/// of its bar (or of the start of the axis, "n/a") ends `SHARE_GAP` inside the panel, at the
/// width of the panel the renderer gives it. The end is where the bar ends at the share of the
/// panel the text leaves it: a bar of the length `l` from the start of the axis ends at
/// `l / (1 - share)` of it.
fn widen_for_texts(f: &mut sbmlsim_plot::Figure, costs: &[f64], least_end: f64) {
    let width = sbmlsim_plot::geometry(f).plots[0].rect.width;
    let plot = &mut f.plots[0];
    let log = plot.x.scale == AxisScale::Log;
    let t = |v: f64| if log { libm::log10(v) } else { v };
    let Some(min) = plot.x.min else {
        return;
    };
    // the start of every text right of its bar, its offset from there in pixels and its text
    let right = |plot: &mut sbmlsim_plot::Plot| -> Vec<(f64, f64, String, f64)> {
        plot.elements
            .iter()
            .filter_map(|e| {
                let k: usize = e.id.strip_prefix("share_")?.parse().ok()?;
                match &e.kind {
                    ElementKind::Text {
                        x: Some(x),
                        text,
                        size,
                        anchor: Anchor::Start,
                        ..
                    } => {
                        let cost = costs.get(k).copied().unwrap_or(f64::NAN);
                        let (at, offset) = if cost.is_finite() {
                            (cost, SHARE_GAP)
                        } else {
                            (*x, 0.0)
                        };
                        Some((at, offset, text.clone(), size.unwrap_or(10.0)))
                    }
                    _ => None,
                }
            })
            .collect()
    };
    let share = |offset: f64, text: &str, size: f64| {
        (offset + sbmlsim_plot::text_width(text, size) + SHARE_GAP) / width
    };
    let texts = right(plot);
    if texts
        .iter()
        .any(|(_, offset, text, size)| share(*offset, text, *size) > MOST_TEXT_SHARE)
    {
        // every share without its percentage, so that they read alike
        for e in &mut plot.elements {
            if !e.id.starts_with("share_") {
                continue;
            }
            if let ElementKind::Text { text, .. } = &mut e.kind
                && let Some((cost, _)) = text.split_once(" (")
            {
                *text = cost.to_owned();
            }
        }
    }
    let mut end = t(least_end);
    for (at, offset, text, size) in right(plot) {
        let share = share(offset, &text, size).min(MOST_TEXT_SHARE);
        end = end.max(t(min) + (t(at) - t(min)) / (1.0 - share));
    }
    plot.x.max = Some(if log { libm::pow(10.0, end) } else { end });
}

/// Horizontal bars of a colour at the positions of the rows.
fn bars(id: &str, positions: Vec<f64>, heights: Vec<f64>, color: &str) -> sbmlsim_plot::Element {
    let mut b = element(
        id.to_owned(),
        ElementKind::Bar {
            x: positions,
            height: heights,
            err: None,
            horizontal: true,
            width: Some(0.7),
            error_cap: 0.0,
            error_width: None,
            error_color: None,
            base: None,
            edge_color: None,
            edge_width: None,
        },
    );
    b.style = Style {
        color: Some(color.to_owned()),
        opacity: 0.8,
        ..Style::default()
    };
    b
}
