//! The estimated parameters against their bounds and their nominal values.

use sbmlsim_plot::{Anchor, ElementKind, Figure, FigureLegendPosition, MarkerType, Style};

use crate::Built;
use crate::build::{
    BLACK, BLUE, GREY, LIGHT_GREY, ORANGE, axis, category_axis, curve, edged_marker_style, element,
    figure, format_g, labelled, marker_style, plot, right_legend, text, title_of, used_groups,
    widest, width_of,
};
use crate::input::{Outcome, Parameters, Scale};

/// Within this share of the range of the bounds a value is at a bound.
const AT_BOUND: f64 = 0.01;

/// The scale of the parameter `k`: the given one, else the one of its bounds.
fn scale_of(p: &Parameters, k: usize) -> Result<Scale, String> {
    match p.scales.as_ref().map(|s| s[k].as_str()) {
        Some(name) => Scale::from_name(name).ok_or_else(|| {
            format!(
                "the scale '{name}' of {} is none of lin, log and log10",
                p.parameters[k]
            )
        }),
        None => Ok(Scale::of_bounds(p.lower[k], p.upper[k])),
    }
}

/// The position of values within the bounds of a parameter on its scale, 0 at the lower and 1
/// at the upper bound; a side which is not finite takes the furthest value given.
struct Position {
    log: bool,
    low: f64,
    high: f64,
    /// Whether the lower and the upper bound are finite on the scale, a side a value can be at.
    bounded: (bool, bool),
}

impl Position {
    fn new(lower: f64, upper: f64, log: bool, values: &[f64]) -> Position {
        let t = |v: f64| if log { libm::log10(v) } else { v };
        let shown: Vec<f64> = values
            .iter()
            .map(|v| t(*v))
            .filter(|v| v.is_finite())
            .collect();
        let low = if t(lower).is_finite() {
            t(lower)
        } else {
            shown.iter().copied().fold(f64::INFINITY, f64::min)
        };
        let high = if t(upper).is_finite() {
            t(upper)
        } else {
            shown.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        };
        Position {
            log,
            low,
            high,
            bounded: (t(lower).is_finite(), t(upper).is_finite()),
        }
    }

    fn of(&self, v: f64) -> f64 {
        let t = if self.log { libm::log10(v) } else { v };
        if self.high.is_nan() || self.low.is_nan() || self.high <= self.low {
            return if t.is_finite() { 0.5 } else { f64::NAN };
        }
        (t - self.low) / (self.high - self.low)
    }
}

