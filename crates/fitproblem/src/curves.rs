//! The curves of a request `fit/1`, sbmlsim's `fit_core._curve`, `_reduced_curve` and
//! `_dimension_curve` with `after_change_of` and the columns a curve reads
//! (`_observable_column`, `_log_observable`).
//!
//! A curve of a group which outputs the times of its data measures at the merged output times
//! of its data and reads the state before a change at its time unless it is flagged; a curve
//! of a group which keeps its output reduces a column of its condition; a curve over a
//! dimension interpolates between the conditions of the points around its data.

use sbmlsim_fit::{CurveRequest, DimensionRequest, Reduction};

use crate::FitProblemError;
use crate::build::Resolved;
use crate::kept::{KeptCurve, KeptGroup};
use crate::names::{group_observable, log_observable};
use crate::noise::{baseline, is_log, likelihood_of, negated, noise_column, noise_of};
use crate::parts::Part;
use crate::plans::at_change;

/// The column of a group a curve of an observable reads, sbmlsim's `_observable_column`.
pub(crate) fn observable_column(resolved: &Resolved<'_>, g: usize, column: &str) -> String {
    match &resolved.groups[g].pointwise {
        Some(observables) if observables.nodes.iter().any(|n| n.id() == column) => {
            group_observable(g, column)
        }
        _ => column.to_string(),
    }
}

/// The column of the simulated values of a part of a mapping: the column of its observable
/// model, or the column of the observable of its group a `Formula` of its experiment is (no
/// symbol of the model), or else the symbol of the model its y names.
pub(crate) fn simulated_column(resolved: &Resolved<'_>, k: usize, part: &Part) -> String {
    let mapping = &resolved.document.mappings[k];
    part.column
        .clone()
        .unwrap_or_else(|| observable_column(resolved, mapping.group, &mapping.y.id))
}

/// The column a part of a mapping reads, the logarithm of its simulated values for a log kind
/// of a likelihood.
pub(crate) fn column_of(resolved: &Resolved<'_>, k: usize, part: &Part) -> String {
    let column = simulated_column(resolved, k, part);
    if is_log(resolved.document, k) {
        log_observable(&column)
    } else {
        column
    }
}

/// Which points of a mapping read the state after a change, sbmlsim's `after_change_of`.
pub(crate) fn after_change_of(
    resolved: &Resolved<'_>,
    g: usize,
    k: usize,
) -> Result<Option<Vec<bool>>, FitProblemError> {
    let gp = &resolved.groups[g];
    let model = &resolved.infos[resolved.model_at(&resolved.document.groups[g].model)];
    let plan = match &gp.points {
        None => gp.plan.clone(),
        Some(points) => points.plan(&gp.plan, 0, model)?,
    };
    let times = resolved.document.mappings[k]
        .data
        .x
        .clone()
        .unwrap_or_default();
    if plan.change_times().is_empty() || times.is_empty() {
        return Ok(None);
    }
    let shifted: Vec<f64> = times.iter().map(|t| t - plan.time_shift).collect();
    let at = at_change(&plan, &shifted);
    let after: Vec<bool> = match &resolved.mappings[k].before_change {
        None => at.iter().map(|&c| c >= 0).collect(),
        Some(before) => at
            .iter()
            .zip(before)
            .map(|(&c, &b)| c >= 0 && b < 0)
            .collect(),
    };
    Ok(after.iter().any(|a| *a).then_some(after))
}

/// The curve of a mapping of a group which outputs the times of its data, sbmlsim's `_curve`.
pub(crate) fn curve_of(
    resolved: &Resolved<'_>,
    k: usize,
    condition: &str,
    part: &Part,
    numbered: bool,
) -> Result<CurveRequest, FitProblemError> {
    let document = resolved.document;
    let mapping = &document.mappings[k];
    let times = resolved.mappings[k]
        .x_plan
        .clone()
        .or_else(|| mapping.data.x.clone())
        .unwrap_or_default();
    let log = is_log(document, k);
    let values: Vec<f64> = part
        .at
        .iter()
        .map(|&i| {
            let y = mapping.data.y[i];
            if log { libm::log(y) } else { y }
        })
        .collect();
    let noise = match noise_column(document, k) {
        Some(_) => None,
        None => {
            let noise = noise_of(document, k)?;
            Some(part.at.iter().map(|&i| noise[i]).collect())
        }
    };
    let after = after_change_of(resolved, mapping.group, k)?
        .map(|after| part.at.iter().map(|&i| after[i]).collect());
    Ok(CurveRequest {
        id: Some(curve_id(&mapping.mapping, part, numbered)),
        condition: condition.to_string(),
        column: column_of(resolved, k, part),
        times: part.at.iter().map(|&i| times[i]).collect(),
        values,
        noise,
        weight: 1.0,
        negated: negated(document, k),
        after_change: after,
        likelihood: likelihood_of(document, k, part),
        reduction: None,
        baseline: baseline(document),
        skip: Vec::new(),
        dimension: None,
    })
}

