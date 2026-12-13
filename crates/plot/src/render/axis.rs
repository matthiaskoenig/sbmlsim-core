//! The axes of a plot: their limits, their ticks and the labels of the ticks.
//!
//! The rules follow `plot.ts` of sbmlsim-web (and with it `sbmlsim.plot`), so a figure of the
//! renderer and a panel of the web app have the same axes:
//!
//! - a linear axis spans its values with the margin [`AXIS_MARGIN`] of their span on both
//!   sides, a span of 0 is opened to 5 % of the value (or to 1 at 0), and no value gives
//!   `[0, 1]`,
//! - a logarithmic axis spans at most `max_decades` decades (6 by default) below its largest
//!   positive value with the margin of its decades, one value takes the decade below and the
//!   decade above it, and no positive value gives `[0.1, 1]`; a value which is not positive is
//!   no point of it,
//! - a category axis spans its categories from `-0.5` to `n - 0.5`,
//! - a linear value axis (y) of a quantity which is not negative, every value drawn against it
//!   at 0 or above it (a value [`ZERO_NOISE`] of the largest magnitude below 0 counted as 0),
//!   starts at 0 at the lowest and not at the margin below it, and the ends of its error bars
//!   below 0 hold no part of it (since 0.67.1; the rule of the panels of sbmlsim-web 0.14.2),
//! - `min` and `max` are the ends exactly, and with one of them the other end is derived from
//!   the values cut at it,
//! - a `frame` is the values the axis is derived from instead of the drawn ones.
//!
//! Charton draws every axis as a linear axis of the coordinate `u`, which is the value, its
//! `log10` on a logarithmic axis, and its negative on a reversed axis, with the ticks this module
//! computes. Every transcendental function goes through `libm`, so the native and the wasm
//! build compute the same bits.

use crate::spec::{Axis, AxisScale};

/// The margin of the limits of an axis, a share of its span on both sides (matplotlib's).
pub(crate) const AXIS_MARGIN: f64 = 0.05;
/// The share of the largest magnitude of the values of a linear value axis which a value below
/// 0 may reach and still count as 0 (since 0.67.1, `ZERO_NOISE` of sbmlsim-web): an integrator
/// leaves a quantity which starts at 0, or decays to it, a few of its tolerances below it, which
/// is no value a reader can see.
pub(crate) const ZERO_NOISE: f64 = 1e-6;
/// The decades of data a logarithmic axis shows when its spec gives none.
pub(crate) const LOG_DECADES: f64 = 6.0;
/// The fewest ticks of an axis.
const LEAST_TICKS: f64 = 3.0;
/// The most ticks of an axis.
const MOST_TICKS: f64 = 8.0;
/// The pixels one tick of the x axis is given.
pub(crate) const X_TICK_ROOM: f64 = 70.0;
/// The pixels one tick of the y axis is given.
pub(crate) const Y_TICK_ROOM: f64 = 50.0;
/// The most decimals of a plain tick label; an axis which needs more is exponential.
const PLAIN_DECIMALS: i32 = 6;
/// The digits after the point of the mantissa of an exponential tick label at least.
const EXPONENTIAL_DIGITS: i32 = 2;
/// The most digits a tick label grows to.
const MOST_DIGITS: i32 = 16;
/// The span of a linear axis below which its coordinate is the value scaled by a power of ten
/// (since 0.54.1): Charton draws a domain narrower than the precision of a double, about
/// `2.2e-16`, as one line at its middle, so the values of a curve of order `1e-25` were drawn
/// flat with every tick at one place.
const SMALL_SPAN: f64 = 1e-9;

/// `log10` of the crate, the same bits in every build.
pub(crate) fn log10(v: f64) -> f64 {
    libm::log10(v)
}

/// [`ResolvedAxis::share`] of a coordinate on a domain computed already, for a caller which
/// maps many coordinates onto one axis (a domain of a log axis takes two `log10`).
pub(crate) fn share_in((lo, hi): (f64, f64), u: f64) -> f64 {
    if hi > lo { (u - lo) / (hi - lo) } else { 0.5 }
}

/// `10^e` of the crate, the same bits in every build.
pub(crate) fn pow10(e: f64) -> f64 {
    libm::pow(10.0, e)
}

/// The room the ticks of an axis are given: the pixels of one tick of a linear axis, and of a
/// log axis the pixels matplotlib gives one tick (since 0.33.0; `get_tick_space`: three tick
/// label sizes along x, two along y), from which `LogLocator` takes the number of its decades.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TickRoom {
    /// The pixels of one tick of a linear axis.
    pub linear: f64,
    /// The pixels of one tick of a log axis.
    pub log: f64,
}

impl TickRoom {
    /// The room of the ticks of an x axis of tick labels of `size`.
    pub(crate) fn x(size: f64) -> Self {
        TickRoom {
            linear: X_TICK_ROOM,
            log: 3.0 * size,
        }
    }

    /// The room of the ticks of a y axis of tick labels of `size`.
    pub(crate) fn y(size: f64) -> Self {
        TickRoom {
            linear: Y_TICK_ROOM,
            log: 2.0 * size,
        }
    }
}

/// How the values of an axis become its coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transform {
    /// The value.
    Linear,
    /// `log10` of the value; a value which is not positive has no coordinate.
    Log,
    /// The position of a category, 0, 1, ...
    Category,
}

/// An axis with its limits and ticks resolved.
#[derive(Debug, Clone)]
pub(crate) struct ResolvedAxis {
    /// How a value becomes its coordinate.
    pub transform: Transform,
    /// Whether the axis runs from its upper to its lower limit.
    pub reverse: bool,
    /// The lower limit in data units.
    pub low: f64,
    /// The upper limit in data units, above `low`.
    pub high: f64,
    /// The ticks in data units with their labels.
    pub ticks: Vec<(f64, String)>,
    /// The multiplier of the labels, `×10^{n}`, written at the end of the axis (since 0.31.0).
    pub multiplier: Option<String>,
    /// The tick marks of a log axis in data units, each with whether it is major (since
    /// 0.33.0): the decades of `LogLocator` long and its minor ticks short, as matplotlib draws
    /// them; `None` for an axis whose marks are the ticks.
    pub marks: Option<Vec<(f64, bool)>>,
    /// The coordinate of one unit of the value of a linear axis (since 0.54.1): 1, or for an
    /// axis whose span is below [`SMALL_SPAN`] the power of ten which makes its span at least
    /// 1, so Charton is given a domain it can draw (see [`coordinate_scale`]).
    pub scale: f64,
}

impl ResolvedAxis {
    /// The coordinate of a value, NaN for a value the axis cannot show.
    pub fn u(&self, v: f64) -> f64 {
        let t = match self.transform {
            Transform::Log if v > 0.0 && v.is_finite() => log10(v),
            Transform::Log => f64::NAN,
            Transform::Linear if v.is_finite() => v * self.scale,
            Transform::Category if v.is_finite() => v,
            Transform::Linear | Transform::Category => f64::NAN,
        };
        if self.reverse { -t } else { t }
    }

    /// The value of a coordinate, the inverse of [`ResolvedAxis::u`].
    pub fn value_of(&self, u: f64) -> f64 {
        let t = if self.reverse { -u } else { u };
        match self.transform {
            Transform::Log => pow10(t),
            Transform::Linear => t / self.scale,
            Transform::Category => t,
        }
    }

    /// The coordinates of the ends, the lower one first.
    pub fn domain(&self) -> (f64, f64) {
        let (a, b) = (self.u(self.low), self.u(self.high));
        if a <= b { (a, b) } else { (b, a) }
    }

    /// Where a coordinate lies along the axis, 0 at the start of its domain and 1 at its end.
    pub fn share(&self, u: f64) -> f64 {
        share_in(self.domain(), u)
    }

