//! The zeros of the root functions which are affine functions of the time alone
//! ([`sbmlsim_abi::ModelDescription::time_roots`]) as stop times of the integration.
//!
//! A step of CVODE across the jump of a `piecewise` of the time (an input which switches on at a
//! time) fails its error test until the root finding has bracketed the zero, which it then
//! reports at the end of its bracket: the restart there can still be on the branch before the
//! jump, and the first step after it crosses the jump again within a step below the rounding of
//! the time (Isensee_JCB2018 at an absolute tolerance of 1e-12 ended with `mxstep` at t = 60).
//! The engine locates the zeros of these root functions itself, from two values of them: the
//! last time before the zero at which a root function has its sign of the start (every
//! condition of it has its value before the jump there) and the first time at which it has the
//! other sign (every condition has its other value there, whether it holds at the zero itself,
//! `k <= t`, or not, `k < t`), one or two roundings of the time apart. It integrates to the
//! first as a stop time, takes the state there as the state at the second (as at a stop too
//! close to integrate to) and treats that as a return of CVODE at a zero of the root function,
//! which CVODE sees as the constant 1 ([`Problem::mask`]): every step before the jump is on the
//! branch before it, and the integration starts again on the branch after it. The parameters
//! change only where the integration starts again, so the zeros are located again at every
//! start.

use crate::EngineError;
use crate::model::ModelFns;
use crate::solver::Problem;

/// The bound of the steps of one rounding of the time with which a zero of the linear
/// interpolation is moved to the first time at which its root function has the other sign.
const MAX_NUDGES: usize = 64;

/// The next zeros of the root functions of a run which are affine functions of the time alone.
#[derive(Debug, Default)]
pub(crate) struct TimeRoots {
    /// The indices of the root functions.
    roots: Vec<usize>,
    /// The index of the first root function of a discontinuity.
    first_discontinuity: usize,
    /// The next zero of every root function of `roots`, the first time of the other sign,
    /// infinity without one.
    zeros: Vec<f64>,
    /// The time the integration stops at for every zero, the last time of the sign of the start
    /// before it.
    stops: Vec<f64>,
    /// The values of all root functions at the start, at the horizon and at a probe.
    start: Vec<f64>,
    end: Vec<f64>,
    probe: Vec<f64>,
}

impl TimeRoots {
    /// The root functions of `problem` which are affine functions of the time alone.
    pub fn new(problem: &Problem<'_>) -> TimeRoots {
        let roots: Vec<usize> = problem.time_roots.iter().map(|&r| r as usize).collect();
        TimeRoots {
            zeros: vec![f64::INFINITY; roots.len()],
            stops: vec![f64::INFINITY; roots.len()],
            first_discontinuity: problem.n_roots - problem.n_discontinuity_roots,
            start: vec![0.0; problem.n_roots],
            end: vec![0.0; problem.n_roots],
            probe: vec![0.0; problem.n_roots],
            roots,
        }
    }

