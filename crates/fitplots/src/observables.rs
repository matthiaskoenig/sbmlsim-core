//! The observables with their data and the prediction of the best fit (the curves of the figure
//! of a fit mapping of the fit report of sbmlsim), a panel per observable (or experiment).

use sbmlsim_plot::{AxisScale, ElementKind, Errors, LineType, MarkerType};

use crate::Built;
use crate::agreement::panels;
use crate::build::{
    BLACK, area, curve, edged_marker_style, extent, labelled, line_style, padded, title_of,
};
use crate::input::{Curve, Evaluation, Group, Noise};
use crate::points::{INTERVAL, Intervals, NO_EXPERIMENT, Points};
use crate::runs::empty;

/// A complete grid needs a single noise model. Fall back to the measured
/// rows for ambiguous curves or gaps, never bridge a failed evaluation.
fn bounds(c: &Curve, noise: Noise, log: bool) -> Option<(Vec<f64>, Vec<f64>)> {
    let sigma = c.sigma.as_ref()?;
    if c.time.len() < 2 || c.time.first() == c.time.last() {
        return None;
    }
    let mut lower = Vec::with_capacity(c.time.len());
    let mut upper = Vec::with_capacity(c.time.len());
    for ((&t, &f), &s) in c.time.iter().zip(&c.values).zip(sigma) {
        if !t.is_finite() || (log && f <= 0.0) {
            return None;
        }
        let (lo, hi) = noise.interval(f, s)?;
        lower.push(lo);
        upper.push(hi);
    }
    Some((lower, upper))
}

