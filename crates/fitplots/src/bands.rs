//! The prediction bands of an ensemble over the measurements, a panel per observable (or
//! experiment): the median of the members as a line, the central bands of their levels as
//! nested areas and the bands of the observation with the noise of the measurements as dashed
//! lines, in the colour of the experiment (or observable), with the data as squares.

use sbmlsim_plot::{LineType, MarkerType};

use crate::Built;
use crate::agreement::panels;
use crate::build::{
    BAND_OPACITY, BLACK, area, curve, edged_marker_style, extent, format_g, labelled, line_style,
    padded, title_of,
};
use crate::input::{BandCurve, BandLevel, Group, Noise, PredictionBands};
use crate::points::{NO_EXPERIMENT, Point, Points};
use crate::runs::empty;

/// The name of a level, e.g. `95%`.
fn percent(level: f64) -> String {
    format!("{}%", format_g(100.0 * level, 3))
}

/// The experiment of a curve as the points name it.
fn experiment_of(c: &BandCurve) -> &str {
    c.experiment
        .as_deref()
        .filter(|x| !x.is_empty())
        .unwrap_or(NO_EXPERIMENT)
}

/// The index of a name in names, appended when new.
fn index_of(names: &mut Vec<String>, name: &str) -> usize {
    match names.iter().position(|n| n == name) {
        Some(k) => k,
        None => {
            names.push(name.to_owned());
            names.len() - 1
        }
    }
}

/// The panels and colours of the measurements and then of the curves, and the points of the
/// measurements.
fn points_of(e: &PredictionBands) -> Points {
    let mut groups = Vec::new();
    let mut colors = Vec::new();
    let mut place = |observable: &str, experiment: &str| match e.by {
        Group::Observable => (
            index_of(&mut groups, observable),
            index_of(&mut colors, experiment),
        ),
        Group::Experiment => (
            index_of(&mut groups, experiment),
            index_of(&mut colors, observable),
        ),
    };
    let mut points = Vec::with_capacity(e.measurements.len());
    for m in &e.measurements {
        let experiment = m
            .experiment
            .as_deref()
            .filter(|x| !x.is_empty())
            .unwrap_or(NO_EXPERIMENT);
        let (group, color) = place(&m.observable, experiment);
        points.push(Point {
            group,
            color,
            time: m.time,
            measured: m.measurement,
            simulated: f64::NAN,
            sigma: f64::NAN,
            noise: Noise::Normal,
        });
    }
    for c in &e.curves {
        place(&c.observable, experiment_of(c));
    }
    Points {
        groups,
        colors,
        points,
        weighted: false,
        by: e.by,
    }
}

/// Checks that every array of a band of a curve is one value per time.
fn check(c: &BandCurve) -> Result<(), String> {
    let n = c.time.len();
    let what = format!("the curve of {} in {}", c.observable, experiment_of(c));
    let summaries = std::iter::once(("prediction", &c.prediction))
        .chain(c.observation.as_ref().map(|o| ("observation", o)));
    for (name, summary) in summaries {
        let lengths = std::iter::once(summary.median.len()).chain(
            summary
                .bands
                .iter()
                .flat_map(|b| [b.lower.len(), b.upper.len()]),
        );
        for length in lengths {
            if length != n {
                return Err(format!(
                    "{what} has {n} times and {length} values of its {name}"
                ));
            }
        }
    }
    Ok(())
}

/// The bands of a summary from the widest level down.
fn widest_first(bands: &[BandLevel]) -> Vec<&BandLevel> {
    let mut sorted: Vec<&BandLevel> = bands.iter().collect();
    sorted.sort_by(|a, b| b.level.total_cmp(&a.level));
    sorted
}

