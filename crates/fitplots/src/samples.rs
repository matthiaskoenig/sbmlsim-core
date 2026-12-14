//! The samples of the posterior of a sampling (`sample/1`): the traces of the chains, the
//! marginal distributions of the parameters and their pairs.
//!
//! The samples are drawn in the space of the sampling, the logarithm of a parameter estimated on
//! a logarithmic scale (`log10(k1)`), where the sampler moves and the posterior is smooth; the
//! best and the true values, which come in the units of the model, are taken to it.

use sbmlsim_plot::{
    ColorBar, ColorBarExtend, ColorBarPlacement, ColorScale, ElementKind, Fill, HeatmapCells,
    LineType, MarkerType, Orientation, Style,
};

use crate::Built;
use crate::build::{
    BLACK, BLUE, POINT_OPACITY, RED, axis, category_color, curve, element, figure, grid_of,
    label_axes_not_shared, labelled, line_style, marker_style, padded, plot, right_legend, rule,
    title_of, used_groups,
};
use crate::input::{PairsKind, Samples, Scale};
use crate::runs::{empty, note};

/// The bins of a histogram without `bins`.
const BINS: usize = 30;
/// The most samples a chain of `chains` draws without `max_points`.
const CHAIN_POINTS: usize = 1000;
/// The most samples a panel of `pairs` draws without `max_points`.
const PAIR_POINTS: usize = 2000;
/// The size of a panel of `chains`.
const CHAIN_PANEL: (f64, f64) = (720.0, 170.0);
/// The size of a panel of `marginals`.
const MARGINAL_PANEL: (f64, f64) = (300.0, 240.0);
/// The side of a panel of `pairs`.
const PAIR_PANEL: f64 = 170.0;
/// The legend groups of the values of the parameters.
const VALUE_GROUPS: [&str; 3] = ["burn_in", "best", "true"];

/// The label of a parameter in the space of the sampling, e.g. `log10(k1)`.
fn label(id: &str, scale: Scale) -> String {
    match scale {
        Scale::Lin => id.to_owned(),
        Scale::Log => format!("ln({id})"),
        Scale::Log10 => format!("log10({id})"),
    }
}

/// A value in the units of the model taken to the space of the sampling; NaN for a value which
/// has none there (one not positive on a logarithmic scale).
fn sampled(value: f64, scale: Scale) -> f64 {
    match scale {
        Scale::Lin => value,
        Scale::Log if value > 0.0 => libm::log(value),
        Scale::Log10 if value > 0.0 => libm::log10(value),
        _ => f64::NAN,
    }
}

/// The stride which keeps at most `most` of `count` samples.
fn stride(count: usize, most: usize) -> usize {
    count.div_ceil(most.max(1)).max(1)
}

/// The finite values of the parameter `j` of every chain after the burn-in.
fn posterior(s: &Samples, j: usize) -> Vec<f64> {
    s.chains
        .iter()
        .flat_map(|chain| chain.x.iter().skip(s.burn_in).map(move |row| row[j]))
        .filter(|v| v.is_finite())
        .collect()
}

/// The finite pairs of the parameters `i` (x) and `j` (y) of every chain after the burn-in.
fn posterior_pairs(s: &Samples, i: usize, j: usize) -> (Vec<f64>, Vec<f64>) {
    s.chains
        .iter()
        .flat_map(|chain| chain.x.iter().skip(s.burn_in))
        .map(|row| (row[i], row[j]))
        .filter(|(a, b)| a.is_finite() && b.is_finite())
        .unzip()
}

