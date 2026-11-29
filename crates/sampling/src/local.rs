//! The local sensitivity index of a scan over a local design: `sbmlsim.sensitivity.indices.local`
//! of sbmlsim 0.56 without its units.
//!
//! A local design (`design/1` of the method `local`) moves every target `t` of its reference
//! `p_ref` up and down by `delta p_ref`, the points `t+` and `t-` next to the point
//! `reference`. The index of a target is the central difference of the values of every element
//! of an output over its two points:
//!
//! - `raw = (y(+) - y(-)) / (2 delta p_ref)`, in the unit of the output per unit of the target;
//! - `normalized = (y(+) - y(-)) / (2 delta y_ref)`, with `y_ref` the value at the reference.
//!
//! A step which the design clamped to the domain of its target (the `clamped` of its record, the
//! two values it reached) is differentiated over those values, `y_ref` scaled with them: the
//! one-sided difference it is. A target whose reference is zero, which the design does not move,
//! and one whose two steps were clamped to one value have `NaN` indices; a value at the
//! reference or a moved point which is not finite (a failed simulation) gives a `NaN` index of
//! its element, and a zero `y_ref` a `NaN` normalized index. The arithmetic is the one of
//! sbmlsim in its order, so the indices are its bits.

use sbmlsim_stats::python::{python_str_list, shape_text};

use crate::{Datum, Number, Result, SamplingError};

/// The label of the point of the reference of a local design.
pub const REFERENCE: &str = "reference";

/// The local indices of the targets of a design, a row per target and a column per element.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalIndex {
    /// The targets of the design, the rows of the indices.
    pub parameters: Vec<String>,
    /// The elements of the output, the columns of the indices.
    pub elements: usize,
    /// `(y(+) - y(-)) / (2 delta p_ref)`, row major.
    pub raw: Vec<f64>,
    /// `(y(+) - y(-)) / (2 delta y_ref)`, row major.
    pub normalized: Vec<f64>,
    /// The elements with a value which is not finite at any point, which sbmlsim counts in one
    /// warning.
    pub failed: usize,
}

