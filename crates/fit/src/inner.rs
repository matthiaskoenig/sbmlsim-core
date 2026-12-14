//! The inner problem of a hierarchical fit: offsets, scaling factors and standard deviations
//! of the noise of measurements, solved in closed form at every evaluation.
//!
//! A measurement of relative data is a simulated value `y` seen through an offset `b` and a
//! scaling factor `s` of the measurement method, `h = s * y + b + c` with a constant `c` the
//! scaling does not multiply, and its noise is normal of a standard deviation `sigma` which may
//! be a parameter as well. For a fixed `y` the negative log-likelihood is a weighted least
//! squares problem in `s` and `b` and, given them, a function of `sigma` alone, so the three
//! have optima in closed form (Loos et al. 2018, Schmiester et al. 2020, the analytical inner
//! solver of pyPESTO):
//!
//! - an offset alone is the weighted mean of `m - y - c`, a scaling alone the weighted
//!   regression of `m - c` on `y` through zero, and an offset with its scaling the weighted
//!   linear regression of `m - c` on `y`, each in the weights `1 / sigma^2`;
//! - a standard deviation is the root of the mean of the squared deviations of its
//!   measurements, `sigma^2 = sum (m - h)^2 / n`, given the offsets and scalings.
//!
//! An inner parameter is kept in its bounds: a solution outside of them is the optimum on
//! the boundary of the box, which is the bound for one parameter and, for an offset with its
//! scaling, the best of the solutions on the edges of the box. A standard deviation is kept
//! in its bounds as well, which is the optimum of its unimodal likelihood in them; pyPESTO
//! takes `[0, inf)` for every standard deviation instead.
//!
//! The fit of the outer parameters then sees the problem with the inner ones at their optimum,
//! the profile of the likelihood over the inner parameters. Its residuals are the two rows
//! per measurement of the full fit (the deviation over the standard deviation and the row of
//! the scale of the noise, see [`crate::Likelihood`]), with the inner parameters at their
//! optimum, so that half the sum of their squares is the negative log-likelihood at the
//! optimum, plus the constant of the rows of the scale. Their jacobian is the total
//! derivative of these rows, the derivatives of the inner optimum in the outer parameters
//! included (the variable projection of Golub and Pereyra): its product with the residuals
//! is the gradient of the profile, which by the envelope theorem is the partial gradient of
//! the full likelihood at the inner optimum, and its square is the Gauss-Newton matrix of the
//! profile. Every optimizer of the crate takes them as the residuals of any other fit.
//!
//! The inner problem reads the simulated values and the standard deviations of a column off
//! rows of curves of least squares of their columns themselves ([`InnerMeasurement::data`]
//! and [`InnerMeasurement::scale`]), and writes the two rows of the likelihood over them,
//! so the residuals and their jacobian keep their layout and every path of the crate (the
//! batch, the sensitivities, the finite differences and the evaluations a host tells)
//! profiles the same rows.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::problem::{FAILED_RESIDUAL, FitError, NoiseKind, measurement_rows};

/// What an inner parameter of a hierarchical fit is to its measurements.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InnerKind {
    /// An offset `b` of `h = s * y + b + c`.
    Offset,
    /// A scaling factor `s` of `h = s * y + b + c`.
    Scaling,
    /// The standard deviation of a normal noise.
    Sigma,
}

impl InnerKind {
    /// The name of the kind, the `parameterType` of pyPESTO.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            InnerKind::Offset => "offset",
            InnerKind::Scaling => "scaling",
            InnerKind::Sigma => "sigma",
        }
    }

    /// The kind of a name, in any case.
    #[must_use]
    pub fn from_name(name: &str) -> Option<InnerKind> {
        match name.trim().to_ascii_lowercase().as_str() {
            "offset" => Some(InnerKind::Offset),
            "scaling" => Some(InnerKind::Scaling),
            "sigma" => Some(InnerKind::Sigma),
            _ => None,
        }
    }

    /// The value of a parameter of the kind which says nothing: what an inner parameter
    /// takes where its data does not determine it, as pyPESTO's `DUMMY_INNER_VALUE`.
    fn neutral(self) -> f64 {
        match self {
            InnerKind::Offset => 0.0,
            InnerKind::Scaling | InnerKind::Sigma => 1.0,
        }
    }
}

/// An inner parameter of a hierarchical fit.
#[derive(Clone, Debug, PartialEq)]
pub struct InnerParameter {
    /// Its id, which a refusal names.
    pub id: String,
    /// What it is to its measurements.
    pub kind: InnerKind,
    /// Its lower bound, on the linear scale.
    pub lower: f64,
    /// Its upper bound, on the linear scale.
    pub upper: f64,
}

/// The standard deviation of the normal noise of a measurement of the inner problem.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InnerNoise {
    /// A number.
    Number(f64),
    /// A column of the simulation, which the row of [`InnerMeasurement::scale`] reads.
    Column,
    /// An inner parameter of the kind [`InnerKind::Sigma`], its index in
    /// [`Inner::parameters`].
    Parameter(usize),
}

/// A measurement of the inner problem: `h = s * y + b + c` of a normal noise.
#[derive(Clone, Debug, PartialEq)]
pub struct InnerMeasurement {
    /// The row which carries the simulated value `y`, a curve of the definition and the index
    /// of the point in it, where the residual of the data of the measurement goes.
    pub data: (usize, usize),
    /// The row which carries the standard deviation of a column ([`InnerNoise::Column`]),
    /// a curve and a point as well, where the residual of the scale of its noise goes; any
    /// row of its own for a noise which is no column, whose value is not read.
    pub scale: (usize, usize),
    /// The measured value `m`.
    pub value: f64,
    /// The constant `c`, which the scaling does not multiply.
    pub constant: f64,
    /// The offset, its index in [`Inner::parameters`]; `b = 0` without one.
    pub offset: Option<usize>,
    /// The scaling factor, its index in [`Inner::parameters`]; `s = 1` without one.
    pub scaling: Option<usize>,
    /// The standard deviation of its noise.
    pub noise: InnerNoise,
}

