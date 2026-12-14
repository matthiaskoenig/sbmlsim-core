//! The misfit of a point, the cost of the rows of its data, which every relative test of the
//! cost of a fit is relative to.
//!
//! The cost of a fit is half the sum of the squares of its residuals. A likelihood adds a row
//! of the scale of the noise of every measurement, `sqrt(2 (ln sigma + ln sqrt(2 pi)) +
//! LIKELIHOOD_OFFSET)`, and a prior a row of its own, and these rows carry constants: the
//! offset of every such row and the normalisation of the densities. None of them says how far
//! a point is from the optimum, and a test relative to the whole cost is as loose as they are
//! large: the cost of `Fujita_SciSignal2010` is 7147 at its optimum, 7200 of it offset, where
//! the misfit of its data is 380. So every relative test of the cost takes the misfit
//! ([`crate::Problem::data_rows`]) where scipy and basin take the cost:
//!
//! - the trust region, its `ftol` ([`crate::trf`]);
//! - the optimizers of basin which read `cost_tolerance`: the Levenberg-Marquardt, whose test
//!   `|F_k - F_{k-1}| <= ftol |F_{k-1}|` becomes `|F_k - F_{k-1}| <= ftol M_{k-1}`, and
//!   L-BFGS-B, whose test of scipy `F_{k-1} - F_k <= ftol max(|F_{k-1}|, |F_k|, 1)` becomes
//!   `F_{k-1} - F_k <= ftol max(M_{k-1}, M_k, 1)`, with `M` the misfit of the point
//!   ([`CostChange`]). basin sees the cost alone, so the test runs at the boundary of every
//!   step of the run in place of basin's own, which is then off;
//! - the differential evolution, whose population converges when the standard deviation of
//!   its costs is within `atol + tol |mean|` of the mean of the misfits of its members.
//!
//! The reduction of a step is the one of the whole cost, as it is the one the optimizer
//! minimizes. A problem whose rows are all of the data, a weighted least squares without
//! priors, has no constant: its misfit is its cost and its tests are scipy's and basin's.

use basin::{ApplicationStop, State, Termination, TerminationReport};

use crate::{Algorithm, Settings};

/// The code of the stop of a run of basin by the test of the cost relative to the misfit,
/// which the fit reports as the status of basin's own test of the cost.
pub(crate) const STOP: &str = "relative_cost_tolerance_of_the_misfit";

/// The status of a run of basin which ended with a report: the name of its code, and
/// `RelativeCostTolerance` for the stop of [`CostChange`].
pub(crate) fn status(report: &TerminationReport<f64>) -> String {
    match &report.termination {
        Termination::Application(stop) if stop.code == STOP => "RelativeCostTolerance".into(),
        _ => format!("{:?}", report.code()),
    }
}

/// The misfit of residuals whose rows of the data are `data`: half the sum of the squares of
/// those rows, the cost itself where every row is one of them (`None`).
pub(crate) fn misfit(data: Option<&[bool]>, residuals: &[f64]) -> f64 {
    match data {
        None => 0.5 * crate::loss::dot(residuals, residuals),
        Some(rows) => {
            0.5 * residuals
                .iter()
                .zip(rows)
                .filter(|(_, data)| **data)
                .map(|(value, _)| value * value)
                .sum::<f64>()
        }
    }
}

/// How an optimizer of basin tests the change of the cost of a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// The absolute change, the Levenberg-Marquardt's `|F_k - F_{k-1}| <= tol |F_{k-1}|`.
    Change,
    /// The signed reduction, L-BFGS-B's `F_{k-1} - F_k <= tol max(|F_{k-1}|, |F_k|, 1)`.
    Reduction,
}

/// A point at the boundary of a step: the iterations completed there, its bits, its cost and
/// its misfit.
#[derive(Clone, Debug, PartialEq)]
struct Boundary {
    iteration: u64,
    x: Vec<u64>,
    cost: f64,
    misfit: f64,
}

/// The test of the cost tolerance of an optimizer of basin relative to the misfit, see the
/// module, which a fit runs at the boundary of every step in place of basin's own.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CostChange {
    tolerance: f64,
    form: Form,
    data: Vec<bool>,
    /// The point of the last boundary.
    last: Option<Boundary>,
}

impl CostChange {
    /// The test of an optimizer of the settings over residuals whose rows of the data are
    /// `data`: `None` for an optimizer without a test of the change of its cost, for settings
    /// without a `cost_tolerance` and for residuals which are all data, whose optimizer keeps
    /// its own test, relative to the cost which is then the misfit.
    pub(crate) fn of(settings: &Settings, data: Option<Vec<bool>>) -> Option<CostChange> {
        let form = match settings.algorithm {
            Algorithm::LevenbergMarquardt(_) => Form::Change,
            Algorithm::Lbfgsb(_) => Form::Reduction,
            _ => return None,
        };
        Some(CostChange {
            tolerance: settings.cost_tolerance?,
            form,
            data: data?,
            last: None,
        })
    }

