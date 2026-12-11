//! The plan every group simulates, sbmlsim's `OptimizationProblem._compile_plans`: the plan of
//! its request `scan/1` with the output a fit needs, and per mapping the output time and the
//! state every measurement reads.
//!
//! A group *outputs the times of its data* when every mapping of it reads a selection or an
//! observable model over the time, or when it is a group of one point whose mappings are
//! timecourses over the time of observables which are formulas without reductions; every
//! other group *keeps the output* of its simulation. The output times of a group of its data
//! are the times of the data and the start, merged within the resolution of the time
//! ([`merge_times`]), a merged time at a change the time of the change (with `data_at_change`
//! `before`), and the steady state after the end for a time `inf`; nothing after the last
//! output time changes the output, so a model without events ends there ([`until`]).

use sbmlsim_scan::{
    CompiledObservable, CompiledObservables, Expanded, ModelInfo, ObservableKind, OutputMode, Plan,
    STEADY_STATE, merge_times, time_tolerance,
};

use crate::FitProblemError;
use crate::document::{DataAtChange, FitProblem, Group, Observation, Source};
use crate::linear::TIME;

/// The plan of a group and what a fit derives from it.
#[derive(Debug, Clone)]
pub(crate) struct GroupPlan {
    /// The plan the group simulates, before the values of the parameters and of a point.
    pub plan: Plan,
    /// The plan of the simulation of the group with its own output, before the output of the
    /// times of its data: the plan of the curves of a report.
    pub own: Plan,
    /// The end of a group which outputs the times of its data, [`until`] after the values.
    pub end: Option<f64>,
    /// The observables of a group of one point which reads observables at the times of its
    /// data, every one a formula of the values at a time.
    pub pointwise: Option<CompiledObservables>,
    /// The points of a group of a scan.
    pub points: Option<Points>,
    /// The observables of a group which keeps its output, compiled on the plan of its first
    /// point, which its curves reduce.
    pub kept: Option<CompiledObservables>,
    /// The times of the changes (in the time of the plan) a group which keeps its explicit
    /// output times outputs besides them for its timecourses, which its values per simulation
    /// are reduced without (the `skip` of their reductions); empty for every other group.
    pub added: Vec<f64>,
}

impl GroupPlan {
    /// The plan of a point of the group without the values of the parameters, sbmlsim's
    /// `point_plan_of`.
    pub fn point_plan(&self, k: usize, model: &ModelInfo) -> Result<Plan, FitProblemError> {
        match &self.points {
            None => Ok(self.plan.clone()),
            Some(points) => points.plan(&self.plan, k, model),
        }
    }
}

/// The points of a group of a scan, by their position in the group.
#[derive(Debug, Clone)]
pub(crate) struct Points {
    /// The scan expanded against the model.
    pub expanded: Expanded,
    /// The flat index of every point of the group, in its order.
    pub flat: Vec<usize>,
}

impl Points {
    /// The values of the dimensions without a time and per time the values of a dimension
    /// with one, of the `k`-th point of the group.
    pub fn values(&self, k: usize) -> sbmlsim_scan::PointValues {
        self.expanded
            .point_values(&self.expanded.position(self.flat[k]))
    }

    /// The plan of the `k`-th point, sbmlsim's `point_plan`: the values of the dimensions
    /// without a time first, then the changes of the dimensions with one.
    pub fn plan(&self, plan: &Plan, k: usize, model: &ModelInfo) -> Result<Plan, FitProblemError> {
        let point = self.values(k);
        let mut plan = plan.with_values(&point.values, None, model)?;
        for (at, values) in &point.timed {
            plan = plan.with_values(values, Some(*at), model)?;
        }
        Ok(plan)
    }
}

/// What a mapping of a group reads of its plan.
#[derive(Debug, Clone, Default)]
pub(crate) struct MappingPlan {
    /// The output time of every measurement in the time of the plan, the merged time of its
    /// own time, for a mapping of a group which outputs the times of its data.
    pub x_plan: Option<Vec<f64>>,
    /// The change whose state before it every measurement takes, `-1` for the others
    /// (`_before_change`), with `data_at_change` `before`.
    pub before_change: Option<Vec<i64>>,
    /// The time every measurement of a timecourse of a group which keeps its output reads,
    /// a time at a change the time of the change (`_x_at_data`).
    pub x_at_data: Option<Vec<f64>>,
}