/// The best and the true value of the parameter `j` in the space of the sampling, where finite.
fn marks(s: &Samples, j: usize) -> [(Option<f64>, &'static str); 2] {
    let of = |values: &Option<Vec<f64>>| {
        values
            .as_ref()
            .map(|v| sampled(v[j], s.scales[j]))
            .filter(|v| v.is_finite())
    };
    [(of(&s.best), "best"), (of(&s.truth), "true")]
}

/// The colour and the line of a mark of a value.
fn mark_style(group: &str) -> Style {
    match group {
        "best" => line_style(BLACK, LineType::Dashed, 1.5),
        _ => line_style(RED, LineType::Solid, 1.5),
    }
}

/// A line at a value of a parameter, labelled for the legend of the figure.
fn mark(id: String, orientation: Orientation, value: f64, group: &str) -> sbmlsim_plot::Element {
    labelled(
        rule(id, orientation, value, mark_style(group)),
        &format!("{group} value"),
        group,
    )
}

/// The least and the largest of values with a margin, a span of 1 around a single value.
fn limits(values: &[f64], extra: &[f64]) -> Option<(f64, f64)> {
    let (lo, hi) = values
        .iter()
        .chain(extra)
        .copied()
        .filter(|v| v.is_finite())
        .fold(None, |acc: Option<(f64, f64)>, v| {
            Some(acc.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))))
        })?;
    Some(if hi > lo {
        padded(lo, hi, 0.05)
    } else {
        (lo - 0.5, hi + 0.5)
    })
}

/// The edges of `bins` equal bins over limits.
fn edges(lo: f64, hi: f64, bins: usize) -> Vec<f64> {
    let width = (hi - lo) / bins as f64;
    (0..=bins)
        .map(|k| if k == bins { hi } else { lo + k as f64 * width })
        .collect()
}

/// The bin of a value among edges, the last bin holding the upper edge.
fn bin(value: f64, edges: &[f64]) -> Option<usize> {
    let bins = edges.len() - 1;
    let (lo, hi) = (edges[0], edges[bins]);
    if !(value >= lo && value <= hi) {
        return None;
    }
    let k = ((value - lo) / (hi - lo) * bins as f64) as usize;
    Some(k.min(bins - 1))
}

/// The density of values over edges: the counts divided by the values and the width of a bin.
fn density(values: &[f64], edges: &[f64]) -> Vec<f64> {
    let mut counts = vec![0.0; edges.len() - 1];
    for v in values {
        if let Some(k) = bin(*v, edges) {
            counts[k] += 1.0;
        }
    }
    let width = (edges[edges.len() - 1] - edges[0]) / counts.len() as f64;
    let total = values.len() as f64 * width;
    counts.iter().map(|c| c / total).collect()
}

/// A histogram of a density in blue.
fn histogram(id: String, edges: Vec<f64>, counts: Vec<f64>) -> sbmlsim_plot::Element {
    let mut e = element(
        id,
        ElementKind::Histogram {
            edges,
            counts,
            base: None,
            edge_color: Some(BLUE.to_owned()),
            edge_width: Some(0.8),
        },
    );
    e.style = Style {
        color: Some(BLUE.to_owned()),
        fill: Some(Fill {
            color: Some(BLUE.to_owned()),
            opacity: 0.35,
        }),
        ..Style::default()
    };
    e
}

/// The legend of the figure of the groups its plots use.
fn legend_of(f: &mut sbmlsim_plot::Figure, groups: &[String]) {
    let used = used_groups(&f.plots, groups);
    if !used.is_empty() {
        f.legends = Some(vec![right_legend(used, None)]);
    }
}