    /// The settings an optimizer of basin is built from: without its own test of the cost
    /// where the test of the misfit runs in its place.
    pub(crate) fn basin_settings(settings: &Settings, change: Option<&CostChange>) -> Settings {
        let mut settings = settings.clone();
        if change.is_some() {
            settings.cost_tolerance = None;
        }
        settings
    }

    /// Whether the step to a point of the cost `cost` and the misfit `misfit`, at the boundary
    /// after `iteration` completed iterations, converged against the point of the boundary
    /// before it, as basin tests it:
    ///
    /// - a boundary seen again (the checks of a stop run at every step, and a fit asked for its
    ///   evaluations resumes at a boundary it saw) tests nothing;
    /// - a step of the Levenberg-Marquardt which was rejected leaves its point where it was,
    ///   and basin tests the next accepted step against that point;
    /// - every iteration of L-BFGS-B is an accepted step (a failed line search ends the run),
    ///   tested even where the step was too short to move the point, whose reduction is zero;
    /// - a cost which is not finite forgets the point before.
    pub(crate) fn converged(&mut self, iteration: u64, x: &[f64], cost: f64, misfit: f64) -> bool {
        if !cost.is_finite() {
            self.last = None;
            return false;
        }
        let here = Boundary {
            iteration,
            x: x.iter().map(|value| value.to_bits()).collect(),
            cost,
            misfit,
        };
        let Some(last) = self.last.as_ref() else {
            self.last = Some(here);
            return false;
        };
        if last.iteration == iteration || (self.form == Form::Change && last.x == here.x) {
            return false;
        }
        let last = self.last.replace(here).expect("the boundary before");
        let reduction = last.cost - cost;
        match self.form {
            Form::Change => reduction.abs() <= self.tolerance * last.misfit,
            Form::Reduction => reduction <= self.tolerance * last.misfit.max(misfit).max(1.0),
        }
    }

    /// The stop of a run of basin at the boundary of its state, whose misfit at a point is
    /// `misfit`: the test of the step to the current point of the state, none where the
    /// misfit of the point is not known.
    #[cfg(feature = "native")]
    pub(crate) fn check<S>(
        &mut self,
        state: &S,
        misfit: impl FnOnce(&[f64]) -> Option<f64>,
    ) -> Option<ApplicationStop>
    where
        S: State<Param = Vec<f64>, Float = f64>,
    {
        let current = state.current_record()?;
        let cost = current.cost?;
        let misfit = misfit(current.param)?;
        self.converged(state.iter(), current.param, cost, misfit)
            .then(|| ApplicationStop::new(STOP))
    }

    /// [`CostChange::check`] of a run whose residuals at a point are `residuals`, the ones a
    /// host told.
    pub(crate) fn check_told<S>(
        &mut self,
        state: &S,
        residuals: impl FnOnce(&[f64]) -> Option<Vec<f64>>,
    ) -> Option<ApplicationStop>
    where
        S: State<Param = Vec<f64>, Float = f64>,
    {
        let current = state.current_record()?;
        let cost = current.cost?;
        let misfit = misfit(Some(&self.data), &residuals(current.param)?);
        self.converged(state.iter(), current.param, cost, misfit)
            .then(|| ApplicationStop::new(STOP))
    }
}

/// The misfits of the points a run of basin on the batch evaluated, by their bits, which its
/// [`CostChange`] reads at the boundary of a step: the cost function of the run notes the
/// misfit of every point it evaluates, and a boundary keeps the one of its own point only.
#[cfg(feature = "native")]
#[derive(Clone, Debug, Default)]
pub(crate) struct Misfits {
    /// The rows of the data, `None` for a run which tests no misfit and notes none.
    data: Option<std::sync::Arc<[bool]>>,
    values: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<Vec<u64>, f64>>>,
}

#[cfg(feature = "native")]
impl Misfits {
    /// The misfits a run of the test `change` reads.
    pub(crate) fn of(change: Option<&CostChange>) -> Misfits {
        Misfits {
            data: change.map(|change| change.data.as_slice().into()),
            values: std::sync::Arc::default(),
        }
    }