/// The prediction bands of an ensemble over the measurements over time, see the module. With
/// `log` the values are on a logarithmic axis, on which a value which is not positive is a gap.
/// A measurement of a steady state (time `inf`) has no place on the axis of time and is left
/// out.
pub fn prediction_bands(e: &PredictionBands) -> Built {
    for c in &e.curves {
        check(c)?;
    }
    let points = points_of(e);
    let title = title_of(&e.title, "Prediction bands");
    let shown = |v: f64| {
        if e.log && (v.is_nan() || v <= 0.0) {
            f64::NAN
        } else {
            v
        }
    };
    let shown_all = |values: &[f64]| values.iter().map(|v| shown(*v)).collect::<Vec<f64>>();
    let single = points.colors.len() == 1;
    // a legend entry per level of the bands, from the widest down
    let mut levels: Vec<f64> = e
        .curves
        .iter()
        .flat_map(|c| c.prediction.bands.iter().map(|b| b.level))
        .collect();
    levels.sort_by(|a, b| b.total_cmp(a));
    levels.dedup();
    let band_names: Vec<String> = levels
        .iter()
        .map(|l| format!("{} band", percent(*l)))
        .collect();
    let mut groups: Vec<&str> = vec!["data", "median"];
    groups.extend(band_names.iter().map(String::as_str));
    groups.push("observation");
    let f = panels(
        &points,
        title,
        &groups,
        |k, mut p| {
            p.y.label = Some("Value".to_owned());
            if e.log {
                p.y.scale = sbmlsim_plot::AxisScale::Log;
            }
            let mut values: Vec<f64> = Vec::new();
            let mut drawn = false;
            let mut steady = 0usize;
            for color in 0..points.colors.len() {
                let hex = points.color(color);
                let name = &points.colors[color];
                let (observable, experiment) = match points.by {
                    Group::Observable => (&points.groups[k], name),
                    Group::Experiment => (name, &points.groups[k]),
                };
                let given = e
                    .curves
                    .iter()
                    .find(|c| &c.observable == observable && experiment_of(c) == experiment);
                if let Some(c) = given {
                    drawn = true;
                    let observation = c
                        .observation
                        .as_ref()
                        .filter(|_| e.observation != Some(false));
                    // the widest band of the observation as dashed lines, beneath the bands
                    let widest = observation.and_then(|o| widest_first(&o.bands).first().copied());
                    if let Some(widest) = widest {
                        for (side, edge) in [("lower", &widest.lower), ("upper", &widest.upper)] {
                            let mut line = curve(
                                format!("observation_{side}_{k}_{color}"),
                                c.time.clone(),
                                shown_all(edge),
                                line_style(&hex, LineType::Dashed, 1.2),
                            );
                            line.style.opacity = 0.9;
                            values.extend(line_values(&line));
                            if single && side == "lower" {
                                let label = format!("{} observation", percent(widest.level));
                                line = labelled(line, &label, "observation");
                            }
                            p.elements.push(line);
                        }
                    }
                    // the bands from the widest down, each an area the narrower ones darken
                    for (b, band) in widest_first(&c.prediction.bands).into_iter().enumerate() {
                        let lower = shown_all(&band.lower);
                        let upper = shown_all(&band.upper);
                        values.extend(lower.iter().chain(&upper).copied());
                        let mut a = area(
                            format!("band_{k}_{color}_{b}"),
                            c.time.clone(),
                            lower,
                            upper,
                            &hex,
                            // a narrower band is darker in the legend as well
                            BAND_OPACITY + 0.08 * b as f64,
                        );
                        if single {
                            let name = format!("{} band", percent(band.level));
                            a = labelled(a, &name, &name);
                        }
                        p.elements.push(a);
                    }
                    let median = shown_all(&c.prediction.median);
                    values.extend(median.iter().copied());
                    let mut line = curve(
                        format!("median_{k}_{color}"),
                        c.time.clone(),
                        median,
                        line_style(&hex, LineType::Solid, 2.0),
                    );
                    line = if single {
                        labelled(line, "median", "median")
                    } else {
                        labelled(line, name, &points.color_group(color))
                    };
                    p.elements.push(line);
                }
                let mut of: Vec<&Point> = points
                    .of_group(k)
                    .filter(|q| q.color == color)
                    .filter(|q| {
                        let finite = q.time.is_finite();
                        if !finite {
                            steady += 1;
                        }
                        finite
                    })
                    .collect();
                if of.is_empty() {
                    continue;
                }
                drawn = true;
                of.sort_by(|a, b| a.time.total_cmp(&b.time));
                values.extend(of.iter().map(|q| shown(q.measured)));
                let mut data = curve(
                    format!("data_{k}_{color}"),
                    of.iter().map(|q| q.time).collect(),
                    of.iter().map(|q| shown(q.measured)).collect(),
                    edged_marker_style(
                        if single { BLACK } else { &hex },
                        MarkerType::Square,
                        7.0,
                        1.0,
                    ),
                );
                if single {
                    data = labelled(data, "data", "data");
                } else {
                    data.legend = Some(points.color_group(color));
                }
                p.elements.push(data);
            }
            if let Some((lo, hi)) = extent(&values) {
                let (lo, hi) = if e.log {
                    (lo / 1.5, hi * 1.5)
                } else {
                    padded(lo, hi, 0.08)
                };
                p.y.min = Some(lo);
                p.y.max = Some(hi);
            }
            if !drawn {
                let message = if steady > 0 {
                    "only steady-state measurements"
                } else {
                    "no measurements"
                };
                empty(&mut p, &format!("note_{k}"), message);
            }
            p
        },
        ("Time", "Value"),
    );
    Ok(f)
}

/// The values of a curve, for the extent of the axis.
fn line_values(line: &sbmlsim_plot::Element) -> Vec<f64> {
    match &line.kind {
        sbmlsim_plot::ElementKind::Curve { y, .. } => y.clone(),
        _ => Vec::new(),
    }
}