    /// Whether the run has no such root function.
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    /// Locates the zero of every root function after `t` and up to `horizon` with the state `y`
    /// (which they do not read) and the parameters `p`: the first time at which it has the sign
    /// other than at `t`, and the last time before it at which it has the sign at `t`, the stop.
    /// A root function which is 0 at `t` has no zero after it.
    pub fn locate(
        &mut self,
        model: &dyn ModelFns,
        t: f64,
        y: &[f64],
        p: &[f64],
        horizon: f64,
    ) -> Result<(), EngineError> {
        self.zeros.fill(f64::INFINITY);
        self.stops.fill(f64::INFINITY);
        if self.roots.is_empty() || horizon <= t || !horizon.is_finite() {
            return Ok(());
        }
        model.roots(t, y, p, &mut self.start);
        model.check_error()?;
        model.roots(horizon, y, p, &mut self.end);
        model.check_error()?;
        for (k, &root) in self.roots.iter().enumerate() {
            let (a, b) = (self.start[root], self.end[root]);
            if a == 0.0 || !a.is_finite() || !b.is_finite() || b == 0.0 || b.signum() == a.signum()
            {
                continue;
            }
            let interpolated = t + (horizon - t) * (a / (a - b));
            let mut zero = if interpolated.is_finite() {
                interpolated.clamp(t.next_up(), horizon)
            } else {
                horizon
            };
            // the first time at which it has the other sign
            let sign = |time: f64, g: &mut Vec<f64>| -> Result<f64, EngineError> {
                model.roots(time, y, p, g);
                model.check_error()?;
                Ok(if g[root] == 0.0 {
                    0.0
                } else {
                    g[root].signum()
                })
            };
            let crossed = |time: f64, g: &mut Vec<f64>| -> Result<bool, EngineError> {
                Ok(sign(time, g)? == -a.signum())
            };
            let mut nudges = 0;
            while !crossed(zero, &mut self.probe)? && zero < horizon && nudges < MAX_NUDGES {
                zero = zero.next_up();
                nudges += 1;
            }
            nudges = 0;
            while zero.next_down() > t
                && nudges < MAX_NUDGES
                && crossed(zero.next_down(), &mut self.probe)?
            {
                zero = zero.next_down();
                nudges += 1;
            }
            // the last time before it of the sign at `t`, past a time at which it is 0
            let mut stop = zero.next_down();
            nudges = 0;
            while stop > t && nudges < MAX_NUDGES && sign(stop, &mut self.probe)? == 0.0 {
                stop = stop.next_down();
                nudges += 1;
            }
            self.zeros[k] = zero;
            self.stops[k] = stop.max(t);
        }
        Ok(())
    }

    /// The stop of the next zero after `t` and before `limit` (the next change or pending
    /// execution, or the end, which come first), `t` itself for one whose stop is behind it.
    pub fn next(&self, t: f64, limit: f64) -> Option<f64> {
        self.zeros
            .iter()
            .zip(&self.stops)
            .filter(|(zero, _)| **zero > t && **zero < limit)
            .map(|(_, stop)| stop.max(t))
            .min_by(f64::total_cmp)
    }

    /// The zeros after `t` and before `limit` whose stop the integration reached at `stop`: the
    /// first of their root functions, the time of the zero (the last of them), and whether one
    /// of them is a root function of a discontinuity.
    pub fn at(&self, t: f64, stop: f64, limit: f64) -> Option<Zero> {
        let mut zero: Option<Zero> = None;
        for ((&root, &time), _) in self
            .roots
            .iter()
            .zip(&self.zeros)
            .zip(&self.stops)
            .filter(|((_, zero), s)| **s <= stop && **zero > t && **zero < limit)
        {
            let discontinuity = root >= self.first_discontinuity;
            zero = Some(match zero {
                None => Zero {
                    root,
                    time,
                    discontinuity,
                },
                Some(z) => Zero {
                    root: z.root,
                    time: z.time.max(time),
                    discontinuity: z.discontinuity || discontinuity,
                },
            });
        }
        zero
    }
}