    /// The ticks as coordinates with their labels, inside the domain.
    ///
    /// A tick outside of the domain is dropped. The tick rules keep a tick within a relative
    /// 1e-9 of an end (a tick at an exact end computes as `24.000000000000004` or as the `log10`
    /// of a decade a bit past it), which is set onto the end, so the end keeps its tick and
    /// Charton is never given a tick outside of its domain.
    pub fn tick_coordinates(&self) -> Vec<(f64, String)> {
        self.tick_coordinates_indexed()
            .into_iter()
            .map(|(_, u, l)| (u, l))
            .collect()
    }

    /// The tick marks of a log axis inside the domain as shares along the axis, each with
    /// whether it is major (since 0.33.0); `None` for an axis whose marks are its ticks.
    pub fn mark_shares(&self) -> Option<Vec<(f64, bool)>> {
        let (lo, hi) = self.domain();
        let slack = ((hi - lo) * 1e-9).max(1e-9);
        self.marks.as_ref().map(|marks| {
            marks
                .iter()
                .filter_map(|(v, major)| {
                    let u = self.u(*v);
                    (u >= lo - slack && u <= hi + slack)
                        .then(|| (self.share(u.clamp(lo, hi)), *major))
                })
                .collect()
        })
    }

    /// The ticks inside the domain as [`ResolvedAxis::tick_coordinates`], each with its index
    /// among the ticks of the axis (since 0.33.0).
    pub fn tick_coordinates_indexed(&self) -> Vec<(usize, f64, String)> {
        let (lo, hi) = self.domain();
        // a relative 1e-9 of a decade is an absolute 4.3e-10 of its log10
        let slack = match self.transform {
            Transform::Log => ((hi - lo) * 1e-9).max(1e-9),
            Transform::Linear | Transform::Category => (hi - lo) * 1e-9,
        };
        self.ticks
            .iter()
            .enumerate()
            .filter_map(|(k, (v, label))| {
                let u = self.u(*v);
                (u >= lo - slack && u <= hi + slack).then(|| (k, u.clamp(lo, hi), label.clone()))
            })
            .collect()
    }
}

/// The text of an axis title: `<label> [<unit>]`.
pub(crate) fn axis_title(axis: &Axis) -> String {
    let label = axis.label.as_deref().unwrap_or("");
    match axis.unit.as_deref() {
        Some(u) if !u.is_empty() && !label.is_empty() => format!("{label} [{u}]"),
        Some(u) if !u.is_empty() => format!("[{u}]"),
        _ => label.to_string(),
    }
}

/// Resolves an axis over the values drawn against it.
///
/// `length` is the pixels the axis is expected to be long, `room` the pixels one tick is given.
/// `sticky` are the values an end the axis derives sticks to instead of its margin when no
/// value lies beyond them (the base of bars, matplotlib's sticky edges). `errors` are the ends
/// of the error bars of a value axis (y), `None` for an axis of positions (x), whose error bars
/// are among its `values`; with `floorable` a value axis of a quantity which is not negative
/// starts at 0 and cuts them there (see [`non_negative`]).
pub(crate) fn resolve(
    axis: &Axis,
    values: &[f64],
    (errors, floorable): (Option<&[f64]>, bool),
    sticky: &[f64],
    length: f64,
    room: TickRoom,
) -> ResolvedAxis {
    let count = tick_count(length, room.linear);
    match axis.scale {
        AxisScale::Category => {
            let names = axis.categories.as_deref().unwrap_or(&[]);
            let n = names.len().max(1) as f64;
            let (low, high) = ends_of(&[-0.5, n - 0.5], axis.min, axis.max);
            let ticks = names
                .iter()
                .enumerate()
                .map(|(i, name)| (i as f64, name.clone()))
                .filter(|(i, _)| *i >= low && *i <= high)
                .collect();
            ResolvedAxis {
                transform: Transform::Category,
                reverse: axis.reverse,
                low,
                high,
                ticks,
                multiplier: None,
                marks: None,
                scale: 1.0,
            }
        }
        AxisScale::Linear | AxisScale::Log => {
            let log = axis.scale == AxisScale::Log;
            let decades = axis.max_decades.unwrap_or(LOG_DECADES);
            // the frame is the values the axis is derived from instead of the drawn ones
            let framed = axis.frame.map(|r| [r.low, r.high]);
            let drawn = framed.as_ref().map_or(values, |f| &f[..]);
            let floor = floorable && !log && non_negative(drawn);
            let held = match framed {
                Some(f) => f.to_vec(),
                None => [values, errors.unwrap_or(&[])].concat(),
            };
            // a quantity which is not negative: what an integrator left below 0 is 0, and an
            // error bar which reaches below 0 is cut there, so neither holds the axis below 0
            let held = if floor {
                held.into_iter()
                    .map(|v| if v < 0.0 { 0.0 } else { v })
                    .collect()
            } else {
                held
            };
            let derive = |v: &[f64]| {
                if log {
                    log_limits(v, decades)
                } else {
                    linear_limits(v)
                }
            };
            let (mut low, mut high) = limits_of(&held, log, axis.min, axis.max, derive);
            if floor && axis.min.is_none() && low < 0.0 && 0.0 < high {
                low = 0.0;
            }
            if axis.frame.is_none() {
                (low, high) = stick(&held, sticky, log, (axis.min, axis.max), (low, high));
            }
            // a log axis has decades, a ladder of round values or round linear values (since
            // 0.50.0, matplotlib's `LogLocator` from 0.33.0)
            let logged = log.then(|| {
                let request = (length / room.log).floor().clamp(2.0, 9.0) as usize;
                log_locator(low, high, request, count)
            });
            let ticks = match &logged {
                Some(l) => l.labelled.iter().map(|(v, _)| *v).collect(),
                None => linear_ticks(low, high, count),
            };
            // the given ticks with their labels (since 0.31.0), else the computed ones
            let given = axis.ticks.is_some();
            let ticks = axis.ticks.clone().unwrap_or(ticks);
            let (labels, multiplier) = match (&axis.tick_labels, &logged) {
                (Some(l), _) => (l.clone(), None),
                (None, Some(l)) if !given => (
                    l.labelled.iter().map(|(_, t)| t.clone()).collect(),
                    l.multiplier.clone(),
                ),
                (None, _) => axis_labels(&ticks, log, true),
            };
            let marks = logged.map(|l| {
                // the given ticks are the major ones, the minor ticks of the locator beside them
                let majors: Vec<f64> = if given { ticks.clone() } else { l.majors };
                let mut marks: Vec<(f64, bool)> = majors.iter().map(|v| (*v, true)).collect();
                marks.extend(
                    l.minors
                        .iter()
                        .filter(|m| !majors.iter().any(|v| (v / *m - 1.0).abs() < 1e-9))
                        .map(|m| (*m, false)),
                );
                marks
            });
            let ticks = if given {
                ticks.into_iter().zip(labels).collect()
            } else {
                distinct_ticks(ticks, labels)
            };
            ResolvedAxis {
                transform: if log {
                    Transform::Log
                } else {
                    Transform::Linear
                },
                reverse: axis.reverse,
                low,
                high,
                ticks,
                multiplier,
                marks,
                scale: if log {
                    1.0
                } else {
                    coordinate_scale(low, high)
                },
            }
        }
    }
}

