//! The agreement of prediction and measurement: the goodness of fit and the Bland-Altman plot
//! (`plot_goodness_of_fit` and `plot_bland_altman` of the fit report of sbmlsim), a panel per
//! observable (or experiment), the points coloured by experiment (or observable).
//!
//! The data of a fit spans orders of magnitude, so a panel whose values are all positive has
//! logarithmic axes, and the agreement of the Bland-Altman plot as the log ratio
//! `log10(f(x) / y)`; a panel with a value which is zero or negative has linear axes and the
//! classical Bland-Altman plot of the difference `f(x) - y` over the mean. The scale is chosen
//! per panel: the panels of a figure are of different observables with limits of their own, and
//! one observable which starts at zero would otherwise squash the panels of all others into a
//! linear corner, or a logarithmic figure would drop its points of zero, which are the misfits
//! the plot is for. The label of a logarithmic axis says so, and every panel has the labels of
//! its axes, which no other panel shares.

use sbmlsim_plot::{Aspect, AxisScale, Figure, LegendLoc, LineType, MarkerType, Orientation, Plot};

use crate::Built;
use crate::build::{
    BAND_OPACITY, BLACK, POINT_OPACITY, POINT_SIZE, TWOFOLD, area, axis, corner_text, curve,
    edged_marker_style, extent, figure, format_g, grid_of, label_axes_not_shared, labelled,
    line_style, mean, padded, plot, right_legend, rule, sample_sd, title_of, used_groups,
};
use crate::input::{AgreementScale, Evaluation};
use crate::points::{INTERVAL, Intervals, Points};
use crate::runs::empty;

/// The width and the height of a panel (`PANEL_SIZE` of the fit report is 396 for one row).
const PANEL: f64 = 330.0;
/// The panels in a row.
const COLUMNS: usize = 3;
/// The space between two rows of panels as a share of a panel, more than the 0.3 of the other
/// figures: every panel has the label of its x axis above the title of the panel below it, and
/// the gap between the two is then clearly wider than the one between a title and its panel.
const ROW_SPACE: f64 = 0.42;

/// The legend groups of the lines, apart from the names of the colours (PEtab ids have no `:`).
const IDENTITY: &str = "line:identity";
const TWOFOLD_GROUP: &str = "line:twofold";
const BIAS: &str = "line:bias";
const LIMITS: &str = "line:limits";

/// The labels of the axes (`GOF_X_LABEL`, `GOF_Y_LABEL`, `ALTMAN_X_LABEL`, `ALTMAN_Y_LABEL`).
const GOF_X: &str = "Measurement y";
const GOF_Y: &str = "Prediction f(x)";
/// The labels of the logarithmic axes of the goodness of fit.
const GOF_LOG_X: &str = "Measurement y (log)";
const GOF_LOG_Y: &str = "Prediction f(x) (log)";
const ALTMAN_LOG_X: &str = "Geometric mean √(f(x) · y)";
const ALTMAN_LOG_Y: &str = "log10(f(x) / y)";
const ALTMAN_X: &str = "Mean (f(x) + y) / 2";
const ALTMAN_Y: &str = "Difference f(x) - y";

struct Panel {
    pairs: Vec<(f64, f64, usize)>,
    log: bool,
    intervals: Intervals,
    // Predictions whose additive lower bound crosses zero. Draw to the
    // panel boundary once its logarithmic limits have been set.
    open: Vec<(usize, f64)>,
}

/// Transform an observation into agreement coordinates, keeping the model
/// prediction fixed. On the log x axis the Bland-Altman segment is straight.
fn altman(m: f64, s: f64, log: bool) -> (f64, f64) {
    if log {
        (m.sqrt() * s.sqrt(), libm::log10(s) - libm::log10(m))
    } else {
        ((m + s) / 2.0, s - m)
    }
}

