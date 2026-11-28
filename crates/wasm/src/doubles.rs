//! What the calls of the analyses share (`stats_call` of [`crate::stats`] and `sampling_call` of
//! [`crate::sampling`]): the doubles of a request and of an answer, which cross the boundary as
//! the little-endian bytes of their bits and are referred to from the JSON as `{"at", "shape"}`,
//! the answer and the error of a call.

use serde::Deserialize;
use serde_json::{Value, json};

/// The error of a call: the name of the class of the exception of python (the kind of the error
/// of the crate of the call, or `TypeError` of a request the binding cannot read) and its
/// message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The name of the kind: `ValueError`, `OverflowError`, `ZeroDivisionError`,
    /// `IndexError` or `TypeError`.
    pub kind: &'static str,
    /// The message.
    pub message: String,
}

/// A request the binding cannot read.
pub(crate) fn type_error(message: impl Into<String>) -> Failure {
    Failure {
        kind: "TypeError",
        message: message.into(),
    }
}

/// The answer of a call: the JSON and the doubles it refers to.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// The JSON of the answer, every double an `{"at", "shape"}` of [`Answer::values`].
    pub json: String,
    /// The doubles of the answer.
    pub values: Vec<f64>,
}

/// A double or an array of doubles of the request: its index in the values and its shape.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Doubles {
    pub(crate) at: usize,
    pub(crate) shape: Vec<usize>,
}

/// The most dimensions of an array of numpy.
const MAX_DIMENSIONS: usize = 64;

/// The doubles of a request.
pub(crate) struct Values(Vec<f64>);

impl Values {
    /// The doubles of the little-endian bytes.
    pub(crate) fn of(bytes: &[u8]) -> Result<Self, Failure> {
        if !bytes.len().is_multiple_of(8) {
            return Err(type_error(format!(
                "the values are {} bytes, not a multiple of 8",
                bytes.len()
            )));
        }
        Ok(Self(
            bytes
                .as_chunks::<8>()
                .0
                .iter()
                .map(|&chunk| f64::from_le_bytes(chunk))
                .collect(),
        ))
    }

    /// The doubles of an array of the request and its shape.
    pub(crate) fn array<'a>(
        &'a self,
        doubles: &'a Doubles,
    ) -> Result<(&'a [f64], &'a [usize]), Failure> {
        // the dimensions numpy holds, which bounds the recursion of a message of nested lists
        if doubles.shape.len() > MAX_DIMENSIONS {
            return Err(Failure {
                kind: "ValueError",
                message: format!(
                    "maximum supported dimension for an ndarray is currently {MAX_DIMENSIONS}, found {}",
                    doubles.shape.len()
                ),
            });
        }
        let len = doubles
            .shape
            .iter()
            .try_fold(1_usize, |len, &n| len.checked_mul(n));
        let end = len.and_then(|len| doubles.at.checked_add(len));
        match end {
            Some(end) if end <= self.0.len() => Ok((&self.0[doubles.at..end], &doubles.shape)),
            _ => Err(type_error(format!(
                "the array at {} of the shape {:?} is past the {} values",
                doubles.at,
                doubles.shape,
                self.0.len()
            ))),
        }
    }

    #[cfg(feature = "stats")]
    /// The doubles of an array of any shape, in the order numpy ravels it.
    pub(crate) fn vector<'a>(&'a self, doubles: &'a Doubles) -> Result<&'a [f64], Failure> {
        Ok(self.array(doubles)?.0)
    }

    /// A double alone.
    pub(crate) fn number(&self, doubles: &Doubles) -> Result<f64, Failure> {
        match self.array(doubles)? {
            (&[x], []) => Ok(x),
            (_, shape) => Err(type_error(format!(
                "a number is a double of the shape [], not {shape:?}"
            ))),
        }
    }

    #[cfg(feature = "stats")]
    /// A double alone which may be absent, the default then.
    pub(crate) fn number_or(
        &self,
        doubles: Option<&Doubles>,
        default: f64,
    ) -> Result<f64, Failure> {
        doubles.map_or(Ok(default), |doubles| self.number(doubles))
    }

    #[cfg(feature = "stats")]
    /// Booleans of any shape, `np.asarray(values, dtype=bool)`: a value which is not zero is
    /// true, a not a number included.
    pub(crate) fn booleans(&self, doubles: &Doubles) -> Result<Vec<bool>, Failure> {
        Ok(self.vector(doubles)?.iter().map(|&x| x != 0.0).collect())
    }
}

/// The answer under construction: its doubles.
#[derive(Default)]
pub(crate) struct Out(pub(crate) Vec<f64>);

impl Out {
    /// An array of the shape, as `{"at", "shape"}` of the doubles of the answer.
    pub(crate) fn array(&mut self, values: Vec<f64>, shape: &[usize]) -> Value {
        let at = self.0.len();
        self.0.extend(values);
        json!({ "at": at, "shape": shape })
    }

    /// A vector.
    #[cfg(feature = "stats")]
    pub(crate) fn vector(&mut self, values: Vec<f64>) -> Value {
        let n = values.len();
        self.array(values, &[n])
    }

    /// A double alone.
    pub(crate) fn number(&mut self, x: f64) -> Value {
        self.array(vec![x], &[])
    }
}
