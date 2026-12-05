//! The optimizer and the starts of a fit of a document: the arguments of scipy sbmlsim hands
//! to `scipy.optimize.least_squares` and `scipy.optimize.differential_evolution`, with the
//! defaults of sbmlsim (`optimizer_arguments` of `sbmlsim.fit.optimization`), as the settings
//! of the optimizers of sbmlsim-core, and the start values of its runs.
//!
//! The defaults of sbmlsim follow the relative tolerance `rtol` of the integrator of the
//! settings of the document:
//!
//! - least squares: `diff_step = sqrt(rtol)` and `ftol = xtol = gtol = max(rtol, 1e-8)`, unless
//!   given (a given `None` is scipy's own: the default step of scipy, a tolerance disabled);
//!   scipy's `max_nfev`, 100 per parameter, unless given;
//! - differential evolution: `popsize` 5 (`max(5, 5 * parameters)` members), `maxiter` 1000,
//!   `tol` 0.01, `atol` 0, `mutation` `(0.5, 1)`, `recombination` 0.7, `strategy` `best1bin`,
//!   `init` `latinhypercube`, `updating` `deferred` and the least squares polish of the best
//!   member with the defaults of least squares above.
//!
//! An argument which is none of these is refused, naming it: what sbmlsim refuses (a `loss` or
//! an `f_scale` of scipy, which change the objective of the fit, and `workers` other than one,
//! which the engine sets), and what the optimizers of sbmlsim-core do not run (another
//! `method` than `trf`, another `jac` than `2-point`, another strategy, initialization or
//! updating of an evolution, scipy's polish by L-BFGS-B, its `seed` of its own).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use sbmlsim_fit::{Algorithm, Evolution, Settings, XScale};

use crate::FitProblemError;
use crate::document::FitProblem;
use crate::starts::{MIN_BOUND, Sampling, create_samples, start_parameters};

/// The optimizer of a fit, sbmlsim's `OptimizationAlgorithmType`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FitAlgorithm {
    /// `scipy.optimize.least_squares`, the trust region reflective, from the starts of the
    /// sampling.
    #[default]
    LeastSquare,
    /// `scipy.optimize.differential_evolution` with the least squares polish.
    DifferentialEvolution,
}

/// The size of a fit of sbmlsim, its runs.
fn five() -> usize {
    5
}

/// A fit of a document: its optimizer, its runs and its starts, as sbmlsim's
/// `OptimizationProblem.optimize` takes them.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FitOptions {
    /// The optimizer.
    #[serde(default)]
    pub algorithm: FitAlgorithm,
    /// The runs, every one from a start of the sampling; 5 by default.
    #[serde(default = "five")]
    pub size: usize,
    /// The seed of the starts and of the populations of an evolution.
    pub seed: u64,
    /// The sampling of the starts of least squares.
    #[serde(default)]
    pub sampling: Sampling,
    /// The lower bound of a logarithmic sampling whose lower bound is not positive.
    #[serde(default = "min_bound")]
    pub min_bound: f64,
    /// The time a run may take, `timeout` of sbmlsim: not negative, an infinite time (the
    /// text `"inf"` of the numbers of the contract) no limit.
    #[serde(default, deserialize_with = "seconds")]
    pub max_seconds: Option<f64>,
    /// The arguments of the optimizer of scipy, by their names.
    #[serde(default)]
    pub arguments: Map<String, Value>,
    /// The runs of the `size` runs of the fit which run, increasing, `run_indices` of
    /// sbmlsim: every one keeps its index, its start and the stream of an evolution, so the
    /// runs of the pieces of a fit are the runs of the whole fit; all of them when absent.
    /// Only the fit of a document problem ([`crate::DocumentProblem::fit`]) runs some of the
    /// runs: a request numbers its runs by their starts.
    #[serde(default)]
    pub indices: Option<Vec<usize>>,
}

fn min_bound() -> f64 {
    MIN_BOUND
}

/// A time of the options of a fit: `null` none, a number, or the text of a number JSON has
/// none of (`"inf"`, `"-inf"`, `"NaN"`).
fn seconds<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    use serde::de::Error;
    match Option::<Value>::deserialize(deserializer)? {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => Ok(number.as_f64()),
        Some(Value::String(text)) => match text.as_str() {
            "inf" => Ok(Some(f64::INFINITY)),
            "-inf" => Ok(Some(f64::NEG_INFINITY)),
            "NaN" => Ok(Some(f64::NAN)),
            other => Err(D::Error::custom(format!("'{other}' is no time"))),
        },
        Some(other) => Err(D::Error::custom(format!("{other} is no time"))),
    }
}