/// The inner problem of a hierarchical fit, which [`crate::Problem::with_inner`] profiles out
/// of the residuals of a fit.
///
/// The rows of [`InnerMeasurement::data`] and [`InnerMeasurement::scale`] are rows of curves
/// of least squares of the column itself: no likelihood, no reduction, no baseline, no
/// dimension, a weight of one, values of zero and a noise of one, so their residuals are the
/// simulated values and their rows of the jacobian the derivatives of them.
///
/// The parameters of the measurements of an offset or a scaling are weighed by their noise,
/// so an offset and a scaling which share a measurement share all of them, and the
/// measurements of an offset or a scaling with a standard deviation of the inner problem
/// share it, as pyPESTO asks of them: the closed form of the offset and the scaling is then
/// the one of the optimum of all three.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inner {
    /// The inner parameters.
    pub parameters: Vec<InnerParameter>,
    /// The measurements of the inner parameters.
    pub measurements: Vec<InnerMeasurement>,
}

/// The measurements of an offset and its scaling, of an offset alone or of a scaling alone.
#[derive(Clone, Debug)]
struct Pair {
    offset: Option<usize>,
    scaling: Option<usize>,
    members: Vec<usize>,
}

/// The measurements of a standard deviation of the inner problem.
#[derive(Clone, Debug)]
struct SigmaGroup {
    parameter: usize,
    members: Vec<usize>,
}

/// A measurement of the inner problem with its rows resolved in the residuals of the fit.
#[derive(Clone, Debug)]
struct Row {
    data: usize,
    scale: usize,
    condition: usize,
    value: f64,
    constant: f64,
    offset: Option<usize>,
    scaling: Option<usize>,
    noise: InnerNoise,
}

/// The inner problem resolved against the rows of the residuals of a fit.
#[derive(Debug)]
pub(crate) struct Profiled {
    parameters: Vec<InnerParameter>,
    rows: Vec<Row>,
    pairs: Vec<Pair>,
    sigmas: Vec<SigmaGroup>,
}

/// The inner parameters at their optimum for the simulated values of one evaluation, and
/// what the rows and their derivatives are made of (the latter read by the jacobian of the
/// sensitivities, which a page does not compute).
#[cfg_attr(not(feature = "native"), allow(dead_code))]
pub(crate) struct Solution {
    /// The value of every inner parameter.
    pub(crate) values: Vec<f64>,
    /// The simulated value `y` of every measurement.
    y: Vec<f64>,
    /// The prediction `h = s * y + b + c` of every measurement.
    h: Vec<f64>,
    /// The standard deviation of every measurement.
    sigma: Vec<f64>,
    /// The weight of every measurement in the solution of its pair, `1 / sigma^2` of a noise
    /// of a number or a column and 1 of a noise of the inner problem, which is the same for
    /// every measurement of the pair.
    weights: Vec<f64>,
    /// Whether the scaling and the offset of every pair are inside their bounds, where the
    /// optimum moves with the simulated values: a parameter at its bound or of a value which
    /// the data does not determine has no derivative.
    free: Vec<(bool, bool)>,
    /// Whether the standard deviation of every group is inside its bounds.
    sigma_free: Vec<bool>,
}

/// The weight of a standard deviation in a weighted least squares, `1 / sigma^2`; zero for a
/// standard deviation which is none or infinite, whose measurement says nothing.
fn weight(sigma: f64) -> f64 {
    if sigma > 0.0 {
        1.0 / (sigma * sigma)
    } else {
        0.0
    }
}

/// A value in its bounds, and whether it was inside them.
fn clip(value: f64, parameter: &InnerParameter) -> (f64, bool) {
    if value < parameter.lower {
        (parameter.lower, false)
    } else if value > parameter.upper {
        (parameter.upper, false)
    } else {
        (value, true)
    }
}

/// The weighted sums of a pair: `sum w`, `sum w y`, `sum w y^2`, `sum w z` and `sum w y z` of
/// `z = m - c`.
#[derive(Clone, Copy, Debug, Default)]
struct Sums {
    w: f64,
    wy: f64,
    wyy: f64,
    wz: f64,
    wyz: f64,
}