/// The axes of a panel of `(width, height)` pixels with an aspect (since 0.30.0): the limits of
/// one of them widened about their middle until one unit of the coordinate of y is `ratio`
/// times as long as one unit of x, and its ticks resolved again for the new limits.
///
/// The axis whose units are the longer ones is widened, so the data keeps its room on both
/// (matplotlib's `adjustable="datalim"`); on a log axis a unit of the coordinate is a decade.
/// `x_axis` and `y_axis` are the axes of the spec the resolved ones were resolved from.
pub(crate) fn with_aspect(
    (x_axis, y_axis): (&Axis, &Axis),
    (xa, ya): (ResolvedAxis, ResolvedAxis),
    ratio: f64,
    (width, height): (f64, f64),
    (x_room, y_room): (TickRoom, TickRoom),
) -> (ResolvedAxis, ResolvedAxis) {
    let (x0, x1) = xa.domain();
    let (y0, y1) = ya.domain();
    // the spans of the values (of their log10 on a log axis), whatever the scale of the
    // coordinates of a linear axis of a small span
    let (dx, dy) = ((x1 - x0) / xa.scale, (y1 - y0) / ya.scale);
    if !(dx > 0.0 && dy > 0.0 && width > 0.0 && height > 0.0 && ratio > 0.0) {
        return (xa, ya);
    }
    // the span of y which gives the aspect with the span of x, and the other way round
    let dy_wanted = height * dx / (ratio * width);
    if dy_wanted > dy {
        let ya = widened(y_axis, &ya, dy_wanted, height, y_room);
        (xa, ya)
    } else {
        let dx_wanted = ratio * width * dy / height;
        let xa = widened(x_axis, &xa, dx_wanted, width, x_room);
        (xa, ya)
    }
}

/// An axis resolved again with its limits widened about their middle to a span `wanted` of
/// its coordinate (without a reversal: the value, or its `log10` on a log axis).
fn widened(
    axis: &Axis,
    resolved: &ResolvedAxis,
    wanted: f64,
    length: f64,
    room: TickRoom,
) -> ResolvedAxis {
    let log = resolved.transform == Transform::Log;
    let to = |v: f64| if log { log10(v) } else { v };
    let from = |t: f64| if log { pow10(t) } else { t };
    let middle = (to(resolved.low) + to(resolved.high)) / 2.0;
    let (low, high) = (from(middle - wanted / 2.0), from(middle + wanted / 2.0));
    if !(low.is_finite() && high.is_finite() && low < high) {
        return resolved.clone();
    }
    let ends = Axis {
        min: Some(low),
        max: Some(high),
        frame: None,
        ..axis.clone()
    };
    resolve(&ends, &[], (None, false), &[], length, room)
}

/// The coordinate of one unit of the value of a linear axis from `low` to `high`: 1, or for a
/// span below [`SMALL_SPAN`] the power of ten `10^-e` of the exponent `e` of the span, which
/// takes the span to `[1, 10)`. A span which is no positive number keeps 1, so an axis of one
/// value or of no value is drawn as before.
fn coordinate_scale(low: f64, high: f64) -> f64 {
    let span = high - low;
    if !(span.is_finite() && span > 0.0 && span < SMALL_SPAN) {
        return 1.0;
    }
    let scale = pow10(-log10(span).floor());
    if scale.is_finite() { scale } else { 1.0 }
}

/// The ticks with their labels, a tick whose label is the one of the tick before dropped: at a
/// resolution near the precision of a double neighbouring ticks round onto one value or one
/// label, which would be written twice.
fn distinct_ticks(ticks: Vec<f64>, labels: Vec<String>) -> Vec<(f64, String)> {
    let mut out: Vec<(f64, String)> = Vec::with_capacity(ticks.len());
    for (t, l) in ticks.into_iter().zip(labels) {
        if out.last().is_none_or(|(_, last)| *last != l) {
            out.push((t, l));
        }
    }
    out
}

/// The limits of an axis with the ends it derives moved onto its sticky values.
///
/// An end which is not given and whose margin passes a sticky value with no value beyond it
/// is set onto that value, as long as the limits stay a span; a sticky value a log axis cannot
/// show is not taken.
fn stick(
    values: &[f64],
    sticky: &[f64],
    log: bool,
    (min, max): (Option<f64>, Option<f64>),
    (mut low, mut high): (f64, f64),
) -> (f64, f64) {
    let shown = |v: &f64| v.is_finite() && (!log || *v > 0.0);
    let (mut smallest, mut largest) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in values.iter().filter(|v| shown(v)) {
        smallest = smallest.min(*v);
        largest = largest.max(*v);
    }
    for s in sticky.iter().filter(|v| shown(v)) {
        if min.is_none() && low < *s && *s <= smallest && *s < high {
            low = *s;
        }
        if max.is_none() && high > *s && *s >= largest && *s > low {
            high = *s;
        }
    }
    (low, high)
}

/// Whether the values of a linear value axis are a quantity which does not go below 0 (since
/// 0.67.1, `nonNegative` of sbmlsim-web): its smallest finite value is 0 or above, or below it
/// by no more than [`ZERO_NOISE`] of the largest magnitude; no finite value is no quantity.
pub(crate) fn non_negative(values: &[f64]) -> bool {
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in values.iter().filter(|v| v.is_finite()) {
        low = low.min(*v);
        high = high.max(*v);
    }
    low.is_finite() && low >= -ZERO_NOISE * low.abs().max(high.abs())
}

/// The ends of a category axis: the given ones, else the span of the categories.
fn ends_of(span: &[f64; 2], min: Option<f64>, max: Option<f64>) -> (f64, f64) {
    let low = min.unwrap_or(span[0]);
    let high = max.unwrap_or(span[1]);
    if low < high {
        (low, high)
    } else {
        (span[0], span[1])
    }
}

/// How many ticks an axis of a length is given, between 3 and 8.
fn tick_count(length: f64, room: f64) -> usize {
    (length / room).round().clamp(LEAST_TICKS, MOST_TICKS) as usize
}

/// The limits of a linear axis over its values.
fn linear_limits(values: &[f64]) -> (f64, f64) {
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for &v in values {
        if v.is_finite() {
            low = low.min(v);
            high = high.max(v);
        }
    }
    if !low.is_finite() || !high.is_finite() {
        return (0.0, 1.0);
    }
    let margin = if high > low {
        (high - low) * AXIS_MARGIN
    } else if low != 0.0 {
        low.abs() * AXIS_MARGIN
    } else {
        1.0
    };
    (low - margin, high + margin)
}

/// The decade below and the decade above a positive value.
fn decade_around(value: f64) -> (f64, f64) {
    let e = log10(value);
    let below = pow10(e.floor());
    let above = pow10(e.ceil());
    (
        if below < value { below } else { below / 10.0 },
        if above > value { above } else { above * 10.0 },
    )
}

/// The limits of a logarithmic axis over its values, at most `decades` below the largest.
fn log_limits(values: &[f64], decades: f64) -> (f64, f64) {
    let (mut smallest, mut largest) = (f64::INFINITY, f64::NEG_INFINITY);
    for &v in values {
        if v.is_finite() && v > 0.0 {
            smallest = smallest.min(v);
            largest = largest.max(v);
        }
    }
    if !smallest.is_finite() || !largest.is_finite() {
        return (0.1, 1.0);
    }
    let bottom = smallest.max(largest / pow10(decades));
    let (low, high) = if largest > bottom {
        (bottom, largest)
    } else {
        decade_around(largest)
    };
    let margin = pow10(AXIS_MARGIN * log10(high / low));
    (low / margin, high * margin)
}

/// The limits of an axis of its values and the ends it is given.
///
/// An end which is given is the end exactly; with one end given, the other is derived from the
/// values cut at it and the end itself. On a logarithmic axis an end which is not positive is
/// not taken, and a pair which is no span is not taken either.
fn limits_of(
    values: &[f64],
    log: bool,
    min: Option<f64>,
    max: Option<f64>,
    derive: impl Fn(&[f64]) -> (f64, f64),
) -> (f64, f64) {
    let usable = |e: Option<f64>| e.filter(|v| v.is_finite() && (!log || *v > 0.0));
    let (mut low, mut high) = (usable(min), usable(max));
    if let (Some(l), Some(h)) = (low, high) {
        if l < h {
            return (l, h);
        }
        low = None;
        high = None;
    }
    let kept = values
        .iter()
        .copied()
        .filter(|v| v.is_finite() && (!log || *v > 0.0));
    match (low, high) {
        (None, Some(top)) => {
            let cut: Vec<f64> = kept.map(|v| v.min(top)).chain([top]).collect();
            (derive(&cut).0, top)
        }
        (Some(bottom), None) => {
            let cut: Vec<f64> = kept.map(|v| v.max(bottom)).chain([bottom]).collect();
            (bottom, derive(&cut).1)
        }
        _ => derive(values),
    }
}

