//! The errors of the planner of a fit.

use thiserror::Error;

/// The kind of a [`FitProblemError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// A document which is no document of `fitproblem/1`, or whose parts do not fit together.
    Document,
    /// A model the document names which the host did not give, or which does not fit it.
    Model,
    /// A problem the engine does not fit, by the code of its gap (`fit_core.gaps_of` of
    /// sbmlsim): the error names every gap of the problem.
    Gap,
    /// A request which needs what this planner does not do, e.g. a formula at a change which
    /// is folded by a simulation of the segment before it.
    Unsupported,
    /// An analysis of a fit which is not defined at its inputs, e.g. a posterior of a direction
    /// neither the data nor the priors constrain, or whose evaluation failed in the engine.
    Analysis,
}

impl ErrorKind {
    /// The name of the kind, as the bindings write it.
    pub fn name(self) -> &'static str {
        match self {
            ErrorKind::Document => "document",
            ErrorKind::Model => "model",
            ErrorKind::Gap => "gap",
            ErrorKind::Unsupported => "unsupported",
            ErrorKind::Analysis => "analysis",
        }
    }
}

/// A gap of a problem: what keeps the problem out of the fit of the engine, by its code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    /// The code of the gap, the one of sbmlsim (`loss_function`, `residual`, `parameter`,
    /// `weights`, `observable`, `change_value`, `parameter_value`, `objective`).
    pub code: String,
    /// What the gap is, in words.
    pub message: String,
}

impl Gap {
    /// A gap of a code.
    pub fn new(code: &str, message: impl Into<String>) -> Gap {
        Gap {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

/// An error of the planner of a fit.
#[derive(Debug, Clone, Error)]
#[error("{message}")]
pub struct FitProblemError {
    /// The kind.
    pub kind: ErrorKind,
    /// The message.
    pub message: String,
    /// The gaps of a problem the engine does not fit, empty for another kind.
    pub gaps: Vec<Gap>,
}

impl FitProblemError {
    /// An error of the kind with the message.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> FitProblemError {
        FitProblemError {
            kind,
            message: message.into(),
            gaps: Vec::new(),
        }
    }

    /// An error of the document.
    pub fn document(message: impl Into<String>) -> FitProblemError {
        FitProblemError::new(
            ErrorKind::Document,
            format!("The document fitproblem/1 {}.", message.into()),
        )
    }

    /// An error of a model.
    pub fn model(message: impl Into<String>) -> FitProblemError {
        FitProblemError::new(ErrorKind::Model, message)
    }

    /// An error of what the planner does not do.
    pub fn unsupported(message: impl Into<String>) -> FitProblemError {
        FitProblemError::new(ErrorKind::Unsupported, message)
    }

    /// An error of an analysis.
    pub fn analysis(message: impl Into<String>) -> FitProblemError {
        FitProblemError::new(ErrorKind::Analysis, message)
    }

    /// The refusal of a problem with gaps, which names every one of them.
    pub fn gaps(id: &str, gaps: Vec<Gap>) -> FitProblemError {
        let listed: Vec<String> = gaps
            .iter()
            .map(|g| format!("{}: {}", g.code, g.message))
            .collect();
        FitProblemError {
            kind: ErrorKind::Gap,
            message: format!(
                "'{id}': the engine does not fit the problem: {}.",
                listed.join("; ")
            ),
            gaps,
        }
    }
}

impl From<sbmlsim_scan::ScanError> for FitProblemError {
    fn from(err: sbmlsim_scan::ScanError) -> FitProblemError {
        FitProblemError::model(err.to_string())
    }
}
