//! The curves a mapping is, sbmlsim's `fit_core._parts_of`, `_data_points`, `_over_points`,
//! `_placeholder_rows` and `_observable_names`.
//!
//! A mapping is one curve of the request, except (a) a mapping over a dimension of a scan
//! whose measurements are at its points, one curve per run of consecutive measurements at one
//! point; (b) a mapping over a dimension with data between its points, one curve over the
//! points around the data; (c) an observable whose placeholders have more than one row of
//! values over the measurements, one curve per run of consecutive measurements of one row,
//! each reading the observable of its row.

use crate::document::{FitProblem, ObservableModel, Observation, PlaceholderValue};
use crate::names::{column_key, observable_id};

/// The relative tolerance within which a value of the data is a value of a dimension,
/// sbmlsim's `END_RTOL`.
pub(crate) const END_RTOL: f64 = 1e-9;

/// One curve of a mapping.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Part {
    /// The column the curve reads, `None` for the column of the mapping itself.
    pub column: Option<String>,
    /// The positions of its measurements in the data of the mapping, consecutive.
    pub at: Vec<usize>,
    /// The point of the scan of the group it reads, 0 for a group of a simulation.
    pub point: usize,
    /// The points a curve over a dimension interpolates between, in the order of their
    /// values; empty for a curve of one point.
    pub over: Vec<usize>,
    /// The row of the placeholders of the noise of its measurements, a position in
    /// `noise_rows`, 0 for a mapping whose noise is one scale.
    pub noise: usize,
}

/// The rows of the values of the placeholders of an observable, in the order they first
/// appear, sbmlsim's `_placeholder_rows`: one empty row without placeholders, `None` without
/// a row per measurement.
pub(crate) fn placeholder_rows(
    observable: &ObservableModel,
    size: usize,
) -> Option<Vec<Vec<PlaceholderValue>>> {
    if observable.placeholders.is_empty() {
        return Some(vec![Vec::new()]);
    }
    if observable.placeholder_values.len() != size {
        return None;
    }
    let mut rows: Vec<Vec<PlaceholderValue>> = Vec::new();
    for row in &observable.placeholder_values {
        if !rows.contains(row) {
            rows.push(row.clone());
        }
    }
    Some(rows)
}

/// The column of every row of an observable, sbmlsim's `_observable_names`.
pub(crate) fn observable_names(key: &str, rows: usize) -> Vec<String> {
    if rows == 1 {
        return vec![observable_id(key)];
    }
    (0..rows)
        .map(|n| format!("{}__r{n}", observable_id(key)))
        .collect()
}

/// `numpy.isclose(a, b, rtol, atol=0)`.
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= END_RTOL * b.abs()
}

/// The point of the scan every measurement of a mapping over a dimension is at, sbmlsim's
/// `_data_points`; `None` for a mapping which is no mapping over a dimension or one whose data
/// is not at the points.
pub(crate) fn data_points(document: &FitProblem, k: usize) -> Option<Vec<usize>> {
    let mapping = &document.mappings[k];
    if mapping.observation != Observation::Dimension {
        return None;
    }
    let values = mapping.dimension_values.as_ref()?;
    let x = mapping.data.x.as_ref()?;
    x.iter()
        .map(|&x| values.iter().position(|&v| close(x, v)))
        .collect()
}

/// The points of the scan a mapping whose data is between them reads, in the order of their
/// values, sbmlsim's `_over_points`; empty otherwise.
pub(crate) fn over_points(document: &FitProblem, k: usize) -> Vec<usize> {
    let mapping = &document.mappings[k];
    if mapping.observation != Observation::Dimension || data_points(document, k).is_some() {
        return Vec::new();
    }
    let (Some(values), Some(x)) = (mapping.dimension_values.as_ref(), mapping.data.x.as_ref())
    else {
        return Vec::new();
    };
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]));
    let ordered: Vec<f64> = order.iter().map(|&i| values[i]).collect();
    let last = ordered.len().saturating_sub(1);
    let mut read: Vec<usize> = Vec::new();
    for &x in x {
        // `searchsorted(side="right") - 1`, clipped into the points
        let right = ordered.partition_point(|&v| v <= x);
        let lower = right.saturating_sub(1).min(last);
        read.push(lower);
        if lower + 1 < ordered.len() && ordered[lower] != x {
            read.push(lower + 1);
        }
    }
    read.sort_unstable();
    read.dedup();
    read.into_iter().map(|i| order[i]).collect()
}

