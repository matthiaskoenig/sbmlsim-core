//! The starts of a fit: the waterfall of their final objectives and the traces of their costs,
//! of their objectives where the runs give their offsets (`plot_waterfall` and `plot_traces` of
//! the fit report of sbmlsim).

use sbmlsim_plot::{AxisScale, Coordinates, LegendLoc, LineType, MarkerType};

use crate::Built;
use crate::build::{
    BLACK, GREEN, GREY, ORANGE, RED, axis, category_color, curve, edged_marker_style, extent,
    figure, labelled, line_style, marker_style, plot, positive, text, title_of,
};
use crate::input::{Fit, Outcome};

/// The decades a log axis shows below its largest value when it sets none.
const DEFAULT_DECADES: f64 = 6.0;

/// The size of the figure of the starts, square as in the fit report.
const SIZE: f64 = 400.0;

/// Marks a panel which has nothing to draw: its elements removed (lines on axes without data
/// mean nothing), a note in its middle, e.g. `no measurements`, and its axes without ticks and
/// grid lines.
pub(crate) fn empty(p: &mut sbmlsim_plot::Plot, id: &str, content: &str) {
    p.elements.clear();
    for a in [&mut p.x, &mut p.y] {
        a.ticks_visible = false;
        a.grid = false;
        a.ticks = None;
        a.tick_labels = None;
    }
    p.legend = false;
    p.elements.push(note(id, content));
}

/// A note in the middle of a panel, e.g. `no points`.
pub(crate) fn note(id: &str, content: &str) -> sbmlsim_plot::Element {
    let mut e = text(
        id.to_owned(),
        0.5,
        0.5,
        content,
        sbmlsim_plot::Anchor::Middle,
        crate::build::NOTE_COLOR,
    );
    e.coordinates = Coordinates::Axes;
    e
}

/// The final objective of every start, sorted, relative to the best one, on a logarithmic axis.
///
/// The y value of a start is `objective - best + 1`, so the best start is at 1 and a start
/// whose objective is one higher at 2: starts which reach the same optimum form a step. A start
/// which converged is a filled circle, one which stopped (at its iterations, its time) a hollow
/// one, and a start which failed (its objective not finite) a red cross at the top of the axis,
/// after the others; the legend counts them.
pub fn waterfall(fit: &Fit) -> Built {
    let mut finite: Vec<(f64, Outcome)> = Vec::new();
    let mut failed = 0usize;
    for run in &fit.runs {
        match run.outcome() {
            Outcome::Failed => failed += 1,
            outcome => finite.push((run.objective, outcome)),
        }
    }
    // a stable sort of numbers which are all finite: the same order for the same input
    finite.sort_by(|a, b| a.0.total_cmp(&b.0));
    let best = finite.first().map_or(0.0, |f| f.0);
    let offsets: Vec<f64> = finite.iter().map(|(o, _)| o - best + 1.0).collect();
    let ranks: Vec<f64> = (1..=finite.len()).map(|k| k as f64).collect();

    let mut x = axis(Some("Index (ordered start)"));
    x.grid = true;
    let n = fit.runs.len().max(1) as f64;
    x.min = Some(0.5);
    x.max = Some(n + 0.5);
    if n <= 10.0 {
        x.ticks = Some((1..=fit.runs.len().max(1)).map(|k| k as f64).collect());
    }
    let mut y = axis(Some("Objective - best objective + 1"));
    y.scale = AxisScale::Log;
    y.grid = true;
    let high = extent(&offsets).map_or(1.0, |(_, hi)| hi);
    // where a failed start is drawn: above the highest start, below the top of the axis
    let top = high * 3.0;
    y.min = Some(0.5);
    y.max = Some(if failed > 0 { top * 2.0 } else { top });

    let mut p = plot("waterfall", 0, 0, x, y);
    p.legend_loc = Some(LegendLoc::UpperLeft);
    if !finite.is_empty() {
        p.elements.push(curve(
            "objectives".to_owned(),
            ranks.clone(),
            offsets.clone(),
            line_style(GREY, LineType::Solid, 1.5),
        ));
    }
    for (outcome, id, label, fill) in [
        (Outcome::Converged, "converged", "converged", None),
        (Outcome::Stopped, "stopped", "not converged", Some("none")),
    ] {
        let (xs, ys): (Vec<f64>, Vec<f64>) = finite
            .iter()
            .zip(ranks.iter().zip(&offsets))
            .filter(|((_, o), _)| *o == outcome)
            .map(|(_, (r, y))| (*r, *y))
            .unzip();
        if xs.is_empty() {
            continue;
        }
        let color = if outcome == Outcome::Converged {
            GREEN
        } else {
            ORANGE
        };
        let mut style = edged_marker_style(color, MarkerType::Circle, 8.0, 1.0);
        if let Some(fill) = fill {
            style.marker.fill = Some(fill.to_owned());
            style.marker.edge = Some(color.to_owned());
            style.marker.edge_width = 1.5;
        }
        let count = xs.len();
        p.elements.push(labelled(
            curve(id.to_owned(), xs, ys, style),
            &format!("{label} ({count})"),
            id,
        ));
    }
    if failed > 0 {
        let xs: Vec<f64> = (finite.len() + 1..=finite.len() + failed)
            .map(|k| k as f64)
            .collect();
        let mut e = curve(
            "failed".to_owned(),
            xs,
            vec![top; failed],
            marker_style(RED, MarkerType::X, 9.0),
        );
        e.style.marker.edge_width = 2.0;
        p.elements
            .push(labelled(e, &format!("failed ({failed})"), "failed"));
    }
    if fit.runs.is_empty() {
        empty(&mut p, "note", "no starts");
    } else if finite.is_empty() {
        p.legend_loc = Some(LegendLoc::LowerRight);
        p.elements
            .push(note("note", "no start has a finite objective"));
    }
    let mut f = figure(SIZE, SIZE, 1, 1);
    f.title = title_of(&fit.title, "Waterfall");
    f.plots.push(p);
    Ok(f)
}

