//! The profile likelihoods of parameters (`plot_profiles` of `sbmlsim.fit.identifiability`): a
//! panel per parameter with the confidence threshold.

use sbmlsim_plot::{AxisScale, LineType, MarkerType, Orientation};

use crate::Built;
use crate::build::{
    BLACK, BLUE, GREEN, GREY, ORANGE, PURPLE, RED, area, axis, curve, figure, format_g, grid_of,
    label_axes_not_shared, labelled, line_style, marker_style, plot, right_legend, rule, title_of,
    used_groups,
};
use crate::input::{Profile, Profiles, Scale};
use crate::runs::note;

/// The width and the height of a panel.
const PANEL: (f64, f64) = (330.0, 270.0);

/// The colour and the text of an identifiability (`COLORS` of the identifiability of sbmlsim).
fn identifiability(name: Option<&str>) -> (&'static str, Option<String>) {
    match name {
        Some("identifiable") => (GREEN, Some("identifiable".to_owned())),
        Some("non_identifiable_lower") => (ORANGE, Some("non-identifiable (lower)".to_owned())),
        Some("non_identifiable_upper") => (ORANGE, Some("non-identifiable (upper)".to_owned())),
        Some("non_identifiable") => (RED, Some("non-identifiable".to_owned())),
        Some("structural") => (PURPLE, Some("structurally non-identifiable".to_owned())),
        Some(other) => (BLUE, Some(other.replace('_', " "))),
        None => (BLUE, None),
    }
}

/// The limits of the axis of a profile: the finite bounds with a margin, the range of the
/// values on a side without one (`_x_limits`).
fn x_limits(p: &Profile, log: bool) -> (f64, f64) {
    let values: Vec<f64> = p
        .values
        .iter()
        .chain(std::iter::once(&p.value))
        .copied()
        .filter(|v| v.is_finite() && (!log || *v > 0.0))
        .collect();
    let least = values.iter().copied().fold(f64::INFINITY, f64::min);
    let most = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let lo = if p.lower.is_finite() && (p.lower > 0.0 || !log) {
        p.lower
    } else {
        least
    };
    let hi = if p.upper.is_finite() { p.upper } else { most };
    // bounds which hold no range on the axis (equal, crossed, not positive on a log axis) give
    // way to the values
    let (lo, hi) = if lo < hi && (!log || lo > 0.0) {
        (lo, hi)
    } else {
        (least, most)
    };
    if !(lo.is_finite() && hi.is_finite()) {
        return if log { (0.1, 10.0) } else { (-1.0, 1.0) };
    }
    if log {
        (lo / 1.5, hi * 1.5)
    } else {
        let margin = if hi > lo {
            0.1 * (hi - lo)
        } else {
            0.1 * lo.abs().max(1.0)
        };
        (lo - margin, hi + margin)
    }
}