/// The curves of a mapping, see the module, and (d) one per run of consecutive measurements
/// of one row of the placeholders of a noise whose scale is a column, each reading the scale
/// of its row: a scale which is a value per run of measurements, e.g. an estimated `sd` per
/// replicate, is one column of the model of the fit per run.
pub(crate) fn parts_of(document: &FitProblem, k: usize) -> Vec<Part> {
    let parts = observable_parts(document, k);
    let Some(rows) = crate::noise::noise_rows(document, k) else {
        return parts;
    };
    if rows.len() < 2 || parts.iter().any(|p| !p.over.is_empty()) {
        return parts;
    }
    let values = &document.mappings[k].noise.placeholder_values;
    let row_of = |i: usize| {
        rows.iter()
            .position(|r| *r == values[i])
            .expect("a row of the noise")
    };
    let mut split: Vec<Part> = Vec::new();
    for part in parts {
        let mut current: Option<Part> = None;
        for &i in &part.at {
            let row = row_of(i);
            match current.as_mut() {
                Some(c) if c.noise == row => c.at.push(i),
                _ => {
                    if let Some(done) = current.take() {
                        split.push(done);
                    }
                    current = Some(Part {
                        at: vec![i],
                        noise: row,
                        ..part.clone()
                    });
                }
            }
        }
        split.extend(current);
    }
    split
}

/// The curves of a mapping by (a), (b) and (c) of the module.
fn observable_parts(document: &FitProblem, k: usize) -> Vec<Part> {
    let mapping = &document.mappings[k];
    let n = mapping.data.y.len();
    let all: Vec<usize> = (0..n).collect();
    let whole = |column: Option<String>| {
        vec![Part {
            column,
            at: all.clone(),
            point: 0,
            over: Vec::new(),
            noise: 0,
        }]
    };
    if let Some(at_points) = data_points(document, k)
        && n > 0
    {
        let mut parts: Vec<Part> = Vec::new();
        for (i, &point) in at_points.iter().enumerate() {
            match parts.last_mut() {
                Some(part) if part.point == point && i > 0 && at_points[i - 1] == point => {
                    part.at.push(i);
                }
                _ => parts.push(Part {
                    column: None,
                    at: vec![i],
                    point,
                    over: Vec::new(),
                    noise: 0,
                }),
            }
        }
        return parts;
    }
    let over = over_points(document, k);
    if !over.is_empty() && n > 0 {
        return vec![Part {
            column: None,
            at: all,
            point: over[0],
            over,
            noise: 0,
        }];
    }
    let Some(observable) = &mapping.observable_model else {
        return whole(None);
    };
    let Some(rows) = placeholder_rows(observable, n) else {
        return whole(None);
    };
    let names = observable_names(&column_key(document, k), rows.len());
    if observable.placeholders.is_empty() {
        return whole(Some(names[0].clone()));
    }
    let name_of = |row: &Vec<PlaceholderValue>| {
        names[rows
            .iter()
            .position(|r| r == row)
            .expect("a row of the observable")]
        .clone()
    };
    let mut parts: Vec<Part> = Vec::new();
    let mut at: Vec<usize> = Vec::new();
    let mut row: Option<&Vec<PlaceholderValue>> = None;
    for (point, values) in observable.placeholder_values.iter().enumerate() {
        if let Some(previous) = row
            && previous != values
        {
            parts.push(Part {
                column: Some(name_of(previous)),
                at: std::mem::take(&mut at),
                point: 0,
                over: Vec::new(),
                noise: 0,
            });
        }
        row = Some(values);
        at.push(point);
    }
    if let Some(row) = row {
        parts.push(Part {
            column: Some(name_of(row)),
            at,
            point: 0,
            over: Vec::new(),
            noise: 0,
        });
    }
    parts
}