/// The step of the ticks of a linear axis: 1, 2 or 5 times a power of ten, as its digit and
/// the exponent of its power, `(d, e)` of `d×10^e`.
fn nice_step(span: f64, count: usize) -> (f64, i64) {
    let raw = span / count.max(1) as f64;
    let e = log10(raw).floor();
    let share = raw / pow10(e);
    let digit = if share <= 1.5 {
        1.0
    } else if share <= 3.0 {
        2.0
    } else if share <= 7.0 {
        5.0
    } else {
        10.0
    };
    (digit, e as i64)
}

/// The ticks of a linear axis inside its limits, each the double nearest to its decimal
/// (`0.6` and `1.00002`, not `0.6000000000000001` and `1.0000200000000001`).
fn linear_ticks(low: f64, high: f64, count: usize) -> Vec<f64> {
    let span = high - low;
    if span.is_nan() || span <= 0.0 {
        return vec![low];
    }
    let (digit, e) = nice_step(span, count);
    let step = scaled(digit, e);
    let first = (low / step - 1e-9).ceil();
    let mut ticks = Vec::new();
    for i in 0..1000 {
        let v = scaled((first + i as f64) * digit, e);
        if v > high + step * 1e-9 {
            break;
        }
        ticks.push(v);
    }
    ticks
}

/// The ticks of a log axis (since 0.50.0; matplotlib's `LogLocator` and
/// `LogFormatterSciNotation` from 0.33.0, the ladders 1-2-5 and 1-3 before).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LogTicks {
    /// The major ticks: the decades, those just outside of the limits included, or the values
    /// of a ladder.
    pub majors: Vec<f64>,
    /// The minor ticks.
    pub minors: Vec<f64>,
    /// The ticks with a label inside the limits, in order.
    pub labelled: Vec<(f64, String)>,
    /// The multiplier of the labels of a span too short for a ladder, `×10^{n}` (see
    /// [`axis_labels`]).
    pub multiplier: Option<String>,
}

/// The ticks of a log axis from `low` to `high`, with `request` decades asked for and at most
/// `most` labels of a ladder (since 0.50.0).
///
/// - Three decades or more inside the limits: a major tick at every decade, every `stride`
///   decades when more than `request` ask for it (matplotlib 3.11's `LogLocator.tick_values`
///   with `numticks` of the tick space of the axis), and minor ticks at 2 to 9 of every decade
///   when the major ones are every decade and fewer than ten; the decades alone are labelled.
/// - Fewer: the values 1, 2 and 5 of every decade inside the limits when three to `most` of them
///   lie inside, else, when more lie inside, 1 and 3 of every decade (the decades when even
///   these are too many), and when fewer, 1, 2, 3 and 5 (two values of 1, 2 and 5 when even
///   these are too few); the values of the ladder are the major ticks and labelled, the other
///   integers of their decades the minor ticks.
/// - A span too short for a ladder (less than about a factor of 2.5): the ticks of a linear
///   axis of `most` ticks, round values labelled as on a linear axis.
///
/// A label is the value as written on a linear axis: plain, a decade `0.01` or `100`, unless a
/// labelled tick reaches 1e5 or lies below 1e-3, when every label is written with its power of
/// ten (`10^{n}`, `2×10^{n}`). A tick is never a limit of the data unless the limit is a round
/// value of the rules above.
pub(crate) fn log_locator(low: f64, high: f64, request: usize, most: usize) -> LogTicks {
    let within = |v: &f64| *v >= low * (1.0 - 1e-9) && *v <= high * (1.0 + 1e-9);
    let (efmin, efmax) = (log10(low), log10(high));
    // the decades inside the limits, within a relative 1e-9 of an end
    let (emin, emax) = ((efmin - 1e-9).ceil() as i64, (efmax + 1e-9).floor() as i64);
    let n_avail = emax - emin + 1;
    let most = most.max(3);
    let decades = || matplotlib_decades(efmin, efmax, emin, emax, request);
    let ladder = |coefficients: &[f64]| -> Vec<f64> {
        let mut values = Vec::new();
        for e in (emin - 1)..=(emax + 1) {
            for c in coefficients {
                let v = scaled(*c, e);
                if within(&v) {
                    values.push(v);
                }
            }
        }
        values
    };
    let integers = |majors: &[f64]| -> Vec<f64> {
        let mut minors = Vec::new();
        for e in (emin - 1)..=(emax + 1) {
            for c in 2..10 {
                let v = scaled(f64::from(c), e);
                if within(&v) && !majors.iter().any(|m| (m / v - 1.0).abs() < 1e-9) {
                    minors.push(v);
                }
            }
        }
        minors
    };
    let labelled = |values: &[f64]| -> (Vec<(f64, String)>, Option<String>) {
        let shown: Vec<f64> = values.iter().copied().filter(within).collect();
        let (labels, multiplier) = axis_labels(&shown, true, true);
        (shown.into_iter().zip(labels).collect(), multiplier)
    };
    if n_avail >= 3 {
        let (majors, minors) = decades();
        let (labelled, multiplier) = labelled(&majors);
        return LogTicks {
            majors,
            minors,
            labelled,
            multiplier,
        };
    }
    let fits = |v: &Vec<f64>| (3..=most).contains(&v.len());
    let fine = ladder(&[1.0, 2.0, 5.0]);
    let chosen = if fits(&fine) {
        Some(fine)
    } else if fine.len() > most {
        let coarse = ladder(&[1.0, 3.0]);
        (fits(&coarse) || n_avail < 2).then_some(coarse)
    } else {
        let finer = ladder(&[1.0, 2.0, 3.0, 5.0]);
        if fits(&finer) {
            Some(finer)
        } else {
            (fine.len() == 2).then_some(fine)
        }
    };
    match chosen {
        Some(majors) => {
            let minors = integers(&majors);
            let (labelled, multiplier) = labelled(&majors);
            LogTicks {
                majors,
                minors,
                labelled,
                multiplier,
            }
        }
        None if n_avail >= 2 => {
            let (majors, minors) = decades();
            let (labelled, multiplier) = labelled(&majors);
            LogTicks {
                majors,
                minors,
                labelled,
                multiplier,
            }
        }
        None => {
            // too short for a ladder: the round values of a linear axis
            let majors = linear_ticks(low, high, most);
            let shown: Vec<f64> = majors.iter().copied().filter(within).collect();
            let (labels, multiplier) = axis_labels(&shown, false, true);
            LogTicks {
                labelled: shown.into_iter().zip(labels).collect(),
                majors,
                minors: Vec::new(),
                multiplier,
            }
        }
    }
}

/// `c × 10^e` as the double nearest to it: a division by `10^-e` for a negative `e`, so `3e-1`
/// is `0.3` and not `0.30000000000000004`.
fn scaled(c: f64, e: i64) -> f64 {
    if e >= 0 {
        c * pow10(e as f64)
    } else {
        c / pow10(-e as f64)
    }
}