/// The profile likelihood of every parameter: its objective along the values of the parameter
/// (the others optimized), the threshold dashed, the minimal objective dotted, the confidence
/// interval a band in the colour of the identifiability (an open side reaching the bound), the
/// points whose optimization failed as crosses at the threshold, the optimum a diamond and the
/// bounds grey lines; the axis of a parameter estimated on a logarithmic scale is logarithmic.
pub fn profiles(input: &Profiles) -> Built {
    for p in &input.profiles {
        if p.objectives.len() != p.values.len() {
            return Err(format!(
                "the profile of {} has {} values and {} objectives",
                p.parameter,
                p.values.len(),
                p.objectives.len()
            ));
        }
        if let Some(c) = &p.converged
            && c.len() != p.values.len()
        {
            return Err(format!(
                "the profile of {} has {} values and {} converged flags",
                p.parameter,
                p.values.len(),
                c.len()
            ));
        }
    }
    let threshold = input.threshold;
    let minimum = if input.minimum.is_finite() {
        input.minimum
    } else {
        input
            .profiles
            .iter()
            .flat_map(|p| p.objectives.iter().chain(std::iter::once(&p.objective)))
            .copied()
            .filter(|v| v.is_finite())
            .fold(f64::INFINITY, f64::min)
    };
    let n = input.profiles.len();
    let columns = input.columns.map_or(3, |c| c as usize);
    let (rows, columns) = grid_of(n, columns);
    let default_title = match input.level {
        Some(level) => format!(
            "Profile likelihood ({:.0}%, threshold {})",
            100.0 * level,
            format_g(threshold, 4)
        ),
        None => format!("Profile likelihood (threshold {})", format_g(threshold, 4)),
    };
    let title = title_of(&input.title, &default_title);
    let mut f = figure(
        PANEL.0 * columns as f64,
        PANEL.1 * rows as f64 + if title.is_some() { 30.0 } else { 0.0 },
        rows,
        columns,
    );
    f.title = title;
    if n == 0 {
        let mut p = plot(
            "profile_0",
            0,
            0,
            axis(Some("Parameter")),
            axis(Some("Objective")),
        );
        crate::runs::empty(&mut p, "note", "no profiles");
        f.plots.push(p);
        return Ok(f);
    }
    for (k, pr) in input.profiles.iter().enumerate() {
        let scale = match &pr.scale {
            Some(name) => Scale::from_name(name).ok_or_else(|| {
                format!(
                    "the scale '{name}' of {} is none of lin, log and log10",
                    pr.parameter
                )
            })?,
            None => Scale::of_bounds(pr.lower, pr.upper),
        };
        let log = scale.is_log();
        let (color, class) = identifiability(pr.identifiability.as_deref());
        let (x_lo, x_hi) = x_limits(pr, log);
        let converged: Vec<bool> = pr
            .converged
            .clone()
            .unwrap_or_else(|| vec![true; pr.values.len()]);
        let shown = |v: f64| v.is_finite() && (!log || v > 0.0);
        let (good_x, good_y): (Vec<f64>, Vec<f64>) = pr
            .values
            .iter()
            .zip(&pr.objectives)
            .zip(&converged)
            .filter(|((v, o), c)| **c && shown(**v) && o.is_finite())
            .map(|((v, o), _)| (*v, *o))
            .unzip();
        let failed_x: Vec<f64> = pr
            .values
            .iter()
            .zip(&pr.objectives)
            .zip(&converged)
            .filter(|((v, o), c)| (!**c || !o.is_finite()) && shown(**v))
            .map(|((v, _), _)| *v)
            .collect();
        let y_top = good_y.iter().copied().fold(threshold, f64::max);
        let base = if minimum.is_finite() {
            minimum
        } else {
            threshold
        };
        let span = (y_top - base).max(1e-12);
        let (y_lo, y_hi) = (base - 0.1 * span, y_top + 0.2 * span);

        let mut x = axis(Some(&match &pr.unit {
            Some(unit) => format!("{} [{unit}]", pr.parameter),
            None => pr.parameter.clone(),
        }));
        x.min = Some(x_lo);
        x.max = Some(x_hi);
        x.grid = true;
        if log {
            x.scale = AxisScale::Log;
        }
        let mut y = axis(Some("Objective"));
        y.min = Some(y_lo);
        y.max = Some(y_hi);
        y.grid = true;
        let mut p = plot(
            &format!("profile_{k}"),
            (k / columns as usize) as u32,
            (k % columns as usize) as u32,
            x,
            y,
        );
        p.title = Some(match &class {
            Some(c) => format!("{}: {c}", pr.parameter),
            None => pr.parameter.clone(),
        });
        if let Some(interval) = &pr.interval {
            let open_low = if pr.lower.is_finite() && (pr.lower > 0.0 || !log) {
                pr.lower.max(x_lo)
            } else {
                x_lo
            };
            let open_high = if pr.upper.is_finite() {
                pr.upper.min(x_hi)
            } else {
                x_hi
            };
            let lo = interval
                .first()
                .copied()
                .filter(|v| shown(*v))
                .unwrap_or(open_low);
            let hi = interval
                .get(1)
                .copied()
                .filter(|v| shown(*v))
                .unwrap_or(open_high);
            p.elements.push(area(
                format!("interval_{k}"),
                vec![lo, hi],
                vec![y_lo; 2],
                vec![y_hi; 2],
                color,
                0.12,
            ));
        }
        for (j, bound) in [pr.lower, pr.upper].into_iter().enumerate() {
            if bound.is_finite() && (bound > 0.0 || !log) {
                p.elements.push(rule(
                    format!("bound_{k}_{j}"),
                    Orientation::Vertical,
                    bound,
                    line_style(GREY, LineType::Solid, 0.8),
                ));
            }
        }
        if threshold.is_finite() {
            p.elements.push(labelled(
                rule(
                    format!("threshold_{k}"),
                    Orientation::Horizontal,
                    threshold,
                    line_style(BLACK, LineType::Dashed, 1.5),
                ),
                "threshold",
                "threshold",
            ));
        }
        if minimum.is_finite() {
            p.elements.push(labelled(
                rule(
                    format!("minimum_{k}"),
                    Orientation::Horizontal,
                    minimum,
                    line_style(GREY, LineType::Dotted, 1.5),
                ),
                "minimal objective",
                "minimum",
            ));
        }
        if !good_x.is_empty() {
            let mut style = line_style(color, LineType::Solid, 1.5);
            style.marker.kind = MarkerType::Circle;
            style.marker.size = 5.0;
            p.elements.push(labelled(
                curve(format!("profile_{k}"), good_x, good_y, style),
                "profile",
                "profile",
            ));
        }
        if !failed_x.is_empty() {
            let count = failed_x.len();
            let mut style = marker_style(BLACK, MarkerType::X, 7.0);
            style.marker.edge_width = 1.5;
            p.elements.push(labelled(
                curve(
                    format!("failed_{k}"),
                    failed_x,
                    vec![threshold; count],
                    style,
                ),
                "failed",
                "failed",
            ));
        }
        if shown(pr.value) && pr.objective.is_finite() {
            p.elements.push(labelled(
                curve(
                    format!("optimum_{k}"),
                    vec![pr.value],
                    vec![pr.objective],
                    marker_style(BLACK, MarkerType::Diamond, 11.0),
                ),
                "optimum",
                "optimum",
            ));
        }
        if pr.values.is_empty() {
            p.elements.push(note(&format!("note_{k}"), "no points"));
        }
        f.plots.push(p);
    }
    // the objective once per row where its panels share its limits
    label_axes_not_shared(&mut f.plots, columns as usize);
    let groups = ["profile", "optimum", "threshold", "minimum", "failed"].map(str::to_owned);
    let used = used_groups(&f.plots, &groups);
    if !used.is_empty() {
        f.legends = Some(vec![right_legend(used, None)]);
    }
    Ok(f)
}