fn panel_data(e: &Evaluation, points: &Points, k: usize, p: &mut Plot, ba: bool) -> Panel {
    let mut rows: Vec<_> = points
        .of_group(k)
        .filter(|q| q.measured.is_finite() && q.simulated.is_finite())
        .collect();
    let n = rows.len();
    let positive = |q: &&crate::points::Point| q.measured > 0.0 && q.simulated > 0.0;
    let log = match e.agreement_scale {
        AgreementScale::Auto => n > 0 && rows.iter().all(positive),
        AgreementScale::Linear => false,
        AgreementScale::Log => true,
    };
    if log {
        rows.retain(positive);
        if rows.len() < n {
            p.title = Some(format!(
                "{} ({} nonpositive omitted)",
                points.groups[k],
                n - rows.len()
            ));
        }
    }
    let mut intervals = Intervals::default();
    let mut open = Vec::new();
    if e.prediction_intervals.unwrap_or(true) {
        for q in &rows {
            let Some((lo, hi)) = q.interval() else {
                continue;
            };
            let f = q.simulated;
            let project = |m| if ba { altman(m, f, log) } else { (m, f) };
            if log && lo <= 0.0 {
                intervals.push(project(f), project(hi));
                open.push((intervals.x.len() - 2, f));
            } else {
                intervals.push(project(lo), project(hi));
            }
        }
    }
    let pairs = rows
        .iter()
        .map(|q| (q.measured, q.simulated, q.color))
        .collect();
    Panel {
        pairs,
        log,
        intervals,
        open,
    }
}

/// The fold factor of a difference of decimal logarithms, in two decimals (`bias 1.02x`), in
/// three significant digits where two decimals do not show it.
fn fold(decades: f64) -> String {
    let factor = libm::pow(10.0, decades);
    if (0.1..1000.0).contains(&factor) {
        format!("{factor:.2}")
    } else {
        format_g(factor, 3)
    }
}

/// The coefficient of determination of a prediction, `1 - SSE / SST`, as `r_squared` of
/// `sbmlsim-stats` and the report of sbmlsim: negative for a prediction worse than the mean of
/// the measurements, NaN for fewer than two of them or measurements without spread.
fn r_squared(measured: &[f64], predicted: &[f64]) -> f64 {
    if measured.len() < 2 {
        return f64::NAN;
    }
    let m = mean(measured);
    let sst: f64 = measured.iter().map(|y| (y - m) * (y - m)).sum();
    let sse: f64 = measured
        .iter()
        .zip(predicted)
        .map(|(y, f)| (y - f) * (y - f))
        .sum();
    if sst > 0.0 { 1.0 - sse / sst } else { f64::NAN }
}

/// The figure of the panels of an evaluation, its legend of the colours and of the given lines
/// right of the grid; a figure of one empty panel without a measurement.
pub(crate) fn panels(
    points: &Points,
    title: Option<String>,
    lines: &[&str],
    mut panel: impl FnMut(usize, Plot) -> Plot,
    axes: (&str, &str),
) -> Figure {
    let n = points.groups.len();
    let (rows, columns) = grid_of(n, COLUMNS);
    let mut f = figure(
        PANEL * columns as f64,
        PANEL * rows as f64 + if title.is_some() { 30.0 } else { 0.0 },
        rows,
        columns,
    );
    f.title = title;
    f.grid.hspace = ROW_SPACE;
    if n == 0 {
        let mut p = plot("panel_0", 0, 0, axis(Some(axes.0)), axis(Some(axes.1)));
        empty(&mut p, "note", "no measurements");
        f.plots.push(p);
        return f;
    }
    for (k, name) in points.groups.iter().enumerate() {
        let (row, column) = ((k / columns as usize) as u32, (k % columns as usize) as u32);
        let mut x = axis(Some(axes.0));
        let mut y = axis(Some(axes.1));
        x.grid = true;
        y.grid = true;
        let mut p = plot(&format!("panel_{k}"), row, column, x, y);
        p.title = Some(name.clone());
        f.plots.push(panel(k, p));
    }
    label_axes_not_shared(&mut f.plots, columns as usize);
    let colors: Vec<String> = (0..points.colors.len())
        .map(|k| points.color_group(k))
        .collect();
    let mut groups = used_groups(&f.plots, &colors);
    let named = !groups.is_empty();
    let lines: Vec<String> = lines.iter().map(|g| (*g).to_owned()).collect();
    groups.extend(used_groups(&f.plots, &lines));
    if !groups.is_empty() {
        f.legends = Some(vec![right_legend(
            groups,
            named.then(|| points.color_title()),
        )]);
    }
    f
}

