//! The metrics of a parameter set, sbmlsim's `metrics.FitMetrics`: the tables of the data
//! points, of the mappings and of the kinds of the data.
//!
//! Every evaluated mapping is evaluated, the training, the validation and the outlier data;
//! the validation and the outlier data never enter the cost, which is reported for the training
//! data alone. The predictions are the simulated observable at the data (`IPRED`, the baseline
//! subtracted where the residuals are the ones to it); without a population parameter set
//! `PRED` is `IPRED`. The criteria are the ones of `sbmlsim.fit.evaluation`: the fold errors,
//! the percentages within 1.25, 1.5 and 2 fold and within one and two standard deviations.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use sbmlsim_stats::metrics as m;
use sbmlsim_stats::numpy::numpy_mean;

use super::{Analyses, Miss, Of, ParameterSet, Source};
use crate::FitProblemError;
use crate::document::{Kind, Observation};

/// The columns of the data points before the fields of the metadata of their mappings.
pub const POINT_COLUMNS: [&str; 17] = [
    "experiment",
    "mapping",
    "kind",
    "x",
    "DV",
    "PRED",
    "IPRED",
    "RES",
    "IRES",
    "NRES",
    "IWRES",
    "observable",
    "observation",
    "DV_SD",
    "N",
    "x_unit",
    "unit",
];

/// The columns of the criteria which follow the metrics, `within_2fold` has its place next to
/// `R2`.
pub const CRITERIA_COLUMNS: [&str; 6] = [
    "GMFE",
    "AFE",
    "within_1.25fold",
    "within_1.5fold",
    "within_1sd",
    "within_2sd",
];

/// A table: its columns and its rows, a value per column, `NaN` as `null` and an infinity as
/// `"inf"` or `"-inf"`, as a table of sbmlsim's records writes them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Table {
    /// The names of the columns.
    pub columns: Vec<String>,
    /// The rows.
    pub rows: Vec<Vec<Value>>,
}

/// The tables of the metrics of a parameter set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FitMetrics {
    /// A row per data point, `datapoints_df`.
    pub datapoints: Table,
    /// A row per evaluated mapping, `mappings_df`.
    pub mappings: Table,
    /// A row per kind of the data, `summary_df`.
    pub summary: Table,
}

/// A number of a table.
fn number(x: f64) -> Value {
    if x.is_finite() {
        json!(x)
    } else if x.is_nan() {
        Value::Null
    } else if x > 0.0 {
        json!("inf")
    } else {
        json!("-inf")
    }
}

/// The name of a kind.
pub(crate) fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Training => "training",
        Kind::Validation => "validation",
        Kind::Outlier => "outlier",
    }
}

/// The name of an observation.
fn observation_name(observation: Observation) -> &'static str {
    match observation {
        Observation::Timecourse => "timecourse",
        Observation::Scalar => "scalar",
        Observation::Dimension => "dimension",
    }
}

/// A data point of the tables.
struct Point {
    experiment: String,
    mapping: String,
    kind: Kind,
    dv: f64,
    ipred: f64,
    ires: f64,
    nres: f64,
    iwres: f64,
    sd: f64,
}

/// The error of a function of the statistics.
fn stats(error: sbmlsim_stats::StatsError) -> Miss {
    Miss::Failed(FitProblemError::analysis(error.message))
}

/// The criteria of data points, `within_2fold` first, sbmlsim's `_criteria`.
fn criteria(points: &[&Point]) -> Result<Vec<f64>, Miss> {
    let y: Vec<f64> = points.iter().map(|p| p.dv).collect();
    let f: Vec<f64> = points.iter().map(|p| p.ipred).collect();
    let sd: Vec<f64> = points.iter().map(|p| p.sd).collect();
    let percent = |accepted: Vec<f64>| -> f64 {
        let finite: Vec<f64> = accepted.into_iter().filter(|a| a.is_finite()).collect();
        if finite.is_empty() {
            f64::NAN
        } else {
            100.0 * numpy_mean(finite.len(), |i| finite[i])
        }
    };
    let within = |fold: f64| -> Result<f64, Miss> {
        Ok(percent(m::fold_accepted(&y, &f, fold).map_err(stats)?))
    };
    Ok(vec![
        within(2.0)?,
        m::gmfe(&y, &f).map_err(stats)?,
        m::afe(&y, &f).map_err(stats)?,
        within(1.25)?,
        within(1.5)?,
        percent(m::sd_accepted(&y, &f, &sd, 1.0).map_err(stats)?),
        percent(m::sd_accepted(&y, &f, &sd, 2.0).map_err(stats)?),
    ])
}