/// The cost of every iteration of every start on a logarithmic axis, the final cost of every
/// start a black point (`plot_traces` of the fit report). Where every start gives its `offset`
/// (a fit of a PEtab problem), the trace is the one of the objective, `cost - offset`, the
/// quantity of the waterfall and of the runs, and the axis says so. A start without a trace is
/// left out, a cost which is not finite is a gap, and the axis is linear when a finite value is
/// not positive or no value is.
pub fn traces(fit: &Fit) -> Built {
    let traced = || {
        fit.runs
            .iter()
            .enumerate()
            .filter(|(_, run)| run.trace.as_ref().is_some_and(|t| !t.is_empty()))
    };
    let objective = traced().count() > 0 && traced().all(|(_, run)| run.offset.is_finite());
    let traces: Vec<(usize, Vec<f64>)> = traced()
        .map(|(k, run)| {
            let costs = run.trace_costs();
            let shift = if objective { run.offset } else { 0.0 };
            (k, costs.into_iter().map(|c| c - shift).collect())
        })
        .collect();
    let log = traces
        .iter()
        .all(|(_, t)| t.iter().all(|c| !c.is_finite() || *c > 0.0))
        && traces
            .iter()
            .any(|(_, t)| !positive(t.iter().copied()).is_empty());
    let mut x = axis(Some("Iteration"));
    x.grid = true;
    let mut y = axis(Some(if objective { "Objective" } else { "Cost" }));
    y.grid = true;
    if log {
        y.scale = AxisScale::Log;
        // a fit from a far start falls by more decades than the six a log axis shows by
        // default, which would cut off its first iterations
        let costs = positive(traces.iter().flat_map(|(_, t)| t.iter().copied()));
        if let Some((lo, hi)) = extent(&costs) {
            let decades = libm::ceil(libm::log10(hi / lo)) + 1.0;
            if decades > DEFAULT_DECADES {
                y.max_decades = Some(decades);
            }
        }
    }
    let mut p = plot("traces", 0, 0, x, y);
    p.legend = false;
    let total = fit.runs.len();
    for (k, trace) in &traces {
        let shown: Vec<f64> = trace
            .iter()
            .map(|c| if c.is_finite() { *c } else { f64::NAN })
            .collect();
        let iterations: Vec<f64> = (0..shown.len()).map(|i| i as f64).collect();
        let color = category_color(*k, total);
        let mut style = line_style(&color, LineType::Solid, 1.5);
        style.opacity = 0.8;
        p.elements.push(curve(
            format!("trace_{k}"),
            iterations,
            shown.clone(),
            style,
        ));
        let last = shown.len() - 1;
        let mut end = marker_style(BLACK, MarkerType::Circle, 6.0);
        end.opacity = 0.8;
        p.elements.push(curve(
            format!("end_{k}"),
            vec![last as f64],
            vec![shown[last]],
            end,
        ));
    }
    if traces.is_empty() {
        empty(&mut p, "note", "no trace of the iterations");
    }
    let mut f = figure(SIZE, SIZE, 1, 1);
    f.title = title_of(&fit.title, "Optimizer traces");
    f.plots.push(p);
    Ok(f)
}