    fn values(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<Vec<u64>, f64>> {
        self.values
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Notes the misfit of the residuals of a point, for a run which tests it.
    pub(crate) fn note(&self, x: &[f64], residuals: &[f64]) {
        if let Some(data) = &self.data {
            let key = x.iter().map(|value| value.to_bits()).collect();
            self.values().insert(key, misfit(Some(data), residuals));
        }
    }

    /// The misfit of a point the run evaluated, and the misfits of the points before it
    /// forgotten: the next boundary is a point the step to it evaluates.
    pub(crate) fn at(&self, x: &[f64]) -> Option<f64> {
        let key: Vec<u64> = x.iter().map(|value| value.to_bits()).collect();
        let mut values = self.values();
        let misfit = values.get(&key).copied();
        values.retain(|at, _| *at == key);
        misfit
    }
}

#[cfg(test)]
mod tests {
    use super::{CostChange, Form, misfit};
    use crate::{Algorithm, Settings};

    fn change(form: Form, tolerance: f64) -> CostChange {
        CostChange {
            tolerance,
            form,
            data: vec![true, false],
            last: None,
        }
    }

    #[test]
    fn the_misfit_is_the_cost_of_the_rows_of_the_data() {
        let residuals = [3.0, 10.0, 4.0];
        assert_eq!(misfit(None, &residuals), 62.5);
        assert_eq!(misfit(Some(&[true, false, true]), &residuals), 12.5);
    }

    #[test]
    fn the_test_replaces_the_one_of_basin_for_residuals_with_constants() {
        let lbfgsb = Settings {
            algorithm: Algorithm::Lbfgsb(crate::solvers::Lbfgsb::default()),
            cost_tolerance: Some(1e-8),
            ..Settings::default()
        };
        let rows = Some(vec![true, false]);
        let change = CostChange::of(&lbfgsb, rows.clone()).unwrap();
        assert_eq!(change.form, Form::Reduction);
        assert_eq!(
            CostChange::basin_settings(&lbfgsb, Some(&change)).cost_tolerance,
            None
        );
        // residuals which are all data, no tolerance, an optimizer without a test of its cost
        assert!(CostChange::of(&lbfgsb, None).is_none());
        let none = Settings {
            cost_tolerance: None,
            ..lbfgsb.clone()
        };
        assert!(CostChange::of(&none, rows.clone()).is_none());
        let tnc = Settings {
            algorithm: Algorithm::Tnc(crate::solvers::Tnc::default()),
            ..lbfgsb.clone()
        };
        assert!(CostChange::of(&tnc, rows).is_none());
        assert_eq!(
            CostChange::basin_settings(&lbfgsb, None).cost_tolerance,
            Some(1e-8)
        );
    }

    #[test]
    fn a_step_converges_relative_to_the_misfit_and_not_to_the_cost() {
        // a cost of 7000 of which the misfit is 100: a reduction of 1e-2 is below 1e-5 of the
        // cost (7e-2) but not of the misfit (1e-3), one of 9e-4 below both
        let mut test = change(Form::Change, 1e-5);
        assert!(!test.converged(0, &[0.0], 7000.0, 100.0));
        assert!(!test.converged(1, &[1.0], 6999.0, 99.0));
        assert!(!test.converged(2, &[2.0], 6998.99, 98.99));
        assert!(test.converged(3, &[3.0], 6998.9891, 98.9891));
    }

    #[test]
    fn a_boundary_seen_again_or_a_rejected_step_tests_nothing() {
        let mut test = change(Form::Change, 1e-5);
        assert!(!test.converged(0, &[0.0], 7000.0, 100.0));
        // the same boundary again, and a rejected step of the Levenberg-Marquardt
        assert!(!test.converged(0, &[0.0], 7000.0, 100.0));
        assert!(!test.converged(1, &[0.0], 7000.0, 100.0));
        assert!(!test.converged(2, &[1.0], 6000.0, 50.0));
        // a cost which is not finite forgets the point before
        assert!(!test.converged(3, &[2.0], f64::INFINITY, 0.0));
        assert!(!test.converged(4, &[3.0], 6000.0, 50.0));
        assert!(test.converged(5, &[4.0], 6000.0, 50.0));
    }

    #[test]
    fn the_reduction_of_l_bfgs_b_is_signed_and_at_least_relative_to_one() {
        let mut test = change(Form::Reduction, 1e-3);
        assert!(!test.converged(0, &[0.0], 10.0, 0.1));
        // a reduction of 2e-3 against max(0.1, 0.1, 1) = 1
        assert!(!test.converged(1, &[1.0], 9.998, 0.1));
        assert!(test.converged(2, &[2.0], 9.9975, 0.1));
        // a rise is no reduction, and converges as it does in basin
        assert!(test.converged(3, &[3.0], 11.0, 0.1));
        // a step too short to move the point reduces nothing, and converges
        assert!(!test.converged(3, &[3.0], 11.0, 0.1));
        assert!(test.converged(4, &[3.0], 11.0, 0.1));
    }
}