/// The estimated parameters against their bounds: a row per parameter, the bounds the grey
/// range from 0 to 1 on the scale of the parameter (logarithmic where PEtab estimates it so),
/// the nominal value a hollow diamond, the final points of the converged starts grey points,
/// and the best fit a blue point with its value; a best fit within 1% of a bound is orange.
pub fn parameters(p: &Parameters) -> Built {
    let n = p.parameters.len();
    for (name, len) in [
        ("lower", p.lower.len()),
        ("upper", p.upper.len()),
        ("x", p.x.len()),
        ("nominal", p.nominal.as_ref().map_or(n, Vec::len)),
        ("scales", p.scales.as_ref().map_or(n, Vec::len)),
    ] {
        if len != n {
            return Err(format!("{n} parameters and {len} values of {name}"));
        }
    }
    for (k, run) in p.runs.iter().flatten().enumerate() {
        if !run.x.is_empty() && run.x.len() != n {
            return Err(format!(
                "run {k} has {} values of x and there are {n} parameters",
                run.x.len()
            ));
        }
    }
    let starts: Vec<&Vec<f64>> = p
        .runs
        .iter()
        .flatten()
        .filter(|r| r.outcome() == Outcome::Converged && !r.x.is_empty())
        .map(|r| &r.x)
        .collect();
    let rows: Vec<f64> = (0..n).map(|k| k as f64).collect();
    let mut best = Vec::with_capacity(n);
    let mut nominal = Vec::with_capacity(n);
    let (mut start_x, mut start_y) = (Vec::new(), Vec::new());
    let (mut bound_x, mut bound_y) = (Vec::new(), Vec::new());
    let mut labels = Vec::with_capacity(n);
    for k in 0..n {
        let scale = scale_of(p, k)?;
        let mut values = vec![p.x[k]];
        values.extend(p.nominal.as_ref().map(|v| v[k]));
        values.extend(starts.iter().map(|x| x[k]));
        let position = Position::new(p.lower[k], p.upper[k], scale.is_log(), &values);
        let at = position.of(p.x[k]);
        best.push(at);
        nominal.push(p.nominal.as_ref().map_or(f64::NAN, |v| position.of(v[k])));
        for x in &starts {
            start_x.push(position.of(x[k]));
            start_y.push(k as f64);
        }
        let (bounded_low, bounded_high) = position.bounded;
        if at.is_finite()
            && ((bounded_low && at <= AT_BOUND) || (bounded_high && at >= 1.0 - AT_BOUND))
        {
            bound_x.push(at);
            bound_y.push(k as f64);
        }
        labels.push(match scale {
            Scale::Lin => p.parameters[k].clone(),
            Scale::Log => format!("{} (ln)", p.parameters[k]),
            Scale::Log10 => format!("{} (log10)", p.parameters[k]),
        });
    }
    let mut x = axis(Some(LABELS[0]));
    x.min = Some(-0.04);
    x.max = Some(LEAST_END);
    x.ticks = Some(vec![0.0, 0.25, 0.5, 0.75, 1.0]);
    x.tick_labels = Some(["lower", "", "", "", "upper"].map(str::to_owned).to_vec());
    x.grid = true;
    let mut y = category_axis(None, labels.clone());
    y.reverse = true;
    if n == 0 {
        y = axis(None);
    }
    let mut pl = plot("parameters", 0, 0, x, y);
    let mut range = element(
        "bounds".to_owned(),
        ElementKind::Bar {
            x: rows.clone(),
            height: vec![1.0; n],
            err: None,
            horizontal: true,
            width: Some(0.42),
            error_cap: 0.0,
            error_width: None,
            error_color: None,
            base: None,
            edge_color: None,
            edge_width: None,
        },
    );
    range.style = Style {
        color: Some(LIGHT_GREY.to_owned()),
        opacity: 0.7,
        ..Style::default()
    };
    pl.elements.push(labelled(range, "bounds", "bounds"));
    if !start_x.is_empty() {
        let mut style = marker_style(GREY, MarkerType::Circle, 5.0);
        style.opacity = 0.6;
        pl.elements.push(labelled(
            curve("starts".to_owned(), start_x, start_y, style),
            "converged starts",
            "starts",
        ));
    }
    if p.nominal.is_some() {
        let mut style = marker_style(BLACK, MarkerType::Diamond, 9.0);
        style.marker.fill = Some("none".to_owned());
        style.marker.edge = Some(BLACK.to_owned());
        style.marker.edge_width = 1.5;
        pl.elements.push(labelled(
            curve("nominal".to_owned(), nominal, rows.clone(), style),
            "nominal",
            "nominal",
        ));
    }
    pl.elements.push(labelled(
        curve(
            "best".to_owned(),
            best,
            rows.clone(),
            edged_marker_style(BLUE, MarkerType::Circle, 9.0, 1.0),
        ),
        "best fit",
        "best",
    ));
    if !bound_x.is_empty() {
        pl.elements.push(labelled(
            curve(
                "at_bound".to_owned(),
                bound_x,
                bound_y,
                edged_marker_style(ORANGE, MarkerType::Circle, 9.0, 1.0),
            ),
            "at a bound",
            "at_bound",
        ));
    }
    for k in 0..n {
        let mut t = text(
            format!("value_{k}"),
            1.05,
            k as f64,
            &format!(
                "{}  [{}, {}]",
                format_g(p.x[k], 4),
                format_g(p.lower[k], 4),
                format_g(p.upper[k], 4)
            ),
            Anchor::Start,
            BLACK,
        );
        if let ElementKind::Text { size, .. } = &mut t.kind {
            *size = Some(10.0);
        }
        pl.elements.push(t);
    }
    if n == 0 {
        crate::runs::empty(&mut pl, "note", "no estimated parameters");
    }
    let title = title_of(&p.title, "Parameters");
    let width = width_of(p.width, 520.0 + widest(&labels))?;
    let height = (100.0 + 30.0 * n as f64).max(260.0) + if title.is_some() { 30.0 } else { 0.0 };
    let mut f = figure(width, height, 1, 1);
    f.title = title;
    let groups = ["bounds", "starts", "nominal", "best", "at_bound"].map(str::to_owned);
    let mut legend = right_legend(used_groups(std::slice::from_ref(&pl), &groups), None);
    legend.position = FigureLegendPosition::Bottom;
    f.legends = Some(vec![legend]);
    f.plots.push(pl);
    fit_values(&mut f);
    Ok(f)
}