/// The change after the start every time is at, sbmlsim's `Plan.at_change`: the index of the
/// change in [`Plan::change_times`], `-1` for a time at no change.
pub(crate) fn at_change(plan: &Plan, times: &[f64]) -> Vec<i64> {
    let changes = plan.change_times();
    let tolerance = time_tolerance(plan.start, plan.end);
    times
        .iter()
        .map(|&t| {
            // the first change which is not before the time by more than the tolerance
            let first = changes.partition_point(|&c| c < t - tolerance);
            if first < changes.len() && changes[first] <= t + tolerance {
                first as i64
            } else {
                -1
            }
        })
        .collect()
}

/// The plan which ends at a time, without the changes after it, sbmlsim's `Plan.until`.
pub(crate) fn until(plan: &Plan, time: f64) -> Plan {
    if time == plan.end {
        return plan.clone();
    }
    let mut plan = plan.clone();
    plan.end = time;
    plan.events.retain(|e| e.time <= time);
    plan
}

/// The change whose state before it every measurement of a mapping takes, sbmlsim's
/// `_first_after`: the first points of a curve, those within the resolution of the time of its
/// start, take the state after a change when the mapping has a later time too. The start is the
/// one of the data (`start` of [`Data`](crate::document::Data), since `fitproblem/1.2`), else
/// the smallest time of `x`; a curve with no measurement at its start, e.g. urine collected from
/// the dose whose first row is the end of the first collection, has no first points.
fn first_after(x: &[f64], start: Option<f64>, plan: &Plan, at_change: &[i64]) -> Vec<i64> {
    if x.is_empty() {
        return at_change.to_vec();
    }
    let times: Vec<f64> = x.iter().map(|t| t - plan.time_shift).collect();
    let start = start.map_or_else(
        || times.iter().copied().fold(f64::INFINITY, f64::min),
        |s| s - plan.time_shift,
    );
    let tolerance = time_tolerance(plan.start, plan.end);
    let first: Vec<bool> = times.iter().map(|&t| t <= start + tolerance).collect();
    if first.iter().all(|f| *f) {
        return at_change.to_vec();
    }
    first
        .iter()
        .zip(at_change)
        .map(|(f, c)| if *f { -1 } else { *c })
        .collect()
}

/// Whether a mapping reads the time as its x.
fn over_time(document: &FitProblem, k: usize) -> bool {
    document.mappings[k]
        .x
        .as_ref()
        .is_some_and(|x| x.id == TIME)
}