/// `rmse` of sbmlsim, the root of the mean of the squares.
fn rmse(residuals: &[f64]) -> Result<f64, Miss> {
    m::rmse_from_mse(m::mse(residuals).map_err(stats)?).map_err(stats)
}

/// The metrics of data points, the columns from `MSE` to `within_2fold` and the criteria of
/// the table of the mappings.
fn metrics_of(points: &[&Point]) -> Result<Vec<Value>, Miss> {
    let ires: Vec<f64> = points.iter().map(|p| p.ires).collect();
    let nres: Vec<f64> = points.iter().map(|p| p.nres).collect();
    let iwres: Vec<f64> = points.iter().map(|p| p.iwres).collect();
    let dv: Vec<f64> = points.iter().map(|p| p.dv).collect();
    let ipred: Vec<f64> = points.iter().map(|p| p.ipred).collect();
    let mse = m::mse(&ires).map_err(stats)?;
    let criteria = criteria(points)?;
    let mut row = vec![
        number(mse),
        number(m::rmse_from_mse(mse).map_err(stats)?),
        number(rmse(&nres)?),
        number(rmse(&iwres)?),
        number(m::r_squared(&dv, &ipred).map_err(stats)?),
    ];
    row.extend(criteria.into_iter().map(number));
    Ok(row)
}