/// The local indices of the values of the points of a local design.
///
/// `record` is the record of the design (`Design.to_dict()` of sbmlsim, the `record` of
/// `design/1`): its options `delta`, `targets` and `clamped`, and its `references`. `labels` are
/// the labels of the points of the dimension of the design in the order of the values, which
/// are a row of `values.len() / labels.len()` elements per label, row major, of the `shape` of
/// the array of the host (its first axis the labels); `dim` is the name of the dimension, for
/// the message of labels which are not those of the design.
///
/// # Errors
///
/// Values whose first axis is not one row per label, a record which is not of a local design
/// or misses a field, and labels which are not the
/// points of the design (a result which was cut or whose labels changed), with the message of
/// sbmlsim.
pub fn local_index(
    record: &Datum,
    labels: &[String],
    values: &[f64],
    shape: &[usize],
    dim: &str,
) -> Result<LocalIndex> {
    if shape.first() != Some(&labels.len()) {
        return Err(SamplingError::value(format!(
            "The values of the shape {} have no row per label of the {} labels.",
            shape_text(shape),
            labels.len()
        )));
    }
    if let Some(method) = record.get("method")
        && method != &Datum::Text("local".into())
    {
        return Err(SamplingError::value(format!(
            "The local index needs the record of a local design, not of {}.",
            method.repr()
        )));
    }
    let options = record
        .get("options")
        .ok_or_else(|| SamplingError::value("The record of the design has no options."))?;
    let delta = options
        .get("delta")
        .and_then(Datum::as_f64)
        .ok_or_else(|| SamplingError::value("The record of a local design has no delta."))?;
    let targets: Vec<String> = match options.get("targets") {
        Some(Datum::List(items)) => items
            .iter()
            .map(|item| match item {
                Datum::Text(text) => text.clone(),
                other => other.repr(),
            })
            .collect(),
        _ => {
            return Err(SamplingError::value(
                "The record of a local design has no targets.",
            ));
        }
    };
    let clamped = |target: &str| -> Result<Option<(f64, f64)>> {
        let Some(span) = options.get("clamped").and_then(|c| c.get(target)) else {
            return Ok(None);
        };
        match span {
            Datum::List(pair) if pair.len() == 2 => match (pair[0].as_f64(), pair[1].as_f64()) {
                (Some(a), Some(b)) => Ok(Some((a, b))),
                _ => Err(clamped_error(target)),
            },
            _ => Err(clamped_error(target)),
        }
    };
    let reference = |target: &str| -> Result<f64> {
        record
            .get("references")
            .and_then(|references| references.get(target))
            .map(Number::from_datum)
            .transpose()?
            .flatten()
            .map(|number| number.value)
            .ok_or_else(|| {
                SamplingError::value(format!(
                    "The record of the design has no reference of '{target}'."
                ))
            })
    };
    let mut expected = vec![REFERENCE.to_owned()];
    for target in &targets {
        expected.push(format!("{target}+"));
        expected.push(format!("{target}-"));
    }
    let (mut sorted, mut wanted) = (labels.to_vec(), expected.clone());
    sorted.sort();
    wanted.sort();
    if sorted != wanted {
        return Err(SamplingError::value(format!(
            "The labels of the dimension '{dim}' must be {}, the points of its design, not {}; \
             the result was cut or its labels changed.",
            python_str_list(&expected),
            python_str_list(labels)
        )));
    }
    let elements = values.len().checked_div(labels.len()).unwrap_or(0);
    if elements * labels.len() != values.len() {
        return Err(SamplingError::value(format!(
            "The values of {} numbers are no rows of the {} labels.",
            values.len(),
            labels.len()
        )));
    }
    let row = |label: &str| -> &[f64] {
        let at = labels
            .iter()
            .position(|l| l == label)
            .expect("the labels are the points of the design");
        &values[at * elements..][..elements]
    };
    let failed = (0..elements)
        .filter(|&element| {
            (0..labels.len()).any(|label| !values[label * elements + element].is_finite())
        })
        .count();
    let y_ref = row(REFERENCE);
    let mut raw = Vec::with_capacity(targets.len() * elements);
    let mut normalized = Vec::with_capacity(targets.len() * elements);
    for target in &targets {
        let up = row(&format!("{target}+"));
        let down = row(&format!("{target}-"));
        let p_ref = reference(target)?;
        // the step of a target whose domain clamped it ends at the values of the record, so the
        // difference is taken over those
        let span = clamped(target)?;
        let dp = match span {
            Some((a, b)) => a - b,
            None => 2.0 * delta * p_ref,
        };
        if p_ref == 0.0 || dp == 0.0 {
            // the design does not move a target whose reference is zero and none whose domain
            // clamped both of its steps to one value
            raw.extend(std::iter::repeat_n(f64::NAN, elements));
            normalized.extend(std::iter::repeat_n(f64::NAN, elements));
            continue;
        }
        for ((&u, &d), &y) in up.iter().zip(down).zip(y_ref) {
            let dy = match span {
                Some(_) => dp * y / p_ref,
                None => 2.0 * delta * y,
            };
            // a value which is not finite at the reference or a moved point is a failed point
            let usable = u.is_finite() && d.is_finite() && y.is_finite();
            raw.push(if usable { (u - d) / dp } else { f64::NAN });
            normalized.push(if usable && y != 0.0 {
                (u - d) / dy
            } else {
                f64::NAN
            });
        }
    }
    Ok(LocalIndex {
        parameters: targets,
        elements,
        raw,
        normalized,
        failed,
    })
}

/// The error of a clamped step which is not a pair of numbers.
fn clamped_error(target: &str) -> SamplingError {
    SamplingError::value(format!(
        "The clamped step of '{target}' of the record is not a pair of numbers."
    ))
}