/// The curve of a mapping of a group which keeps its output, sbmlsim's `_reduced_curve`.
pub(crate) fn reduced_curve(
    resolved: &Resolved<'_>,
    k: usize,
    condition: &str,
    kept: &KeptGroup,
    part: &Part,
    numbered: bool,
) -> Result<CurveRequest, FitProblemError> {
    let document = resolved.document;
    let mapping = &document.mappings[k];
    let curve = kept.curve(k);
    // a noise which is a column of the simulation is read at the time of every measurement
    let noise = match noise_column(document, k) {
        Some(_) => None,
        None => {
            let noise = noise_of(document, k)?;
            Some(part.at.iter().map(|&i| noise[i]).collect())
        }
    };
    // the column of the row of placeholders of the part of an observable model
    let column = match (&mapping.observable_model, &part.column) {
        (Some(_), Some(column)) => column.clone(),
        _ => curve.column.clone(),
    };
    Ok(CurveRequest {
        id: Some(curve_id(&mapping.mapping, part, numbered)),
        condition: condition.to_string(),
        column,
        times: if curve.times.is_empty() {
            Vec::new()
        } else {
            part.at.iter().map(|&i| curve.times[i]).collect()
        },
        values: part.at.iter().map(|&i| mapping.data.y[i]).collect(),
        noise,
        weight: 1.0,
        negated: negated(document, k),
        after_change: None,
        likelihood: likelihood_of(document, k, part),
        reduction: Some(part_reduction(&curve.reduction, &part.at)),
        baseline: baseline(document),
        skip: curve.skip.clone(),
        dimension: None,
    })
}

/// The reduction of the curve of a part of a mapping (a run of measurements of one row of the
/// placeholders of an observable model) with the flags of the state before a jump of its
/// measurements `at` only.
fn part_reduction(reduction: &Reduction, at: &[usize]) -> Reduction {
    let pick = |before: &Option<Vec<bool>>| {
        before
            .as_ref()
            .map(|flags| at.iter().map(|&i| flags[i]).collect::<Vec<bool>>())
    };
    match reduction {
        Reduction::At {
            factor,
            time_shift,
            tolerance,
            changes,
            before,
        } => Reduction::At {
            factor: *factor,
            time_shift: *time_shift,
            tolerance: *tolerance,
            changes: changes.clone(),
            before: pick(before),
        },
        other => other.clone(),
    }
}

/// The curve over a dimension of a mapping whose data is between the points of its scan,
/// sbmlsim's `_dimension_curve`.
pub(crate) fn dimension_curve<'k>(
    resolved: &Resolved<'_>,
    k: usize,
    part: &Part,
    condition_of: &dyn Fn(usize, usize) -> String,
    kept_at: &dyn Fn(usize) -> Option<&'k KeptGroup>,
) -> Result<CurveRequest, FitProblemError> {
    let document = resolved.document;
    let mapping = &document.mappings[k];
    let g = mapping.group;
    let kept: Vec<&KeptCurve> = part
        .over
        .iter()
        .map(|&point| {
            kept_at(point).map(|kept| kept.curve(k)).ok_or_else(|| {
                FitProblemError::unsupported(format!(
                    "the mapping '{}' is a curve over a dimension of a group which outputs \
                         the times of its data",
                    mapping.id
                ))
            })
        })
        .collect::<Result<_, _>>()?;
    let first = kept[0];
    if kept
        .iter()
        .any(|c| c.column != first.column || c.times != first.times)
    {
        return Err(FitProblemError::gaps(
            &document.id,
            vec![crate::Gap::new(
                "observable",
                format!(
                    "the points of the scan of the mapping '{}' reduce other columns or at other \
                     times, which a curve over a dimension reads alike",
                    mapping.mapping
                ),
            )],
        ));
    }
    let as_json = |r: &Reduction| serde_json::to_value(r).ok();
    let same = kept
        .iter()
        .all(|c| as_json(&c.reduction) == as_json(&first.reduction));
    let values = mapping.dimension_values.clone().unwrap_or_default();
    let x = mapping.data.x.clone().unwrap_or_default();
    let noise = noise_of(document, k)?;
    Ok(CurveRequest {
        id: Some(mapping.mapping.clone()),
        condition: String::new(),
        column: first.column.clone(),
        times: if first.times.is_empty() {
            Vec::new()
        } else {
            part.at.iter().map(|&i| first.times[i]).collect()
        },
        values: part.at.iter().map(|&i| mapping.data.y[i]).collect(),
        noise: Some(part.at.iter().map(|&i| noise[i]).collect()),
        weight: 1.0,
        negated: negated(document, k),
        after_change: None,
        likelihood: likelihood_of(document, k, part),
        reduction: same.then(|| first.reduction.clone()),
        baseline: false,
        skip: Vec::new(),
        dimension: Some(DimensionRequest {
            conditions: part.over.iter().map(|&p| condition_of(g, p)).collect(),
            values: part.over.iter().map(|&p| values[p]).collect(),
            x: part.at.iter().map(|&i| x[i]).collect(),
            reductions: if same {
                Vec::new()
            } else {
                kept.iter().map(|c| c.reduction.clone()).collect()
            },
        }),
    })
}

/// The id of a curve: the key of its mapping, with the positions of its measurements for a
/// mapping of several curves.
pub(crate) fn curve_id(key: &str, part: &Part, numbered: bool) -> String {
    if numbered {
        format!("{key}[{}:{}]", part.at[0], part.at[part.at.len() - 1] + 1)
    } else {
        key.to_string()
    }
}
