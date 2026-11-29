//! What the calls of the analyses share (`stats_call` of [`crate::stats`], `sampling_call` of
//! [`crate::sampling`], `sensitivity_call` of [`crate::sensitivity`] and `chaos_call` of
//! [`crate::chaos`]): the doubles of a request and of an answer, which cross the boundary as the
//! little-endian bytes of their bits and are referred to from the JSON as `{"at", "shape"}`, the
//! integers of a request as the strings of their digits, the arguments of a function, the answer
//! and the error of a call and the call of the C ABI.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::{bytes, give};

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

    /// The doubles of an array of any shape, in the order numpy ravels it.
    #[cfg(any(feature = "stats", feature = "sampling", feature = "sensitivity"))]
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

    #[cfg(any(feature = "stats", feature = "sensitivity", feature = "chaos"))]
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
    #[cfg(any(feature = "stats", feature = "sampling", feature = "chaos"))]
    pub(crate) fn vector(&mut self, values: Vec<f64>) -> Value {
        let n = values.len();
        self.array(values, &[n])
    }

    /// A double alone.
    pub(crate) fn number(&mut self, x: f64) -> Value {
        self.array(vec![x], &[])
    }
}

/// An integer of the request, from the string of its digits.
#[cfg(any(feature = "stats", feature = "sensitivity", feature = "chaos"))]
#[derive(Deserialize)]
#[serde(try_from = "String")]
pub(crate) struct Integer(pub(crate) i128);

#[cfg(any(feature = "stats", feature = "sensitivity", feature = "chaos"))]
impl TryFrom<String> for Integer {
    type Error = String;

    fn try_from(digits: String) -> Result<Self, String> {
        digits
            .parse()
            .map(Self)
            .map_err(|_| format!("{digits:?} is not an integer"))
    }
}

#[cfg(any(feature = "stats", feature = "sensitivity", feature = "chaos"))]
impl Integer {
    /// The integer as an `i64`, which every integer argument of python is but a seed.
    pub(crate) fn i64(&self) -> Result<i64, Failure> {
        i64::try_from(self.0)
            .map_err(|_| type_error(format!("the integer {} is out of range", self.0)))
    }
}

/// The arguments of a function, the fields of its request but `function`.
pub(crate) fn arguments<T: DeserializeOwned>(
    function: &str,
    request: Map<String, Value>,
) -> Result<T, Failure> {
    serde_json::from_value(Value::Object(request))
        .map_err(|error| type_error(format!("{function}(): {error}")))
}

/// The function a request names and its other fields.
#[cfg(any(feature = "sampling", feature = "sensitivity", feature = "chaos"))]
pub(crate) fn request_of(request: &[u8]) -> Result<(String, Map<String, Value>), Failure> {
    let request: Value = serde_json::from_slice(request)
        .map_err(|error| type_error(format!("the request is no JSON: {error}")))?;
    let Value::Object(mut request) = request else {
        return Err(type_error("the request is no JSON object"));
    };
    match request.remove("function") {
        Some(Value::String(function)) => Ok((function, request)),
        _ => Err(type_error("the request names no function")),
    }
}

/// Runs `call` of the C ABI: writes the JSON of the answer and the little-endian bytes of its
/// doubles to the four words at `out` and gives 1, or the JSON of the error (`kind`,
/// `message`), no values and 0.
///
/// # Safety
///
/// `request` is a buffer of [`crate::allocate`] of `request_len` bytes, `values` one of
/// `values_len` bytes (or null of none) and `out` four words of the caller.
pub(crate) unsafe fn run_call(
    call: fn(&[u8], &[u8]) -> Result<Answer, Failure>,
    request: *const u8,
    request_len: usize,
    values: *const u8,
    values_len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    let (request, values) = unsafe { (bytes(request, request_len), bytes(values, values_len)) };
    let (status, text, values) = match call(request, values) {
        Ok(answer) => {
            let bytes: Vec<u8> = answer.values.iter().flat_map(|x| x.to_le_bytes()).collect();
            (1, answer.json, bytes)
        }
        Err(failure) => (
            0,
            json!({ "kind": failure.kind, "message": failure.message }).to_string(),
            Vec::new(),
        ),
    };
    // SAFETY: the caller gives four words of its own memory
    unsafe {
        give(text.into_bytes(), out);
        give(values, out.add(2));
    }
    status
}
