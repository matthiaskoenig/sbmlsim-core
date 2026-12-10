//! The forward sensitivities of a run carried across the stops where its state or its rate
//! jumps: the executions of its events and the zeros of the root functions of the
//! discontinuities of its math.
//!
//! A sensitivity is a direction of the run (see [`crate::segments::Sensitivities`]): the run
//! whose target is moved by the step `ε` of the sensitivity has the state `y + ε s` and the
//! parameters `p + δ` at a time `t`. Where the run stops at a time `τ` which the target moves
//! (the zero of a root function, `g(τ, y(τ), p) = 0`), the moved run stops at `τ + ε τ'`, with
//!
//! ```text
//! τ' = -(∂g/∂y s + ∂g/∂p δ) / (∂g/∂t + ∂g/∂y f⁻),
//! ```
//!
//! the derivative of the time of the zero along the direction, where `f⁻` is the rate of the
//! state before `τ`. At that time the moved state is `y⁻ + ε (s⁻ + τ' f⁻)`, the moved run
//! executes the same events there as the run itself (the assignments `h` of the events,
//! evaluated at the moved time, state and parameters), and from there on it continues with the
//! rate `f⁺` after the stop. Its state at `τ` is then the one after the events less
//! `ε τ' f⁺`, so the sensitivity after the stop is
//!
//! ```text
//! s⁺ = (h(τ + ε τ', y⁻ + ε (s⁻ + τ' f⁻), p + δ) - h(τ, y⁻, p)) / ε - τ' f⁺,
//! ```
//!
//! the jump of the sensitivities of an event of the theory of the hybrid systems
//! (`s⁺ = h_y s⁻ + h_p + (h_y f⁻ + h_t - f⁺) τ'`), in the form of a difference along the
//! direction, as the engine carries the changes of a request across ([`crate::segments`]) and
//! as it takes the initial values of the sensitivities. A zero of a root function of a
//! discontinuity executes nothing, `h` is the identity there and the jump is
//! `s⁺ = s⁻ + τ' (f⁻ - f⁺)`; a stop whose time no target moves (a change, an output time, the
//! start, the end) has `τ' = 0` and the jump is the one of the assignments alone.
//!
//! An event with a delay executes at the time of its trigger plus its delay, so the moved run
//! executes it `ε (τ' + d')` later than the run, where `d'` is the derivative of the delay
//! along the direction at the trigger; the values of an event which uses the values of the
//! time of its trigger are the ones of the moved run at that time. Both are kept with the
//! pending execution ([`Moved`]): where it executes, the moved run is carried along the rate
//! of the run from the time its stop is at to the one of the execution.
//!
//! The moved runs execute the events the run executes, in its order, as the sensitivities are
//! the derivatives of the run with the same sequence of events: a target which changes the
//! events which execute (a trigger which touches its threshold, a tie of priorities) has no
//! derivative there.
//!
//! The rates on either side of a stop are the ones of the model a little before and a little
//! after it ([`WINDOW_RTOL`]), where the conditions of its `piecewise` are the ones of either
//! side and not the ones exactly at the zero, which CVODE locates on one side or the other.

use crate::EngineError;
use crate::model::ModelFns;

/// The window around a stop, relative to the magnitude of the times of the simulation, at
/// whose ends the rates on either side of the stop are evaluated, and over which the time
/// derivative of a root function is taken: the square root of the rounding, far above the
/// accuracy with which CVODE locates a zero (100 roundings of the time) and far below the
/// times over which a rate changes.
pub const WINDOW_RTOL: f64 = 1.4901161193847656e-8;

/// What a pending execution of an event moves along every sensitivity.
#[derive(Debug, Clone)]
pub(crate) struct Moved {
    /// The derivative of the time of the execution along every sensitivity, `τ' + d'`.
    pub shift: Vec<f64>,
    /// The values of the assignments of the moved runs at the trigger, `k * n_assignments`
    /// row major, for an event which uses the values of the time of its trigger.
    pub values: Option<Vec<f64>>,
}

impl Moved {
    /// The number of values it holds.
    pub fn len(&self) -> usize {
        self.shift.len() + self.values.as_ref().map_or(0, Vec::len)
    }
}

/// The moved runs of the sensitivities while a stop executes its events.
#[derive(Debug, Clone)]
pub(crate) struct Carry {
    /// The number of sensitivities, of states and of values of `p`.
    k: usize,
    n: usize,
    n_p: usize,
    /// The step of every sensitivity.
    steps: Vec<f64>,
    /// The states (`k * n`) and the parameters (`k * n_p`) of the moved runs.
    y: Vec<f64>,
    p: Vec<f64>,
    /// The derivative of the time of every moved run along its sensitivity, the shift the
    /// moved states are at.
    shift: Vec<f64>,
    /// Whether an event executed since [`Carry::open`].
    executed: bool,
    /// Scratch: the rate of the run, and the values of the assignments of a moved run.
    rate: Vec<f64>,
    values: Vec<f64>,
}

