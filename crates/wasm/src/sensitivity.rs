//! The global sensitivity analysis (`sbmlsim-sensitivity`) in a browser: every function of
//! `sbmlsim_core.sensitivity` of python, which `js/sensitivity.mjs` calls by its name.
//!
//! One call of the C ABI, `sensitivity_call(request, request_len, values, values_len, out)`,
//! runs a function as `stats_call` of [`crate::stats`] does: the request is the UTF-8 JSON of
//! `{"function": <the name of python>, <its arguments by their names of python>...}`, the values
//! the little-endian bytes of the doubles of its arrays, which the JSON refers to as `{"at":
//! <the index in the values>, "shape": [...]}`, an integer and a seed the string of its digits,
//! a flag a JSON boolean and the kind of a classification its name. The given resamples of a
//! bootstrap are doubles which are integers. The call writes four words to `out`: for a result
//! 1 and the JSON of the answer and the bytes of its doubles in the same form (a matrix
//! `{"at", "shape"}`, a dictionary of indices a JSON object of them); for an error 0 and the
//! JSON of `{"kind": <the class of the exception of python>, "message": ...}`. Every function
//! runs on one thread, whose values are the ones of any number of threads natively.
//! `{"function": "constants"}` gives the constants of `sbmlsim_core.sensitivity`.

use serde::Deserialize;
use serde_json::{Value, json};

use sbmlsim_sensitivity::binding::{self, BootstrapArguments};
use sbmlsim_sensitivity::{Classification, Matrix, SensitivityError, classify, symbols};

pub use crate::doubles::{Answer, Failure};
use crate::doubles::{Doubles, Integer, Out, Values, arguments, request_of, run_call, type_error};

impl From<SensitivityError> for Failure {
    fn from(error: SensitivityError) -> Self {
        Self {
            kind: "ValueError",
            message: error.0,
        }
    }
}

/// The level of the intervals of a bootstrap without one.
const CONF_LEVEL: f64 = 0.95;

/// A seed of the request: an integer of `[0, 2^64)`, the error of python of another one.
fn seed(integer: &Integer) -> Result<u64, Failure> {
    u64::try_from(integer.0).map_err(|_| {
        Failure::from(SensitivityError(format!(
            "A seed is an integer of [0, 2^64), not {}.",
            integer.0
        )))
    })
}

/// A seed which may be absent.
fn seed_or_none(integer: Option<&Integer>) -> Result<Option<u64>, Failure> {
    integer.map(seed).transpose()
}

/// An integer which may be absent, the default then.
fn integer_or(integer: Option<&Integer>, default: i64) -> Result<i64, Failure> {
    integer.map_or(Ok(default), Integer::i64)
}

/// A count of points to skip, an integer of `u64`.
fn skip(integer: Option<&Integer>) -> Result<u64, Failure> {
    integer.map_or(Ok(0), |skip| {
        u64::try_from(skip.0)
            .map_err(|_| type_error(format!("the skip {} is out of range", skip.0)))
    })
}

/// A matrix of a result as `{"at", "shape"}`.
fn matrix(out: &mut Out, matrix: Matrix) -> Value {
    out.array(matrix.data, &[matrix.rows, matrix.columns])
}

/// The given resamples of the doubles of a request: integers, their shape.
fn given(v: &Values, doubles: &Doubles) -> Result<(Vec<i64>, Vec<usize>), Failure> {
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
                Err(type_error(format!("the resamples are integers, not {x}")))
            }
        })
        .collect::<Result<_, _>>()?;
    Ok((integers, shape.to_vec()))
}

/// The classification of its name, `sensitivity` without one.
fn classification(kind: Option<&str>) -> Result<Classification, Failure> {
    Ok(Classification::parse(kind.unwrap_or("sensitivity"))?)
}