/// The tolerances `ftol`, `xtol` and `gtol` of scipy's least squares, its default, the floor of
/// [`default_tolerance`].
pub const LEAST_SQUARES_TOLERANCE: f64 = 1e-8;

/// The population of a differential evolution per parameter of sbmlsim, `DE_POPSIZE`.
pub const DE_POPSIZE: usize = 5;

/// The relative step of the differences of a fit of the relative tolerance of its integrator,
/// sbmlsim's `default_diff_step`.
#[must_use]
pub fn default_diff_step(relative_tolerance: f64) -> f64 {
    relative_tolerance.sqrt()
}

/// The tolerances of the least squares of a fit of the relative tolerance of its integrator,
/// sbmlsim's `default_tolerance`.
#[must_use]
pub fn default_tolerance(relative_tolerance: f64) -> f64 {
    relative_tolerance.max(LEAST_SQUARES_TOLERANCE)
}

/// The settings and the starts of a fit of a document, the starts in the units of the model
/// as the parameters of a request `fit/1` are.
#[derive(Clone, Debug)]
pub struct FitRun {
    /// The optimizer of the request.
    pub optimizer: Settings,
    /// The start of every run, the values of the parameters of the request.
    pub starts: Vec<Vec<f64>>,
    /// The index of the run of every start in the whole fit, its position without
    /// [`FitOptions::indices`].
    pub runs: Vec<u64>,
}

/// Checks the options of a fit without a document: the arguments of scipy the fit does not
/// take (named), a value of one it refuses, no run, the runs of `indices` and the time of a
/// run, which [`fit_run`] refuses as well. What depends on the document, the bounds of an
/// evolution and the starts of the sampling, is checked by [`fit_run`].
///
/// # Errors
///
/// As [`fit_run`] for what does not depend on the document.
pub fn check_fit_options(options: &FitOptions) -> Result<(), FitProblemError> {
    check_runs(options)?;
    // the refusals of the arguments do not depend on the number of the parameters and on
    // the tolerance of the integrator, which only give the defaults
    match options.algorithm {
        FitAlgorithm::LeastSquare => least_squares(&options.arguments, 1, 1e-6).map(|_| ()),
        FitAlgorithm::DifferentialEvolution => {
            evolution(&options.arguments, 1, 1e-6, options.seed).map(|_| ())
        }
    }
}

/// The time, the size and the runs of the options of a fit, see [`fit_run`]; the index of
/// the run of every start.
fn check_runs(options: &FitOptions) -> Result<Vec<usize>, FitProblemError> {
    if let Some(seconds) = options.max_seconds
        && (seconds.is_nan() || seconds < 0.0)
    {
        return Err(crate::starts::refused(format!(
            "'max_seconds' must not be negative, but '{seconds}' given."
        )));
    }
    if options.size < 1 {
        return Err(crate::starts::refused(format!(
            "'size' must be a positive integer, but '{}' given.",
            options.size
        )));
    }
    let Some(indices) = &options.indices else {
        return Ok((0..options.size).collect());
    };
    if indices.is_empty() {
        return Err(crate::starts::refused(
            "'indices' selects no run, give at least one or none for all of them.".to_string(),
        ));
    }
    if let Some(index) = indices.iter().find(|&&index| index >= options.size) {
        return Err(crate::starts::refused(format!(
            "'indices' has the run {index}, and a fit of 'size' {} has the runs 0 to {}.",
            options.size,
            options.size - 1
        )));
    }
    if indices.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(crate::starts::refused(format!(
            "'indices' must be increasing without a run twice, but {indices:?} given."
        )));
    }
    Ok(indices.clone())
}

