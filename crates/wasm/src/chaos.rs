//! The polynomial chaos expansion (`sbmlsim-chaos`) in a browser: every function of
//! `sbmlsim_core.chaos` of python, which `js/chaos.mjs` calls by its name.
//!
//! One call of the C ABI, `chaos_call(request, request_len, values, values_len, out)`, runs a
//! function as `stats_call` of [`crate::stats`] does: the request is the UTF-8 JSON of
//! `{"function": <the name of python>, <its arguments by their names of python>...}`, the values
//! the little-endian bytes of the doubles of its arrays (the points, the values, the
//! coefficients and the multi-indices, whose doubles are integers), which the JSON refers to as
//! `{"at": <the index in the values>, "shape": [...]}`, an integer the string of its digits and
//! the names of the parameters a JSON array of strings. The call writes four words to `out`:
//! for a result 1 and the JSON of the answer and the bytes of its doubles in the same form (the
//! multi-indices, the counts and the degrees JSON integers); for an error 0 and the JSON of
//! `{"kind": "ValueError" | "TypeError", "message": ...}`. Every function runs on one thread,
//! whose values are the ones of any number of threads natively. `{"function": "constants"}`
//! gives the constants of `sbmlsim_core.chaos`.

use serde::Deserialize;
use serde_json::{Value, json};

use sbmlsim_chaos::{
    Basis, ChaosError, FitOptions, MAX_TERMS, POINTS_PER_TERM, RANK_TOLERANCE, binding,
};

pub use crate::doubles::{Answer, Failure};
use crate::doubles::{Doubles, Integer, Out, Values, arguments, request_of, run_call, type_error};

impl From<ChaosError> for Failure {
    fn from(error: ChaosError) -> Self {
        Self {
            kind: "ValueError",
            message: error.to_string(),
        }
    }
}

/// The multi-indices of the doubles of a request: integers, their shape.
fn integers(v: &Values, doubles: &Doubles) -> Result<(Vec<i64>, Vec<usize>), Failure> {
    let (values, shape) = v.array(doubles)?;
    let integers = values
        .iter()
        .map(|&x| {
            #[allow(clippy::cast_possible_truncation)]
            let integer = x as i64;
            #[allow(clippy::cast_precision_loss)]
            if integer as f64 == x {
                Ok(integer)
            } else {
                Err(type_error(format!(
                    "the multi-indices are integers, not {x}"
                )))
            }
        })
        .collect::<Result<_, _>>()?;
    Ok((integers, shape.to_vec()))
}

/// The multi-indices of a basis as JSON, a row of integers per term.
fn multi_indices(basis: &Basis) -> Value {
    let dense = basis.multi_indices();
    let rows: Vec<&[u32]> = dense
        .chunks(basis.inputs().max(1))
        .take(basis.len())
        .collect();
    json!(rows)
}