/// The label of the axis of the positions, and shorter ones for a narrow figure.
const LABELS: [&str; 3] = [
    "Position within the bounds, on the scale of the parameter",
    "Position within the bounds,\non the scale of the parameter",
    "Position within the bounds",
];

/// The upper end of the axis of the positions at least, which leaves the values room at the
/// width of the builder.
const LEAST_END: f64 = 1.55;

/// The gap in pixels between the end of a value and the right of its panel.
const VALUE_GAP: f64 = 6.0;

/// The largest share of its panel the values with their bounds take; beyond, the values are
/// given alone.
const MOST_SHARE: f64 = 0.45;

/// The largest share of its panel the end of the axis leaves a value alone: the bounds keep at
/// least the rest of the panel, at a width too narrow for the value as well.
const MOST_VALUE_SHARE: f64 = 0.6;

/// The share of the width of the panel a value takes, with its gap.
fn share_of(text: &str, size: Option<f64>, panel: f64) -> f64 {
    (sbmlsim_plot::text_width(text, size.unwrap_or(10.0)) + VALUE_GAP) / panel
}

/// The position, the text and the size of the value of every parameter.
fn values(plot: &mut sbmlsim_plot::Plot) -> Vec<(f64, &mut String, Option<f64>)> {
    plot.elements
        .iter_mut()
        .filter(|e| e.id.starts_with("value_"))
        .filter_map(|e| match &mut e.kind {
            ElementKind::Text {
                x: Some(x),
                text,
                size,
                ..
            } => Some((*x, text, *size)),
            _ => None,
        })
        .collect()
}

/// Fits the texts into the figure at its width: gives the values without their bounds where
/// they would take most of the panel the renderer gives it, raises the upper end of the axis so
/// that the value of every parameter right of its bounds ends inside the panel, and gives the
/// axis a shorter label where its label would reach out of the figure.
fn fit_values(f: &mut Figure) {
    let panel = sbmlsim_plot::geometry(f).plots[0].rect.width;
    let mut texts = values(&mut f.plots[0]);
    if texts
        .iter()
        .any(|(_, text, size)| share_of(text, *size, panel) > MOST_SHARE)
    {
        for (_, text, _) in &mut texts {
            if let Some((value, _)) = text.split_once("  [") {
                **text = value.to_owned();
            }
        }
    }
    // the end of the axis hardly changes the panel: a second step takes up what is left
    for _ in 0..2 {
        let panel = sbmlsim_plot::geometry(f).plots[0].rect.width;
        let plot = &mut f.plots[0];
        let Some(min) = plot.x.min else {
            return;
        };
        let mut end = LEAST_END;
        for (x, text, size) in values(plot) {
            let share = share_of(text, size, panel).min(MOST_VALUE_SHARE);
            end = end.max(min + (x - min) / (1.0 - share));
        }
        plot.x.max = Some(end);
    }
    // the label of the axis is centred on the panel: the first which fits into the figure
    for label in LABELS {
        f.plots[0].x.label = Some(label.to_owned());
        let geometry = sbmlsim_plot::geometry(f);
        let rect = geometry.plots[0].rect;
        let size = f.plots[0].x.label_size.unwrap_or(f.fonts.label);
        let half = sbmlsim_plot::text_width(label, size) / 2.0;
        let centre = rect.x + rect.width / 2.0;
        if centre - half >= 0.0 && centre + half <= geometry.width {
            return;
        }
    }
}