/// The decades of matplotlib 3.11's `LogLocator.tick_values` with `request` ticks asked for, and
/// its minor ticks at 2 to 9 of every decade when the major ones are every decade and fewer than
/// ten (see [`log_locator`]).
fn matplotlib_decades(
    efmin: f64,
    efmax: f64,
    emin: i64,
    emax: i64,
    request: usize,
) -> (Vec<f64>, Vec<f64>) {
    let n_avail = emax - emin + 1;
    let mut n_request = request.max(2) as i64;
    let mut stride = n_avail.max(0) / (n_request + 1) + 1;
    let nr = (n_avail.max(0) + stride - 1) / stride;
    if nr <= n_request {
        n_request = nr;
    }
    let decades: Vec<i64> = if n_request == 0 {
        stride = (emax + 1) - (emin - 1);
        vec![emin - 1, emax + 1]
    } else if n_request == 1 {
        let mid = ((efmin + efmax) / 2.0).round() as i64;
        stride = (mid - (emin - 1)).max((emax + 1) - mid);
        vec![mid - stride, mid, mid + stride]
    } else {
        stride = (n_avail - 1) / (n_request - 1);
        if (stride as f64) < n_avail as f64 / n_request as f64 {
            stride = n_avail / n_request;
        }
        let olo = (n_avail - stride * n_request).max(0);
        let ohi = (n_avail - stride * (n_request - 1)).min(stride);
        let mut offset = (-emin).rem_euclid(stride);
        if !(olo <= offset && offset < ohi) {
            offset = olo;
        }
        let mut d = Vec::new();
        let mut e = emin + offset - stride;
        while e < emax + stride + 1 {
            d.push(e);
            e += stride;
        }
        d
    };
    let majors: Vec<f64> = decades.iter().map(|e| pow10(*e as f64)).collect();
    let mut minors: Vec<f64> = Vec::new();
    if n_avail < 10 && (stride == 1 || n_avail <= 1) {
        for e in (emin - 1)..=emax {
            for c in 2..10 {
                minors.push(f64::from(c) * pow10(e as f64));
            }
        }
    }
    (majors, minors)
}

/// Whether the labels of the ticks of a log axis are written with powers of ten: a tick of
/// 1e5 or more, or below 1e-3.
fn exponential_ticks(ticks: &[f64]) -> bool {
    ticks.iter().any(|&v| {
        let m = v.abs();
        v != 0.0 && v.is_finite() && (m >= 1e5 || m < 1e-3)
    })
}

/// The decimals the labels of the ticks need: of their smallest step, of their smallest, and
/// of every tick to a thousandth of the step (`1.5` of the given ticks 1.5, 3 and 4.5, which
/// the step alone writes `2`).
fn tick_decimals(ticks: &[f64]) -> i32 {
    let smallest = ticks
        .iter()
        .filter(|v| **v != 0.0 && v.is_finite())
        .map(|v| v.abs())
        .fold(f64::INFINITY, f64::min);
    let mut step = ticks
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(f64::INFINITY, f64::min);
    if !step.is_finite() {
        step = match ticks.first() {
            Some(v) if *v != 0.0 => v.abs(),
            _ => 1.0,
        };
    }
    let of = |v: f64| (-log10(v)).ceil() as i32;
    let needed = of(step).max(if smallest.is_finite() {
        of(smallest)
    } else {
        0
    });
    let digits = |v: f64| {
        (0..MOST_DIGITS)
            .find(|&d| (scaled(scaled(v, d.into()).round(), (-d).into()) - v).abs() <= step * 1e-3)
            .unwrap_or(MOST_DIGITS)
    };
    let finest = ticks
        .iter()
        .filter(|v| v.is_finite())
        .map(|v| digits(*v))
        .max()
        .unwrap_or(0);
    needed.max(finest).clamp(0, MOST_DIGITS)
}

/// The exponent of a power of ten as a label writes it, with the minus sign U+2212.
fn exponent(n: i64) -> String {
    if n < 0 {
        format!("\u{2212}{}", -n)
    } else {
        n.to_string()
    }
}

/// `10^{n}`, a power of ten with its exponent as a superscript (see `text::runs`).
fn power(n: i64) -> String {
    format!("10^{{{}}}", exponent(n))
}

/// A number of a label without trailing zeros, `0` for zero in either form: plain with
/// `digits` decimals, or with `scientific` as `m×10^{n}` with `digits` decimals of the
/// mantissa, `10^{n}` for a mantissa of 1 (matplotlib's `LogFormatterSciNotation`).
pub(crate) fn format_number(value: f64, digits: i32, scientific: bool) -> String {
    if !value.is_finite() || value == 0.0 {
        return "0".into();
    }
    let digits = digits.clamp(0, MOST_DIGITS) as usize;
    let text = if scientific {
        let s = format!("{value:.digits$e}");
        let (mantissa, e) = s.split_once('e').unwrap_or((&s, "0"));
        let n: i64 = e.parse().unwrap_or(0);
        match trim_zeros(mantissa) {
            "1" => power(n),
            "-1" => format!("-{}", power(n)),
            m => format!("{m}\u{d7}{}", power(n)),
        }
    } else {
        trim_zeros(&format!("{value:.digits$}")).to_string()
    };
    if text == "-0" { "0".into() } else { text }
}

/// The label of one value alone, the tick of a colour bar of a scale of one value (since
/// 0.52.0): to 4 significant digits without trailing zeros, plain from 1e-4 to below 1e6 and
/// `m×10^{n}` beyond, as the labels of an axis (`2.5`, `0.0125`, `2.5×10^{6}`), where the
/// decimals of a tick would come from the step to its neighbours, which it has none of.
pub(crate) fn value_label(value: f64) -> String {
    let magnitude = value.abs();
    if !value.is_finite() || value == 0.0 {
        return "0".into();
    }
    if !(1e-4..1e6).contains(&magnitude) {
        return format_number(value, 3, true);
    }
    let digits = (3 - log10(magnitude).floor() as i32).clamp(0, MOST_DIGITS);
    format_number(value, digits, false)
}

/// A decimal without its trailing zeros and without a trailing point.
fn trim_zeros(s: &str) -> &str {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s
    }
}

/// The labels of ticks written with `digits` decimals and more, grown digit by digit until
/// neighbours differ.
fn grown(ticks: &[f64], mut digits: i32, scientific: bool) -> Vec<String> {
    let write = |d: i32| -> Vec<String> {
        ticks
            .iter()
            .map(|v| format_number(*v, d, scientific))
            .collect()
    };
    let mut labels = write(digits);
    while digits < MOST_DIGITS
        && ticks
            .windows(2)
            .zip(labels.windows(2))
            .any(|(t, l)| t[0] != t[1] && l[0] == l[1])
    {
        digits += 1;
        labels = write(digits);
    }
    labels
}

/// The order of magnitude of the multiplier of the ticks of a linear axis, matplotlib's
/// `ScalarFormatter` with its `axes.formatter.limits` of (-5, 6): of the largest tick, when it
/// is at least 1e6 or below 1e-4.
fn order_of_magnitude(ticks: &[f64]) -> Option<i64> {
    let largest = ticks
        .iter()
        .filter(|v| v.is_finite())
        .map(|v| v.abs())
        .fold(0.0, f64::max);
    if largest == 0.0 {
        return None;
    }
    let oom = log10(largest).floor() as i64;
    (oom >= 6 || oom <= -5).then_some(oom)
}

/// The fewest digits an offset saves the labels of the ticks of a linear axis, matplotlib's
/// `axes.formatter.offset_threshold`.
const OFFSET_THRESHOLD: i32 = 4;

/// `floor(value / 10^n)`, of a value which is a multiple of `10^n` up to rounding the
/// multiple itself.
fn floor_div(value: f64, n: i32) -> f64 {
    let q = value / pow10(f64::from(n));
    (q + q.abs() * 8.0 * f64::EPSILON).floor()
}

