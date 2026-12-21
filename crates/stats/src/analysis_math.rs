//! Numerical kernels for sensitivity plots and comparison of adaptive trajectories.

use crate::{StatsError, numpy::numpy_var};

/// Gaussian density estimate with Scott's bandwidth and unbiased sample variance.
pub fn gaussian_kde_1d(sample: &[f64], points: &[f64]) -> Result<Vec<f64>, StatsError> {
    if sample.len() < 2 || !sample.iter().all(|v| v.is_finite()) {
        return Err(StatsError::value(
            "Density needs at least two finite observations",
        ));
    }
    let count = sample.len() as f64;
    let width = numpy_var(sample, 1).sqrt() * count.powf(-0.2);
    if !width.is_finite() || width <= 0.0 {
        return Err(StatsError::value(
            "Density needs a finite, positive sample variance",
        ));
    }
    let scale = 1.0 / (std::f64::consts::TAU.sqrt() * width * count);
    Ok(points
        .iter()
        .map(|point| {
            sample
                .iter()
                .map(|value| {
                    let z = (point - value) / width;
                    (-0.5 * z * z).exp()
                })
                .sum::<f64>()
                * scale
        })
        .collect())
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Leaf order of single linkage on Euclidean distances between rows. Grow a minimum
/// spanning tree from row zero, retaining the first row in a tie. Sorting its edges
/// stably gives the merge order without storing the quadratic distance matrix.
pub fn single_linkage_order(
    values: &[f64],
    rows: usize,
    cols: usize,
) -> Result<Vec<i32>, StatsError> {
    if rows.checked_mul(cols) != Some(values.len()) || rows > i32::MAX as usize {
        return Err(StatsError::value("Invalid clustering matrix dimensions"));
    }
    if rows < 2 {
        return Ok((0..rows as i32).collect());
    }
    let mut used = vec![false; rows];
    let mut distance = vec![f64::INFINITY; rows];
    let mut edges = Vec::with_capacity(rows - 1);
    let mut current = 0;
    let row = |i: usize| &values[i * cols..(i + 1) * cols];
    for _ in 1..rows {
        used[current] = true;
        let mut next = 0;
        let mut best = f64::INFINITY;
        for i in 0..rows {
            if used[i] {
                continue;
            }
            let d = row(current)
                .iter()
                .zip(row(i))
                .map(|(x, y)| {
                    let delta = x - y;
                    delta * delta
                })
                .sum::<f64>()
                .sqrt();
            if !d.is_finite() {
                return Err(StatsError::value("Pairwise distances must be finite"));
            }
            distance[i] = distance[i].min(d);
            if distance[i] < best {
                next = i;
                best = distance[i];
            }
        }
        edges.push((best, current, next));
        current = next;
    }
    edges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut parent: Vec<_> = (0..2 * rows - 1).collect();
    let mut children = Vec::with_capacity(rows - 1);
    for (_, a, b) in edges {
        let l = root(&mut parent, a);
        let r = root(&mut parent, b);
        parent[l] = rows + children.len();
        parent[r] = rows + children.len();
        children.push((l.min(r), l.max(r)));
    }
    // Visit the lower label first, with an explicit stack for a chain of merges.
    let mut stack = vec![2 * rows - 2];
    let mut order = Vec::with_capacity(rows);
    while let Some(node) = stack.pop() {
        if node < rows {
            order.push(node as i32);
        } else {
            let (left, right) = children[node - rows];
            stack.extend([right, left]);
        }
    }
    Ok(order)
}

/// One-sided three-point slope, limited to keep the end interval monotone.
fn endpoint(h: f64, next_h: f64, d: f64, next_d: f64) -> f64 {
    let slope = ((2.0 * h + next_h) * d - h * next_d) / (h + next_h);
    if d == 0.0 || slope.signum() != d.signum() {
        0.0
    } else if (next_d == 0.0 || d.signum() != next_d.signum()) && slope.abs() > 3.0 * d.abs() {
        3.0 * d
    } else {
        slope
    }
}

/// PCHIP uses a weighted harmonic mean where consecutive secants have the same sign.
fn pchip(h: &[f64], d: &[f64]) -> Vec<f64> {
    let last = h.len() - 1;
    let mut slopes = Vec::with_capacity(h.len() + 1);
    slopes.push(endpoint(h[0], h[1], d[0], d[1]));
    for i in 1..h.len() {
        let (a, b) = (d[i - 1], d[i]);
        slopes.push(if a == 0.0 || b == 0.0 || a.signum() != b.signum() {
            0.0
        } else {
            let w1 = 2.0 * h[i] + h[i - 1];
            let w2 = h[i] + 2.0 * h[i - 1];
            1.0 / ((w1 / a + w2 / b) / (w1 + w2))
        });
    }
    slopes.push(endpoint(h[last], h[last - 1], d[last], d[last - 1]));
    slopes
}

/// Solve for first derivatives enforcing continuous curvature and equal third
/// derivatives across the first and last interior knots (not-a-knot boundaries).
fn spline(h: &[f64], d: &[f64]) -> Vec<f64> {
    let n = h.len();
    if n == 2 {
        // The two boundary conditions coincide: fit the unique parabola.
        let middle = (h[1] * d[0] + h[0] * d[1]) / (h[0] + h[1]);
        return vec![2.0 * d[0] - middle, middle, 2.0 * d[1] - middle];
    }
    let boundary = |a: usize, b: usize| {
        let span = h[a] + h[b];
        ((h[a] + 2.0 * span) * h[b] * d[a] + h[a] * h[a] * d[b]) / span
    };
    let mut diagonal = vec![0.0; n + 1];
    let mut upper = vec![0.0; n + 1];
    let mut rhs = vec![0.0; n + 1];
    diagonal[0] = h[1];
    upper[0] = h[0] + h[1];
    rhs[0] = boundary(0, 1);
    for i in 1..n {
        diagonal[i] = 2.0 * (h[i - 1] + h[i]);
        upper[i] = h[i - 1];
        rhs[i] = 3.0 * (h[i] * d[i - 1] + h[i - 1] * d[i]);
    }
    diagonal[n] = h[n - 2];
    rhs[n] = boundary(n - 1, n - 2);
    // Eliminate the subdiagonal. A pivot introduces a second superdiagonal.
    let mut second = vec![0.0; n + 1];
    for i in 0..n {
        let lower = if i + 1 == n {
            h[n - 1] + h[n - 2]
        } else {
            h[i + 1]
        };
        if diagonal[i].abs() >= lower {
            let factor = lower / diagonal[i];
            diagonal[i + 1] -= factor * upper[i];
            rhs[i + 1] -= factor * rhs[i];
        } else {
            let factor = diagonal[i] / lower;
            diagonal[i] = lower;
            std::mem::swap(&mut upper[i], &mut diagonal[i + 1]);
            diagonal[i + 1] -= factor * upper[i];
            second[i] = upper[i + 1];
            upper[i + 1] *= -factor;
            rhs.swap(i, i + 1);
            rhs[i + 1] -= factor * rhs[i];
        }
    }
    rhs[n] /= diagonal[n];
    for i in (0..n).rev() {
        let extra = if i + 1 < n {
            second[i] * rhs[i + 2]
        } else {
            0.0
        };
        rhs[i] = (rhs[i] - upper[i] * rhs[i + 1] - extra) / diagonal[i];
    }
    rhs
}

/// Row-major interpolation bounds and the spread before widening.
pub struct Envelope {
    pub low: Vec<f64>,
    pub high: Vec<f64>,
    pub spread: Vec<f64>,
}

/// Interpolate each continuous segment independently. Repeated times mark a jump.
/// Columns with nonfinite data on a segment only use the linear interpolant there.
pub fn interpolation_envelope(
    times: &[f64],
    values: &[f64],
    cols: usize,
    at: &[f64],
) -> Result<Envelope, StatsError> {
    if times.len().checked_mul(cols) != Some(values.len())
        || times.iter().any(|t| !t.is_finite())
        || times.windows(2).any(|p| p[0] > p[1])
    {
        return Err(StatsError::value(
            "Expected finite ascending times and a row per time",
        ));
    }
    let size = at
        .len()
        .checked_mul(cols)
        .ok_or_else(|| StatsError::value("Too many interpolation points"))?;
    let mut out = Envelope {
        low: vec![0.0; size],
        high: vec![0.0; size],
        spread: vec![0.0; size],
    };
    let mut starts = vec![0];
    starts.extend((1..times.len()).filter(|&i| times[i] == times[i - 1]));
    let mut groups = vec![Vec::new(); starts.len()];
    for (q, &point) in at.iter().enumerate() {
        let end = times.partition_point(|&t| t <= point);
        if end == 0 || end == times.len() {
            return Err(StatsError::value(
                "Interpolation needs a pair of enclosing times",
            ));
        }
        let segment = starts.partition_point(|&i| i < end) - 1;
        groups[segment].push((q, end - 1 - starts[segment], point - times[end - 1]));
    }
    starts.push(times.len());
    for (range, queries) in starts.windows(2).zip(groups) {
        if queries.is_empty() {
            continue;
        }
        let h: Vec<_> = times[range[0]..range[1]]
            .windows(2)
            .map(|p| p[1] - p[0])
            .collect();
        for col in 0..cols {
            let y = |i: usize| values[(range[0] + i) * cols + col];
            let mut curves = None;
            if h.len() >= 2 && (0..=h.len()).all(|i| y(i).is_finite()) {
                let d: Vec<_> = h
                    .iter()
                    .enumerate()
                    .map(|(i, dt)| (y(i + 1) - y(i)) / dt)
                    .collect();
                curves = Some(([pchip(&h, &d), spline(&h, &d)], d));
            }
            for &(q, i, dx) in &queries {
                let linear = y(i) + (dx / h[i]) * (y(i + 1) - y(i));
                let (mut low, mut high) = (linear, linear);
                if let Some((slopes, d)) = &curves {
                    for s in slopes {
                        let t = (s[i] + s[i + 1] - 2.0 * d[i]) / h[i];
                        let quadratic = (d[i] - s[i]) / h[i] - t;
                        let cubic = t / h[i];
                        let value = y(i) + dx * (s[i] + dx * (quadratic + dx * cubic));
                        low = low.min(value);
                        high = high.max(value);
                    }
                }
                let index = q * cols + col;
                let width = high - low;
                out.low[index] = low - width;
                out.high[index] = high + width;
                out.spread[index] = width;
            }
        }
    }
    Ok(out)
}