/// The observables over time: the measurements of every experiment as squares with the sigma of
/// their noise as error bars, and the prediction of the best fit as a line in the same colour,
/// the given simulated curves or else the simulated values at the measured times (hollow
/// circles on the line). With `log` the values are on a logarithmic axis, on which a value
/// which is not positive is a gap. A measurement of a steady state (time `inf`) has no place on
/// the axis of time and is left out.
pub fn observables(e: &Evaluation) -> Built {
    let points = Points::of(e)?;
    for c in e.curves.iter().flatten() {
        if let Some(name) = &c.distribution {
            Noise::from_name(name)?;
        }
        if let Some(sigma) = &c.sigma
            && sigma.len() != c.time.len()
        {
            return Err(format!(
                "the curve of {} has {} times and {} sigmas",
                c.observable,
                c.time.len(),
                sigma.len()
            ));
        }
        if c.time.len() != c.values.len() {
            return Err(format!(
                "the curve of {} in {} has {} times and {} values",
                c.observable,
                curve_experiment(c),
                c.time.len(),
                c.values.len()
            ));
        }
    }
    let title = title_of(&e.title, "Observables");
    let shown = |v: f64| {
        if e.log && (v.is_nan() || v <= 0.0) {
            f64::NAN
        } else {
            v
        }
    };
    let f = panels(
        &points,
        title,
        &["data", "fit", INTERVAL],
        |k, mut p| {
            p.y.label = Some("Value".to_owned());
            if e.log {
                p.y.scale = AxisScale::Log;
            }
            let mut steady = 0usize;
            let mut drawn = false;
            // the values the axis holds: the data and the prediction, and the ends of the
            // error bars of the data, which it holds as well when they are drawn
            let mut values: Vec<f64> = Vec::new();
            let mut ends: Vec<f64> = Vec::new();
            let mut intervals = Intervals::default();
            let mut bands = Vec::new();
            for color in 0..points.colors.len() {
                let mut of: Vec<_> = points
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
                // the order of time, ties in the order of the measurements
                of.sort_by(|a, b| a.time.total_cmp(&b.time));
                let hex = points.color(color);
                let name = &points.colors[color];
                let (observable, experiment) = match points.by {
                    Group::Observable => (&points.groups[k], name),
                    Group::Experiment => (name, &points.groups[k]),
                };
                let mut matching =
                    e.curves.iter().flatten().filter(|c| {
                        &c.observable == observable && curve_experiment(c) == experiment
                    });
                let given = matching.next();
                if e.prediction_intervals.unwrap_or(true) {
                    let noise = of[0].noise;
                    if let Some(c) = given
                        && matching.next().is_none()
                        && of.iter().all(|q| q.noise == noise)
                        && let Some((lower, upper)) = bounds(
                            c,
                            c.distribution
                                .as_deref()
                                .and_then(|d| Noise::from_name(d).ok())
                                .unwrap_or(noise),
                            e.log,
                        )
                    {
                        ends.extend(lower.iter().chain(&upper).copied().map(shown));
                        bands.push((color, c, lower, upper));
                    } else {
                        for q in &of {
                            if shown(q.simulated).is_finite()
                                && let Some((lo, hi)) = q.interval()
                            {
                                intervals.push((q.time, lo), (q.time, hi));
                            }
                        }
                    }
                }
                values.extend(
                    of.iter()
                        .flat_map(|q| [shown(q.measured), shown(q.simulated)]),
                );
                if let Some(c) = given {
                    values.extend(c.values.iter().map(|v| shown(*v)));
                }
                if points.weighted {
                    // the error bars of a value the axis has no place for are not drawn
                    ends.extend(
                        of.iter()
                            .filter(|q| shown(q.measured).is_finite())
                            .flat_map(|q| {
                                let (low, high) = q.errors();
                                [shown(q.measured - low), shown(q.measured + high)]
                            }),
                    );
                }
                let mut fit = match given {
                    Some(c) => curve(
                        format!("fit_{k}_{color}"),
                        c.time.clone(),
                        c.values.iter().map(|v| shown(*v)).collect(),
                        line_style(&hex, LineType::Solid, 2.0),
                    ),
                    None => {
                        let mut style = line_style(&hex, LineType::Solid, 2.0);
                        style.marker.kind = MarkerType::Circle;
                        style.marker.size = 6.0;
                        style.marker.fill = Some("none".to_owned());
                        style.marker.edge = Some(hex.clone());
                        style.marker.edge_width = 1.5;
                        curve(
                            format!("fit_{k}_{color}"),
                            of.iter().map(|q| q.time).collect(),
                            of.iter().map(|q| shown(q.simulated)).collect(),
                            style,
                        )
                    }
                };
                fit.style.opacity = 0.9;
                // a single colour (one experiment) is the data in black and the best fit in
                // colour, several are the data and the best fit of every colour in its colour
                let single = points.colors.len() == 1;
                fit = if single {
                    labelled(fit, "best fit", "fit")
                } else {
                    labelled(fit, name, &points.color_group(color))
                };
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
                if points.weighted
                    && let ElementKind::Curve {
                        yerr, error_width, ..
                    } = &mut data.kind
                {
                    // the sigma of a logarithmic noise is of the logarithm: its error bars
                    // are a factor below and above the value
                    *yerr = Some(if of.iter().any(|q| q.noise.logarithmic()) {
                        let (low, high) = of.iter().map(|q| q.errors()).unzip();
                        Errors::Sides { low, high }
                    } else {
                        Errors::Symmetric(of.iter().map(|q| q.sigma).collect())
                    });
                    *error_width = Some(1.0);
                }
                if single {
                    data = labelled(data, "data", "data");
                } else {
                    data.legend = Some(points.color_group(color));
                }
                p.elements.push(fit);
                p.elements.push(data);
            }
            // an error bar longer than the span of the values of the panel would cross it from
            // edge to edge and say nothing of a single point: such error bars are left out
            let span = extent(&values).map_or(0.0, |(lo, hi)| hi - lo);
            let widest_sigma = points
                .of_group(k)
                .map(|q| {
                    let (low, high) = q.errors();
                    low.max(high)
                })
                .filter(|s| s.is_finite())
                .fold(0.0, f64::max);
            let bars = widest_sigma <= span;
            if !bars {
                for el in &mut p.elements {
                    if let ElementKind::Curve {
                        yerr, error_width, ..
                    } = &mut el.kind
                    {
                        *yerr = None;
                        *error_width = None;
                    }
                }
            }
            ends.extend(intervals.y.iter().copied().map(shown));
            if let Some((lo, hi)) = limits(&values, if bars { &ends } else { &[] }, e.log) {
                p.y.min = Some(lo);
                p.y.max = Some(hi);
                if e.log {
                    for v in &mut intervals.y {
                        if *v <= 0.0 {
                            *v = lo;
                        }
                    }
                }
            }
            for (color, c, mut lower, upper) in bands {
                if e.log
                    && let Some(min) = p.y.min
                {
                    for v in &mut lower {
                        *v = v.max(min);
                    }
                }
                let band = area(
                    format!("band_{k}_{color}"),
                    c.time.clone(),
                    lower,
                    upper,
                    "#008880",
                    0.18,
                );
                p.elements
                    .insert(0, labelled(band, "95% prediction interval", INTERVAL));
            }
            intervals.draw(&mut p, k);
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

/// How far below and above its values a logarithmic axis reaches at most for the ends of their
/// error bars: a decade. A lower end closer to zero, as a sigma as large as its value gives, runs
/// off the bottom of the panel instead of squeezing the values into its top.
const LOG_REACH: f64 = 10.0;

/// The limits of the y axis of a panel: the values (the data and the prediction) and the ends of
/// the error bars of the data with a margin, on a linear axis 8% of their span on both sides, on
/// a logarithmic one a factor of 1.5. On a logarithmic axis an end at or below zero (or not a
/// number) has no place and is left out, and the ends count up to a decade beyond the values;
/// the error bars are drawn up to the edge of the panel. `None` without a value.
fn limits(values: &[f64], ends: &[f64], log: bool) -> Option<(f64, f64)> {
    let (lo, hi) = extent(values)?;
    let (lo, hi) = extent(ends)
        .map(|(a, b)| {
            if log {
                (lo.min(a.max(lo / LOG_REACH)), hi.max(b.min(hi * LOG_REACH)))
            } else {
                (lo.min(a), hi.max(b))
            }
        })
        .unwrap_or((lo, hi));
    Some(if log {
        (lo / 1.5, hi * 1.5)
    } else {
        padded(lo, hi, 0.08)
    })
}

/// The experiment of a curve as the points name it: none (absent or empty) is
/// [`NO_EXPERIMENT`], as for a measurement.
fn curve_experiment(c: &Curve) -> &str {
    c.experiment
        .as_deref()
        .filter(|x| !x.is_empty())
        .unwrap_or(NO_EXPERIMENT)
}
