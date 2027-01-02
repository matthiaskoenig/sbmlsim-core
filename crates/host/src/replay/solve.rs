//! Integrate the downstream equations on a shared, immutable trajectory.
//! The lanes of a field are adjacent. No symbol resolution inside the solver.
use super::graph::Graph;
use sbmlsim_abi::SimulationResult;

pub(super) const MAX_STATES: usize = 8;
pub(super) const MAX_INPUTS: usize = 4;
type State<const N: usize> = [[f64; N]; MAX_STATES];
type Signal = [f64; MAX_INPUTS];

pub(super) struct Knot {
    pub time: f64,
    pub signal: Signal,
    pub slope: Signal,
}

impl Knot {
    pub fn from_rows(rows: &SimulationResult, inputs: &[usize]) -> Option<Vec<Self>> {
        let mut knots = Vec::with_capacity(rows.n_rows);
        for row in rows.values.chunks_exact(rows.columns.len()) {
            let mut signal = [0.; MAX_INPUTS];
            for (dst, &k) in signal.iter_mut().zip(inputs) {
                *dst = row[k];
            }
            if !row[0].is_finite() || signal.iter().any(|v| !v.is_finite()) {
                return None;
            }
            knots.push(Self {
                time: row[0],
                signal,
                slope: [0.; MAX_INPUTS],
            });
        }
        // Weighted harmonic means preserve the range on each monotone
        // interval. Duplicate times bracket a discontinuity, never bridge it.
        for i in 0..knots.len() {
            let a = &knots[i.saturating_sub(1)];
            let b = &knots[i];
            let c = &knots[(i + 1).min(knots.len() - 1)];
            let l = b.time - a.time;
            let r = c.time - b.time;
            if l < 0. || r < 0. {
                return None;
            }
            knots[i].slope = std::array::from_fn(|k| {
                let p = (b.signal[k] - a.signal[k]) / l;
                let q = (c.signal[k] - b.signal[k]) / r;
                if l == 0. && r == 0. {
                    0.
                } else if l == 0. {
                    q
                } else if r == 0. {
                    p
                } else if p * q <= 0. {
                    0.
                } else {
                    3. * (l + r) / ((l + 2. * r) / p + (r + 2. * l) / q)
                }
            });
        }
        Some(knots)
    }

    fn at(&self, next: &Self, t: f64) -> Signal {
        if t == self.time {
            return self.signal;
        }
        if t == next.time {
            return next.signal;
        }
        let h = next.time - self.time;
        let x = (t - self.time) / h;
        std::array::from_fn(|k| {
            let a = self.signal[k];
            let b = next.signal[k];
            let p = self.slope[k] * h;
            let q = next.slope[k] * h;
            a + x * (p + x * (3. * (b - a) - 2. * p - q + x * (p + q - 2. * (b - a))))
        })
    }
}

struct Solver<'a, const N: usize> {
    g: &'a Graph,
    slots: Vec<[f64; N]>,
    rtol: f64,
    budget: usize,
}