/// The points of a panel, a curve of markers per colour, labelled by the name of the colour.
pub(crate) fn draw_points(p: &mut Plot, points: &Points, xy: &[(f64, f64, usize)], k: usize) {
    for color in 0..points.colors.len() {
        let (x, y): (Vec<f64>, Vec<f64>) = xy
            .iter()
            .filter(|(_, _, c)| *c == color)
            .map(|(x, y, _)| (*x, *y))
            .unzip();
        if x.is_empty() {
            continue;
        }
        let mut style =
            edged_marker_style(&points.color(color), MarkerType::Circle, POINT_SIZE, 1.0);
        style.opacity = POINT_OPACITY;
        let mut c = curve(format!("points_{k}_{color}"), x, y, style);
        if !points.unnamed() {
            c = labelled(c, &points.colors[color], &points.color_group(color));
        }
        p.elements.push(c);
    }
}

/// The ends of the lines of a panel from `lo` to `hi`: two of its spans further on either side
/// (of the decades on a logarithmic axis), past the limits an equal aspect widens.
fn beyond(lo: f64, hi: f64, log: bool) -> (f64, f64) {
    if log {
        let decades = libm::log10(hi / lo);
        let factor = libm::pow(10.0, 2.0 * decades);
        (lo / factor, hi * factor)
    } else {
        let span = hi - lo;
        (lo - 2.0 * span, hi + 2.0 * span)
    }
}

/// The simulated against the measured values, a panel per observable (or experiment).
///
/// The axes of a panel have the same limits and an equal aspect, so the identity is its
/// diagonal at 45 degrees; a panel of positive values is logarithmic, any other one linear,
/// its labels saying which. Every panel has the dark red dotted lines of twofold (`f = 2y`,
/// `f = y/2`), clipped to the panel. The box of a panel states its points and prediction statistics on the original scale.
pub fn goodness_of_fit(e: &Evaluation) -> Built {
    let points = Points::of(e)?;
    let title = title_of(&e.title, "Goodness of fit");
    let f = panels(
        &points,
        title,
        &[IDENTITY, TWOFOLD_GROUP, INTERVAL],
        |k, mut p| {
            let Panel {
                pairs: xy,
                log,
                mut intervals,
                open,
            } = panel_data(e, &points, k, &mut p, false);
            let values: Vec<f64> = xy
                .iter()
                .flat_map(|(m, s, _)| [*m, *s])
                .chain(intervals.x.iter().copied())
                .collect();
            let (lo, hi) = match (extent(&values), log) {
                (Some((lo, hi)), true) => (lo / 2.0, hi * 2.0),
                (Some((lo, hi)), false) => padded(lo, hi, 0.08),
                (None, true) => (0.1, 1.0),
                (None, false) => (0.0, 1.0),
            };
            for a in [&mut p.x, &mut p.y] {
                a.min = Some(lo);
                a.max = Some(hi);
                if log {
                    a.scale = AxisScale::Log;
                }
            }
            if log {
                p.x.label = Some(GOF_LOG_X.to_owned());
                p.y.label = Some(GOF_LOG_Y.to_owned());
            }
            for (i, _) in open {
                intervals.x[i] = lo;
            }
            intervals.draw(&mut p, k);
            // one unit of y as long as one of x, so the identity is the diagonal at 45 degrees
            // in a panel of any shape, which widens the limits of one axis about their middle
            p.aspect = Some(Aspect::Equal);
            // the lines run past the limits, which the aspect may widen, and are clipped
            let (lo, hi) = beyond(lo, hi, log);
            // the lines of twofold on every panel: through the origin of a linear panel, which
            // a value of zero (an observable which starts at zero) or a negative one makes
            for (j, factor) in [2.0, 0.5].into_iter().enumerate() {
                let mut c = curve(
                    format!("twofold_{k}_{j}"),
                    vec![lo, hi],
                    vec![lo * factor, hi * factor],
                    line_style(TWOFOLD, LineType::Dotted, 2.0),
                );
                c.label = Some("2-fold".to_owned());
                c.legend = Some(TWOFOLD_GROUP.to_owned());
                p.elements.push(c);
            }
            p.elements.push(labelled(
                curve(
                    format!("identity_{k}"),
                    vec![lo, hi],
                    vec![lo, hi],
                    line_style(BLACK, LineType::Solid, 1.5),
                ),
                "prediction = measurement",
                IDENTITY,
            ));
            draw_points(&mut p, &points, &xy, k);
            if xy.is_empty() {
                empty(
                    &mut p,
                    &format!("note_{k}"),
                    if log {
                        "no positive pairs"
                    } else {
                        "no finite values"
                    },
                );
            } else {
                // on the values, not their logarithms, as the report of sbmlsim
                let measured: Vec<f64> = xy.iter().map(|(m, _, _)| *m).collect();
                let predicted: Vec<f64> = xy.iter().map(|(_, s, _)| *s).collect();
                let r2 = r_squared(&measured, &predicted);
                let mut text = format!("n = {}", xy.len());
                if r2.is_finite() {
                    text.push_str(&format!("\nR² = {r2:.2}"));
                }
                let errors: Vec<_> = xy.iter().map(|(m, s, _)| s - m).collect();
                let n = errors.len() as f64;
                let rmse = (errors.iter().map(|r| r * r).sum::<f64>() / n).sqrt();
                let mae = errors.iter().map(|r| r.abs()).sum::<f64>() / n;
                text.push_str(&format!(
                    "\nRMSE {}\nMAE {}\nBias {}",
                    format_g(rmse, 3),
                    format_g(mae, 3),
                    format_g(mean(&errors), 3)
                ));
                p.elements.push(corner_text(
                    format!("metrics_{k}"),
                    &text,
                    LegendLoc::UpperLeft,
                ));
            }
            p
        },
        (GOF_X, GOF_Y),
    );
    Ok(f)
}