/// The offset of the ticks of a linear axis and the power of ten of its last digit, matplotlib's
/// `ScalarFormatter._compute_offset` (since 0.81.0): of ticks of one sign whose span is so
/// short against their values that an offset saves `OFFSET_THRESHOLD` digits of every label,
/// the leading digits they share, e.g. `1` of 1 to 1.00000002, whose labels are the ticks above
/// it; none else.
fn tick_offset(ticks: &[f64]) -> Option<(f64, i32)> {
    let finite: Vec<f64> = ticks.iter().copied().filter(|v| v.is_finite()).collect();
    let lmin = finite.iter().copied().fold(f64::INFINITY, f64::min);
    let lmax = finite.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if finite.len() < 2 || lmin == lmax || (lmin <= 0.0 && lmax >= 0.0) {
        return None;
    }
    let (abs_min, abs_max) = if lmin.abs() < lmax.abs() {
        (lmin.abs(), lmax.abs())
    } else {
        (lmax.abs(), lmin.abs())
    };
    let sign = lmin.signum();
    let oom_max = log10(abs_max).ceil() as i32;
    // the highest power of ten whose multiples of the ends differ, and the next one up
    let differ = |gap: f64| {
        (oom_max - 40..=oom_max)
            .rev()
            .find(|&n| floor_div(abs_max, n) - floor_div(abs_min, n) >= gap)
            .map(|n| n + 1)
    };
    let mut oom = differ(1.0)?;
    if (abs_max - abs_min) / pow10(f64::from(oom)) <= 1e-2 {
        oom = differ(2.0)?;
    }
    let leading = floor_div(abs_max, oom);
    (leading >= pow10(f64::from(OFFSET_THRESHOLD - 1)))
        .then(|| (sign * leading * pow10(f64::from(oom)), oom))
}

/// The ticks above their offset, each difference rounded to a thousandth of the power of ten
/// of the smallest step between the ticks, finer than any digit of a tick.
///
/// A tick near its offset is a double near it: their difference is its decimals and the error
/// of its last bits, which the offset turns into digits of a label once it is gone, `2` above
/// `1` as `2.0000000000575113e-5` and the tick at `1` as `2.2e-16`, written
/// `1.99999999999` and `-0.00000000001` with the decimals the error asks for.
fn above_offset(ticks: &[f64], offset: f64) -> Vec<f64> {
    let step = ticks
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .filter(|d| d.is_finite() && *d > 0.0)
        .fold(f64::INFINITY, f64::min);
    if !step.is_finite() {
        return ticks.iter().map(|v| v - offset).collect();
    }
    let e = log10(step).floor() as i64 - 3;
    ticks
        .iter()
        .map(|v| scaled(scaled(v - offset, -e).round(), e))
        .collect()
}

/// The label of the magnitude of an offset whose last digit is at `10^oom`: plain from 1e-4 to
/// below 1e6, else `m×10^{n}`, with every digit down to its last one.
fn offset_label(offset: f64, oom: i32) -> String {
    let n = log10(offset).floor() as i32;
    if (1e-4..1e6).contains(&offset) {
        format_number(offset, (-oom).max(0), false)
    } else {
        format_number(offset, (n - oom).max(0), true)
    }
}

/// The labels of the ticks of an axis and their multiplier (since 0.31.0).
///
/// - A log axis whose ticks reach 1e5 or lie below 1e-3 writes them `m×10^{n}` and its decades
///   `10^{n}`, else plain, its decades too (`0.01`, `100`; since 0.50.0, `10^{n}` before).
/// - A linear axis whose largest tick is at least 1e6 or below 1e-4 writes the ticks divided by
///   the power of ten of that tick, and with `multiplier` that power as the multiplier
///   `×10^{n}` of the axis, else every label with it (`m×10^{n}`), as matplotlib's
///   `ScalarFormatter`; ticks which need more than 6 decimals are written `m×10^{n}`; the
///   others plain.
/// - With `multiplier`, the ticks of a linear axis whose span is short against their values
///   are written above their offset (`tick_offset`), the offset at the end of the axis with
///   the multiplier of what remains, `×10^{−8} + 1` (since 0.81.0), as matplotlib's
///   `ScalarFormatter`, instead of labels of every digit (`1.00000002×10^{0}`).
///
/// The labels grow digit by digit until neighbours differ.
pub(crate) fn axis_labels(
    ticks: &[f64],
    log: bool,
    multiplier: bool,
) -> (Vec<String>, Option<String>) {
    let decimals = tick_decimals(ticks);
    if log {
        if exponential_ticks(ticks) || decimals > PLAIN_DECIMALS {
            return (grown(ticks, 0, true), None);
        }
        return (grown(ticks, decimals, false), None);
    }
    if multiplier && let Some((offset, oom)) = tick_offset(ticks) {
        // the ticks above their offset, with the multiplier of what remains
        let above = above_offset(ticks, offset);
        let (labels, scale) = match order_of_magnitude(&above) {
            Some(n) => {
                let scale = pow10(n as f64);
                let scaled: Vec<f64> = above.iter().map(|v| v / scale).collect();
                (
                    grown(&scaled, tick_decimals(&scaled), false),
                    Some(format!("\u{d7}{}", power(n))),
                )
            }
            None => (grown(&above, tick_decimals(&above), false), None),
        };
        let sign = if offset < 0.0 { "\u{2212}" } else { "+" };
        let term = format!("{sign} {}", offset_label(offset.abs(), oom));
        let text = match scale {
            Some(scale) => format!("{scale} {term}"),
            None => term,
        };
        return (labels, Some(text));
    }
    if let Some(oom) = order_of_magnitude(ticks) {
        let scale = pow10(oom as f64);
        let scaled: Vec<f64> = ticks.iter().map(|v| v / scale).collect();
        let labels = grown(&scaled, tick_decimals(&scaled), false);
        let factor = power(oom);
        if multiplier {
            return (labels, Some(format!("\u{d7}{factor}")));
        }
        let labels = labels
            .into_iter()
            .map(|l| match l.as_str() {
                "0" => l,
                "1" => factor.clone(),
                _ => format!("{l}\u{d7}{factor}"),
            })
            .collect();
        return (labels, None);
    }
    if decimals > PLAIN_DECIMALS {
        return (grown(ticks, EXPONENTIAL_DIGITS, true), None);
    }
    (grown(ticks, decimals, false), None)
}

