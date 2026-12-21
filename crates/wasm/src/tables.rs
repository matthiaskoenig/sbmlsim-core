//! The results of the simulations of a host as a module of the browser takes them: the shape of
//! every table as JSON and their values as the bytes of their `f64`s, which cross exactly
//! (`NaN` and the infinities included), shared by the problems of PEtab and the fits of
//! `fit/1`.

use sbmlsim_abi::{EngineError, SimulationResult};
use serde::Deserialize;

/// The result of a simulation as the host gives it: the shape of the table of `simulation/1`,
/// whose values are in the buffer of the values, or the message of its failure.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum HostResult {
    Table {
        columns: Vec<String>,
        n_rows: usize,
        #[serde(default)]
        sensitivities: Vec<String>,
    },
    Failure {
        error: String,
        /// The kind of the error of the engine, `integration` for an integration which
        /// failed: a fit reads a failed integration as a point it may not take, and any other
        /// failure as its own.
        #[serde(default)]
        kind: Option<String>,
    },
}

/// A result of a host: its table, or the message and the kind of its failure.
pub(crate) type Told = Result<SimulationResult, (String, Option<String>)>;

/// The results of a host with the values of their tables, the little-endian bytes of their
/// `f64`s one table after the other.
pub(crate) fn tables(results: Vec<HostResult>, values: &[u8]) -> Result<Vec<Told>, String> {
    let (chunks, rest) = values.as_chunks::<8>();
    if !rest.is_empty() {
        return Err(format!(
            "the values are {} bytes, no whole number of f64",
            values.len()
        ));
    }
    let mut values = chunks.iter().map(|bytes| f64::from_le_bytes(*bytes));
    let mut tables = Vec::with_capacity(results.len());
    for result in results {
        tables.push(match result {
            HostResult::Table {
                columns,
                n_rows,
                sensitivities,
            } => {
                let n = n_rows
                    .checked_mul(columns.len())
                    .ok_or("a table of more values than an address")?;
                let table: Vec<f64> = values.by_ref().take(n).collect();
                if table.len() != n {
                    return Err("the values end before the tables of the results".to_string());
                }
                Ok(SimulationResult {
                    columns,
                    n_rows,
                    values: table,
                    sensitivities: if sensitivities.is_empty() {
                        None
                    } else {
                        let count = n
                            .checked_mul(sensitivities.len())
                            .filter(|&k| k <= values.len())
                            .ok_or("truncated sensitivity table")?;
                        Some(sbmlsim_abi::Sensitivities {
                            parameters: sensitivities,
                            values: values.by_ref().take(count).collect(),
                        })
                    },
                    local_errors: None,
                    root_guard: None,
                })
            }
            HostResult::Failure { error, kind } => Err((error, kind)),
        });
    }
    if values.next().is_some() {
        return Err("the values are more than the tables of the results".to_string());
    }
    Ok(tables)
}

/// The results of a host as the results of the engine a fit reads: a failure of the kind
/// `integration` an integration which failed (a point the fit may not take), `request` and
/// `unsupported` those of the engine, any other an internal one.
#[cfg_attr(not(any(feature = "fit", feature = "fitproblem")), allow(dead_code))]
pub(crate) fn engine_results(told: Vec<Told>) -> Vec<Result<SimulationResult, EngineError>> {
    told.into_iter()
        .map(|result| {
            result.map_err(|(message, kind)| match kind.as_deref() {
                Some("integration") => EngineError::Integration {
                    flag: 0,
                    time: f64::NAN,
                    message,
                },
                Some("request") => EngineError::Request(message),
                Some("unsupported") => EngineError::Unsupported(message),
                _ => EngineError::Internal(message),
            })
        })
        .collect()
}