/// The optimizer and the starts of a fit of a document.
///
/// # Errors
///
/// An argument of scipy the fit does not take (named), a value of one it refuses, no run, and
/// the errors of the sampling of the starts.
pub fn fit_run(document: &FitProblem, options: &FitOptions) -> Result<FitRun, FitProblemError> {
    let selected = check_runs(options)?;
    let runs: Vec<u64> = selected.iter().map(|&k| k as u64).collect();
    let n = document.parameters.len();
    let rtol = document.settings.relative_tolerance;
    let factors = crate::build::factors_of(document);
    let in_model_units =
        |values: &[f64]| -> Vec<f64> { values.iter().zip(&factors).map(|(v, f)| v * f).collect() };
    match options.algorithm {
        FitAlgorithm::LeastSquare => {
            let mut optimizer = least_squares(&options.arguments, n, rtol)?;
            optimizer.max_seconds = options.max_seconds.filter(|seconds| seconds.is_finite());
            let samples = create_samples(
                &start_parameters(document),
                options.size,
                options.sampling,
                options.seed,
                options.min_bound,
            )?;
            // the starts of every run of the whole fit, of which the selected ones run
            Ok(FitRun {
                optimizer,
                starts: selected
                    .iter()
                    .map(|&k| in_model_units(&samples[k]))
                    .collect(),
                runs,
            })
        }
        FitAlgorithm::DifferentialEvolution => {
            // the population is drawn in the box of the bounds, which a bound that is not
            // finite leaves without a size
            if let Some(p) = document
                .parameters
                .iter()
                .find(|p| !p.lower.is_finite() || !p.upper.is_finite())
            {
                return Err(FitProblemError::unsupported(format!(
                    "The parameter '{}' has the bounds [{}, {}], and a differential evolution \
                     draws its population in a box whose bounds are finite.",
                    p.id,
                    sbmlsim_stats::python::python_repr(p.lower),
                    sbmlsim_stats::python::python_repr(p.upper)
                )));
            }
            let mut optimizer = evolution(&options.arguments, n, rtol, options.seed)?;
            optimizer.max_seconds = options.max_seconds.filter(|seconds| seconds.is_finite());
            // an evolution draws its population, its runs report the start of the
            // parameters, and the run of a start draws from a stream of its own
            let start: Vec<f64> = document
                .parameters
                .iter()
                .zip(&factors)
                .map(|(p, f)| (p.start * f).max(p.lower * f).min(p.upper * f))
                .collect();
            Ok(FitRun {
                optimizer,
                starts: vec![start; selected.len()],
                runs,
            })
        }
    }
}

/// The trust region of the arguments of `scipy.optimize.least_squares` with the defaults of
/// sbmlsim for `n` parameters of a document, the optimizer of a fit of the other parameters of a
/// profile.
///
/// # Errors
///
/// An argument of scipy the fit does not take (named), and a value of one it refuses.
pub(crate) fn least_squares_settings(
    arguments: &Map<String, Value>,
    n: usize,
    document: &FitProblem,
) -> Result<Settings, FitProblemError> {
    least_squares(arguments, n, document.settings.relative_tolerance)
}

/// The arguments of an optimizer, which every read takes out, so the ones left are refused.
struct Arguments {
    of: &'static str,
    left: Map<String, Value>,
}

impl Arguments {
    fn take(&mut self, name: &str) -> Option<Value> {
        self.left.remove(name)
    }

    fn refuse(name: &str, of: &str, why: &str) -> FitProblemError {
        FitProblemError::unsupported(format!("The argument '{name}' of {of} is {why}."))
    }

    fn number(&mut self, name: &str) -> Result<Option<f64>, FitProblemError> {
        match self.take(name) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => value.as_f64().map(Some).ok_or_else(|| {
                Arguments::refuse(name, self.of, &format!("{value}, which is no number"))
            }),
        }
    }

    fn integer(&mut self, name: &str) -> Result<Option<u64>, FitProblemError> {
        match self.take(name) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => value.as_u64().map(Some).ok_or_else(|| {
                Arguments::refuse(name, self.of, &format!("{value}, which is no count"))
            }),
        }
    }

    /// An argument which only takes one value, the one of scipy the engine runs.
    fn only(&mut self, name: &str, allowed: &[Value]) -> Result<(), FitProblemError> {
        match self.take(name) {
            None => Ok(()),
            Some(value) if allowed.contains(&value) => Ok(()),
            Some(value) => Err(Arguments::refuse(
                name,
                self.of,
                &format!(
                    "{value}, and the optimizer of sbmlsim-core runs only {}",
                    allowed
                        .iter()
                        .map(Value::to_string)
                        .collect::<Vec<_>>()
                        .join(" or ")
                ),
            )),
        }
    }

    fn finish(self) -> Result<(), FitProblemError> {
        match self.left.keys().next() {
            None => Ok(()),
            Some(name) => Err(Arguments::refuse(
                name,
                self.of,
                "none the optimizers of sbmlsim-core take",
            )),
        }
    }
}