/// The Bland-Altman plot of prediction and measurement, a panel per observable (or experiment).
///
/// A panel of positive values draws the log ratio `log10(f(x)/y)` over the geometric mean on a
/// logarithmic axis, whose bias and limits of agreement `bias ± 1.96 SD` are fold factors, with
/// the lines of twofold `±log10(2)`; another panel the difference `f(x) - y` over the mean. The
/// band of the limits, the bias (dash-dot), the limits (dashed) and no difference (solid) are
/// the styles of the fit report; the box of a panel states them.
pub fn bland_altman(e: &Evaluation) -> Built {
    let points = Points::of(e)?;
    let title = title_of(&e.title, "Bland-Altman");
    let f = panels(
        &points,
        title,
        &[IDENTITY, BIAS, LIMITS, TWOFOLD_GROUP, INTERVAL],
        |k, mut p| {
            let Panel {
                pairs: xy,
                log,
                mut intervals,
                open,
            } = panel_data(e, &points, k, &mut p, true);
            let shown: Vec<(f64, f64, usize)> = xy
                .iter()
                .map(|(m, s, c)| {
                    let (x, y) = altman(*m, *s, log);
                    (x, y, *c)
                })
                .collect();
            let ys: Vec<f64> = shown.iter().map(|(_, y, _)| *y).collect();
            let xs: Vec<f64> = shown
                .iter()
                .map(|(x, _, _)| *x)
                .chain(intervals.x.iter().copied())
                .collect();
            let bias = mean(&ys);
            let half = 1.96 * sample_sd(&ys);
            let (x_lo, x_hi) = match (extent(&xs), log) {
                (Some((lo, hi)), true) => (lo / 1.5, hi * 1.5),
                (Some((lo, hi)), false) => padded(lo, hi, 0.08),
                (None, true) => (0.1, 1.0),
                (None, false) => (0.0, 1.0),
            };
            let mut shown_y = ys.clone();
            shown_y.push(0.0);
            shown_y.extend(&intervals.y);
            if log {
                shown_y.extend([libm::log10(2.0), -(libm::log10(2.0))]);
            }
            if bias.is_finite() {
                shown_y.extend([bias - half, bias + half]);
            }
            // room above the points and the lines for the box of the agreement
            let (y_lo, y_hi) = extent(&shown_y).map_or((-1.0, 1.0), |(lo, hi)| {
                let (lo, hi) = padded(lo, hi, 0.08);
                (lo, hi + 0.3 * (hi - lo))
            });
            p.x.min = Some(x_lo);
            p.x.max = Some(x_hi);
            p.y.min = Some(y_lo);
            p.y.max = Some(y_hi);
            if log {
                p.x.scale = AxisScale::Log;
                p.x.label = Some(ALTMAN_LOG_X.to_owned());
                p.y.label = Some(ALTMAN_LOG_Y.to_owned());
            } else {
                p.x.label = Some(ALTMAN_X.to_owned());
                p.y.label = Some(ALTMAN_Y.to_owned());
            }
            if ys.len() >= 2 && bias.is_finite() {
                p.elements.push(area(
                    format!("band_{k}"),
                    vec![x_lo, x_hi],
                    vec![bias - half; 2],
                    vec![bias + half; 2],
                    BLACK,
                    BAND_OPACITY,
                ));
            }
            for (i, f) in open {
                // x = sqrt(f*m), so log10(f/m) = 2 log10(f/x).
                intervals.x[i] = x_lo;
                intervals.y[i] = 2.0 * (libm::log10(f) - libm::log10(x_lo));
            }
            intervals.draw(&mut p, k);
            p.elements.push(labelled(
                rule(
                    format!("identity_{k}"),
                    Orientation::Horizontal,
                    0.0,
                    line_style(BLACK, LineType::Solid, 1.5),
                ),
                "no difference",
                IDENTITY,
            ));
            if log {
                for (j, sign) in [1.0, -1.0].into_iter().enumerate() {
                    p.elements.push(labelled(
                        rule(
                            format!("twofold_{k}_{j}"),
                            Orientation::Horizontal,
                            sign * libm::log10(2.0),
                            line_style(TWOFOLD, LineType::Dotted, 2.0),
                        ),
                        "2-fold",
                        TWOFOLD_GROUP,
                    ));
                }
            }
            if bias.is_finite() {
                p.elements.push(labelled(
                    rule(
                        format!("bias_{k}"),
                        Orientation::Horizontal,
                        bias,
                        line_style(BLACK, LineType::Dashdot, 1.2),
                    ),
                    "bias",
                    BIAS,
                ));
            }
            if ys.len() >= 2 && bias.is_finite() {
                for (j, limit) in [bias - half, bias + half].into_iter().enumerate() {
                    p.elements.push(labelled(
                        rule(
                            format!("limit_{k}_{j}"),
                            Orientation::Horizontal,
                            limit,
                            line_style(BLACK, LineType::Dashed, 1.2),
                        ),
                        "limits of agreement",
                        LIMITS,
                    ));
                }
            }
            draw_points(&mut p, &points, &shown, k);
            if shown.is_empty() {
                empty(
                    &mut p,
                    &format!("note_{k}"),
                    if log {
                        "no positive pairs"
                    } else {
                        "no finite values"
                    },
                );
            } else {
                let text = if shown.len() == 1 {
                    let b = if log {
                        format!("{}x", fold(bias))
                    } else {
                        format_g(bias, 3)
                    };
                    format!("bias {b}\nLoA n/a\nn = 1")
                } else if log {
                    format!(
                        "bias {}x\nLoA {}-{}x\nn = {}",
                        fold(bias),
                        fold(bias - half),
                        fold(bias + half),
                        shown.len()
                    )
                } else {
                    format!(
                        "bias {}\nLoA {} to {}\nn = {}",
                        format_g(bias, 3),
                        format_g(bias - half, 3),
                        format_g(bias + half, 3),
                        shown.len()
                    )
                };
                p.elements.push(corner_text(
                    format!("metrics_{k}"),
                    &text,
                    LegendLoc::UpperRight,
                ));
            }
            p
        },
        (ALTMAN_LOG_X, ALTMAN_LOG_Y),
    );
    Ok(f)
}
