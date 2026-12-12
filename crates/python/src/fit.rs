//! The problem of a fit as an object of python: the objective of the engine under an
//! optimizer of a caller.
//!
//! [`crate::runtime::LoadedModel::fit`] runs the whole fit in the engine, which is what a
//! host wants once its problem is a request of `fit/1`. A host whose optimizer stays in
//! python (scipy, a sampler, a fit of its own reports) asks for the residuals and the
//! jacobian of a point instead: every call is one batch of the engine, the residuals of a
//! point are computed on the thread of the point, and the GIL is held for none of it.

use numpy::{PyArray1, PyArray2};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::errors::fit_error;

/// The problem of a fit of the contract `fit/1`, resolved against a model and the pool of
/// its batch: the residuals, the cost and the jacobian of a point of the search space.
#[pyclass(frozen, module = "sbmlsim_core")]
pub(crate) struct FitProblem {
    problem: sbmlsim_fit::Problem,
}

impl FitProblem {
    pub(crate) fn new(problem: sbmlsim_fit::Problem) -> FitProblem {
        FitProblem { problem }
    }

    /// The point of the search space a call was given, of the parameters of the fit.
    fn point(&self, x: Vec<f64>) -> PyResult<Vec<f64>> {
        let wanted = self.problem.parameters().len();
        if x.len() != wanted {
            return Err(PyValueError::new_err(format!(
                "the fit has {wanted} parameters and the point has {} values",
                x.len()
            )));
        }
        if let Some(value) = x.iter().find(|value| !value.is_finite()) {
            return Err(PyValueError::new_err(format!(
                "the point of the search space has the value {value}, which is not finite"
            )));
        }
        Ok(x)
    }
}

#[pymethods]
impl FitProblem {
    /// The ids of the parameters an optimizer searches, in the order of the point.
    #[getter]
    fn parameters(&self) -> Vec<String> {
        self.problem
            .parameters()
            .iter()
            .map(|parameter| parameter.id.clone())
            .collect()
    }

    /// The number of residuals of one evaluation, the measurements of every curve.
    #[getter]
    fn n_residuals(&self) -> usize {
        self.problem.n_residuals()
    }

    /// The threads of the batch of an evaluation.
    #[getter]
    fn threads(&self) -> usize {
        self.problem.threads()
    }

    /// The start of the fit, in the space an optimizer searches.
    #[getter]
    fn start(&self) -> Vec<f64> {
        self.problem.start()
    }

    /// The bounds of the parameters in that space, as `(lower, upper)`.
    #[getter]
    fn bounds(&self) -> (Vec<f64>, Vec<f64>) {
        self.problem.bounds()
    }