impl Carry {
    /// The moved runs of `k` sensitivities of steps `steps` of a model of `n` states and `n_p`
    /// values of `p`.
    pub fn new(steps: Vec<f64>, n: usize, n_p: usize) -> Carry {
        let k = steps.len();
        Carry {
            k,
            n,
            n_p,
            steps,
            y: vec![0.0; k * n],
            p: Vec::new(),
            shift: vec![0.0; k],
            executed: false,
            rate: vec![0.0; n],
            values: Vec::new(),
        }
    }

    /// Whether an event executed in the window, since [`Carry::open`].
    pub fn executed(&self) -> bool {
        self.executed
    }

    /// Whether the time of a moved run is another one than the time of the run.
    pub fn shifted(&self) -> bool {
        self.shift.iter().any(|shift| *shift != 0.0)
    }

    /// The time of the moved run `a` at the time `t` of the run.
    fn time(&self, a: usize, t: f64) -> f64 {
        t + self.steps[a] * self.shift[a]
    }

    /// The moved state and parameters of the run `a`.
    fn moved(&mut self, a: usize) -> (&mut [f64], &mut [f64]) {
        let width = self.p.len() / self.k.max(1);
        (
            &mut self.y[a * self.n..(a + 1) * self.n],
            &mut self.p[a * width..(a + 1) * width],
        )
    }

    /// Opens a stop at the state `y` and the parameters `p` of the run, with the sensitivities
    /// `states` (`k * n`) and `deltas` (`k * n_p`): every moved run is at the time `t + ε
    /// shift`, its state carried there along the rate `rate` of the run before the stop.
    pub fn open(
        &mut self,
        y: &[f64],
        p: &[f64],
        states: &[f64],
        deltas: &[f64],
        shift: &[f64],
        rate: &[f64],
    ) {
        let (k, n, n_p) = (self.k, self.n, self.n_p);
        self.p.clear();
        for a in 0..k {
            let step = self.steps[a];
            for state in 0..n {
                self.y[a * n + state] =
                    y[state] + step * (states[a * n + state] + shift[a] * rate[state]);
            }
            let first = self.p.len();
            self.p.extend_from_slice(p);
            for (slot, delta) in self.p[first..first + n_p]
                .iter_mut()
                .zip(&deltas[a * n_p..(a + 1) * n_p])
            {
                *slot += delta;
            }
        }
        self.shift.copy_from_slice(shift);
        self.executed = false;
    }

    /// The trigger of the event `i` at `t` in the run (state `y`, parameters `p`, the delay
    /// `delay` of an event with one): what its pending execution moves along every
    /// sensitivity.
    #[allow(clippy::too_many_arguments)]
    pub fn trigger(
        &mut self,
        model: &dyn ModelFns,
        i: u32,
        t: f64,
        delay: Option<f64>,
        n_values: Option<usize>,
    ) -> Result<Moved, EngineError> {
        let mut shift = self.shift.clone();
        let mut values = n_values.map(|count| vec![0.0; self.k * count]);
        for a in 0..self.k {
            let time = self.time(a, t);
            let step = self.steps[a];
            let (y, p) = self.moved(a);
            model.assign(time, y, p);
            if let Some(delay) = delay {
                let moved = model.delay(i, time, y, p);
                shift[a] += (moved - delay) / step;
            }
            if let (Some(values), Some(count)) = (values.as_mut(), n_values) {
                model.event_values(i, time, y, p, &mut values[a * count..(a + 1) * count]);
            }
            model.check_error()?;
        }
        Ok(Moved { shift, values })
    }

    /// Executes the event `i` with `n_values` assignments at `t` in every moved run, before the
    /// run (state `y`, parameters `p`) executes it: a moved run whose execution is at another
    /// time than the one it is at is carried there along the rate of the run.
    #[allow(clippy::too_many_arguments)]
    pub fn execute(
        &mut self,
        model: &dyn ModelFns,
        i: u32,
        t: f64,
        y: &[f64],
        p: &[f64],
        n_values: usize,
        moved: Option<&Moved>,
    ) -> Result<(), EngineError> {
        if let Some(moved) = moved
            && moved.shift != self.shift
        {
            model.rhs(t, y, p, &mut self.rate);
            model.check_error()?;
            let n = self.n;
            for a in 0..self.k {
                let by = self.steps[a] * (moved.shift[a] - self.shift[a]);
                for state in 0..n {
                    self.y[a * n + state] += by * self.rate[state];
                }
            }
            self.shift.copy_from_slice(&moved.shift);
        }
        self.values.resize(n_values, 0.0);
        for a in 0..self.k {
            let time = self.time(a, t);
            let mut values = std::mem::take(&mut self.values);
            let (y, p) = self.moved(a);
            model.assign(time, y, p);
            match moved.and_then(|moved| moved.values.as_ref()) {
                Some(at_trigger) => {
                    values.copy_from_slice(&at_trigger[a * n_values..(a + 1) * n_values]);
                }
                None => model.event_values(i, time, y, p, &mut values),
            }
            model.event_apply(i, time, &values, y, p);
            self.values = values;
            model.check_error()?;
        }
        self.executed = true;
        Ok(())
    }

