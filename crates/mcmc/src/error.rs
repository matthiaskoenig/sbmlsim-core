//! The errors of a sampling.

use thiserror::Error;

/// What a sampler refuses.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum McmcError {
    /// Settings, starts or bounds which are refused.
    #[error("{0}")]
    Invalid(String),
    /// Densities which are not the ones of the points asked for: a tell without an ask, of
    /// another number of densities, or a start of no finite density.
    #[error("{0}")]
    Told(String),
}

/// The result of a sampling.
pub type Result<T> = std::result::Result<T, McmcError>;