/// The traces of the chains: the log posterior and every shown parameter over the iterations, a
/// panel each and a colour per chain, the burn-in a dashed grey line and the best and the true
/// value of a parameter a line across its panel. A chain of more than `max_points` samples (1000
/// by default) draws every k-th one.
pub fn chains(s: &Samples) -> Built {
    let posterior_panel = s.chains.iter().any(|c| !c.log_posterior.is_empty());
    let rows = s.shown.len() + usize::from(posterior_panel);
    let title = title_of(&s.title, "MCMC chains");
    let mut f = figure(
        CHAIN_PANEL.0,
        CHAIN_PANEL.1 * rows.max(1) as f64 + 40.0 + if title.is_some() { 30.0 } else { 0.0 },
        rows.max(1) as u32,
        1,
    );
    f.title = title;
    if s.chains.is_empty() || rows == 0 {
        let mut p = plot("chain_0", 0, 0, axis(Some("Iteration")), axis(None));
        empty(&mut p, "note", "no chains");
        f.plots.push(p);
        return Ok(f);
    }
    let most = s.max_points.unwrap_or(CHAIN_POINTS);
    let count = s.chains.len();
    let longest = s.chains.iter().map(|c| c.x.len()).max().unwrap_or(0);
    let mut panels: Vec<(String, Option<usize>)> = Vec::new();
    if posterior_panel {
        panels.push(("log posterior".to_owned(), None));
    }
    for &j in &s.shown {
        panels.push((label(&s.parameters[j], s.scales[j]), Some(j)));
    }
    for (row, (name, parameter)) in panels.into_iter().enumerate() {
        let mut x = axis(Some("Iteration"));
        x.min = Some(0.0);
        x.max = Some(longest.saturating_sub(1).max(1) as f64);
        x.label_visible = row + 1 == rows;
        x.ticks_visible = row + 1 == rows;
        x.grid = true;
        let mut y = axis(None);
        y.grid = true;
        let mut p = plot(&format!("chain_{row}"), row as u32, 0, x, y);
        // the name above the panel: a parameter id is too long for a label along a low panel
        p.title = Some(name);
        for (k, chain) in s.chains.iter().enumerate() {
            let step = stride(chain.x.len(), most);
            let (xs, ys): (Vec<f64>, Vec<f64>) = (0..chain.x.len())
                .step_by(step)
                .map(|i| {
                    let value = match parameter {
                        Some(j) => chain.x[i][j],
                        None => chain.log_posterior.get(i).copied().unwrap_or(f64::NAN),
                    };
                    (i as f64, value)
                })
                .filter(|(_, v)| v.is_finite())
                .unzip();
            if xs.is_empty() {
                continue;
            }
            let color = category_color(k, count);
            let mut style = line_style(&color, LineType::Solid, 0.9);
            style.opacity = 0.85;
            p.elements.push(labelled(
                curve(format!("chain_{row}_{k}"), xs, ys, style),
                &format!("chain {}", k + 1),
                &format!("chain_{k}"),
            ));
        }
        if s.burn_in > 0 {
            p.elements.push(labelled(
                rule(
                    format!("burn_in_{row}"),
                    Orientation::Vertical,
                    s.burn_in as f64,
                    line_style(crate::build::GREY, LineType::Dashed, 1.2),
                ),
                "burn-in",
                "burn_in",
            ));
        }
        if let Some(j) = parameter {
            for (value, group) in marks(s, j) {
                if let Some(value) = value {
                    p.elements.push(mark(
                        format!("{group}_{row}"),
                        Orientation::Horizontal,
                        value,
                        group,
                    ));
                }
            }
        }
        if p.elements.is_empty() {
            p.elements
                .push(note(&format!("note_{row}"), "no finite samples"));
        }
        f.plots.push(p);
    }
    let mut groups: Vec<String> = (0..count).map(|k| format!("chain_{k}")).collect();
    groups.extend(VALUE_GROUPS.map(str::to_owned));
    legend_of(&mut f, &groups);
    Ok(f)
}

/// The marginal distribution of every shown parameter: the density of the samples of all chains
/// after the burn-in as a histogram of `bins` bins (30 by default), the best and the true value
/// a line across it.
pub fn marginals(s: &Samples) -> Built {
    let n = s.shown.len();
    let (rows, columns) = grid_of(n, s.columns.map_or(3, |c| c as usize));
    let title = title_of(&s.title, "Marginal posterior distributions");
    let mut f = figure(
        MARGINAL_PANEL.0 * columns as f64,
        MARGINAL_PANEL.1 * rows as f64 + if title.is_some() { 30.0 } else { 0.0 },
        rows,
        columns,
    );
    f.title = title;
    if n == 0 {
        let mut p = plot("marginal_0", 0, 0, axis(None), axis(Some("Density")));
        empty(&mut p, "note", "no parameters");
        f.plots.push(p);
        return Ok(f);
    }
    let bins = s.bins.unwrap_or(BINS);
    for (k, &j) in s.shown.iter().enumerate() {
        let values = posterior(s, j);
        let marked = marks(s, j);
        let extra: Vec<f64> = marked.iter().filter_map(|(v, _)| *v).collect();
        let mut x = axis(Some(&label(&s.parameters[j], s.scales[j])));
        x.grid = true;
        let mut y = axis(Some("Density"));
        y.grid = true;
        let mut p = plot(
            &format!("marginal_{k}"),
            (k / columns as usize) as u32,
            (k % columns as usize) as u32,
            x,
            y,
        );
        match limits(&values, &extra) {
            Some((lo, hi)) if !values.is_empty() => {
                let e = edges(lo, hi, bins);
                let d = density(&values, &e);
                p.x.min = Some(lo);
                p.x.max = Some(hi);
                p.elements.push(histogram(format!("marginal_{k}"), e, d));
                for (value, group) in marked {
                    if let Some(value) = value {
                        p.elements.push(mark(
                            format!("{group}_{k}"),
                            Orientation::Vertical,
                            value,
                            group,
                        ));
                    }
                }
            }
            _ => empty(&mut p, &format!("note_{k}"), "no samples"),
        }
        f.plots.push(p);
    }
    // the densities of the parameters have limits of their own
    label_axes_not_shared(&mut f.plots, columns as usize);
    legend_of(&mut f, &VALUE_GROUPS.map(str::to_owned));
    Ok(f)
}

