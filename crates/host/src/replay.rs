//! Optional feed-forward rate-rule integration for repeated simulations.
//!
//! The reference and its trajectory live for one prepared condition or
//! one batch. Only varying, downstream parameters can use the trajectory.
//! The ordinary solver handles any unsupported feature or numerical failure.
mod graph;
mod solve;
#[cfg(test)]
mod tests;

use crate::NativeInstance;
use graph::Graph;
use sbmlsim_abi::{Output, SimulationRequest, SimulationResult};
use solve::Knot;

pub(crate) struct Trajectory {
    graph: Graph,
    reference: SimulationResult,
    knots: Vec<Knot>,
    rtol: f64,
}

impl Trajectory {
    pub(crate) fn prepare(
        instance: &mut NativeInstance,
        r: &SimulationRequest,
        varying: &[String],
    ) -> Option<Self> {
        if !r.settings.replay_rate_rules
            || !r.settings.method.is_deterministic()
            || r.steady_state.is_some()
            || r.steady_state_after.is_some()
            || !r.sensitivities.is_empty()
            || r.local_errors
            || r.before_events
            || r.root_guard.is_some()
            || r.selections.first()?.as_str() != "time"
            || r.start >= r.end
        {
            return None;
        }
        let m = instance.equations.as_ref()?;
        let graph = Graph::compile(m, r, varying, &r.selections)?;
        let base = varying
            .iter()
            .map(|id| {
                let default = m.entity(m.symbol(id)?).default;
                Some(
                    r.preinit
                        .iter()
                        .find(|p| &p.0 == id)
                        .map_or(default, |p| p.1),
                )
            })
            .collect::<Option<Vec<_>>>()?;
        let adaptive = matches!(r.output, Output::IntegratorSteps);
        let mut input = r.clone();
        input.output = Output::IntegratorSteps;
        if !adaptive {
            input.selections = vec!["time".into()];
        }
        let mut inputs = vec![];
        for (_, id) in &graph.drivers {
            let k = input
                .selections
                .iter()
                .position(|v| v == id)
                .unwrap_or_else(|| {
                    input.selections.push(id.clone());
                    input.selections.len() - 1
                });
            inputs.push(k);
        }
        let mut full = instance.simulate(&input).ok()?;
        let knots = Knot::from_rows(&full, &inputs)?;
        let reference = if adaptive {
            let width = full.columns.len();
            let kept = r.selections.len();
            if kept < width {
                for i in 0..full.n_rows {
                    full.values
                        .copy_within(i * width..i * width + kept, i * kept);
                }
                full.columns.truncate(kept);
                full.values.truncate(kept * full.n_rows);
            }
            full
        } else {
            // The requested grid determines which side(s) of a change are
            // reported and the ordering of duplicate observations.
            drop(full);
            instance.simulate(r).ok()?
        };
        if reference.columns != r.selections {
            return None;
        }
        let rtol = r.settings.relative_tolerance;
        let result = Self {
            graph,
            reference,
            knots,
            rtol,
        };
        // Check the split against a coupled solve before accepting it.
        let replay = result.evaluate(&base)?;
        let tol = result
            .graph
            .states
            .iter()
            .map(|s| s.2)
            .fold(f64::INFINITY, f64::min);
        for (&a, &b) in replay.values.iter().zip(&result.reference.values) {
            if a.to_bits() != b.to_bits()
                && (!a.is_finite() || !b.is_finite() || (a - b).abs() > tol + rtol * b.abs())
            {
                return None;
            }
        }
        Some(result)
    }

    pub(crate) fn evaluate(&self, point: &[f64]) -> Option<SimulationResult> {
        self.integrate::<1>(&[point])?.pop()
    }
}

impl NativeInstance {
    /// Evaluate a homogeneous batch using one upstream trajectory. None
    /// leaves the batch to the caller's independent full integrations.
    pub fn rate_rule_batch(
        &mut self,
        requests: &[SimulationRequest],
    ) -> Option<Vec<SimulationResult>> {
        let first = requests.first()?;
        if !first.settings.replay_rate_rules
            || requests.len() < 2
            || !matches!(first.output, Output::IntegratorSteps)
        {
            return None;
        }
        let mut variable = vec![false; first.preinit.len()];
        for request in &requests[1..] {
            if request.preinit.len() != variable.len() {
                return None;
            }
            let mut fixed = request.clone();
            for ((a, b), changed) in fixed
                .preinit
                .iter_mut()
                .zip(&first.preinit)
                .zip(&mut variable)
            {
                if a.0 != b.0 || !a.1.is_finite() {
                    return None;
                }
                *changed |= a.1.to_bits() != b.1.to_bits();
                a.1 = b.1;
            }
            if &fixed != first {
                return None;
            }
        }
        let ids = first
            .preinit
            .iter()
            .zip(&variable)
            .filter(|(_, v)| **v)
            .map(|(p, _)| p.0.clone())
            .collect::<Vec<_>>();
        let plan = Trajectory::prepare(self, first, &ids)?;
        let mut results = Vec::with_capacity(requests.len());
        // Lanes are fields of the downstream subsystem, so no dose tables
        // or model-sized vectors are copied into the integration loop.
        for chunk in requests.chunks(4) {
            let rows = chunk
                .iter()
                .map(|r| {
                    r.preinit
                        .iter()
                        .zip(&variable)
                        .filter(|(_, v)| **v)
                        .map(|(p, _)| p.1)
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            let points = rows.iter().map(Vec::as_slice).collect::<Vec<_>>();
            if points.len() == 1 {
                results.push(plan.evaluate(points[0])?);
            } else {
                results.extend(plan.integrate::<4>(&points)?);
            }
        }
        Some(results)
    }
}