impl<const N: usize> Solver<'_, N> {
    #[inline]
    fn set(&mut self, y: &State<N>, signal: &Signal) {
        for (&(k, _, _), values) in self.g.states.iter().zip(y) {
            self.slots[k] = *values;
        }
        for ((k, _), &v) in self.g.drivers.iter().zip(signal) {
            self.slots[*k] = [v; N];
        }
    }

    #[inline]
    fn rates(&mut self, y: &State<N>, signal: &Signal) -> State<N> {
        self.set(y, signal);
        self.g.rhs.run(&mut self.slots);
        let mut dy = [[0.; N]; MAX_STATES];
        for (row, &(_, k, _)) in dy.iter_mut().zip(&self.g.states) {
            *row = self.slots[k];
        }
        dy
    }

    fn step(
        &mut self,
        y: &State<N>,
        a: &Knot,
        b: &Knot,
        left: f64,
        right: f64,
        depth: u8,
    ) -> Option<State<N>> {
        self.budget = self.budget.checked_sub(1)?;
        let h = right - left;
        let mid = left + h * 0.5;
        let s = a.at(b, left);
        let m = a.at(b, mid);
        let e = a.at(b, right);
        // Embedded Bogacki-Shampine 3(2). The error test covers every
        // field of every lane. A difficult interval is bisected locally.
        let mut tmp = *y;
        let k1 = self.rates(y, &s);
        let n = self.g.states.len();
        for j in 0..n {
            for i in 0..N {
                tmp[j][i] = y[j][i] + 0.5 * h * k1[j][i];
            }
        }
        let k2 = self.rates(&tmp, &m);
        for j in 0..n {
            for i in 0..N {
                tmp[j][i] = y[j][i] + 0.75 * h * k2[j][i];
            }
        }
        let k3 = self.rates(&tmp, &a.at(b, left + 0.75 * h));
        for j in 0..n {
            for i in 0..N {
                tmp[j][i] = y[j][i] + h * (2. * k1[j][i] + 3. * k2[j][i] + 4. * k3[j][i]) / 9.;
            }
        }
        let k4 = self.rates(&tmp, &e);
        for i in 0..N {
            for (j, &(_, _, tol)) in self.g.states.iter().enumerate() {
                let error =
                    h * (-5. * k1[j][i] + 6. * k2[j][i] + 8. * k3[j][i] - 9. * k4[j][i]) / 72.;
                let scale = tol + self.rtol * tmp[j][i].abs().max(y[j][i].abs());
                if !tmp[j][i].is_finite() || !error.is_finite() || error.abs() > 0.01 * scale {
                    if depth >= 18 || mid <= left || mid >= right {
                        return None;
                    }
                    if N > 1 {
                        // Only the lane that failed the local error test takes
                        // smaller steps. Neighbouring factors keep their own grid.
                        let mut lane = Solver {
                            g: self.g,
                            slots: self.slots.iter().map(|field| [field[i]]).collect(),
                            rtol: self.rtol,
                            budget: self.budget,
                        };
                        let first = lane.step(&y.map(|v| [v[i]]), a, b, left, mid, depth + 1)?;
                        let refined = lane.step(&first, a, b, mid, right, depth + 1)?;
                        self.budget = lane.budget;
                        for j in 0..n {
                            tmp[j][i] = refined[j][0];
                        }
                        break;
                    }
                    let first = self.step(y, a, b, left, mid, depth + 1)?;
                    return self.step(&first, a, b, mid, right, depth + 1);
                }
            }
        }
        Some(tmp)
    }
}

impl super::Trajectory {
    pub(super) fn integrate<const N: usize>(
        &self,
        points: &[&[f64]],
    ) -> Option<Vec<SimulationResult>> {
        let g = &self.graph;
        let mut solver = Solver {
            g,
            slots: g.slots.iter().map(|&v| [v; N]).collect(),
            rtol: self.rtol,
            budget: self.knots.len().saturating_mul(8).max(100_000),
        };
        for i in 0..N {
            let v = points[i.min(points.len() - 1)];
            if v.len() != g.inputs.len() || v.iter().any(|x| !x.is_finite()) {
                return None;
            }
            for (&slot, &x) in g.inputs.iter().zip(v) {
                solver.slots[slot][i] = x;
            }
        }
        g.init.run(&mut solver.slots);
        let mut y = [[0.; N]; MAX_STATES];
        for (row, &(k, _, _)) in y.iter_mut().zip(&g.states) {
            *row = solver.slots[k];
        }
        let mut tables = vec![self.reference.clone(); points.len()];
        let width = self.reference.columns.len();
        let mut at = 0;
        let mut t = self.knots.first()?.time;
        for row in 0..self.reference.n_rows {
            let end = self.reference.values[row * width];
            if end < t {
                return None;
            }
            // Consume exactly one side of each repeated event time.
            while t < end {
                let a = self.knots.get(at)?;
                let b = self.knots.get(at + 1)?;
                let next = b.time.min(end);
                if next > t {
                    y = solver.step(&y, a, b, t, next, 0)?;
                }
                t = next;
                if t == b.time {
                    at += 1;
                }
            }
            if row > 0
                && self.reference.values[(row - 1) * width] == end
                && self.knots.get(at + 1).is_some_and(|k| k.time == end)
            {
                at += 1;
            }
            let knot = &self.knots[at];
            let signal = if t == knot.time {
                knot.signal
            } else {
                knot.at(self.knots.get(at + 1)?, t)
            };
            solver.set(&y, &signal);
            g.read.run(&mut solver.slots);
            for &(col, slot) in &g.columns {
                for (table, &value) in tables.iter_mut().zip(&solver.slots[slot]) {
                    if !value.is_finite() {
                        return None;
                    }
                    table.values[row * width + col] = value;
                }
            }
        }
        Some(tables)
    }
}