/// The pairs of the shown parameters, a corner of a grid: the marginal density of every
/// parameter on the diagonal, and below it every pair of parameters, as points of the samples
/// after the burn-in (at most `max_points`, 2000 by default, by a stride) or with `kind:
/// "histogram"` as a heat map of their shares in `bins` by `bins` bins, its colour bar in the
/// empty corner; the best value (a black diamond) and the true one (a red circle) are lines on
/// the diagonal and points below it.
pub fn pairs(s: &Samples) -> Built {
    let n = s.shown.len();
    let title = title_of(&s.title, "Pairs of the posterior samples");
    let side = PAIR_PANEL * n.max(1) as f64;
    let mut f = figure(
        side + 120.0,
        side + 40.0 + if title.is_some() { 30.0 } else { 0.0 },
        n.max(1) as u32,
        n.max(1) as u32,
    );
    f.grid.wspace = 0.12;
    f.grid.hspace = 0.12;
    f.title = title;
    if n == 0 {
        let mut p = plot("pair_0_0", 0, 0, axis(None), axis(None));
        empty(&mut p, "note", "no parameters");
        f.plots.push(p);
        return Ok(f);
    }
    let bins = s.bins.unwrap_or(BINS);
    let most = s.max_points.unwrap_or(PAIR_POINTS);
    let values: Vec<Vec<f64>> = s.shown.iter().map(|&j| posterior(s, j)).collect();
    let marked: Vec<[(Option<f64>, &str); 2]> = s.shown.iter().map(|&j| marks(s, j)).collect();
    let range: Vec<Option<(f64, f64)>> = (0..n)
        .map(|a| {
            let extra: Vec<f64> = marked[a].iter().filter_map(|(v, _)| *v).collect();
            limits(&values[a], &extra)
        })
        .collect();
    let labels: Vec<String> = s
        .shown
        .iter()
        .map(|&j| label(&s.parameters[j], s.scales[j]))
        .collect();
    let mut highest = 0.0f64;
    for row in 0..n {
        for column in 0..=row {
            let mut x = axis(Some(&labels[column]));
            x.label_visible = row + 1 == n;
            x.ticks_visible = row + 1 == n;
            x.grid = true;
            let diagonal = row == column;
            let mut y = axis(Some(if diagonal { "Density" } else { &labels[row] }));
            y.label_visible = column == 0 && !diagonal;
            y.ticks_visible = column == 0 && !diagonal;
            y.grid = !diagonal;
            if let Some((lo, hi)) = range[column] {
                x.min = Some(lo);
                x.max = Some(hi);
            }
            if !diagonal && let Some((lo, hi)) = range[row] {
                y.min = Some(lo);
                y.max = Some(hi);
            }
            let id = format!("pair_{row}_{column}");
            let mut p = plot(&id, row as u32, column as u32, x, y);
            let Some((lo, hi)) = range[column] else {
                empty(&mut p, &format!("note_{row}_{column}"), "no samples");
                f.plots.push(p);
                continue;
            };
            if diagonal {
                let e = edges(lo, hi, bins);
                let d = density(&values[column], &e);
                p.elements.push(histogram(id, e, d));
                for (value, group) in marked[column] {
                    if let Some(value) = value {
                        p.elements.push(mark(
                            format!("{group}_{row}_{column}"),
                            Orientation::Vertical,
                            value,
                            group,
                        ));
                    }
                }
                f.plots.push(p);
                continue;
            }
            let Some((y_lo, y_hi)) = range[row] else {
                empty(&mut p, &format!("note_{row}_{column}"), "no samples");
                f.plots.push(p);
                continue;
            };
            let (xs, ys) = posterior_pairs(s, s.shown[column], s.shown[row]);
            match s.kind {
                PairsKind::Scatter => {
                    let step = stride(xs.len(), most);
                    let xs: Vec<f64> = xs.into_iter().step_by(step).collect();
                    let ys: Vec<f64> = ys.into_iter().step_by(step).collect();
                    let mut style = marker_style(BLUE, MarkerType::Circle, 3.0);
                    style.opacity = POINT_OPACITY * 0.5;
                    p.elements.push(curve(id, xs, ys, style));
                }
                PairsKind::Histogram => {
                    let x_edges = edges(lo, hi, bins);
                    let y_edges = edges(y_lo, y_hi, bins);
                    let mut counts = vec![vec![0.0; bins]; bins];
                    for (a, b) in xs.iter().zip(&ys) {
                        if let (Some(i), Some(k)) = (bin(*a, &x_edges), bin(*b, &y_edges)) {
                            counts[k][i] += 1.0;
                        }
                    }
                    let total = xs.len().max(1) as f64;
                    // shares of the samples, an empty bin 0, white on the scale
                    let values: Vec<Vec<f64>> = counts
                        .into_iter()
                        .map(|row| row.into_iter().map(|c| c / total).collect())
                        .collect();
                    for v in values.iter().flatten() {
                        highest = highest.max(*v);
                    }
                    p.elements.push(element(
                        id,
                        ElementKind::Heatmap {
                            rows: Vec::new(),
                            columns: Vec::new(),
                            values,
                            text: None,
                            scale: share_scale(1.0),
                            x_edges: Some(x_edges),
                            y_edges: Some(y_edges),
                            cells: HeatmapCells::Square,
                        },
                    ));
                }
            }
            for k in 0..2 {
                if let (Some(a), Some(b)) = (marked[column][k].0, marked[row][k].0) {
                    let group = marked[column][k].1;
                    let mut style = if group == "best" {
                        marker_style(BLACK, MarkerType::Diamond, 9.0)
                    } else {
                        marker_style(RED, MarkerType::Circle, 8.0)
                    };
                    style.marker.edge = Some(crate::build::WHITE.to_owned());
                    style.marker.edge_width = 0.8;
                    p.elements.push(curve(
                        format!("{group}_{row}_{column}"),
                        vec![a],
                        vec![b],
                        style,
                    ));
                }
            }
            f.plots.push(p);
        }
    }
    if s.kind == PairsKind::Histogram {
        // one scale of the shares for every panel, its bar right of the corner
        let scale = share_scale(if highest > 0.0 { highest } else { 1.0 });
        for p in &mut f.plots {
            for e in &mut p.elements {
                if let ElementKind::Heatmap { scale: s, .. } = &mut e.kind {
                    *s = scale.clone();
                }
            }
        }
        if n > 1 {
            // the bar in the empty corner above the diagonal, top right
            let mut p = plot("shares", 0, (n - 1) as u32, axis(None), axis(None));
            p.legend = false;
            p.colorbar = Some(ColorBar {
                scale,
                label: Some("Share of samples".to_owned()),
                ticks: None,
                tick_labels: None,
                categorical: false,
                marks: None,
                placement: ColorBarPlacement::Panel,
                loc: None,
                length: None,
                thickness: Some(14.0),
                extend: ColorBarExtend::default(),
                rows: None,
                tick_side: None,
            });
            f.plots.push(p);
        }
    }
    legend_of(&mut f, &VALUE_GROUPS.map(str::to_owned));
    Ok(f)
}

/// The scale of the shares of the samples in the bins of `pairs`, from 0 to the highest.
fn share_scale(high: f64) -> ColorScale {
    ColorScale {
        name: Some("blues".parse().expect("a colour scale of the renderer")),
        stops: None,
        low: 0.0,
        high,
        center: None,
        log: false,
        gamma: None,
        start: 0.0,
        end: 1.0,
    }
}
