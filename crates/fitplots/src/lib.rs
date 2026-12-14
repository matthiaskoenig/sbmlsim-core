//! The plots of a fit as `figure/1` specs, which `sbmlsim-plot` renders.
//!
//! Every builder turns a plain input of [`input`] into a [`Figure`]: the starts of a fit
//! ([`waterfall`], [`traces`]), the evaluation at the best fit ([`goodness_of_fit`],
//! [`bland_altman`], [`residual_boxplot`], [`cost_bar`], [`observables`]), the parameters
//! ([`parameters`]), their profile likelihoods ([`profiles`]), their correlations
//! ([`correlation`]), the global sensitivity of outputs to them ([`sensitivity`]) and the
//! samples of their posterior of a sampling ([`chains`], [`marginals`], [`pairs`]) and the
//! prediction bands of an ensemble of them ([`prediction_bands`]). The look
//! is the one of the fit report of sbmlsim (`sbmlsim.fit.report`, `sbmlsim.fit.identifiability`):
//! its colours, axes, labels and thresholds.
//!
//! [`build`] reads the input of a builder by its name from JSON and gives the spec as JSON, the
//! one call the python package (`sbmlsim_core.fitplots`) and `plot.wasm` (`createFitPlots` of
//! JavaScript) make, so both give the same spec for the same input. A spec does not depend on
//! anything but its input.
//!
//! ```
//! let input = r#"{"runs": [{"objective": 12.5, "status": "SolverConverged"},
//!                          {"objective": 10.0, "status": "SolverConverged"},
//!                          {"objective": null, "status": "Failed"}]}"#;
//! let spec = sbmlsim_fitplots::build("waterfall", input).expect("a waterfall");
//! let figure = sbmlsim_plot::parse(&spec).expect("a figure the renderer reads");
//! assert!(sbmlsim_plot::render_svg(&figure).starts_with("<svg"));
//! ```

mod agreement;
mod bands;
mod build;
mod correlation;
pub mod input;
mod matrix;
mod observables;
mod parameters;
mod points;
mod profiles;
mod residuals;
mod runs;
mod samples;
mod sensitivity;

pub use agreement::{bland_altman, goodness_of_fit};
pub use bands::prediction_bands;
pub use correlation::correlation;
pub use observables::observables;
pub use parameters::parameters;
pub use profiles::profiles;
pub use residuals::{cost_bar, residual_boxplot};
pub use runs::{traces, waterfall};
pub use samples::{chains, marginals, pairs};
pub use sbmlsim_plot::Figure;
pub use sensitivity::{sensitivity, sensitivity_matrix};

use serde::de::DeserializeOwned;

/// The names of the builders, which [`build`] takes.
pub const PLOTS: [&str; 16] = [
    "waterfall",
    "traces",
    "goodness_of_fit",
    "bland_altman",
    "residual_boxplot",
    "cost_bar",
    "parameters",
    "observables",
    "prediction_bands",
    "profiles",
    "correlation",
    "sensitivity",
    "sensitivity_matrix",
    "chains",
    "marginals",
    "pairs",
];

/// Why a plot is not built.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FitPlotError {
    /// No builder has the name.
    #[error("no fit plot is named '{0}', the plots are {plots}", plots = PLOTS.join(", "))]
    UnknownPlot(String),
    /// The input is no JSON of the input of the builder.
    #[error("the input of '{plot}' is wrong at {path}: {message}")]
    Input {
        /// The builder.
        plot: String,
        /// The path of the field, e.g. `runs[2].objective`.
        path: String,
        /// What is wrong.
        message: String,
    },
    /// The input is read but inconsistent, e.g. arrays of different lengths.
    #[error("the input of '{plot}' is wrong: {message}")]
    Inconsistent {
        /// The builder.
        plot: String,
        /// What is wrong.
        message: String,
    },
    /// The spec built is refused by the renderer, a bug of a builder.
    #[error("the figure of '{plot}' is refused by the renderer at {path}: {message}")]
    Spec {
        /// The builder.
        plot: String,
        /// The path of the field.
        path: String,
        /// What is wrong.
        message: String,
    },
}

/// What a builder gives: the figure, or what is inconsistent in its input.
pub type Built = Result<Figure, String>;

/// Reads the input of a builder from JSON text.
fn read<T: DeserializeOwned>(plot: &str, input: &str) -> Result<T, FitPlotError> {
    let mut de = serde_json::Deserializer::from_str(input);
    serde_path_to_error::deserialize(&mut de).map_err(|e| FitPlotError::Input {
        plot: plot.to_owned(),
        path: e.path().to_string(),
        message: e.inner().to_string(),
    })
}

/// Builds the figure of a builder of [`PLOTS`] from its input of JSON text.
///
/// # Errors
///
/// An unknown name, an input which is not read or is inconsistent.
pub fn figure(plot: &str, input: &str) -> Result<Figure, FitPlotError> {
    let built = match plot {
        "waterfall" => waterfall(&read(plot, input)?),
        "traces" => traces(&read(plot, input)?),
        "goodness_of_fit" => goodness_of_fit(&read(plot, input)?),
        "bland_altman" => bland_altman(&read(plot, input)?),
        "residual_boxplot" => residual_boxplot(&read(plot, input)?),
        "cost_bar" => cost_bar(&read(plot, input)?),
        "parameters" => parameters(&read(plot, input)?),
        "observables" => observables(&read(plot, input)?),
        "prediction_bands" => prediction_bands(&read(plot, input)?),
        "profiles" => profiles(&read(plot, input)?),
        "correlation" => correlation(&read(plot, input)?),
        "sensitivity" => sensitivity(&read(plot, input)?),
        "sensitivity_matrix" => sensitivity_matrix(&read(plot, input)?),
        "chains" => chains(&read(plot, input)?),
        "marginals" => marginals(&read(plot, input)?),
        "pairs" => pairs(&read(plot, input)?),
        other => return Err(FitPlotError::UnknownPlot(other.to_owned())),
    };
    built.map_err(|message| FitPlotError::Inconsistent {
        plot: plot.to_owned(),
        message,
    })
}

/// Builds the spec of a builder of [`PLOTS`] from its input, both JSON text.
///
/// The spec is checked by the parser of the renderer, so a spec which is given is one the
/// renderer draws.
///
/// # Errors
///
/// An unknown name, an input which is not read or is inconsistent.
pub fn build(plot: &str, input: &str) -> Result<String, FitPlotError> {
    let figure = figure(plot, input)?;
    let spec = serde_json::to_string(&figure).expect("a figure is JSON");
    sbmlsim_plot::parse(&spec).map_err(|e| FitPlotError::Spec {
        plot: plot.to_owned(),
        path: e.path,
        message: e.message,
    })?;
    Ok(spec)
}