    /// Closes the stop at `t` at the state `y` and the parameters `p` of the run after it, from
    /// which it continues with the rate `rate`: the sensitivities after the stop into `states`
    /// and `deltas`, and the shift the moved runs ended at into `shift`.
    ///
    /// The values the assignment rules derive are the ones of the moved runs at `t`, as the
    /// ones of the run are, so `deltas` differences them at the same time.
    #[allow(clippy::too_many_arguments)]
    pub fn close(
        &mut self,
        model: &dyn ModelFns,
        t: f64,
        y: &[f64],
        p: &[f64],
        rate: &[f64],
        states: &mut [f64],
        deltas: &mut [f64],
        shift: &mut [f64],
    ) -> Result<(), EngineError> {
        let (k, n, n_p) = (self.k, self.n, self.n_p);
        let width = self.p.len() / k.max(1);
        for a in 0..k {
            let (moved_y, moved_p) = self.moved(a);
            model.assign(t, moved_y, moved_p);
        }
        model.check_error()?;
        for a in 0..k {
            let step = self.steps[a];
            for state in 0..n {
                states[a * n + state] =
                    (self.y[a * n + state] - y[state]) / step - self.shift[a] * rate[state];
            }
            for slot in 0..n_p {
                deltas[a * n_p + slot] = self.p[a * width + slot] - p[slot];
            }
        }
        shift.copy_from_slice(&self.shift);
        Ok(())
    }
}

/// The rate of the run right after a stop at `t` (state `y`, parameters `p`): the right hand
/// side at the end of the window after it, with the state carried there along the rate at the
/// stop, into `rate`.
pub(crate) fn rate_after(
    model: &dyn ModelFns,
    t: f64,
    y: &[f64],
    p: &[f64],
    window: f64,
    rate: &mut [f64],
    scratch: &mut Vec<f64>,
) -> Result<(), EngineError> {
    model.rhs(t, y, p, rate);
    model.check_error()?;
    scratch.clear();
    scratch.extend(y.iter().zip(rate.iter()).map(|(y, r)| y + window * r));
    model.rhs(t + window, scratch, p, rate);
    model.check_error()
}

/// The rate of the run right before a zero at `t` (state `y`, parameters `p`), whose rate
/// within the step which reached the zero is `rate`: the right hand side at the start of the
/// window before it, with the state carried there along that rate, into `rate`.
pub(crate) fn rate_before(
    model: &dyn ModelFns,
    t: f64,
    y: &[f64],
    p: &[f64],
    window: f64,
    rate: &mut [f64],
    scratch: &mut Vec<f64>,
) -> Result<(), EngineError> {
    scratch.clear();
    scratch.extend(y.iter().zip(rate.iter()).map(|(y, r)| y - window * r));
    model.rhs(t - window, scratch, p, rate);
    model.check_error()
}

/// The derivative `τ'` of the time of the zero of the root function `root` at `t` along every
/// sensitivity (see the module documentation), into `shift`: the run has the state `y` and the
/// parameters `p` there and the rate `rate` before it, the sensitivities are `states` and
/// `deltas` with the steps `steps`. A root function whose time derivative is 0 there (a zero
/// it touches) moves no time.
#[allow(clippy::too_many_arguments)]
pub(crate) fn root_shift(
    model: &dyn ModelFns,
    n_roots: usize,
    root: usize,
    t: f64,
    y: &[f64],
    p: &[f64],
    rate: &[f64],
    window: f64,
    states: &[f64],
    deltas: &[f64],
    steps: &[f64],
    shift: &mut [f64],
) -> Result<(), EngineError> {
    let (n, n_p, k) = (y.len(), deltas.len() / steps.len().max(1), steps.len());
    let mut g = vec![0.0; n_roots];
    let mut moved_y = y.to_vec();
    let mut moved_p = p.to_vec();
    model.assign(t, &mut moved_y, &mut moved_p);
    model.roots(t, &moved_y, &moved_p, &mut g);
    model.check_error()?;
    let at = g[root];
    // the time derivative along the run, over the window before the zero
    for (state, value) in moved_y.iter_mut().enumerate() {
        *value = y[state] - window * rate[state];
    }
    moved_p.copy_from_slice(p);
    model.assign(t - window, &mut moved_y, &mut moved_p);
    model.roots(t - window, &moved_y, &moved_p, &mut g);
    model.check_error()?;
    let rise = (at - g[root]) / window;
    for a in 0..k {
        let step = steps[a];
        for (state, value) in moved_y.iter_mut().enumerate() {
            *value = y[state] + step * states[a * n + state];
        }
        moved_p.copy_from_slice(p);
        for (slot, delta) in moved_p[..n_p]
            .iter_mut()
            .zip(&deltas[a * n_p..(a + 1) * n_p])
        {
            *slot += delta;
        }
        model.assign(t, &mut moved_y, &mut moved_p);
        model.roots(t, &moved_y, &moved_p, &mut g);
        model.check_error()?;
        let along = (g[root] - at) / step;
        shift[a] = if rise != 0.0 && rise.is_finite() {
            -along / rise
        } else {
            0.0
        };
    }
    Ok(())
}
