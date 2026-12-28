//! Drug-free initial states for a bounded set of sibling simulations.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use sbmlsim_abi::{IntegratorSettings, SteadyState};

use crate::{Engine, Plan, SolverCache, Target};

pub(crate) type Parent = Arc<OnceLock<Vec<f64>>>;

/// One experiment's pre-dose states, dropped when its scans are finished.
/// Only plain deterministic ODEs can branch. A separate engine, even of the
/// same model, always prepares its own states. No integrator memory is shared.
#[derive(Default)]
pub struct EquilibrationBatch(Mutex<Parents>);

#[derive(Default)]
struct Parents {
    layouts: Vec<Layout>,
    bytes: usize,
}

struct Layout {
    engine: Arc<()>,
    settings: IntegratorSettings,
    steady: SteadyState,
    start: u64,
    end: u64,
    targets: Vec<Target>,
    rows: HashMap<Vec<u64>, Parent>,
}

impl EquilibrationBatch {
    pub(crate) fn parent(&self, engine: &Engine, plan: &Plan) -> Option<Parent> {
        let steady = plan.req.steady_state.as_ref()?;
        // Events can carry pending executions, trigger history or random streams.
        // Keep the entire integration for those, delays, DAEs and sensitivities.
        if !matches!(engine.cache, SolverCache::Ode(_))
            || !engine.desc.events.is_empty()
            || !engine.desc.draws.is_empty()
            || !plan.sensitivities.is_empty()
            || plan.stochastic.is_some()
            || engine.desc.states.is_empty()
        {
            return None;
        }
        let start = plan.req.start.to_bits();
        let end = plan.req.end.to_bits();
        let mut parents = self.0.lock().ok()?;
        let Parents { layouts, bytes } = &mut *parents;
        let found = layouts.iter_mut().find(|layout| {
            Arc::ptr_eq(&layout.engine, &engine.identity)
                && layout.start == start
                && layout.end == end
                && layout.settings == plan.req.settings
                && &layout.steady == steady
                && layout
                    .targets
                    .iter()
                    .copied()
                    .eq(plan.preinit.iter().map(|p| p.0))
        });
        let layout = match found {
            Some(layout) => layout,
            None => {
                if layouts.len() >= 128 {
                    return None;
                }
                layouts.push(Layout {
                    engine: engine.identity.clone(),
                    start,
                    end,
                    settings: plan.req.settings.clone(),
                    steady: steady.clone(),
                    targets: plan.preinit.iter().map(|p| p.0).collect(),
                    rows: HashMap::new(),
                });
                layouts.last_mut()?
            }
        };
        let row: Vec<_> = plan.preinit.iter().map(|p| p.1.to_bits()).collect();
        if let Some(parent) = layout.rows.get(&row) {
            return Some(parent.clone());
        }
        // Bound storage even if every draw has different inputs.
        let cost = 128 + 8 * (row.len() + engine.desc.states.len());
        if *bytes + cost > 32 * 1024 * 1024 {
            return None;
        }
        *bytes += cost;
        let parent = Parent::default();
        layout.rows.insert(row, parent.clone());
        Some(parent)
    }
}