/// The labels of ticks of a linear scale without a multiplier of the axis, each with its power
/// of ten where the axis would have one (see [`axis_labels`]): the labels of the given ticks
/// of a colour bar.
#[cfg(test)]
pub(crate) fn tick_labels(ticks: &[f64]) -> Vec<String> {
    axis_labels(ticks, false, false).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_labels() {
        assert_eq!(value_label(2.5), "2.5");
        assert_eq!(value_label(5.0), "5");
        assert_eq!(value_label(0.0125), "0.0125");
        assert_eq!(value_label(1234.567), "1235");
        assert_eq!(value_label(-0.333333), "-0.3333");
        assert_eq!(value_label(2.5e6), "2.5\u{d7}10^{6}");
        assert_eq!(value_label(1e-5), "10^{\u{2212}5}");
        assert_eq!(value_label(0.0), "0");
    }

    #[test]
    fn labels() {
        assert_eq!(tick_labels(&[0.0, 0.5, 1.0]), ["0", "0.5", "1"]);
        assert_eq!(format_number(-0.0001, 2, false), "0");
        // the ticks of a log axis plain, decades too, unless one reaches 1e5 or lies below
        // 1e-3: then every one with its power of ten
        let (l, m) = axis_labels(&[1e-4, 1e-3, 1e-2, 1e-1], true, true);
        assert_eq!(
            l,
            [
                "10^{\u{2212}4}",
                "10^{\u{2212}3}",
                "10^{\u{2212}2}",
                "10^{\u{2212}1}"
            ]
        );
        assert_eq!(m, None);
        assert_eq!(
            axis_labels(&[0.001, 0.01, 0.1, 1.0, 10.0, 100.0], true, true).0,
            ["0.001", "0.01", "0.1", "1", "10", "100"]
        );
        assert_eq!(
            axis_labels(&[0.5, 1.0, 2.0, 5.0], true, true).0,
            ["0.5", "1", "2", "5"]
        );
        assert_eq!(
            axis_labels(&[1e-4, 2e-4, 5e-4, 1e-3], true, true).0,
            [
                "10^{\u{2212}4}",
                "2\u{d7}10^{\u{2212}4}",
                "5\u{d7}10^{\u{2212}4}",
                "10^{\u{2212}3}"
            ]
        );
        // a linear axis of large values: the mantissas and the multiplier
        let (l, m) = axis_labels(&[0.0, 2e6, 4e6], false, true);
        assert_eq!(l, ["0", "2", "4"]);
        assert_eq!(m.as_deref(), Some("\u{d7}10^{6}"));
        assert_eq!(
            tick_labels(&[0.0, 2e6, 4e6]),
            ["0", "2\u{d7}10^{6}", "4\u{d7}10^{6}"]
        );
        // below 1e6 and above 1e-5 plain, as matplotlib
        assert_eq!(tick_labels(&[0.0, 2e5, 4e5]), ["0", "200000", "400000"]);
        assert_eq!(
            tick_labels(&[0.0, 0.0001, 0.0002]),
            ["0", "0.0001", "0.0002"]
        );
        let (l, m) = axis_labels(&[0.0, 2e-5, 4e-5], false, true);
        assert_eq!(l, ["0", "2", "4"]);
        assert_eq!(m.as_deref(), Some("\u{d7}10^{\u{2212}5}"));
    }

    #[test]
    fn ticks_of_a_tiny_relative_span_have_an_offset() {
        // the waterfall of runs which end within 2e-8 of each other: the ticks are
        // the distinct values above an offset, as matplotlib's `ScalarFormatter`
        let ticks = [1.0, 1.000000005, 1.00000001, 1.000000015, 1.00000002];
        let (l, m) = axis_labels(&ticks, false, true);
        assert_eq!(l, ["0", "0.5", "1", "1.5", "2"]);
        assert_eq!(m.as_deref(), Some("\u{d7}10^{\u{2212}8} + 1"));
        // an offset of its own without a multiplier
        let (l, m) = axis_labels(&[1000.1, 1000.2, 1000.3], false, true);
        assert_eq!(l, ["0.1", "0.2", "0.3"]);
        assert_eq!(m.as_deref(), Some("+ 1000"));
        // a negative offset, and the digits of an offset which are not round
        let (l, m) = axis_labels(&[-5.00002, -5.00001, -5.0], false, true);
        assert_eq!(l, ["-2", "-1", "0"]);
        assert_eq!(m.as_deref(), Some("\u{d7}10^{\u{2212}5} \u{2212} 5"));
        let (l, m) = axis_labels(&[123456.1, 123456.2, 123456.3], false, true);
        assert_eq!(l, ["0.1", "0.2", "0.3"]);
        assert_eq!(m.as_deref(), Some("+ 123456"));
        // a span of a few significant digits keeps its plain labels
        let (l, m) = axis_labels(&[9.5, 10.0, 10.5], false, true);
        assert_eq!(l, ["9.5", "10", "10.5"]);
        assert_eq!(m, None);
        let (l, m) = axis_labels(&[100.0, 100.5, 101.0], false, true);
        assert_eq!(l, ["100", "100.5", "101"]);
        assert_eq!(m, None);
        // a log axis of such a span takes its linear ticks with the offset
        let t = log_locator(1.0, 1.00000002, 4, 6);
        let labels: Vec<&str> = t.labelled.iter().map(|(_, l)| l.as_str()).collect();
        let distinct: std::collections::HashSet<&&str> = labels.iter().collect();
        assert!(
            labels.len() >= 3 && distinct.len() == labels.len(),
            "{labels:?}"
        );
        assert!(labels.iter().all(|l| !l.contains("10^")), "{labels:?}");
        assert_eq!(t.multiplier.as_deref(), Some("\u{d7}10^{\u{2212}8} + 1"));
    }

    #[test]
    fn linear_ticks_are_the_doubles_of_their_decimals() {
        assert_eq!(
            linear_ticks(1.0, 1.0001, 5),
            [1.0, 1.00002, 1.00004, 1.00006, 1.00008, 1.0001]
        );
        assert_eq!(linear_ticks(0.0, 0.3, 3), [0.0, 0.1, 0.2, 0.3]);
        assert_eq!(linear_ticks(-0.7, 0.0, 7)[0], -0.7);
        assert_eq!(linear_ticks(0.0, 3e7, 3), [0.0, 1e7, 2e7, 3e7]);
    }

    #[test]
    fn labels_above_an_offset_have_no_noise_of_the_last_bits() {
        // the waterfall of a fit whose runs end within 1e-4 of the best one, with the ticks of
        // the renderer of 0.87.0, a step of `2 × pow10(-5)` times an integer, which it labelled
        // `-0.00000000001`, `1.99999999999` to `7.99999999999` and `10` above `×10^{−5} + 1`:
        // the largest tick above the offset is 1e-4, which takes no multiplier
        let step = 2.0 * pow10(-5.0);
        let noisy: Vec<f64> = (0..6).map(|i| f64::from(50000 + i) * step).collect();
        assert_ne!(noisy[0], 1.0);
        let plain = ["0", "0.00002", "0.00004", "0.00006", "0.00008", "0.0001"];
        let (l, m) = axis_labels(&noisy, false, true);
        assert_eq!(l, plain);
        assert_eq!(m.as_deref(), Some("+ 1"));
        let (l, m) = axis_labels(&linear_ticks(1.0, 1.0001, 5), false, true);
        assert_eq!(l, plain);
        assert_eq!(m.as_deref(), Some("+ 1"));
        // ticks above the offset below 1e-4 take the multiplier, on either side of the offset
        let noisy: Vec<f64> = (0..5).map(|i| f64::from(50000 + i) * step).collect();
        let (l, m) = axis_labels(&noisy, false, true);
        assert_eq!(l, ["0", "2", "4", "6", "8"]);
        assert_eq!(m.as_deref(), Some("\u{d7}10^{\u{2212}5} + 1"));
        let (l, m) = axis_labels(&linear_ticks(0.99996, 1.00004, 4), false, true);
        assert_eq!(l, ["-4", "-2", "0", "2", "4"]);
        assert_eq!(m.as_deref(), Some("\u{d7}10^{\u{2212}5} + 1"));
        let (l, m) = axis_labels(&linear_ticks(-1.00008, -1.0, 4), false, true);
        assert_eq!(l, ["-8", "-6", "-4", "-2", "0"]);
        assert_eq!(m.as_deref(), Some("\u{d7}10^{\u{2212}5} \u{2212} 1"));
        // given ticks finer than their step keep their digits
        assert_eq!(tick_labels(&[1.5, 3.0, 4.5]), ["1.5", "3", "4.5"]);
        assert_eq!(tick_labels(&[0.0, 2.5, 5.0, 7.5]), ["0", "2.5", "5", "7.5"]);
        let (l, m) = axis_labels(&[1.0, 1.000015, 1.00003], false, true);
        assert_eq!(l, ["0", "1.5", "3"]);
        assert_eq!(m.as_deref(), Some("\u{d7}10^{\u{2212}5} + 1"));
        // a span of the last digits of a double keeps the differences of its ticks
        let (l, _) = axis_labels(&linear_ticks(1e16, 1e16 + 8.0, 4), false, true);
        assert_eq!(l, ["0", "2", "4", "6", "8"]);
    }

    #[test]
    fn limits() {
        assert_eq!(linear_limits(&[]), (0.0, 1.0));
        assert_eq!(linear_limits(&[0.0, 0.0]), (-1.0, 1.0));
        let (lo, hi) = log_limits(&[1e-12, 1e2], 6.0);
        assert!(lo < 1e-4 && lo > 1e-5 && hi > 1e2);
        let (lo, hi) = log_limits(&[5.0], 6.0);
        assert!(lo < 1.0 && hi > 10.0);
        let ends = limits_of(&[1.0, 30.0], false, Some(0.0), Some(24.0), linear_limits);
        assert_eq!(ends, (0.0, 24.0));
        let ends = limits_of(&[1.0, 30.0], false, Some(0.0), None, linear_limits);
        assert_eq!(ends.0, 0.0);
        assert!(ends.1 > 30.0);
    }

    #[test]
    fn sticky_ends() {
        // bars from 0: the lower end sticks to 0 instead of its margin below it
        let (lo, hi) = stick(&[0.0, 3.0], &[0.0], false, (None, None), (-0.15, 3.15));
        assert_eq!((lo, hi), (0.0, 3.15));
        // a value below the base keeps the margin, a given end is kept
        let ends = stick(&[-1.0, 3.0], &[0.0], false, (None, None), (-1.2, 3.2));
        assert_eq!(ends, (-1.2, 3.2));
        let ends = stick(&[0.0, 3.0], &[0.0], false, (Some(-1.0), None), (-1.0, 3.15));
        assert_eq!(ends, (-1.0, 3.15));
        // bars all of height 0 keep a span; a log axis takes no sticky 0
        assert_eq!(
            stick(&[0.0], &[0.0], false, (None, None), (-1.0, 1.0)),
            (0.0, 1.0)
        );
        assert_eq!(
            stick(&[1.0], &[0.0], true, (None, None), (0.1, 10.0)),
            (0.1, 10.0)
        );
    }

    #[test]
    fn ticks() {
        assert_eq!(linear_ticks(0.0, 1.0, 5), [0.0, 0.2, 0.4, 0.6, 0.8, 1.0]);
        // a step below the resolution of a double: the ticks round onto the same values, each
        // label is written once
        let t = linear_ticks(1e16, 1e16 + 8.0, 8);
        let labels = tick_labels(&t);
        assert!(labels.windows(2).any(|w| w[0] == w[1]), "{labels:?}");
        let kept = distinct_ticks(t, labels);
        assert!(kept.windows(2).all(|w| w[0].1 != w[1].1), "{kept:?}");
        assert!(kept.len() >= 2, "{kept:?}");
        // matplotlib's LogLocator: a tick every decade from 1e-4 to 1e2 with 9 asked for
        let t = log_locator(5e-5, 200.0, 9, 8);
        let labels: Vec<&str> = t.labelled.iter().map(|(_, l)| l.as_str()).collect();
        assert_eq!(labels.len(), 7, "{labels:?}");
        assert_eq!(t.labelled[0].0, 1e-4);
        // six decades of 3 and of 4 ticks: matplotlib's strides of 3 and 2, no minor ticks
        let t = log_locator(1e-3, 1e3, 3, 3);
        assert_eq!(t.majors, [1e-6, 1e-3, 1.0, 1e3, 1e6]);
        assert!(t.minors.is_empty());
        let t = log_locator(1e-3, 1e3, 4, 4);
        let majors: Vec<f64> = t.labelled.iter().map(|(v, _)| *v).collect();
        assert_eq!(majors, [1e-3, 1e-1, 1e1, 1e3]);
    }

    #[test]
    fn small_spans_are_scaled() {
        // an axis of an ordinary span, of one value or of no span keeps its values
        assert_eq!(coordinate_scale(0.0, 1.0), 1.0);
        assert_eq!(coordinate_scale(-1e-6, 1e-6), 1.0);
        assert_eq!(coordinate_scale(1.0, 1.0), 1.0);
        assert_eq!(coordinate_scale(f64::NAN, 1.0), 1.0);
        // a span of 2.5e-25 is scaled into [1, 10)
        let scale = coordinate_scale(0.25e-25, 2.75e-25);
        assert_eq!(scale, 1e25);
        let tiny: Axis = serde_json::from_str("{}").unwrap();
        let r = resolve(
            &tiny,
            &[1e-25, 3e-25],
            (None, false),
            &[],
            300.0,
            TickRoom::y(10.0),
        );
        assert_eq!(r.scale, 1e25);
        let (lo, hi) = r.domain();
        assert!(hi - lo > 1.0 && hi - lo < 10.0, "{lo} {hi}");
        assert!((r.value_of(r.u(2e-25)) / 2e-25 - 1.0).abs() < 1e-15);
        // the ticks are distinct coordinates with distinct labels and the multiplier
        let ticks = r.tick_coordinates();
        assert!(ticks.len() >= 3, "{ticks:?}");
        assert!(
            ticks
                .windows(2)
                .all(|w| w[1].0 - w[0].0 > 0.1 && w[1].1 != w[0].1)
        );
        assert_eq!(r.multiplier.as_deref(), Some("\u{d7}10^{\u{2212}25}"));
        // exact zeros keep the axis of 0 they had
        let zeros = resolve(
            &tiny,
            &[0.0, 0.0],
            (None, false),
            &[],
            300.0,
            TickRoom::y(10.0),
        );
        assert_eq!((zeros.low, zeros.high, zeros.scale), (-1.0, 1.0, 1.0));
    }

    /// The values and labels of the labelled ticks of a log axis.
    fn log_labels(low: f64, high: f64, most: usize) -> (Vec<f64>, Vec<String>) {
        let t = log_locator(low, high, 9, most);
        t.labelled.into_iter().unzip()
    }

    #[test]
    fn log_ticks_at_round_values() {
        // several decades: the decades, plain
        let (v, l) = log_labels(0.004, 300.0, 8);
        assert_eq!(v, [0.01, 0.1, 1.0, 10.0, 100.0]);
        assert_eq!(l, ["0.01", "0.1", "1", "10", "100"]);
        // about one decade: 1-2-5 within it, its other integers the minor ticks
        let (v, l) = log_labels(3.0, 40.0, 8);
        assert_eq!(v, [5.0, 10.0, 20.0]);
        assert_eq!(l, ["5", "10", "20"]);
        let t = log_locator(3.0, 40.0, 9, 8);
        assert_eq!(t.minors, [3.0, 4.0, 6.0, 7.0, 8.0, 9.0, 30.0, 40.0]);
        let (v, _) = log_labels(0.8, 15.0, 8);
        assert_eq!(v, [1.0, 2.0, 5.0, 10.0]);
        // less than a decade: 1-2-3-5 when 1-2-5 has fewer than three values inside
        let (v, l) = log_labels(1.5, 9.5, 8);
        assert_eq!(v, [2.0, 3.0, 5.0]);
        assert_eq!(l, ["2", "3", "5"]);
        let (v, l) = log_labels(0.15, 0.9, 8);
        assert_eq!(v, [0.2, 0.3, 0.5]);
        assert_eq!(l, ["0.2", "0.3", "0.5"]);
        // a short axis and more values of 1-2-5 than room: 1-3, else the decades
        let (v, l) = log_labels(0.5, 60.0, 4);
        assert_eq!(v, [1.0, 3.0, 10.0, 30.0]);
        assert_eq!(l, ["1", "3", "10", "30"]);
        let (v, _) = log_labels(0.11, 95.0, 3);
        assert_eq!(v, [1.0, 10.0]);
        // a span too short for a ladder: round values of a linear axis, no mantissas
        let (v, l) = log_labels(114.0, 117.0, 6);
        assert!(v.len() >= 3, "{v:?}");
        assert!(l.iter().all(|l| !l.contains('\u{d7}')), "{l:?}");
        assert_eq!(l[0], "114");
        let (_, l) = log_labels(0.00592, 0.00608, 6);
        assert!(l.iter().all(|l| !l.contains('\u{d7}')), "{l:?}");
        assert!(l.contains(&"0.006".to_string()), "{l:?}");
        // small values: a ladder with powers of ten
        let (_, l) = log_labels(1.5e-4, 9.5e-4, 8);
        assert_eq!(
            l,
            [
                "2\u{d7}10^{\u{2212}4}",
                "3\u{d7}10^{\u{2212}4}",
                "5\u{d7}10^{\u{2212}4}"
            ]
        );
        // a tick at a limit only where the limit is a round value
        let (v, _) = log_labels(17.3, 25.7, 6);
        assert!(v.iter().all(|t| *t != 17.3 && *t != 25.7), "{v:?}");
    }
}
