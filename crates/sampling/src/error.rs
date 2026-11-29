//! The error of the crate: the message of the exception sbmlsim raised and its kind, the class
//! of that exception.

use sbmlsim_stats::StatsError;

/// An error of the arguments of a function: its kind and the message of the exception sbmlsim
/// raised, which names a distribution as python writes it (`repr`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct SamplingError {
    /// The class of the exception sbmlsim raised, set where the error is made.
    pub kind: ErrorKind,
    /// The message of the exception of sbmlsim.
    pub message: String,
}

impl SamplingError {
    /// An error of the kind with the message.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// An error sbmlsim raises as a `ValueError`, the kind of most errors.
    pub fn value(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Value, message)
    }

    /// An error of an argument of a type sbmlsim does not take, a `TypeError`.
    pub fn r#type(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Type, message)
    }
}

/// The kind of a [`SamplingError`], the class of the exception sbmlsim raised for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// `ValueError`, of an argument sbmlsim refuses.
    Value,
    /// `TypeError`, of an argument of a type sbmlsim does not take, e.g. an unknown field of a
    /// distribution, which its class refuses as an unexpected keyword argument.
    Type,
    /// `OverflowError`, of a power or an exponential of python past the largest double.
    Overflow,
    /// `ZeroDivisionError`, of a division by zero of a statistic of `sbmlsim-stats`.
    ZeroDivision,
    /// `IndexError`, of a statistic of `sbmlsim-stats` which indexes draws by a mask.
    Index,
}

impl ErrorKind {
    /// The name of the class of the exception of python.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Value => "ValueError",
            Self::Type => "TypeError",
            Self::Overflow => "OverflowError",
            Self::ZeroDivision => "ZeroDivisionError",
            Self::Index => "IndexError",
        }
    }
}

impl From<StatsError> for SamplingError {
    fn from(error: StatsError) -> Self {
        // the class of the exception the statistic raises in python, which sbmlsim let through
        let kind = match error.kind {
            sbmlsim_stats::ErrorKind::Value => ErrorKind::Value,
            sbmlsim_stats::ErrorKind::Overflow => ErrorKind::Overflow,
            sbmlsim_stats::ErrorKind::ZeroDivision => ErrorKind::ZeroDivision,
            sbmlsim_stats::ErrorKind::Index => ErrorKind::Index,
        };
        Self::new(kind, error.message)
    }
}

/// The result of a function of the crate.
pub type Result<T> = std::result::Result<T, SamplingError>;