// The arguments of the functions, by their names of python.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SobolSequence {
    d: Integer,
    n: Integer,
    seed: Option<Integer>,
    skip: Option<Integer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Saltelli {
    d: Integer,
    n: Integer,
    seed: Option<Integer>,
    second_order: Option<bool>,
    skip: Option<Integer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FastSample {
    d: Integer,
    n: Integer,
    m: Option<Integer>,
    seed: Option<Integer>,
    phases: Option<Doubles>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MorrisSample {
    d: Integer,
    trajectories: Integer,
    levels: Option<Integer>,
    seed: Integer,
}

/// The arguments of the bootstrap of an estimator, fields of its arguments.
struct Bootstrap<'a> {
    conf_level: Option<&'a Doubles>,
    num_resamples: Option<&'a Integer>,
    seed: Option<&'a Integer>,
    resamples: Option<&'a Doubles>,
}

/// The bootstrap of the arguments of an estimator.
macro_rules! bootstrap_of {
    ($a:expr) => {
        Bootstrap {
            conf_level: $a.conf_level.as_ref(),
            num_resamples: $a.num_resamples.as_ref(),
            seed: $a.seed.as_ref(),
            resamples: $a.resamples.as_ref(),
        }
    };
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SobolIndices {
    y: Doubles,
    d: Integer,
    second_order: Option<bool>,
    conf_level: Option<Doubles>,
    num_resamples: Option<Integer>,
    seed: Option<Integer>,
    resamples: Option<Doubles>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FastIndices {
    y: Doubles,
    d: Integer,
    m: Option<Integer>,
    conf_level: Option<Doubles>,
    num_resamples: Option<Integer>,
    seed: Option<Integer>,
    resamples: Option<Doubles>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MorrisEffects {
    cube: Doubles,
    y: Doubles,
    levels: Option<Integer>,
    conf_level: Option<Doubles>,
    num_resamples: Option<Integer>,
    seed: Option<Integer>,
    resamples: Option<Doubles>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Classify {
    values: Doubles,
    kind: Option<String>,
}

/// Runs an estimator with the bootstrap of its arguments.
fn with_bootstrap<T>(
    v: &Values,
    bootstrap: &Bootstrap<'_>,
    estimate: impl FnOnce(&BootstrapArguments<'_>) -> Result<T, SensitivityError>,
) -> Result<T, Failure> {
    let conf_level = v.number_or(bootstrap.conf_level, CONF_LEVEL)?;
    let num_resamples = bootstrap.num_resamples.map(Integer::i64).transpose()?;
    let seed = seed_or_none(bootstrap.seed)?;
    let given = bootstrap
        .resamples
        .map(|doubles| given(v, doubles))
        .transpose()?;
    let arguments = BootstrapArguments {
        conf_level,
        num_resamples,
        seed,
        resamples: given
            .as_ref()
            .map(|(values, shape)| (values.as_slice(), shape.as_slice())),
    };
    Ok(estimate(&arguments)?)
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
        "constants" => {
            let classes: serde_json::Map<String, Value> =
                [Classification::Sensitivity, Classification::Uncertainty]
                    .into_iter()
                    .map(|c| {
                        let classes: Vec<Value> = c
                            .classes()
                            .iter()
                            .map(|&(name, bound)| json!([name, out.number(bound)]))
                            .collect();
                        (c.name().to_owned(), Value::Array(classes))
                    })
                    .collect();
            json!({ "CLASSES": classes })
        }
        "sobol_sequence" => {
            let a: SobolSequence = arguments(function, request)?;
            let points = binding::sobol_sequence(
                a.d.i64()?,
                a.n.i64()?,
                seed_or_none(a.seed.as_ref())?,
                skip(a.skip.as_ref())?,
            )?;
            matrix(&mut out, points)
        }
        "saltelli" => {
            let a: Saltelli = arguments(function, request)?;
            let points = binding::saltelli(
                a.d.i64()?,
                a.n.i64()?,
                a.second_order.unwrap_or(false),
                seed_or_none(a.seed.as_ref())?,
                skip(a.skip.as_ref())?,
            )?;
            matrix(&mut out, points)
        }
        "fast_sample" => {
            let a: FastSample = arguments(function, request)?;
            let phases = a.phases.as_ref().map(|p| v.vector(p)).transpose()?;
            let points = binding::fast_sample(
                a.d.i64()?,
                a.n.i64()?,
                integer_or(a.m.as_ref(), 4)?,
                seed_or_none(a.seed.as_ref())?,
                phases,
            )?;
            matrix(&mut out, points)
        }
        "morris_sample" => {
            let a: MorrisSample = arguments(function, request)?;
            let points = binding::morris_sample(
                a.d.i64()?,
                a.trajectories.i64()?,
                integer_or(a.levels.as_ref(), 4)?,
                seed(&a.seed)?,
            )?;
            matrix(&mut out, points)
        }
        "sobol_indices" => {
            let a: SobolIndices = arguments(function, request)?;
            let (y, shape) = v.array(&a.y)?;
            let d = a.d.i64()?;
            let second_order = a.second_order.unwrap_or(false);
            let indices = with_bootstrap(&v, &bootstrap_of!(a), |bootstrap| {
                binding::sobol_indices(y, shape, d, second_order, bootstrap, 1)
            })?;
            let mut answer = json!({
                "S1": matrix(&mut out, indices.s1),
                "S1_conf": matrix(&mut out, indices.s1_conf),
                "ST": matrix(&mut out, indices.st),
                "ST_conf": matrix(&mut out, indices.st_conf),
            });
            if let (Some(s2), Some(s2_conf)) = (indices.s2, indices.s2_conf) {
                let d = s2.rows.isqrt();
                answer["S2"] = out.array(s2.data, &[d, d, s2.columns]);
                answer["S2_conf"] = out.array(s2_conf.data, &[d, d, s2_conf.columns]);
            }
            answer
        }
        "fast_indices" => {
            let a: FastIndices = arguments(function, request)?;
            let (y, shape) = v.array(&a.y)?;
            let (d, m) = (a.d.i64()?, integer_or(a.m.as_ref(), 4)?);
            let indices = with_bootstrap(&v, &bootstrap_of!(a), |bootstrap| {
                binding::fast_indices(y, shape, d, m, bootstrap, 1)
            })?;
            json!({
                "S1": matrix(&mut out, indices.s1),
                "S1_conf": matrix(&mut out, indices.s1_conf),
                "ST": matrix(&mut out, indices.st),
                "ST_conf": matrix(&mut out, indices.st_conf),
            })
        }
        "morris_effects" => {
            let a: MorrisEffects = arguments(function, request)?;
            let (cube, cube_shape) = v.array(&a.cube)?;
            let (y, shape) = v.array(&a.y)?;
            let levels = integer_or(a.levels.as_ref(), 4)?;
            let effects = with_bootstrap(&v, &bootstrap_of!(a), |bootstrap| {
                binding::morris_effects(cube, cube_shape, y, shape, levels, bootstrap, 1)
            })?;
            json!({
                "mu": matrix(&mut out, effects.mu),
                "mu_star": matrix(&mut out, effects.mu_star),
                "sigma": matrix(&mut out, effects.sigma),
                "mu_star_conf": matrix(&mut out, effects.mu_star_conf),
            })
        }
        "classify" => {
            let a: Classify = arguments(function, request)?;
            let classification = classification(a.kind.as_deref())?;
            json!(classify(v.vector(&a.values)?, classification))
        }
        "classification_symbols" => {
            let a: Classify = arguments(function, request)?;
            let classification = classification(a.kind.as_deref())?;
            json!(symbols(v.vector(&a.values)?, classification))
        }
        _ => {
            return Err(type_error(format!(
                "sbmlsim_core.sensitivity has no function {function:?}"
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
pub unsafe extern "C" fn sensitivity_call(
    request: *const u8,
    request_len: usize,
    values: *const u8,
    values_len: usize,
    out: *mut usize,
) -> u32 {
    // SAFETY: the buffers are the caller's, as documented
    unsafe { run_call(call, request, request_len, values, values_len, out) }
}