/// The metrics of a parameter set of a document, see the module.
///
/// # Errors
///
/// [`Miss::Pending`] for an evaluation a host has not told; a parameter set without a value of
/// a parameter, an evaluated data which is no request of the engine (kind `unsupported`, why
/// it is not), and the errors of the engine.
pub fn fit_metrics(
    analyses: &Analyses,
    source: &mut dyn Source,
    set: &ParameterSet,
) -> Result<FitMetrics, Miss> {
    let document = analyses.document();
    let values = analyses.values_of(set)?;
    let x = analyses.to_scale(&values);
    let evaluated = analyses.evaluate(source, &x, Of::Predictions, true)?;
    let mut fields: Vec<String> = Vec::new();
    for &k in &evaluated.evaluated {
        for (key, _) in &document.mappings[k].metadata.0 {
            if !fields.contains(key) {
                fields.push(key.clone());
            }
        }
    }
    let mut datapoints: Vec<Vec<Value>> = Vec::new();
    let mut points: Vec<Point> = Vec::new();
    for &k in &evaluated.evaluated {
        let mapping = &document.mappings[k];
        let data = &mapping.data;
        let dv = &data.y;
        let n = dv.len();
        let sd: Vec<f64> = (0..n)
            .map(|i| {
                let measured = data.measured.as_ref().is_none_or(|m| m[i]);
                match &data.sd {
                    Some(sd) if measured => sd[i],
                    _ => f64::NAN,
                }
            })
            .collect();
        let counts: Vec<f64> = (0..n)
            .map(|i| data.count.as_ref().map_or(f64::NAN, |c| c[i]))
            .collect();
        let ipred = &evaluated.predictions[k];
        let iwres: Vec<f64> = evaluated.weighted[k].iter().map(|r| -r).collect();
        let dv_mean = numpy_mean(n, |i| dv[i]);
        let x_unit = mapping
            .x
            .as_ref()
            .and_then(|x| x.unit.clone())
            .unwrap_or_default();
        let y_unit = mapping.y.unit.clone().unwrap_or_default();
        for i in 0..n {
            let ires = dv[i] - ipred[i];
            let nres = if dv_mean != 0.0 {
                ires / dv_mean
            } else {
                f64::NAN
            };
            let x_value = data.x.as_ref().map_or(f64::NAN, |x| x[i]);
            let mut row = vec![
                json!(mapping.experiment),
                json!(mapping.mapping),
                json!(kind_name(mapping.kind)),
                number(x_value),
                number(dv[i]),
                number(ipred[i]),
                number(ipred[i]),
                number(dv[i] - ipred[i]),
                number(ires),
                number(nres),
                number(iwres[i]),
                json!(mapping.y.id),
                json!(observation_name(mapping.observation)),
                number(sd[i]),
                number(counts[i]),
                json!(x_unit),
                json!(y_unit),
            ];
            for field in &fields {
                row.push(json!(
                    mapping.metadata.get(field).cloned().unwrap_or_default()
                ));
            }
            datapoints.push(row);
            points.push(Point {
                experiment: mapping.experiment.clone(),
                mapping: mapping.mapping.clone(),
                kind: mapping.kind,
                dv: dv[i],
                ipred: ipred[i],
                ires,
                nres,
                iwres: iwres[i],
                sd: sd[i],
            });
        }
    }
    let mut columns: Vec<String> = POINT_COLUMNS.iter().map(|c| (*c).to_string()).collect();
    columns.extend(fields);
    let datapoints = Table {
        columns,
        rows: datapoints,
    };
    // a row per mapping; the mappings of two experiments may have the same key
    let mut mappings = Vec::new();
    for &k in &evaluated.evaluated {
        let mapping = &document.mappings[k];
        let of: Vec<&Point> = points
            .iter()
            .filter(|p| p.experiment == mapping.experiment && p.mapping == mapping.mapping)
            .collect();
        let mut row = vec![
            json!(mapping.experiment),
            json!(mapping.mapping),
            json!(kind_name(mapping.kind)),
            json!(of.len()),
        ];
        row.extend(metrics_of(&of)?);
        mappings.push(row);
    }
    let mut mapping_columns: Vec<String> = [
        "experiment",
        "mapping",
        "kind",
        "n",
        "MSE",
        "RMSE",
        "NRMSE",
        "RMSE_w",
        "R2",
        "within_2fold",
    ]
    .iter()
    .map(|c| (*c).to_string())
    .collect();
    mapping_columns.extend(CRITERIA_COLUMNS.iter().map(|c| (*c).to_string()));
    let mappings = Table {
        columns: mapping_columns,
        rows: mappings,
    };
    // a row per kind of the data, in the order of the kinds
    let k = document.parameters.len() as i64;
    let kinds: Vec<Kind> = [Kind::Training, Kind::Validation, Kind::Outlier]
        .into_iter()
        .filter(|kind| {
            evaluated
                .evaluated
                .iter()
                .any(|&m| document.mappings[m].kind == *kind)
        })
        .collect();
    let mut summary = Vec::new();
    for &kind in &kinds {
        let of: Vec<&Point> = points.iter().filter(|p| p.kind == kind).collect();
        if of.is_empty() {
            return Err(Miss::Failed(FitProblemError::analysis(format!(
                "'{}' has no data points of kind '{}'.",
                document.id,
                kind_name(kind)
            ))));
        }
        let is_training = kind == Kind::Training || kinds == [Kind::Training];
        let cost = if !is_training {
            f64::NAN
        } else if of.iter().all(|p| p.ipred.is_finite()) {
            let iwres: Vec<f64> = of.iter().map(|p| p.iwres).collect();
            0.5 * m::sse(&iwres)
        } else {
            f64::INFINITY
        };
        let ires: Vec<f64> = of.iter().map(|p| p.ires).collect();
        let nres: Vec<f64> = of.iter().map(|p| p.nres).collect();
        let iwres: Vec<f64> = of.iter().map(|p| p.iwres).collect();
        let dv: Vec<f64> = of.iter().map(|p| p.dv).collect();
        let ipred: Vec<f64> = of.iter().map(|p| p.ipred).collect();
        let mse = m::mse(&ires).map_err(stats)?;
        let criteria = criteria(&of)?;
        let n = of.len() as i64;
        let mut row = vec![
            json!(set.sid),
            json!(kind_name(kind)),
            json!(of.len()),
            json!(k),
            number(cost),
            number(mse),
            number(m::rmse_from_mse(mse).map_err(stats)?),
            number(rmse(&nres)?),
            number(rmse(&iwres)?),
            number(m::r_squared(&dv, &ipred).map_err(stats)?),
            number(criteria[0]),
            number(m::aic_from_mse(mse, n, k).map_err(stats)?),
            number(m::bic_from_mse(mse, n, k).map_err(stats)?),
        ];
        row.extend(criteria[1..].iter().map(|c| number(*c)));
        summary.push(row);
    }
    let mut summary_columns: Vec<String> = [
        "parameter_set",
        "kind",
        "n",
        "k",
        "cost",
        "MSE",
        "RMSE",
        "NRMSE",
        "RMSE_w",
        "R2",
        "within_2fold",
        "AIC",
        "BIC",
    ]
    .iter()
    .map(|c| (*c).to_string())
    .collect();
    summary_columns.extend(CRITERIA_COLUMNS.iter().map(|c| (*c).to_string()));
    Ok(FitMetrics {
        datapoints,
        mappings,
        summary: Table {
            columns: summary_columns,
            rows: summary,
        },
    })
}