/// The trust region of the arguments of `scipy.optimize.least_squares` with the defaults of
/// sbmlsim for `n` parameters.
fn least_squares(
    arguments: &Map<String, Value>,
    n: usize,
    rtol: f64,
) -> Result<Settings, FitProblemError> {
    let mut arguments = Arguments {
        of: "scipy.optimize.least_squares",
        left: arguments.clone(),
    };
    let settings = least_squares_of(&mut arguments, n, rtol)?;
    arguments.finish()?;
    Ok(settings)
}

fn least_squares_of(
    arguments: &mut Arguments,
    n: usize,
    rtol: f64,
) -> Result<Settings, FitProblemError> {
    arguments.only("method", &[Value::from("trf")])?;
    arguments.only("jac", &[Value::from("2-point")])?;
    arguments.only("tr_solver", &[Value::from("exact"), Value::Null])?;
    arguments.only("workers", &[Value::from(1), Value::Null])?;
    arguments.only("verbose", &[Value::from(0)])?;
    // sbmlsim refuses a robust loss of scipy: the loss of a fit is its `loss_function`
    arguments.only("loss", &[Value::from("linear")])?;
    if let Some(f_scale) = arguments.number("f_scale")?
        && f_scale != 1.0
    {
        return Err(Arguments::refuse(
            "f_scale",
            arguments.of,
            &format!(
                "{f_scale}, which changes the objective of the fit: its loss is the \
                 loss_function of the settings"
            ),
        ));
    }
    let tolerance = |arguments: &mut Arguments, name: &str| -> Result<f64, FitProblemError> {
        // a given `None` disables the test, as scipy's `check_tolerance` does
        match arguments.take(name) {
            None => Ok(default_tolerance(rtol)),
            Some(Value::Null) => Ok(0.0),
            Some(value) => value.as_f64().ok_or_else(|| {
                Arguments::refuse(name, arguments.of, &format!("{value}, which is no number"))
            }),
        }
    };
    let ftol = tolerance(arguments, "ftol")?;
    let xtol = tolerance(arguments, "xtol")?;
    let gtol = tolerance(arguments, "gtol")?;
    if ftol < f64::EPSILON && xtol < f64::EPSILON && gtol < f64::EPSILON {
        return Err(FitProblemError::unsupported(
            "At least one of the tolerances 'ftol', 'xtol' and 'gtol' of \
             scipy.optimize.least_squares must be higher than the machine epsilon.",
        ));
    }
    let x_scale = match arguments.take("x_scale") {
        None | Some(Value::Null) => XScale::default(),
        Some(value) => serde_json::from_value::<XScale>(value.clone()).map_err(|err| {
            Arguments::refuse("x_scale", arguments.of, &format!("{value}: {err}"))
        })?,
    };
    // a given `None` is scipy's own step, which sbmlsim leaves alone, and which the engine
    // takes for a relative step of zero (`sqrt(eps) * sign(x) * max(1, |x|)`)
    let step_arg = arguments.take("diff_step");
    let automatic = step_arg.is_none();
    let diff_step = match step_arg {
        None => default_diff_step(rtol),
        Some(Value::Null) => 0.0,
        Some(value) => value.as_f64().ok_or_else(|| {
            Arguments::refuse(
                "diff_step",
                arguments.of,
                &format!("{value}, which is no number"),
            )
        })?,
    };
    let max_nfev = match arguments.integer("max_nfev")? {
        Some(0) => {
            return Err(Arguments::refuse(
                "max_nfev",
                arguments.of,
                "0, and it is None or a positive integer",
            ));
        }
        Some(count) => count,
        None => 100 * n as u64,
    };
    Ok(Settings {
        algorithm: Algorithm::TrustRegion,
        // scipy has no limit of the iterations: an iteration takes an evaluation at least, so
        // the evaluations are the limit
        max_iterations: max_nfev,
        max_seconds: None,
        gradient_tolerance: Some(gtol),
        step_tolerance: Some(xtol),
        cost_tolerance: Some(ftol),
        max_evaluations: Some(max_nfev),
        x_scale,
        diff_step: (!automatic).then_some(diff_step),
        automatic_diff_step: automatic.then_some(diff_step),
        ..Settings::default()
    })
}