/// The plan of a group and of its mappings, see the module.
///
/// # Errors
///
/// A scan or a simulation which does not fit the model, a time of the data outside of its
/// simulation, or a group which keeps an output of times between which its changes are.
pub(crate) fn group_plan(
    document: &FitProblem,
    g: usize,
    model: &ModelInfo,
    mappings: &mut [MappingPlan],
) -> Result<GroupPlan, FitProblemError> {
    let group: &Group = &document.groups[g];
    let expanded = sbmlsim_scan::scan_points(&group.scan, model)?;
    let mut plan = expanded.plans[0].clone();
    let own = plan.clone();
    let points = group.points.as_ref().map(|flat| Points {
        expanded: expanded.clone(),
        flat: flat.clone(),
    });
    let first = match &points {
        None => plan.clone(),
        Some(points) => points.plan(&plan, 0, model)?,
    };
    let changes = first.change_times();
    let at_data_selections = group
        .mappings
        .iter()
        .all(|&k| document.mappings[k].source != Source::Observable && over_time(document, k));
    let pointwise = if at_data_selections
        || points.as_ref().is_some_and(|p| p.flat.len() != 1)
        || !group.mappings.iter().all(|&k| {
            over_time(document, k) && document.mappings[k].observation == Observation::Timecourse
        }) {
        None
    } else {
        // the time is an output of every simulation, which `keep` of a group names as well
        let mut scan = group.scan.clone();
        if let Some(keep) = &mut scan.keep {
            keep.retain(|k| k != TIME);
        }
        let observables =
            sbmlsim_scan::compile_observables(&scan, model, std::slice::from_ref(&first))?;
        let formulas = observables.nodes.iter().all(|node| {
            matches!(
                node,
                CompiledObservable::Formula {
                    kind: ObservableKind::Timecourse,
                    reductions: 0,
                    ..
                }
            )
        });
        formulas.then_some(observables)
    };
    let at_data = at_data_selections || pointwise.is_some();
    let kept = if at_data {
        None
    } else {
        let mut scan = group.scan.clone();
        if let Some(keep) = &mut scan.keep {
            keep.retain(|k| k != TIME);
        }
        Some(sbmlsim_scan::compile_observables(
            &scan,
            model,
            std::slice::from_ref(&first),
        )?)
    };
    let before = document.settings.data_at_change == DataAtChange::Before;
    let mut end = None;
    let mut added = Vec::new();
    if !at_data {
        for &k in &group.mappings {
            let mapping = &document.mappings[k];
            if mapping.observation != Observation::Timecourse || !over_time(document, k) {
                continue;
            }
            let times = mapping.data.x.clone().unwrap_or_default();
            let mut x_at_data = times.clone();
            if before {
                let shifted: Vec<f64> = times.iter().map(|t| t - plan.time_shift).collect();
                let at = at_change(&first, &shifted);
                mappings[k].before_change =
                    Some(first_after(&times, mapping.data.start, &plan, &at));
                for (x, &c) in x_at_data.iter_mut().zip(&at) {
                    if c >= 0 {
                        *x = changes[c as usize] + plan.time_shift;
                    }
                }
            }
            mappings[k].x_at_data = Some(x_at_data);
        }
        if plan.output == OutputMode::Times && !plan.times.is_empty() {
            // the times of the changes between the output times are output times of the
            // timecourses as well, whose values per simulation are reduced without them,
            // as a run of the plan has no row there (sbmlsim's `_group_added`)
            let output = plan.times.clone();
            let (lo, hi) = (output[0], output[output.len() - 1]);
            let mut missing: Vec<f64> = changes
                .iter()
                .copied()
                .filter(|&c| c > lo && c < hi && !output.contains(&c))
                .collect();
            missing.sort_by(f64::total_cmp);
            missing.dedup();
            if !missing.is_empty() {
                if points.is_some() {
                    return Err(FitProblemError::unsupported(format!(
                        "the group {g} of a scan keeps the output times of its simulation and \
                         has changes between them, whose times its points may move"
                    )));
                }
                plan.times.extend_from_slice(&missing);
                plan.times.sort_by(f64::total_cmp);
                added = missing;
            }
        }
    } else {
        let mut data_times: Vec<f64> = Vec::new();
        for &k in &group.mappings {
            data_times.extend(document.mappings[k].data.x.iter().flatten());
        }
        let mut shifted: Vec<f64> = data_times.iter().map(|t| t - plan.time_shift).collect();
        shifted.push(plan.start);
        let (mut times, mut index) = merge_times(&shifted, plan.start, plan.end);
        index.truncate(data_times.len());
        if before {
            let at = at_change(&first, &times);
            for (t, &c) in times.iter_mut().zip(&at) {
                if c >= 0 {
                    *t = changes[c as usize];
                }
            }
        }
        let steady = times.last().is_some_and(|t| *t == f64::INFINITY);
        let finite: Vec<f64> = times.iter().copied().filter(|t| t.is_finite()).collect();
        let outside: Vec<f64> = finite
            .iter()
            .copied()
            .filter(|t| *t < plan.start || *t > plan.end)
            .map(|t| t + plan.time_shift)
            .collect();
        if !outside.is_empty() {
            return Err(FitProblemError::document(format!(
                "has data of the group '{}' at the times {outside:?}, which are outside of its \
                 simulation [{}, {}]",
                group.id,
                plan.start + plan.time_shift,
                plan.end + plan.time_shift
            )));
        }
        let x_plan: Vec<f64> = index.iter().map(|&i| times[i]).collect();
        let mut position = 0;
        for &k in &group.mappings {
            let x = document.mappings[k].data.x.clone().unwrap_or_default();
            let own = x_plan[position..position + x.len()].to_vec();
            if before {
                let at = at_change(&first, &own);
                mappings[k].before_change =
                    Some(first_after(&x, document.mappings[k].data.start, &plan, &at));
            }
            mappings[k].x_plan = Some(own);
            position += x.len();
        }
        plan.output = OutputMode::Times;
        plan.times = finite;
        plan.steady_state_output = steady.then_some(STEADY_STATE);
        if let Some(&last) = plan.times.last()
            && !steady
            && !model.has_events()
            && plan.start < last
            && last < plan.end
        {
            end = Some(last);
        }
    }
    Ok(GroupPlan {
        plan,
        own,
        end,
        pointwise,
        points,
        kept,
        added,
    })
}
