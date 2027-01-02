//! One TRF trial and its forward differences. Only a trial whose physical
//! inputs are bitwise unchanged can supply predictions to a probe. No table
//! or accepted point survives the step.

use super::{FitError, JacobianChoice, NoiseKind, NoiseScale, Problem, Shot, measurement_rows};

/// For a direct observation the likelihood can be evaluated from the selected
/// value alone. Interpolation also needs the weights at the actual sample times,
/// so those curves and any model with a dynamic scale keep the normal batch.
pub struct NoiseTrial<'a> {
    problem: &'a Problem,
    physical: Vec<usize>,
    scales: Vec<Vec<(NoiseKind, &'a NoiseScale)>>,
    pending: Option<Predictions>,
}

struct Predictions {
    values: Vec<f64>,
    // One dense vector of unweighted measurements per condition. None is a
    // failed integration, which fails identically at every noise-only probe.
    observations: Vec<Option<Vec<f64>>>,
}

impl<'a> NoiseTrial<'a> {
    /// Prepare one walk's workspace if the noise scales are static and every
    /// residual is a direct observation. Other problems keep the ordinary batch.
    #[must_use]
    pub fn new(problem: &'a Problem) -> Option<Self> {
        let plan = problem.noise.as_ref()?;
        if problem.jacobian != JacobianChoice::DifferenceQuotient
            || problem.inner.is_some()
            || !problem.interpolated.is_empty()
        {
            return None;
        }
        let mut scales = Vec::with_capacity(problem.points.len());
        for (point, columns) in problem.points.iter().zip(&plan.columns) {
            if point.deferred.is_some() || point.host.is_some() || !point.nodes.is_empty() {
                return None;
            }
            let mut curve_scales = Vec::with_capacity(point.curves.len());
            for curve in &point.curves {
                if curve.reduction.is_some()
                    || curve.baseline
                    || columns.iter().any(|(column, _)| *column == curve.column)
                {
                    return None;
                }
                let likelihood = curve.likelihood?;
                let noise_column = likelihood.noise_column?;
                let (_, scale) = columns.iter().find(|(column, _)| *column == noise_column)?;
                curve_scales.push((likelihood.distribution, scale));
            }
            scales.push(curve_scales);
        }
        let physical = (0..problem.slots.len())
            .filter(|k| !plan.parameters.contains(k))
            .collect();
        Some(Self {
            problem,
            physical,
            scales,
            pending: None,
        })
    }

    /// Evaluate a trial, replacing any rejected trial. The flag distinguishes a
    /// failed integration from a finite residual that happens to equal the penalty.
    ///
    /// # Errors
    ///
    /// As [`Problem::residuals_failed`].
    pub fn trial(&mut self, x: &[f64]) -> Result<(Vec<f64>, bool), FitError> {
        self.pending = None;
        let values = self.problem.values(x);
        let shots = self
            .problem
            .points
            .iter()
            .enumerate()
            .map(|(condition, point)| Shot {
                condition,
                point,
                values: &values,
            })
            .collect::<Vec<_>>();
        let observations = self.problem.run_reduced(&shots, |_, point, table| {
            let mut data = Vec::with_capacity(point.n_residuals / 2);
            for curve in &point.curves {
                data.extend(
                    curve
                        .rows
                        .iter()
                        .map(|row| table.values[row * point.columns + curve.column]),
                );
            }
            Ok(data)
        })?;
        let trial = Predictions {
            values,
            observations,
        };
        let residuals = self.score(&trial, &trial.values);
        self.pending = Some(trial);
        Ok(residuals)
    }

    /// Consume the trial once. The coupled model runs for all other columns,
    /// preserving the optimizer's order even when the scales come first.
    ///
    /// # Errors
    ///
    /// As [`Problem::residuals_failed`], which evaluates the whole batch when
    /// there is no trial (for instance the initial difference quotient).
    pub fn probes(&mut self, points: &[Vec<f64>]) -> Result<Vec<(Vec<f64>, bool)>, FitError> {
        let Some(trial) = self.pending.take() else {
            return self.problem.residuals_failed(points);
        };
        let mut solve = vec![];
        let mut rows = Vec::with_capacity(points.len());
        for point in points {
            let values = self.problem.values(point);
            if self
                .physical
                .iter()
                .all(|&k| values[k].to_bits() == trial.values[k].to_bits())
            {
                rows.push(Some(self.score(&trial, &values)));
            } else {
                solve.push(point.clone());
                rows.push(None);
            }
        }
        let mut solved = self.problem.residuals_failed(&solve)?.into_iter();
        Ok(rows
            .into_iter()
            .map(|r| r.unwrap_or_else(|| solved.next().expect("one solve per physical probe")))
            .collect())
    }

    /// Release any unconsumed predictions at the end of a step.
    pub fn discard(&mut self) {
        self.pending = None;
    }

    fn score(&self, trial: &Predictions, values: &[f64]) -> (Vec<f64>, bool) {
        let mut out = vec![0.0; self.problem.n_residuals];
        let mut failed = false;
        for ((point, scales), observations) in self
            .problem
            .points
            .iter()
            .zip(&self.scales)
            .zip(&trial.observations)
        {
            let Some(data) = observations else {
                failed = true;
                point.write_failed(&mut out);
                continue;
            };
            let mut rest = data.as_slice();
            for (curve, (kind, scale)) in point.curves.iter().zip(scales) {
                let (predictions, tail) = rest.split_at(curve.values.len());
                rest = tail;
                let sigma = scale(values);
                curve
                    .write_likelihood(&mut out[curve.offset..curve.offset + curve.n_rows()], |i| {
                        measurement_rows(*kind, sigma, curve.values[i], predictions[i])
                    });
            }
        }
        self.problem
            .priors
            .write(&mut out[self.problem.priors_at()..], values);
        // No inner problem or host observables on this path. Apply the same
        // residual loss, leaving the priors alone.
        self.problem.finish(values, &mut out, &[]);
        (out, failed)
    }
}