/// The zeros at a stop ([`TimeRoots::at`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Zero {
    /// The first of their root functions.
    pub root: usize,
    /// The time of the zero, the first time of the other sign of every one of them.
    pub time: f64,
    /// Whether one of them is a root function of a discontinuity.
    pub discontinuity: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model of no state whose root functions are `t - c` and `c - 2t`.
    struct Lines {
        c: f64,
    }

    impl ModelFns for Lines {
        fn rhs(&self, _t: f64, _y: &[f64], _p: &[f64], _out: &mut [f64]) {}
        fn jac(&self, _t: f64, _y: &[f64], _p: &[f64], _out: &mut [f64]) {}
        fn roots(&self, t: f64, _y: &[f64], _p: &[f64], g: &mut [f64]) {
            g[0] = t - self.c;
            g[1] = self.c - 2.0 * t;
        }
        fn defaults(&self, _p: &mut [f64], _y: &mut [f64]) {}
        fn init(&self, _t: f64, _p: &mut [f64], _y: &mut [f64], _fixed: &[u8]) {}
        fn trigger(&self, _i: u32, _t: f64, _y: &[f64], _p: &[f64]) -> bool {
            false
        }
        fn priority(&self, _i: u32, _t: f64, _y: &[f64], _p: &[f64]) -> f64 {
            0.0
        }
        fn delay(&self, _i: u32, _t: f64, _y: &[f64], _p: &[f64]) -> f64 {
            0.0
        }
        fn event_values(&self, _i: u32, _t: f64, _y: &[f64], _p: &[f64], _out: &mut [f64]) {}
        fn event_apply(&self, _i: u32, _t: f64, _v: &[f64], _y: &mut [f64], _p: &mut [f64]) {}
        fn selections(&self, _t: f64, _y: &[f64], _p: &[f64], _mask: &[u8], _out: &mut [f64]) {}
        fn assign(&self, _t: f64, _y: &mut [f64], _p: &mut [f64]) {}
        fn sizes(&self) -> sbmlsim_abi::ModelSizes {
            unreachable!("the sizes of a test model")
        }
    }

    fn roots(n_discontinuity_roots: usize) -> TimeRoots {
        let roots = vec![0, 1];
        TimeRoots {
            zeros: vec![f64::INFINITY; 2],
            stops: vec![f64::INFINITY; 2],
            first_discontinuity: 2 - n_discontinuity_roots,
            start: vec![0.0; 2],
            end: vec![0.0; 2],
            probe: vec![0.0; 2],
            roots,
        }
    }

    #[test]
    fn the_zeros_are_the_first_times_of_the_other_sign() {
        for c in [60.0, 0.1, 1.0 / 3.0, 1e-9, 59.999_999_999_999_99] {
            let model = Lines { c };
            let mut stops = roots(1);
            stops.locate(&model, 0.0, &[], &[], 65.0).unwrap();
            // `c - 2t`, 0 at `c / 2`: the stop is the time before it
            let first = stops.next(0.0, 65.0).unwrap();
            assert_eq!(first, (c / 2.0).next_down(), "{c}");
            let zero = stops.at(0.0, first, 65.0).unwrap();
            assert_eq!(zero.root, 1);
            assert!(zero.discontinuity);
            assert_eq!(zero.time, (c / 2.0).next_up());
            assert!(c - 2.0 * zero.time < 0.0 && c - 2.0 * first > 0.0);
            // `t - c`
            let second = stops.next(zero.time, 65.0).unwrap();
            assert_eq!(second, c.next_down(), "{c}");
            let after = stops.at(0.0, first, 65.0).unwrap().time;
            let zero = stops.at(after, second, 65.0).unwrap();
            assert_eq!(
                (zero.root, zero.time, zero.discontinuity),
                (0, c.next_up(), false)
            );
            assert_eq!(stops.next(zero.time, 65.0), None);
            // a change or an execution before a zero holds it back
            assert_eq!(stops.next(0.0, c / 2.0), None);
            assert_eq!(stops.at(0.0, first, c / 2.0), None);
        }
    }

    #[test]
    fn a_zero_at_the_start_or_past_the_horizon_is_none() {
        let model = Lines { c: 60.0 };
        let mut stops = roots(0);
        stops.locate(&model, 60.0, &[], &[], 100.0).unwrap();
        assert_eq!(stops.next(60.0, 100.0), None);
        stops.locate(&model, 0.0, &[], &[], 20.0).unwrap();
        assert_eq!(stops.next(0.0, 100.0), None);
        stops.locate(&model, 0.0, &[], &[], 0.0).unwrap();
        assert_eq!(stops.next(0.0, 100.0), None);
    }
}