    /// The scale an optimizer searches every parameter on, in the order of the point:
    /// `"lin"`, the value itself, `"log"`, its natural logarithm, or `"log10"`, its decadic
    /// logarithm. `values` maps a point of that space to the values on the linear scale, and
    /// the columns of `jacobian` are the derivatives in the point of that space.
    #[getter]
    fn scales(&self) -> Vec<&'static str> {
        self.problem
            .parameters()
            .iter()
            .map(|parameter| match parameter.scale {
                sbmlsim_fit::Scale::Lin => "lin",
                sbmlsim_fit::Scale::Log => "log",
                sbmlsim_fit::Scale::Log10 => "log10",
            })
            .collect()
    }

    /// Where the jacobian of the problem comes from: `"sensitivities"`, one simulation per
    /// condition with the forward sensitivities of the parameters, `"difference_quotient"`,
    /// `(parameters + 1)` simulations per condition, `"central_differences"`,
    /// `(2 * parameters + 1)` simulations per condition, or `"refused"` for a problem which has no
    /// jacobian of the engine (`refused_jacobian`), whose `jacobian` raises and whose optimizer
    /// takes the difference quotients of its residuals (`optimizer_jacobian`).
    #[getter]
    fn jacobian_of(&self) -> &'static str {
        if self.problem.refused_jacobian().is_some() {
            return "refused";
        }
        match self.problem.jacobian_of() {
            sbmlsim_fit::JacobianChoice::DifferenceQuotient => "difference_quotient",
            sbmlsim_fit::JacobianChoice::CentralDifferences => "central_differences",
            _ => "sensitivities",
        }
    }

    /// Why the problem has no jacobian of the engine, `None` for one which has one.
    #[getter]
    fn refused_jacobian(&self) -> Option<String> {
        self.problem.refused_jacobian().map(str::to_string)
    }

    /// The simulations the problem has run since it was built, over every call of
    /// `residuals`, `cost` and `jacobian`.
    #[getter]
    fn simulations(&self) -> u64 {
        self.problem.simulations()
    }

    /// The conditions whose forward sensitivities failed to integrate where their simulation
    /// did not, over every jacobian of the sensitivities since the problem was built: their
    /// rows took the central differences instead, once per jacobian.
    #[getter]
    fn sensitivity_fallbacks(&self) -> u64 {
        self.problem.sensitivity_fallbacks()
    }

    /// The ids of the inner parameters of the problem of a hierarchical fit, which its
    /// residuals are profiled over, in the order of `inner_values`; empty for the problem of
    /// a fit of every parameter.
    #[getter]
    fn inner_parameters(&self) -> Vec<String> {
        self.problem.inner_ids()
    }

    /// The values of the parameters at a point of the search space, on the linear scale.
    fn values(&self, x: Vec<f64>) -> PyResult<Vec<f64>> {
        Ok(self.problem.parameter_values(&self.point(x)?))
    }

    /// The inner parameters of the problem of a hierarchical fit at their optimum at a point
    /// of the search space, on the linear scale and in the order of `inner_parameters`: the
    /// optimum the residuals of the point are profiled over. The ones of an evaluation of the
    /// point (`residuals`, `evaluate`, the runs of `optimize`), which the problem remembers,
    /// else out of one more batch of the engine. Raises for the problem of a fit of every
    /// parameter and at a point where a condition of an inner measurement fails to integrate.
    fn inner_values(&self, py: Python<'_>, x: Vec<f64>) -> PyResult<Vec<f64>> {
        let x = self.point(x)?;
        py.detach(|| self.problem.inner_optimum(&x))
            .map_err(fit_error)
    }

    /// The relative step the jacobian of the parameter `at` takes at a point.
    fn step(&self, at: usize, x: Vec<f64>) -> PyResult<f64> {
        let x = self.point(x)?;
        if at >= self.problem.parameters().len() {
            return Err(PyValueError::new_err(format!(
                "the fit has {} parameters, so {at} is none of them",
                self.problem.parameters().len()
            )));
        }
        Ok(self.problem.step(at, &x))
    }

    /// The residuals at a point of the search space, one per measurement, as one batch of
    /// the engine. The residuals of a condition whose integration failed are the large
    /// finite number a failed evaluation is scored with.
    fn residuals<'py>(&self, py: Python<'py>, x: Vec<f64>) -> PyResult<Bound<'py, PyArray1<f64>>> {
        let x = self.point(x)?;
        let residuals = py
            .detach(|| self.problem.residuals(&x))
            .map_err(fit_error)?;
        Ok(PyArray1::from_vec(py, residuals))
    }

    /// Half the sum of the squares of those residuals.
    fn cost(&self, py: Python<'_>, x: Vec<f64>) -> PyResult<f64> {
        let x = self.point(x)?;
        py.detach(|| self.problem.cost(&x)).map_err(fit_error)
    }

    /// The jacobian of the residuals at a point, `(n_residuals, parameters)`.
    ///
    /// The whole jacobian is one batch of the engine, which fans out over its threads at
    /// once: the forward sensitivities of every condition in one simulation per condition,
    /// or `(parameters + 1) * conditions` simulations of the forward differences
    /// (`(2 * parameters + 1) * conditions` of the central ones, `jacobian_of`).
    fn jacobian<'py>(&self, py: Python<'py>, x: Vec<f64>) -> PyResult<Bound<'py, PyArray2<f64>>> {
        let x = self.point(x)?;
        let values = py.detach(|| self.problem.jacobian(&x)).map_err(fit_error)?;
        let shape = (self.problem.n_residuals(), self.problem.parameters().len());
        let jacobian = numpy::ndarray::Array2::from_shape_vec(shape, values).map_err(|error| {
            PyValueError::new_err(format!("the jacobian of the fit has no shape: {error}"))
        })?;
        Ok(PyArray2::from_owned_array(py, jacobian))
    }

    /// The residuals at a point, its jacobian with `jacobian`, and whether the integration of
    /// a condition of the point failed, as a dict of `residuals`, `jacobian` (`None` without
    /// `jacobian`), `failed` and `fallbacks`, the conditions whose forward sensitivities
    /// failed where their simulation did not and whose rows are central differences instead
    /// (0 without `jacobian` and for the differences): one batch of the engine, the one of `residuals` or the one of
    /// `jacobian`, whose simulations simulate the point itself and give its residuals as well.
    ///
    /// It is the call of a host whose objective is a value and its gradient, the half sum of
    /// the squares of the residuals and the jacobian times the residuals: one batch instead of
    /// `residuals` and `jacobian`, and the failure of an integration as a flag instead of the
    /// rows of `FAILED_RESIDUAL` it gives the optimizers of the engine. The residuals of the
    /// sensitivities agree with `residuals` to the tolerances of the integrator. Raises as
    /// `jacobian` does when `jacobian` is asked for.
    #[pyo3(signature = (x, *, jacobian=false))]
    fn evaluate<'py>(
        &self,
        py: Python<'py>,
        x: Vec<f64>,
        jacobian: bool,
    ) -> PyResult<Bound<'py, PyDict>> {
        let x = self.point(x)?;
        let out = PyDict::new(py);
        if jacobian {
            let linearized = py
                .detach(|| self.problem.linearize(&x))
                .map_err(fit_error)?;
            let shape = (self.problem.n_residuals(), self.problem.parameters().len());
            let jacobian = numpy::ndarray::Array2::from_shape_vec(shape, linearized.jacobian)
                .map_err(|error| {
                    PyValueError::new_err(format!("the jacobian of the fit has no shape: {error}"))
                })?;
            out.set_item("residuals", PyArray1::from_vec(py, linearized.residuals))?;
            out.set_item("jacobian", PyArray2::from_owned_array(py, jacobian))?;
            out.set_item("failed", linearized.failed)?;
            out.set_item("fallbacks", linearized.fallbacks)?;
        } else {
            let (residuals, failed) = py
                .detach(|| self.problem.residuals_failed(std::slice::from_ref(&x)))
                .map_err(fit_error)?
                .remove(0);
            out.set_item("residuals", PyArray1::from_vec(py, residuals))?;
            out.set_item("jacobian", py.None())?;
            out.set_item("failed", failed)?;
            out.set_item("fallbacks", 0)?;
        }
        Ok(out)
    }

    /// The residuals at many points of the search space as **one** batch of the engine: the
    /// simulations of every point next to each other on the threads of the problem, the GIL
    /// released, which is how a sampler evaluates the proposals of its walkers or chains. A
    /// dict of the `residuals`, `(points, n_residuals)`, and whether the integration of a
    /// condition of a point `failed`, `(points,)`; the residuals of a point are the ones of
    /// `evaluate` whatever the other points and the threads are.
    fn evaluate_many<'py>(
        &self,
        py: Python<'py>,
        points: Vec<Vec<f64>>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let points = points
            .into_iter()
            .map(|x| self.point(x))
            .collect::<PyResult<Vec<_>>>()?;
        let n = points.len();
        let evaluated = py
            .detach(|| self.problem.residuals_failed(&points))
            .map_err(fit_error)?;
        let mut residuals = Vec::with_capacity(n * self.problem.n_residuals());
        let mut failed = Vec::with_capacity(n);
        for (values, flag) in evaluated {
            residuals.extend(values);
            failed.push(flag);
        }
        let shape = (n, self.problem.n_residuals());
        let residuals =
            numpy::ndarray::Array2::from_shape_vec(shape, residuals).map_err(|error| {
                PyValueError::new_err(format!(
                    "the residuals of the points have no shape: {error}"
                ))
            })?;
        let out = PyDict::new(py);
        out.set_item("residuals", PyArray2::from_owned_array(py, residuals))?;
        out.set_item("failed", PyArray1::from_vec(py, failed))?;
        Ok(out)
    }

    /// The jacobian an optimizer of the problem steps with at a point, `(n_residuals,
    /// parameters)`: the jacobian of the problem, and the difference quotients of the residuals
    /// of a problem which refuses it (`refused_jacobian`).
    fn optimizer_jacobian<'py>(
        &self,
        py: Python<'py>,
        x: Vec<f64>,
    ) -> PyResult<Bound<'py, PyArray2<f64>>> {
        let x = self.point(x)?;
        let values = py
            .detach(|| self.problem.optimizer_jacobian(&x))
            .map_err(fit_error)?;
        let shape = (self.problem.n_residuals(), self.problem.parameters().len());
        let jacobian = numpy::ndarray::Array2::from_shape_vec(shape, values).map_err(|error| {
            PyValueError::new_err(format!("the jacobian of the fit has no shape: {error}"))
        })?;
        Ok(PyArray2::from_owned_array(py, jacobian))
    }

    /// Runs the optimizer of the engine from every start, points of the search space, next to
    /// each other on the threads of the problem, the GIL released: the starts share the pool
    /// with the simulations of their evaluations, so a start whose evaluation fans out fewer
    /// experiments than the pool has threads leaves the others to the starts beside it.
    /// `settings` is the `optimizer` of a request of `fit/1` (the trust region by default).
    /// Gives one dict per start, in its order: the optimum `x` in the search space, its
    /// `cost` (half the sum of the squares of the residuals), the `start_cost`, the `status`
    /// of the optimizer, its `iterations`, `evaluations` and `jacobians`, the `seconds` of
    /// the run and its `trace`, the cost at the start and after every iteration; a run which failed has its `error` instead, `x` the start and the costs `NaN`.
    #[pyo3(signature = (starts, settings=None))]
    fn optimize<'py>(
        &self,
        py: Python<'py>,
        starts: Vec<Vec<f64>>,
        settings: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Vec<Bound<'py, PyDict>>> {
        let settings: sbmlsim_fit::Settings = match settings {
            None => sbmlsim_fit::Settings::default(),
            Some(settings) => serde_path_to_error::deserialize(
                &mut pythonize::Depythonizer::from_object(settings),
            )
            .map_err(|error| {
                PyValueError::new_err(format!("settings: {}: {}", error.path(), error.inner()))
            })?,
        };
        let starts = starts
            .into_iter()
            .map(|start| self.point(start))
            .collect::<PyResult<Vec<_>>>()?;
        let runs = py.detach(|| self.problem.optimize_starts(&settings, &starts));
        starts
            .into_iter()
            .zip(runs)
            .map(|(start, run)| {
                let out = PyDict::new(py);
                match run {
                    Ok((start_cost, fit)) => {
                        out.set_item("x", PyArray1::from_vec(py, fit.x))?;
                        out.set_item("cost", fit.cost)?;
                        out.set_item("start_cost", start_cost)?;
                        out.set_item("status", fit.status)?;
                        out.set_item("polish_status", fit.polish_status)?;
                        out.set_item("iterations", fit.iterations)?;
                        out.set_item("evaluations", fit.evaluations)?;
                        out.set_item("jacobians", fit.jacobians)?;
                        out.set_item("seconds", fit.seconds)?;
                        out.set_item("trace", fit.trace)?;
                    }
                    Err(error) => {
                        out.set_item("x", PyArray1::from_vec(py, start))?;
                        out.set_item("cost", f64::NAN)?;
                        out.set_item("start_cost", f64::NAN)?;
                        out.set_item("error", error.to_string())?;
                    }
                }
                Ok(out)
            })
            .collect()
    }

    fn __repr__(&self) -> String {
        format!(
            "FitProblem(parameters={}, residuals={}, threads={}, jacobian={})",
            self.problem.parameters().len(),
            self.problem.n_residuals(),
            self.problem.threads(),
            self.jacobian_of()
        )
    }
}