impl Inner {
    /// Checks the inner problem by itself: the indices of its parameters, their kinds and
    /// bounds, and the pairings of offsets, scalings and standard deviations.
    ///
    /// # Errors
    ///
    /// An index of no parameter or of one of another kind, bounds which are no interval, a
    /// parameter of no measurement, two of its measurements which share a row, an offset and
    /// a scaling which share some of their measurements and not all, and an offset or a
    /// scaling whose measurements do not share one standard deviation of the inner problem
    /// where one of them has one.
    pub fn check(&self) -> Result<(), FitError> {
        let fault = |message: String| FitError::Inner(message);
        let n = self.parameters.len();
        for parameter in &self.parameters {
            if parameter.lower.is_nan()
                || parameter.upper.is_nan()
                || parameter.lower > parameter.upper
            {
                return Err(fault(format!(
                    "has the {} '{}' between the bounds {} and {}",
                    parameter.kind.name(),
                    parameter.id,
                    parameter.lower,
                    parameter.upper
                )));
            }
        }
        let of_kind = |at: usize, kind: InnerKind, k: usize| -> Result<(), FitError> {
            match self.parameters.get(at) {
                Some(parameter) if parameter.kind == kind => Ok(()),
                Some(parameter) => Err(fault(format!(
                    "has the measurement {k} of the {} '{}' as its {}",
                    parameter.kind.name(),
                    parameter.id,
                    kind.name()
                ))),
                None => Err(fault(format!(
                    "has the measurement {k} of the parameter {at} of its {n} parameters"
                ))),
            }
        };
        let mut used = vec![false; n];
        let mut rows = std::collections::HashSet::new();
        for (k, measurement) in self.measurements.iter().enumerate() {
            if let Some(at) = measurement.offset {
                of_kind(at, InnerKind::Offset, k)?;
                used[at] = true;
            }
            if let Some(at) = measurement.scaling {
                of_kind(at, InnerKind::Scaling, k)?;
                used[at] = true;
            }
            if let InnerNoise::Parameter(at) = measurement.noise {
                of_kind(at, InnerKind::Sigma, k)?;
                used[at] = true;
            }
            if let InnerNoise::Number(sigma) = measurement.noise
                && sigma.is_nan()
            {
                return Err(fault(format!(
                    "has the measurement {k} of the standard deviation NaN"
                )));
            }
            if !measurement.value.is_finite() || !measurement.constant.is_finite() {
                return Err(fault(format!(
                    "has the measurement {k} of the value {} and the constant {}, which are \
                     not finite",
                    measurement.value, measurement.constant
                )));
            }
            if measurement.data == measurement.scale
                || !rows.insert(measurement.data)
                || !rows.insert(measurement.scale)
            {
                return Err(fault(format!(
                    "has the measurement {k} on a row of another measurement"
                )));
            }
        }
        if let Some(at) = used.iter().position(|used| !used) {
            return Err(fault(format!(
                "has the {} '{}', which no measurement has",
                self.parameters[at].kind.name(),
                self.parameters[at].id
            )));
        }
        // an offset and a scaling which share a measurement share every measurement
        let id = |at: usize| self.parameters[at].id.as_str();
        let mut partner: Vec<Option<Option<usize>>> = vec![None; n];
        for measurement in &self.measurements {
            for (one, other) in [
                (measurement.offset, measurement.scaling),
                (measurement.scaling, measurement.offset),
            ] {
                let Some(one) = one else { continue };
                match partner[one] {
                    None => partner[one] = Some(other),
                    Some(known) if known == other => {}
                    Some(known) => {
                        let name = |at: Option<usize>| {
                            at.map_or_else(|| "none".to_string(), |at| format!("'{}'", id(at)))
                        };
                        return Err(fault(format!(
                            "has the {} '{}' with {} in one measurement and with {} in another: \
                             an offset and a scaling which share a measurement share every \
                             measurement, so that the offset and the scaling are one linear \
                             regression",
                            self.parameters[one].kind.name(),
                            id(one),
                            name(known),
                            name(other)
                        )));
                    }
                }
            }
        }
        // the measurements of an offset or a scaling share their standard deviation of the
        // inner problem, if one of them has one
        let mut sigma_of: Vec<Option<Option<usize>>> = vec![None; n];
        for measurement in &self.measurements {
            let sigma = match measurement.noise {
                InnerNoise::Parameter(at) => Some(at),
                _ => None,
            };
            for one in [measurement.offset, measurement.scaling]
                .into_iter()
                .flatten()
            {
                match sigma_of[one] {
                    None => sigma_of[one] = Some(sigma),
                    Some(known) if known == sigma => {}
                    Some(known) => {
                        let name = |at: Option<usize>| {
                            at.map_or_else(
                                || "a standard deviation which is no inner parameter".to_string(),
                                |at| format!("the sigma '{}'", id(at)),
                            )
                        };
                        return Err(fault(format!(
                            "has the {} '{}' with {} in one measurement and with {} in another: \
                             the measurements of an offset or a scaling share their standard \
                             deviation where it is an inner parameter, whose optimum depends \
                             on the offset and the scaling",
                            self.parameters[one].kind.name(),
                            id(one),
                            name(known),
                            name(sigma)
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    /// The inner problem resolved against the rows of the residuals of a fit: the row of a
    /// curve and a point of [`InnerMeasurement::data`], and its condition.
    pub(crate) fn resolve(
        self,
        row: impl Fn((usize, usize)) -> Result<(usize, usize), FitError>,
    ) -> Result<Profiled, FitError> {
        self.check()?;
        let mut rows = Vec::with_capacity(self.measurements.len());
        for measurement in &self.measurements {
            let (data, condition) = row(measurement.data)?;
            let (scale, _) = row(measurement.scale)?;
            rows.push(Row {
                data,
                scale,
                condition,
                value: measurement.value,
                constant: measurement.constant,
                offset: measurement.offset,
                scaling: measurement.scaling,
                noise: measurement.noise,
            });
        }
        let mut pairs: Vec<Pair> = Vec::new();
        let mut sigmas: Vec<SigmaGroup> = Vec::new();
        for (k, row) in rows.iter().enumerate() {
            if row.offset.is_some() || row.scaling.is_some() {
                match pairs
                    .iter_mut()
                    .find(|pair| pair.offset == row.offset && pair.scaling == row.scaling)
                {
                    Some(pair) => pair.members.push(k),
                    None => pairs.push(Pair {
                        offset: row.offset,
                        scaling: row.scaling,
                        members: vec![k],
                    }),
                }
            }
            if let InnerNoise::Parameter(at) = row.noise {
                match sigmas.iter_mut().find(|group| group.parameter == at) {
                    Some(group) => group.members.push(k),
                    None => sigmas.push(SigmaGroup {
                        parameter: at,
                        members: vec![k],
                    }),
                }
            }
        }
        Ok(Profiled {
            parameters: self.parameters,
            rows,
            pairs,
            sigmas,
        })
    }
}

impl Profiled {
    /// The rows of the scales of the noise of the inner measurements in the residuals of the
    /// fit, which carry the constants of the likelihood.
    pub(crate) fn scale_rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.rows.iter().map(|row| row.scale)
    }

    /// The ids of the inner parameters, in their order.
    pub(crate) fn ids(&self) -> Vec<String> {
        self.parameters.iter().map(|p| p.id.clone()).collect()
    }

    /// Whether a condition of an inner measurement failed to integrate, `None` in the outputs
    /// of an evaluation.
    pub(crate) fn failed(&self, outputs: &[Option<Vec<f64>>]) -> bool {
        self.rows
            .iter()
            .any(|row| outputs.get(row.condition).is_none_or(Option::is_none))
    }

    /// The inner parameters at their optimum for the rows of an evaluation before the inner
    /// problem.
    pub(crate) fn solve(&self, raw: &[f64]) -> Solution {
        let n = self.rows.len();
        let y: Vec<f64> = self.rows.iter().map(|row| raw[row.data]).collect();
        let mut values: Vec<f64> = self.parameters.iter().map(|p| p.kind.neutral()).collect();
        let mut sigma: Vec<f64> = self
            .rows
            .iter()
            .map(|row| match row.noise {
                InnerNoise::Number(sigma) => sigma,
                InnerNoise::Column => raw[row.scale],
                InnerNoise::Parameter(_) => 1.0,
            })
            .collect();
        let weights: Vec<f64> = self
            .rows
            .iter()
            .zip(&sigma)
            .map(|(row, sigma)| match row.noise {
                InnerNoise::Parameter(_) => 1.0,
                _ => weight(*sigma),
            })
            .collect();
        let mut free = Vec::with_capacity(self.pairs.len());
        for pair in &self.pairs {
            let mut sums = Sums::default();
            for &k in &pair.members {
                let (w, y) = (weights[k], y[k]);
                let z = self.rows[k].value - self.rows[k].constant;
                sums.w += w;
                sums.wy += w * y;
                sums.wyy += w * y * y;
                sums.wz += w * z;
                sums.wyz += w * y * z;
            }
            let (s, b, flags) = self.solve_pair(pair, &sums, &y, &weights);
            if let Some(at) = pair.scaling {
                values[at] = s;
            }
            if let Some(at) = pair.offset {
                values[at] = b;
            }
            free.push(flags);
        }
        let mut h = vec![0.0; n];
        for (k, row) in self.rows.iter().enumerate() {
            let s = row.scaling.map_or(1.0, |at| values[at]);
            let b = row.offset.map_or(0.0, |at| values[at]);
            h[k] = s * y[k] + b + row.constant;
        }
        let mut sigma_free = Vec::with_capacity(self.sigmas.len());
        for group in &self.sigmas {
            let squares: f64 = group
                .members
                .iter()
                .map(|&k| {
                    let deviation = self.rows[k].value - h[k];
                    deviation * deviation
                })
                .sum();
            let optimum = (squares / group.members.len() as f64).sqrt();
            let (value, inside) = clip(optimum, &self.parameters[group.parameter]);
            values[group.parameter] = value;
            sigma_free.push(inside && value > 0.0);
        }
        for (k, row) in self.rows.iter().enumerate() {
            if let InnerNoise::Parameter(at) = row.noise {
                sigma[k] = values[at];
            }
        }
        Solution {
            values,
            y,
            h,
            sigma,
            weights,
            free,
            sigma_free,
        }
    }

    /// The scaling and the offset of a pair at their optimum in their bounds, and whether each
    /// of them is free there; the scaling of a pair without one is 1 and its offset 0.
    #[allow(clippy::similar_names)]
    fn solve_pair(
        &self,
        pair: &Pair,
        sums: &Sums,
        y: &[f64],
        weights: &[f64],
    ) -> (f64, f64, (bool, bool)) {
        let scaling = pair.scaling.map(|at| &self.parameters[at]);
        let offset = pair.offset.map(|at| &self.parameters[at]);
        // the optimal scaling at an offset, and the optimal offset at a scaling, each in its
        // bounds, and whether it is free there
        let scaling_at = |b: f64, parameter: &InnerParameter| -> (f64, bool) {
            let optimum = (sums.wyz - b * sums.wy) / sums.wyy;
            if sums.wyy > 0.0 && optimum.is_finite() {
                clip(optimum, parameter)
            } else {
                (clip(InnerKind::Scaling.neutral(), parameter).0, false)
            }
        };
        let offset_at = |s: f64, parameter: &InnerParameter| -> (f64, bool) {
            let optimum = (sums.wz - s * sums.wy) / sums.w;
            if sums.w > 0.0 && optimum.is_finite() {
                clip(optimum, parameter)
            } else {
                (clip(InnerKind::Offset.neutral(), parameter).0, false)
            }
        };
        match (scaling, offset) {
            (Some(scaling), None) => {
                let (s, free) = scaling_at(0.0, scaling);
                (s, 0.0, (free, false))
            }
            (None, Some(offset)) => {
                let (b, free) = offset_at(1.0, offset);
                (1.0, b, (false, free))
            }
            (Some(scaling), Some(offset)) => {
                let det = sums.wyy * sums.w - sums.wy * sums.wy;
                let s = (sums.w * sums.wyz - sums.wy * sums.wz) / det;
                let b = (sums.wyy * sums.wz - sums.wy * sums.wyz) / det;
                // a simulation of a constant value over the measurements of the pair cannot
                // tell its offset from its scaling: the offset takes its neutral value, as
                // pyPESTO does, and the scaling its optimum there
                let singular = det.is_nan()
                    || det <= 1e-12 * sums.wyy * sums.w
                    || !s.is_finite()
                    || !b.is_finite();
                if singular {
                    let (b, _) = clip(InnerKind::Offset.neutral(), offset);
                    let (s, free) = scaling_at(b, scaling);
                    return (s, b, (free, false));
                }
                let inside = |value: f64, parameter: &InnerParameter| {
                    value >= parameter.lower && value <= parameter.upper
                };
                if inside(s, scaling) && inside(b, offset) {
                    return (s, b, (true, true));
                }
                // the optimum of a convex quadratic in a box, whose unconstrained optimum is
                // outside of it, is on an edge of the box: a parameter at a bound and the
                // other at its optimum there
                let cost = |s: f64, b: f64| -> f64 {
                    pair.members
                        .iter()
                        .map(|&k| {
                            let z = self.rows[k].value - self.rows[k].constant;
                            let d = z - s * y[k] - b;
                            weights[k] * d * d
                        })
                        .sum()
                };
                let mut best: Option<(f64, f64, f64, (bool, bool))> = None;
                let mut consider = |s: f64, b: f64, flags: (bool, bool)| {
                    let at = cost(s, b);
                    if best.is_none_or(|(_, _, known, _)| at < known) {
                        best = Some((s, b, at, flags));
                    }
                };
                for bound in [scaling.lower, scaling.upper] {
                    if bound.is_finite() {
                        let (b, free) = offset_at(bound, offset);
                        consider(bound, b, (false, free));
                    }
                }
                for bound in [offset.lower, offset.upper] {
                    if bound.is_finite() {
                        let (s, free) = scaling_at(bound, scaling);
                        consider(s, bound, (free, false));
                    }
                }
                let (s, b, _, flags) = best.expect("a bound outside of which the optimum is");
                (s, b, flags)
            }
            (None, None) => (1.0, 0.0, (false, false)),
        }
    }

    /// The values of the inner parameters at their optimum for the rows of an evaluation
    /// before the inner problem.
    pub(crate) fn values(&self, raw: &[f64]) -> Vec<f64> {
        self.solve(raw).values
    }

    /// Writes the two rows of the likelihood of every inner measurement over the rows of an
    /// evaluation before the inner problem, of the inner parameters at their optimum there
    /// (the [`Profiled::solve`] of those rows); [`FAILED_RESIDUAL`] for every one of them
    /// without one, where a condition of an inner measurement failed.
    pub(crate) fn profile(&self, residuals: &mut [f64], solution: Option<&Solution>) {
        let Some(solution) = solution else {
            for row in &self.rows {
                residuals[row.data] = FAILED_RESIDUAL;
                residuals[row.scale] = FAILED_RESIDUAL;
            }
            return;
        };
        for (k, row) in self.rows.iter().enumerate() {
            let rows = measurement_rows(
                NoiseKind::Normal,
                solution.sigma[k],
                row.value,
                solution.h[k],
            );
            residuals[row.data] = rows.map_or(FAILED_RESIDUAL, |rows| rows.data);
            residuals[row.scale] = rows.map_or(FAILED_RESIDUAL, |rows| rows.scale_root);
        }
    }

    /// Writes the rows of the jacobian of every inner measurement, `k` columns, over the rows
    /// of the jacobian before the inner problem: the total derivatives of the rows of
    /// [`Profiled::profile`], with the derivatives of the inner optimum `solution` of the
    /// residuals before the inner problem. The rows are zero without one, where a condition of
    /// an inner measurement failed, as the rows of a failed condition are.
    ///
    /// The derivatives of the simulated values and of the noise of a column are read off the
    /// rows of the jacobian before they are written, so the only buffers are the derivatives
    /// of the inner parameters and of the predictions, one block of `k` columns each.
    #[cfg(any(feature = "native", test))]
    #[allow(clippy::similar_names, clippy::too_many_lines)]
    pub(crate) fn profile_jacobian(
        &self,
        solution: Option<&Solution>,
        jacobian: &mut [f64],
        k: usize,
    ) {
        let Some(solution) = solution else {
            for row in &self.rows {
                jacobian[row.data * k..(row.data + 1) * k].fill(0.0);
                jacobian[row.scale * k..(row.scale + 1) * k].fill(0.0);
            }
            return;
        };
        let n = self.rows.len();
        // the derivative of the weight of a noise of a column, from the derivative of the
        // standard deviation in its row
        let weighs = |i: usize| {
            let (w, sigma) = (solution.weights[i], solution.sigma[i]);
            matches!(self.rows[i].noise, InnerNoise::Column) && w > 0.0 && sigma.is_finite()
        };
        let mut dvalues = vec![0.0; self.parameters.len() * k];
        let mut rhs_s = vec![0.0; k];
        let mut rhs_b = vec![0.0; k];
        for (pair, &(s_free, b_free)) in self.pairs.iter().zip(&solution.free) {
            if !s_free && !b_free {
                continue;
            }
            let s = pair.scaling.map_or(1.0, |at| solution.values[at]);
            let b = pair.offset.map_or(0.0, |at| solution.values[at]);
            let (mut mss, mut msb, mut mbb) = (0.0, 0.0, 0.0);
            rhs_s.fill(0.0);
            rhs_b.fill(0.0);
            for &i in &pair.members {
                let row = &self.rows[i];
                let (w, y) = (solution.weights[i], solution.y[i]);
                let z = row.value - row.constant;
                let e = z - s * y - b;
                mss += w * y * y;
                msb += w * y;
                mbb += w;
                let weighed = weighs(i);
                let sigma = solution.sigma[i];
                for c in 0..k {
                    let dy = jacobian[row.data * k + c];
                    let dw = if weighed {
                        -2.0 * w * jacobian[row.scale * k + c] / sigma
                    } else {
                        0.0
                    };
                    rhs_s[c] += dw * y * e + w * dy * (e - s * y);
                    rhs_b[c] += dw * e - w * s * dy;
                }
            }
            let det = mss * mbb - msb * msb;
            for c in 0..k {
                let (ds, db) = match (s_free, b_free) {
                    (true, true) => (
                        (mbb * rhs_s[c] - msb * rhs_b[c]) / det,
                        (mss * rhs_b[c] - msb * rhs_s[c]) / det,
                    ),
                    (true, false) => (rhs_s[c] / mss, 0.0),
                    (false, true) => (0.0, rhs_b[c] / mbb),
                    (false, false) => unreachable!("skipped above"),
                };
                if let Some(at) = pair.scaling {
                    dvalues[at * k + c] = ds;
                }
                if let Some(at) = pair.offset {
                    dvalues[at * k + c] = db;
                }
            }
        }
        // the derivative of the prediction of every measurement
        let mut dh = vec![0.0; n * k];
        for (i, row) in self.rows.iter().enumerate() {
            let s = row.scaling.map_or(1.0, |at| solution.values[at]);
            for c in 0..k {
                let ds = row.scaling.map_or(0.0, |at| dvalues[at * k + c]);
                let db = row.offset.map_or(0.0, |at| dvalues[at * k + c]);
                dh[i * k + c] = ds * solution.y[i] + s * jacobian[row.data * k + c] + db;
            }
        }
        for (group, &free) in self.sigmas.iter().zip(&solution.sigma_free) {
            if !free {
                continue;
            }
            let sigma = solution.values[group.parameter];
            let scale = 1.0 / (group.members.len() as f64 * sigma);
            let d = &mut dvalues[group.parameter * k..(group.parameter + 1) * k];
            d.fill(0.0);
            for &i in &group.members {
                let deviation = self.rows[i].value - solution.h[i];
                for (c, value) in d.iter_mut().enumerate() {
                    *value -= scale * deviation * dh[i * k + c];
                }
            }
        }
        for (i, row) in self.rows.iter().enumerate() {
            let Some(rows) = measurement_rows(
                NoiseKind::Normal,
                solution.sigma[i],
                row.value,
                solution.h[i],
            ) else {
                jacobian[row.data * k..(row.data + 1) * k].fill(0.0);
                jacobian[row.scale * k..(row.scale + 1) * k].fill(0.0);
                continue;
            };
            for c in 0..k {
                // the derivative of the standard deviation: of its column, read before its
                // row is written, or of its inner parameter
                let dsigma = match row.noise {
                    InnerNoise::Column => jacobian[row.scale * k + c],
                    InnerNoise::Parameter(at) => dvalues[at * k + c],
                    InnerNoise::Number(_) => 0.0,
                };
                jacobian[row.data * k + c] = (dh[i * k + c] - rows.r * dsigma) / rows.sigma;
                jacobian[row.scale * k + c] = if rows.scale_root > 0.0 {
                    (dsigma / rows.sigma) / rows.scale_root
                } else {
                    0.0
                };
            }
        }
    }
}

/// The inner problem of a fit, shared by the problems which hold a parameter of it.
pub(crate) type Shared = Arc<Profiled>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::problem::{LIKELIHOOD_OFFSET, LN_2PI_HALF};

    /// An inner problem whose rows are the raw vector itself: the data of measurement `i` in
    /// the row `i` and its scale in the row `n + i`.
    fn profiled(inner: Inner) -> Profiled {
        let n = inner.measurements.len();
        inner
            .resolve(|(curve, point)| Ok((curve * n + point, 0)))
            .unwrap()
    }

    fn parameter(id: &str, kind: InnerKind, lower: f64, upper: f64) -> InnerParameter {
        InnerParameter {
            id: id.to_string(),
            kind,
            lower,
            upper,
        }
    }

    fn measurement(
        i: usize,
        value: f64,
        offset: Option<usize>,
        scaling: Option<usize>,
        noise: InnerNoise,
    ) -> InnerMeasurement {
        InnerMeasurement {
            data: (0, i),
            scale: (1, i),
            value,
            constant: 0.0,
            offset,
            scaling,
            noise,
        }
    }

    /// The negative log-likelihood of a normal noise of the measurements at inner values.
    fn nllh(inner: &Inner, y: &[f64], sigma_column: &[f64], values: &[f64]) -> f64 {
        inner
            .measurements
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let s = m.scaling.map_or(1.0, |at| values[at]);
                let b = m.offset.map_or(0.0, |at| values[at]);
                let sigma = match m.noise {
                    InnerNoise::Number(sigma) => sigma,
                    InnerNoise::Column => sigma_column[i],
                    InnerNoise::Parameter(at) => values[at],
                };
                let d = (m.value - s * y[i] - b - m.constant) / sigma;
                LN_2PI_HALF + sigma.ln() + 0.5 * d * d
            })
            .sum()
    }

    /// The minimum of a function in a box by nested golden section searches, one per
    /// dimension: a brute force which knows nothing of the closed forms. The profile of the
    /// likelihood over the remaining dimensions is unimodal in each of them (convex in an
    /// offset and a scaling, a monotone function of the convex sum of squares in a sigma), so
    /// the nested searches find its minimum.
    fn brute_force(f: &dyn Fn(&[f64]) -> f64, lower: &[f64], upper: &[f64]) -> Vec<f64> {
        /// The minimum over the dimensions after the prefix `x`, and where it is.
        fn search(
            f: &dyn Fn(&[f64]) -> f64,
            lower: &[f64],
            upper: &[f64],
            x: &[f64],
        ) -> (f64, Vec<f64>) {
            let j = x.len();
            if j == lower.len() {
                return (f(x), x.to_vec());
            }
            let ratio = (5f64.sqrt() - 1.0) / 2.0;
            let at = |value: f64| {
                let mut prefix = x.to_vec();
                prefix.push(value);
                search(f, lower, upper, &prefix)
            };
            let (mut a, mut b) = (lower[j], upper[j]);
            let mut c = b - ratio * (b - a);
            let mut d = a + ratio * (b - a);
            let (mut fc, mut fd) = (at(c).0, at(d).0);
            for _ in 0..80 {
                if fc < fd {
                    b = d;
                    d = c;
                    fd = fc;
                    c = b - ratio * (b - a);
                    fc = at(c).0;
                } else {
                    a = c;
                    c = d;
                    fc = fd;
                    d = a + ratio * (b - a);
                    fd = at(d).0;
                }
            }
            at(0.5 * (a + b))
        }
        search(f, lower, upper, &[]).1
    }

    /// The closed form against the brute force of the likelihood, inner bounds `[-50, 50]`
    /// and `[1e-3, 50]` for a sigma unless the problem gives tighter ones.
    fn agrees(inner: &Inner, y: &[f64], sigma_column: &[f64], tolerance: f64) -> Vec<f64> {
        let n = y.len();
        let mut raw = y.to_vec();
        raw.extend_from_slice(sigma_column);
        assert_eq!(raw.len(), 2 * n);
        let values = profiled(inner.clone()).values(&raw);
        let lower: Vec<f64> = inner
            .parameters
            .iter()
            .map(|p| {
                p.lower.max(if p.kind == InnerKind::Sigma {
                    1e-3
                } else {
                    -50.0
                })
            })
            .collect();
        let upper: Vec<f64> = inner.parameters.iter().map(|p| p.upper.min(50.0)).collect();
        let brute = brute_force(&|x| nllh(inner, y, sigma_column, x), &lower, &upper);
        let closed = nllh(inner, y, sigma_column, &values);
        let forced = nllh(inner, y, sigma_column, &brute);
        assert!(
            closed <= forced + 1e-9,
            "the closed form {values:?} ({closed}) is worse than the brute force {brute:?} ({forced})"
        );
        for (a, b) in values.iter().zip(&brute) {
            assert!(
                (a - b).abs() <= tolerance * (1.0 + b.abs()),
                "{values:?} != {brute:?}"
            );
        }
        values
    }

    const Y: [f64; 6] = [0.5, 1.0, 2.0, 3.5, 4.0, 6.0];
    const M: [f64; 6] = [2.1, 3.0, 4.9, 8.2, 8.9, 13.1];
    const SIGMA: [f64; 6] = [0.3, 0.5, 0.4, 0.8, 0.6, 1.0];

    fn sigma_column() -> Vec<f64> {
        SIGMA.to_vec()
    }

    #[test]
    fn an_offset_alone_is_the_weighted_mean() {
        let inner = Inner {
            parameters: vec![parameter(
                "b",
                InnerKind::Offset,
                f64::NEG_INFINITY,
                f64::INFINITY,
            )],
            measurements: (0..6)
                .map(|i| measurement(i, M[i], Some(0), None, InnerNoise::Column))
                .collect(),
        };
        let values = agrees(&inner, &Y, &sigma_column(), 1e-6);
        let w: Vec<f64> = SIGMA.iter().map(|s| 1.0 / (s * s)).collect();
        let mean = (0..6).map(|i| w[i] * (M[i] - Y[i])).sum::<f64>() / w.iter().sum::<f64>();
        assert!((values[0] - mean).abs() < 1e-12);
    }

    #[test]
    fn a_scaling_alone_and_a_coupled_pair_agree_with_the_brute_force() {
        let scaling = Inner {
            parameters: vec![parameter(
                "s",
                InnerKind::Scaling,
                f64::NEG_INFINITY,
                f64::INFINITY,
            )],
            measurements: (0..6)
                .map(|i| measurement(i, M[i], None, Some(0), InnerNoise::Number(0.5)))
                .collect(),
        };
        agrees(&scaling, &Y, &sigma_column(), 1e-6);
        let pair = Inner {
            parameters: vec![
                parameter("b", InnerKind::Offset, f64::NEG_INFINITY, f64::INFINITY),
                parameter("s", InnerKind::Scaling, f64::NEG_INFINITY, f64::INFINITY),
            ],
            measurements: (0..6)
                .map(|i| measurement(i, M[i], Some(0), Some(1), InnerNoise::Column))
                .collect(),
        };
        let values = agrees(&pair, &Y, &sigma_column(), 1e-6);
        assert!(
            (values[1] - 2.0).abs() < 0.2 && values[0].abs() < 1.5,
            "{values:?}"
        );
    }

    #[test]
    fn a_sigma_with_an_offset_and_a_scaling_is_the_joint_optimum() {
        let inner = Inner {
            parameters: vec![
                parameter("b", InnerKind::Offset, f64::NEG_INFINITY, f64::INFINITY),
                parameter("s", InnerKind::Scaling, f64::NEG_INFINITY, f64::INFINITY),
                parameter("sd", InnerKind::Sigma, 0.0, f64::INFINITY),
            ],
            measurements: (0..6)
                .map(|i| measurement(i, M[i], Some(0), Some(1), InnerNoise::Parameter(2)))
                .collect(),
        };
        agrees(&inner, &Y, &sigma_column(), 1e-5);
        // a sigma of its own measurements, two offsets with it
        let inner = Inner {
            parameters: vec![
                parameter("b1", InnerKind::Offset, f64::NEG_INFINITY, f64::INFINITY),
                parameter("b2", InnerKind::Offset, f64::NEG_INFINITY, f64::INFINITY),
                parameter("sd", InnerKind::Sigma, 0.0, f64::INFINITY),
            ],
            measurements: (0..6)
                .map(|i| {
                    measurement(
                        i,
                        M[i],
                        Some(usize::from(i >= 3)),
                        None,
                        InnerNoise::Parameter(2),
                    )
                })
                .collect(),
        };
        agrees(&inner, &Y, &sigma_column(), 1e-5);
    }

    #[test]
    fn the_bounds_hold_the_optimum_on_the_edges_of_the_box() {
        // the unconstrained optimum is near s = 2, b = 0.2
        for (s_bounds, b_bounds) in [
            ((0.0, 1.5), (f64::NEG_INFINITY, f64::INFINITY)),
            ((2.5, 10.0), (-1.0, 1.0)),
            ((0.0, 1.0), (2.0, 3.0)),
            ((-1.0, 10.0), (1.0, 2.0)),
        ] {
            let inner = Inner {
                parameters: vec![
                    parameter("b", InnerKind::Offset, b_bounds.0, b_bounds.1),
                    parameter("s", InnerKind::Scaling, s_bounds.0, s_bounds.1),
                    parameter("sd", InnerKind::Sigma, 0.4, 0.9),
                ],
                measurements: (0..6)
                    .map(|i| measurement(i, M[i], Some(0), Some(1), InnerNoise::Parameter(2)))
                    .collect(),
            };
            let values = agrees(&inner, &Y, &sigma_column(), 1e-5);
            assert!(
                values[1] >= s_bounds.0 && values[1] <= s_bounds.1,
                "{values:?}"
            );
            assert!(
                values[0] >= b_bounds.0 && values[0] <= b_bounds.1,
                "{values:?}"
            );
        }
        let alone = Inner {
            parameters: vec![parameter("s", InnerKind::Scaling, 3.0, 4.0)],
            measurements: (0..6)
                .map(|i| measurement(i, M[i], None, Some(0), InnerNoise::Number(1.0)))
                .collect(),
        };
        assert_eq!(agrees(&alone, &Y, &sigma_column(), 1e-6), [3.0]);
    }

    #[test]
    fn a_constant_simulation_takes_the_neutral_offset() {
        let inner = Inner {
            parameters: vec![
                parameter("b", InnerKind::Offset, f64::NEG_INFINITY, f64::INFINITY),
                parameter("s", InnerKind::Scaling, f64::NEG_INFINITY, f64::INFINITY),
            ],
            measurements: (0..3)
                .map(|i| {
                    measurement(
                        i,
                        [1.0, 2.0, 3.0][i],
                        Some(0),
                        Some(1),
                        InnerNoise::Number(1.0),
                    )
                })
                .collect(),
        };
        let values = profiled(inner).values(&[2.0, 2.0, 2.0, 1.0, 1.0, 1.0]);
        assert_eq!(values, [0.0, 1.0]);
    }

    /// The simulated values and the standard deviations of a column at the outer parameters
    /// `p`, and their derivatives.
    fn simulated(p: &[f64]) -> (Vec<f64>, Vec<f64>) {
        let n = Y.len();
        let mut raw = vec![0.0; 2 * n];
        let mut jacobian = vec![0.0; 2 * n * 2];
        for i in 0..n {
            let t = Y[i];
            raw[i] = p[0] * (-p[1] * t).exp() + t;
            jacobian[i * 2] = (-p[1] * t).exp();
            jacobian[i * 2 + 1] = -p[0] * t * (-p[1] * t).exp();
            raw[n + i] = SIGMA[i] * (1.0 + 0.1 * p[0] * p[0]);
            jacobian[(n + i) * 2] = SIGMA[i] * 0.2 * p[0];
        }
        (raw, jacobian)
    }

    fn profiled_residuals(problem: &Profiled, p: &[f64]) -> Vec<f64> {
        let (mut raw, _) = simulated(p);
        let solution = problem.solve(&raw);
        problem.profile(&mut raw, Some(&solution));
        raw
    }

    /// The total jacobian of the profiled rows against their central differences, and its
    /// gradient against the partial gradient of the likelihood at the inner optimum (the
    /// envelope theorem), for every combination of inner parameters.
    #[test]
    fn the_jacobian_is_the_total_derivative_of_the_profiled_rows() {
        let free = f64::INFINITY;
        let cases: Vec<(Inner, &str)> = vec![
            (
                Inner {
                    parameters: vec![parameter("b", InnerKind::Offset, -free, free)],
                    measurements: (0..6)
                        .map(|i| measurement(i, M[i], Some(0), None, InnerNoise::Column))
                        .collect(),
                },
                "offset, sigma of a column",
            ),
            (
                Inner {
                    parameters: vec![parameter("s", InnerKind::Scaling, -free, free)],
                    measurements: (0..6)
                        .map(|i| measurement(i, M[i], None, Some(0), InnerNoise::Column))
                        .collect(),
                },
                "scaling, sigma of a column",
            ),
            (
                Inner {
                    parameters: vec![
                        parameter("b", InnerKind::Offset, -free, free),
                        parameter("s", InnerKind::Scaling, -free, free),
                        parameter("sd", InnerKind::Sigma, 0.0, free),
                    ],
                    measurements: (0..6)
                        .map(|i| measurement(i, M[i], Some(0), Some(1), InnerNoise::Parameter(2)))
                        .collect(),
                },
                "offset, scaling and sigma",
            ),
            (
                Inner {
                    parameters: vec![
                        parameter("b", InnerKind::Offset, -free, free),
                        parameter("s", InnerKind::Scaling, 0.0, 1.5),
                    ],
                    measurements: (0..6)
                        .map(|i| measurement(i, M[i], Some(0), Some(1), InnerNoise::Column))
                        .collect(),
                },
                "a scaling at its bound",
            ),
            (
                Inner {
                    parameters: vec![parameter("sd", InnerKind::Sigma, 0.0, free)],
                    measurements: (0..6)
                        .map(|i| measurement(i, M[i], None, None, InnerNoise::Parameter(0)))
                        .collect(),
                },
                "a sigma alone",
            ),
        ];
        let p = [1.3, 0.4];
        for (inner, name) in cases {
            let problem = profiled(inner.clone());
            let (raw, mut jacobian) = simulated(&p);
            problem.profile_jacobian(Some(&problem.solve(&raw)), &mut jacobian, 2);
            let residuals = profiled_residuals(&problem, &p);
            for c in 0..2 {
                let h = 1e-6;
                let mut up = p;
                up[c] += h;
                let mut down = p;
                down[c] -= h;
                let (a, b) = (
                    profiled_residuals(&problem, &up),
                    profiled_residuals(&problem, &down),
                );
                for row in 0..residuals.len() {
                    let difference = (a[row] - b[row]) / (2.0 * h);
                    let exact = jacobian[row * 2 + c];
                    assert!(
                        (difference - exact).abs() <= 1e-5 * (1.0 + exact.abs()),
                        "{name}: row {row} column {c}: {exact} against {difference}"
                    );
                }
                // the gradient of the profile is the partial gradient of the likelihood
                let gradient: f64 = (0..residuals.len())
                    .map(|row| residuals[row] * jacobian[row * 2 + c])
                    .sum();
                let values = problem.values(&simulated(&p).0);
                let nll = |q: &[f64]| {
                    let (raw, _) = simulated(q);
                    let n = Y.len();
                    nllh(&inner, &raw[..n], &raw[n..], &values)
                };
                let partial = (nll(&up) - nll(&down)) / (2.0 * h);
                assert!(
                    (gradient - partial).abs() <= 1e-5 * (1.0 + partial.abs()),
                    "{name}: column {c}: the gradient {gradient} is not the partial {partial}"
                );
            }
            // half the squares of the rows are the likelihood at the optimum, plus the
            // constant of the rows of the scale
            let (raw, _) = simulated(&p);
            let n = Y.len();
            let values = problem.values(&raw);
            let cost = 0.5 * residuals.iter().map(|r| r * r).sum::<f64>();
            let expected =
                nllh(&inner, &raw[..n], &raw[n..], &values) + 0.5 * LIKELIHOOD_OFFSET * n as f64;
            assert!(
                (cost - expected).abs() < 1e-9 * expected,
                "{name}: {cost} != {expected}"
            );
        }
    }

    #[test]
    fn refuses_what_has_no_closed_form() {
        let offset = parameter("b", InnerKind::Offset, -1.0, 1.0);
        let scaling = parameter("s", InnerKind::Scaling, -1.0, 1.0);
        let sigma = parameter("sd", InnerKind::Sigma, 0.0, 1.0);
        let refusal = |inner: Inner| inner.check().unwrap_err().to_string();
        // a scaling with its offset in one measurement and without it in another
        let message = refusal(Inner {
            parameters: vec![offset.clone(), scaling.clone()],
            measurements: vec![
                measurement(0, 1.0, Some(0), Some(1), InnerNoise::Number(1.0)),
                measurement(1, 1.0, None, Some(1), InnerNoise::Number(1.0)),
            ],
        });
        assert!(
            message.contains("'s'") && message.contains("share every measurement"),
            "{message}"
        );
        // an offset whose measurements have the sigma of the inner problem and another one
        let message = refusal(Inner {
            parameters: vec![offset.clone(), sigma.clone()],
            measurements: vec![
                measurement(0, 1.0, Some(0), None, InnerNoise::Parameter(1)),
                measurement(1, 1.0, Some(0), None, InnerNoise::Number(1.0)),
            ],
        });
        assert!(
            message.contains("'b'") && message.contains("the sigma 'sd'"),
            "{message}"
        );
        // a parameter of the wrong kind and one of no measurement
        let message = refusal(Inner {
            parameters: vec![offset.clone(), scaling],
            measurements: vec![measurement(0, 1.0, Some(1), None, InnerNoise::Number(1.0))],
        });
        assert!(message.contains("scaling 's'"), "{message}");
        let message = refusal(Inner {
            parameters: vec![offset, sigma],
            measurements: vec![measurement(0, 1.0, Some(0), None, InnerNoise::Number(1.0))],
        });
        assert!(
            message.contains("'sd', which no measurement has"),
            "{message}"
        );
    }
}