// The arguments of the functions, by their names of python.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expansion {
    d: Integer,
    degree: Integer,
    q: Option<Doubles>,
    max_interaction: Option<Integer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Supported {
    n: Integer,
    terms: Integer,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DesignMatrix {
    u: Doubles,
    multi_indices: Doubles,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Predict {
    u: Doubles,
    multi_indices: Doubles,
    coefficients: Doubles,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fit {
    u: Doubles,
    y: Doubles,
    degree: Option<Integer>,
    q: Option<Doubles>,
    max_interaction: Option<Integer>,
    parameters: Option<Vec<String>>,
}

/// Runs the function a request names on the doubles of `values`: the answer as its JSON and
/// its doubles.
///
/// # Errors
///
/// The error of the function with the class of its exception and its message, and a
/// `TypeError` of a request the binding cannot read.
pub fn call(request: &[u8], values: &[u8]) -> Result<Answer, Failure> {
    let (function, request) = request_of(request)?;
    let function = function.as_str();
    let v = Values::of(values)?;
    let mut out = Out::default();
    let json = match function {
        "constants" => json!({
            "MAX_TERMS": MAX_TERMS,
            "POINTS_PER_TERM": out.number(POINTS_PER_TERM),
            "RANK_TOLERANCE": out.number(RANK_TOLERANCE),
        }),
        "expansion" => {
            let a: Expansion = arguments(function, request)?;
            let max_interaction = a.max_interaction.as_ref().map(Integer::i64).transpose()?;
            let basis = binding::expansion(
                a.d.i64()?,
                a.degree.i64()?,
                v.number_or(a.q.as_ref(), 1.0)?,
                max_interaction,
            )?;
            multi_indices(&basis)
        }
        "supported" => {
            let a: Supported = arguments(function, request)?;
            json!(binding::supported(a.n.i64()?, a.terms.i64()?))
        }
        "design_matrix" => {
            let a: DesignMatrix = arguments(function, request)?;
            let (u, u_shape) = v.array(&a.u)?;
            let (multi, multi_shape) = integers(&v, &a.multi_indices)?;
            let (matrix, shape) = binding::design_matrix(u, u_shape, &multi, &multi_shape, 1)?;
            out.array(matrix, &shape)
        }
        "predict" => {
            let a: Predict = arguments(function, request)?;
            let (u, u_shape) = v.array(&a.u)?;
            let (multi, multi_shape) = integers(&v, &a.multi_indices)?;
            let (coefficients, coefficients_shape) = v.array(&a.coefficients)?;
            let (predicted, shape) = binding::predict(
                u,
                u_shape,
                &multi,
                &multi_shape,
                coefficients,
                coefficients_shape,
                1,
            )?;
            out.array(predicted, &shape)
        }
        "fit" => {
            let a: Fit = arguments(function, request)?;
            let (u, u_shape) = v.array(&a.u)?;
            let (y, y_shape) = v.array(&a.y)?;
            let options = FitOptions {
                degree: a.degree.as_ref().map_or(Ok(5), Integer::i64)?,
                q: v.number_or(a.q.as_ref(), 1.0)?,
                max_interaction: a.max_interaction.as_ref().map(Integer::i64).transpose()?,
                parameters: a.parameters,
                threads: 1,
            };
            let chaos = binding::fit(u, u_shape, y, y_shape, &options)?;
            let (d, terms, elements) = (chaos.basis.inputs(), chaos.basis.len(), chaos.elements);
            let candidates = chaos.candidates();
            let (first, total, second) = (
                chaos.first_order(),
                chaos.total_order(),
                chaos.second_order(),
            );
            let (mean, variance) = (chaos.mean(), chaos.variance());
            json!({
                "parameters": chaos.parameters,
                "multi_indices": multi_indices(&chaos.basis),
                "counts": chaos.counts,
                "coefficients": out.array(chaos.coefficients, &[terms, elements]),
                "loo": out.vector(chaos.loo),
                "degree": chaos.degree,
                "candidate_loo": out.array(chaos.candidate_loo, &[candidates, elements]),
                "first_order": out.array(first, &[d, elements]),
                "total_order": out.array(total, &[d, elements]),
                "second_order": out.array(second, &[d, d, elements]),
                "mean": out.vector(mean),
                "variance": out.vector(variance),
            })
        }
        _ => {
            return Err(type_error(format!(
                "sbmlsim_core.chaos has no function {function:?}"
            )));
        }
    };
    Ok(Answer {
        json: json.to_string(),
        values: out.0,
    })
}

/// [`call`] of the C ABI: writes the JSON of the answer and the little-endian bytes of its
/// doubles to the four words at `out` and gives 1, or the JSON of the error (`kind`,
/// `message`), no values and 0.
///
/// # Safety
///
/// `request` is a buffer of [`crate::allocate`] of `request_len` bytes, `values` one of
/// `values_len` bytes (or null of none) and `out` four words of the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn chaos_call(
    request: *const u8,
    request_len: usize,
    values: *const u8,
    values_len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { run_call(call, request, request_len, values, values_len, out) }
}