/// The differential evolution of the arguments of `scipy.optimize.differential_evolution`
/// with the defaults of sbmlsim for `n` parameters, its polish the least squares of sbmlsim.
fn evolution(
    arguments: &Map<String, Value>,
    n: usize,
    rtol: f64,
    seed: u64,
) -> Result<Settings, FitProblemError> {
    let mut arguments = Arguments {
        of: "scipy.optimize.differential_evolution",
        left: arguments.clone(),
    };
    arguments.only("strategy", &[Value::from("best1bin")])?;
    arguments.only("init", &[Value::from("latinhypercube")])?;
    arguments.only("updating", &[Value::from("deferred")])?;
    arguments.only("workers", &[Value::from(1), Value::Null])?;
    arguments.only("disp", &[Value::from(false)])?;
    let polish = match arguments.take("polish") {
        None => true,
        Some(Value::String(name)) if name == "least_squares" => true,
        Some(Value::Bool(false)) => false,
        Some(value) => {
            return Err(Arguments::refuse(
                "polish",
                arguments.of,
                &format!(
                    "{value}, and the polish of sbmlsim-core is the least squares of sbmlsim \
                     (\"least_squares\") or none (false)"
                ),
            ));
        }
    };
    let maxiter = arguments.integer("maxiter")?.unwrap_or(1000);
    let popsize = arguments.integer("popsize")?.unwrap_or(DE_POPSIZE as u64) as usize;
    let tol = arguments.number("tol")?.unwrap_or(0.01);
    let atol = arguments.number("atol")?.unwrap_or(0.0);
    let (f, dither) = match arguments.take("mutation") {
        None => (None, [0.5, 1.0]),
        Some(Value::Array(range)) if range.len() == 2 => {
            let low = range[0].as_f64();
            let high = range[1].as_f64();
            match (low, high) {
                (Some(low), Some(high)) => (None, [low.min(high), low.max(high)]),
                _ => {
                    return Err(Arguments::refuse(
                        "mutation",
                        arguments.of,
                        "a range of no numbers",
                    ));
                }
            }
        }
        Some(value) => match value.as_f64() {
            Some(f) => (Some(f), [0.5, 1.0]),
            None => {
                return Err(Arguments::refuse(
                    "mutation",
                    arguments.of,
                    &format!("{value}, which is no number or range"),
                ));
            }
        },
    };
    let cr = arguments.number("recombination")?.unwrap_or(0.7);
    arguments.finish()?;
    let polished = least_squares(&Map::new(), n, rtol)?;
    Ok(Settings {
        algorithm: Algorithm::DifferentialEvolution(Evolution {
            seed,
            // scipy's population, with the parameters of equal bounds a document has not
            population: Some(5.max(popsize * n.max(1))),
            f,
            dither,
            cr: Some(cr),
            tol,
            atol,
            polish,
        }),
        max_iterations: maxiter,
        ..polished
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value, json};

    use super::{evolution, least_squares};
    use sbmlsim_fit::{Algorithm, XScale};

    fn arguments(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn the_least_squares_of_sbmlsim_take_the_defaults_of_its_tolerance() {
        let settings = least_squares(&Map::new(), 3, 1e-6).unwrap();
        assert_eq!(settings.diff_step, None);
        assert_eq!(settings.automatic_diff_step, Some(1e-3));
        assert_eq!(settings.cost_tolerance, Some(1e-6));
        assert_eq!(settings.step_tolerance, Some(1e-6));
        assert_eq!(settings.gradient_tolerance, Some(1e-6));
        assert_eq!(settings.max_evaluations, Some(300));
        let tight = least_squares(&Map::new(), 3, 1e-12).unwrap();
        assert_eq!(tight.cost_tolerance, Some(1e-8));
        assert_eq!(tight.automatic_diff_step, Some(1e-6));
        let given = least_squares(
            &arguments(json!({"x_scale": "jac", "diff_step": 0.01, "ftol": 1e-4, "xtol": null})),
            3,
            1e-6,
        )
        .unwrap();
        assert_eq!(given.x_scale, XScale::Jacobian);
        assert_eq!(given.diff_step, Some(0.01));
        assert_eq!(given.automatic_diff_step, None);
        // a given `None` is scipy's own step
        let scipy = least_squares(&arguments(json!({"diff_step": null})), 3, 1e-6).unwrap();
        assert_eq!(scipy.diff_step, Some(0.0));
        assert_eq!(scipy.automatic_diff_step, None);
        assert_eq!(given.cost_tolerance, Some(1e-4));
        assert_eq!(given.step_tolerance, Some(0.0));
    }

    #[test]
    fn an_argument_the_optimizers_do_not_take_is_refused_by_its_name() {
        for (value, name) in [
            (json!({"loss": "soft_l1"}), "loss"),
            (json!({"f_scale": 0.5}), "f_scale"),
            (json!({"method": "lm"}), "method"),
            (json!({"jac": "3-point"}), "jac"),
            (json!({"workers": 4}), "workers"),
            (json!({"bounds": [0, 1]}), "bounds"),
        ] {
            let err = least_squares(&arguments(value), 2, 1e-6).unwrap_err();
            assert!(
                err.message.contains(&format!("'{name}'")),
                "{}",
                err.message
            );
        }
        for (value, name) in [
            (json!({"strategy": "rand1bin"}), "strategy"),
            (json!({"polish": true}), "polish"),
            (json!({"updating": "immediate"}), "updating"),
            (json!({"seed": 3}), "seed"),
            (json!({"maxfun": 3}), "maxfun"),
        ] {
            let err = evolution(&arguments(value), 2, 1e-6, 1).unwrap_err();
            assert!(
                err.message.contains(&format!("'{name}'")),
                "{}",
                err.message
            );
        }
    }

    #[test]
    fn fit_arguments_probe_the_expected_log_coordinates_inside_the_bounds() {
        use sbmlsim_fit::{FitError, Objective, minimize};

        #[derive(Default)]
        struct Probes(Vec<Vec<f64>>);

        impl Objective for Probes {
            type Error = FitError;

            fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, FitError> {
                self.0.extend_from_slice(points);
                Ok(points.to_vec())
            }

            fn sensitive(&self) -> bool {
                false
            }

            fn jacobian(&mut self, _: &[f64]) -> Result<Vec<f64>, FitError> {
                unreachable!("finite differences use residuals")
            }
        }

        // A log10-coordinate close to zero represents a physical parameter close to one.
        // The large negative coordinate lies just inside its lower bound.
        let x = [0.0007, -3.0];
        let sqrt_eps = f64::EPSILON.sqrt();
        for (argument, first, second) in [
            (None, 1e-4, 3e-4),
            (Some(json!(0.001)), x[0] * 0.001, 3.0 * 0.001),
            (Some(Value::Null), sqrt_eps, -3.0 * sqrt_eps),
        ] {
            let mut args = arguments(json!({"max_nfev": 1, "x_scale": [0.5, 2.0]}));
            if let Some(value) = argument {
                args.insert("diff_step".into(), value);
            }
            let settings = least_squares(&args, 2, 1e-8).unwrap();
            let mut probes = Probes::default();
            minimize(
                &mut probes,
                &settings,
                &x,
                &[-1.0, -3.00001],
                &[1.0, 4.0],
                0,
            )
            .unwrap();
            assert_eq!(probes.0, [x, [x[0] + first, x[1]], [x[0], x[1] + second]]);
        }
    }

    #[test]
    fn the_evolution_of_sbmlsim_has_its_population_and_its_polish() {
        let settings = evolution(&arguments(json!({"maxiter": 10})), 3, 1e-6, 7).unwrap();
        let Algorithm::DifferentialEvolution(evolution) = settings.algorithm else {
            panic!("an evolution")
        };
        assert_eq!(evolution.population, Some(15));
        assert_eq!(evolution.seed, 7);
        assert_eq!(evolution.cr, Some(0.7));
        assert!(evolution.polish);
        assert_eq!(settings.max_iterations, 10);
        assert_eq!(settings.diff_step, None);
        assert_eq!(settings.automatic_diff_step, Some(1e-3));
        assert_eq!(settings.cost_tolerance, Some(1e-6));
    }
}
