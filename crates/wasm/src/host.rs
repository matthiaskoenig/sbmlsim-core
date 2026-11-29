//! The round of the observables of the host (sbmlsim's `Custom`) as a module of the browser
//! asks and takes it, the scan's (`scan_ask`, `scan_observed`) and the fit's
//! (`fitproblem_fit_ask`, `fitproblem_fit_observed`): the question as JSON whose numbers are
//! the bytes of their `f64`s, and the answer as JSON which counts the values of every point
//! and those values as their bytes, so the numbers cross exactly (`NaN` and the infinities
//! included).

use sbmlsim_abi::{HostError, HostObservables, HostObserved};
use serde::Deserialize;
use serde_json::{Value, json};

/// Appends the little-endian bytes of `f64`s.
pub(crate) fn put(out: &mut Vec<u8>, values: &[f64]) {
    out.reserve(8 * values.len());
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
}

/// The numbers of the little-endian bytes of `f64`s.
///
/// # Errors
///
/// Bytes which are no whole number of `f64`s.
pub(crate) fn numbers_of(values: &[u8]) -> Result<Vec<f64>, String> {
    let (chunks, rest) = values.as_chunks::<8>();
    if !rest.is_empty() {
        return Err(format!(
            "The values are {} bytes, no whole number of f64.",
            values.len()
        ));
    }
    Ok(chunks.iter().map(|b| f64::from_le_bytes(*b)).collect())
}

/// The question as JSON, `{"observables": [id, ...], "points": [{"index": i, "time": n,
/// "columns": [[symbol, n], ...]}, ...], "scalars": [symbol, ...]}`: per point its `n` finite
/// time points and then every column of its values are appended to `values`, in that order.
pub(crate) fn question_json(question: &HostObservables, values: &mut Vec<u8>) -> Value {
    let points: Vec<Value> = question
        .points
        .iter()
        .map(|point| {
            put(values, &point.time);
            let columns: Vec<Value> = point
                .columns
                .iter()
                .map(|(symbol, column)| {
                    put(values, column);
                    json!([symbol, column.len()])
                })
                .collect();
            json!({
                "index": point.index,
                "time": point.time.len(),
                "columns": columns,
            })
        })
        .collect();
    json!({
        "observables": question.observables,
        "points": points,
        "scalars": question.scalars,
    })
}

/// The answer of a host as its JSON reads it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObservedRequest {
    /// Per observable its id and the number of the values of every point, in the order of the
    /// points of the question.
    observables: Vec<(String, Vec<usize>)>,
    #[serde(default)]
    errors: Vec<HostError>,
}

/// The answer of a host: the JSON `{"observables": [[id, [n of every point]], ...], "errors":
/// [{"observable": id, "index": i, "message": m}, ...]}` and the values, observable after
/// observable and point after point, as the bytes of their `f64`s.
///
/// # Errors
///
/// An input which is no such JSON, and values which are not those the input counts.
pub(crate) fn observed_of(input: &[u8], values: &[u8]) -> Result<HostObserved, String> {
    let input: ObservedRequest = serde_json::from_slice(input)
        .map_err(|err| format!("The answer is no such JSON: {err}"))?;
    let mut values = numbers_of(values)?.into_iter();
    let mut observed = HostObserved {
        values: Default::default(),
        errors: input.errors,
    };
    for (id, counts) in input.observables {
        let mut points = Vec::with_capacity(counts.len());
        for n in counts {
            let point: Vec<f64> = values.by_ref().take(n).collect();
            if point.len() != n {
                return Err("The values end before the values the answer counts.".to_string());
            }
            points.push(point);
        }
        observed.values.insert(id, points);
    }
    if values.next().is_some() {
        return Err("The values are more than the values the answer counts.".to_string());
    }
    Ok(observed)
}
