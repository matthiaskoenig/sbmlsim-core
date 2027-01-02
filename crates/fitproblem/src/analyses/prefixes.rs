//! Share the deterministic lead-in of repeat-dose arms of a predictive check.
//!
//! The fit engine already gathers each curve in its original row order. Pointing short
//! curves at the long condition preserves their row offsets and their change-side flags.
//! Do this only for whole-subject checks, where failure in *any* arm drops the subject.
//! Callers that need the surviving arms of a failed subject keep separate integrations.

use sbmlsim_abi::{Output, SimulationRequest};
use sbmlsim_fit::{ConditionRequest, FitRequest};

use crate::ModelInput;

/// An extra output at a dose boundary cannot change a solver step. Avoid introducing
/// other output times into either integration, even with identical solver tolerances.
fn dose_grid(request: &SimulationRequest, until: f64) -> bool {
    let Output::Times(times) = &request.output else {
        return false;
    };
    times.last().is_some_and(|&last| last == request.end)
        && times.iter().take_while(|&&t| t < until).all(|&time| {
            time == request.start
                || request
                    .changes
                    .binary_search_by(|c| c.time.total_cmp(&time))
                    .is_ok()
        })
}

fn prefix(short: &ConditionRequest, long: &ConditionRequest) -> bool {
    let a = &short.request;
    let b = &long.request;
    // The short arm must stop at exactly the next dose of the long one. The solver
    // then sees the same stop time on its last segment. The first row at that dose
    // is the final, pre-dose state of the short arm.
    a.end < b.end
        && b.changes
            .get(a.changes.len())
            .is_some_and(|c| c.time == a.end)
        && a.changes.last().is_some_and(|c| c.time < a.end)
        && short.model == long.model
        && short.pinned == long.pinned
        && short.derived == long.derived
        && a.start == b.start
        && a.settings == b.settings
        && a.preinit == b.preinit
        && a.steady_state == b.steady_state
        && a.seed == b.seed
        && b.changes.starts_with(&a.changes)
        && dose_grid(a, a.end)
        && dose_grid(b, a.end)
}

fn candidate(condition: &ConditionRequest, models: &[ModelInput]) -> bool {
    let r = &condition.request;
    r.changes.len() >= 2
        && r.settings.method.is_deterministic()
        && !r.before_events
        && r.steady_state_after.is_none()
        && r.root_guard.is_none()
        && r.sensitivities.is_empty()
        && !r.local_errors
        && condition.derive.is_none()
        && matches!(r.output, Output::Times(_))
        && models.iter().any(|m| {
            condition
                .model
                .as_ref()
                .map_or(models.len() == 1, |id| *id == m.id)
                && m.description.events.is_empty()
                && m.description.draws.is_empty()
                && m.description.n_delays == 0
        })
}

pub(super) fn share(request: &mut FitRequest, models: &[ModelInput]) {
    if request.conditions.len() < 2
        || request
            .curves
            .iter()
            .any(|c| c.dimension.is_some() || c.reduction.is_some())
    {
        return;
    }
    let conditions = &mut request.conditions;
    let mut arms: Vec<usize> = (0..conditions.len())
        .filter(|&i| candidate(&conditions[i], models))
        .collect();
    arms.sort_unstable_by_key(|&i| conditions[i].request.changes.len());
    let mut shared = vec![false; conditions.len()];
    for &long in arms.iter().rev() {
        if shared[long] {
            continue;
        }
        let count = conditions[long].request.changes.len();
        for &short in
            &arms[..arms.partition_point(|&i| conditions[i].request.changes.len() < count)]
        {
            if shared[short] || !prefix(&conditions[short], &conditions[long]) {
                continue;
            }
            let [arm, parent] = conditions
                .get_disjoint_mut([short, long])
                .expect("arms of different lengths");
            let (Output::Times(extra), Output::Times(times)) =
                (&mut arm.request.output, &mut parent.request.output)
            else {
                continue;
            };
            for curve in &mut request.curves {
                if curve.condition == arm.id {
                    // Prediction curves have no likelihood. Carry only the column they
                    // read, not the condition-specific noise columns of the original fit.
                    let columns = &mut parent.request.selections;
                    if !columns.is_empty() && !columns.contains(&curve.column) {
                        columns.push(curve.column.clone());
                    }
                    curve.condition.clone_from(&parent.id);
                    // An explicit after flag on a time without a change used to
                    // read its only row. It must not read the extra dose now.
                    if let Some(after) = &mut curve.after_change {
                        for (&t, flag) in curve.times.iter().zip(after) {
                            if t == arm.request.end {
                                *flag = false;
                            }
                        }
                    }
                }
            }
            times.append(extra);
            times.sort_unstable_by(f64::total_cmp);
            times.dedup();
            shared[short] = true;
        }
    }
    for (i, &remove) in shared.iter().enumerate().rev() {
        if remove {
            conditions.remove(i);
        }
    }
}
