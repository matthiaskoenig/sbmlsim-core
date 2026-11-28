//! The sampling (`sbmlsim-sampling`) in a browser: every function of `sbmlsim_core.sampling` of
//! python, which `js/sampling.mjs` calls by its name.
//!
//! The request `design/1` of `design` is its JSON: the distributions and the references read as
//! the doubles of JavaScript (every integer a float, as a distribution of `ppf`), the options,
//! the seed and the correlation as JSON has them (an integer of the JSON an integer, so `n: 8`
//! is the int python gives); a seed past the integers a double holds exactly is the string of
//! its decimal digits. The values and the coordinates of the answer are doubles, its record
//! JSON.
//!
//! One call of the C ABI, `sampling_call(request, request_len, values, values_len, out)`, runs a
//! function as `stats_call` of [`crate::stats`] does: the request is the UTF-8 JSON of
//! `{"function": <the name of python>, <its arguments by their names of python>...}` and the
//! values are the little-endian bytes of the doubles of the arguments, which the JSON refers to
//! as `{"at": <the index in the values>, "shape": [...]}`. A probability, a value, a bound of a
//! domain and an array of them cross as such doubles, so `NaN`, the infinities and `-0.0`
//! cross as their bits. A distribution is the JSON of its dictionary (`to_dict` of sbmlsim) and
//! a reference a JSON number or a quantity `{"value", "unit"}`, a double JSON cannot hold the
//! string `"inf"`, `"-inf"` or `"nan"`; a domain is `{"lower": <doubles>, "upper": <doubles>,
//! "values": <name>}`. Every number of JavaScript is a double, so an integer of the JSON of a
//! distribution is read as a float (python writes the float `1.0` into a message, the int `1`).
//!
//! The call writes four words to `out`: for a result 1 and the JSON of the answer and the bytes
//! of its doubles in the same form (a tuple of python an array, a dictionary of a distribution
//! its JSON); for an error 0 and the JSON of `{"kind": <the class of the exception of python>,
//! "message": ...}` and no values. The kind of a request the binding cannot read is
//! `TypeError`. `{"function": "constants"}` gives the constants of `sbmlsim_core.sampling`.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use sbmlsim_sampling::design::{
    CUBE_METHODS, DESIGN_CONTRACT, GENERATOR, METHODS, design, unit_cube,
};
use sbmlsim_sampling::distrib::{self, ARGUMENTS, MAX_SIGMA, UNCERTAINTY_DIMENSION};
use sbmlsim_sampling::distributions::Quantity;
use sbmlsim_sampling::distributions::TYPES;
use sbmlsim_sampling::domains::{self, DOMAIN, Domain, Values as ValueSet};
use sbmlsim_sampling::fit::{TAIL_POINTS, TAIL_RISE, draw_profile, profile_density};
use sbmlsim_sampling::iman_conover::MAX_REDRAWS;
use sbmlsim_sampling::{Datum, Distribution, EPS, Number, SamplingError};

pub use crate::doubles::{Answer, Failure};
use crate::doubles::{Doubles, Out, Values, type_error};
use crate::{bytes, give};

impl From<SamplingError> for Failure {
    fn from(error: SamplingError) -> Self {
        Self {
            kind: error.kind.name(),
            message: error.message,
        }
    }
}

/// The arguments of a function, the fields of its request but `function`.
fn arguments<T: DeserializeOwned>(
    function: &str,
    request: Map<String, Value>,
) -> Result<T, Failure> {
    serde_json::from_value(Value::Object(request))
        .map_err(|error| type_error(format!("{function}(): {error}")))
}

/// A value of JavaScript, whose every number is a double: an integer of its JSON is a float, so
/// a message writes `1.0` and not the `1` python writes of an int.
fn doubles(datum: &Datum) -> Datum {
    match datum {
        // an integer of JSON which a double of JavaScript wrote
        #[allow(clippy::cast_precision_loss)]
        Datum::Int(i) => Datum::Float(*i as f64),
        Datum::List(items) => Datum::List(items.iter().map(doubles).collect()),
        Datum::Map(entries) => Datum::Map(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), doubles(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// A distribution of its JSON.
fn distribution(datum: &Datum) -> Result<Distribution, Failure> {
    Ok(Distribution::from_datum(&doubles(datum))?)
}

/// A reference of its JSON, `None` without one.
fn reference(datum: Option<&Datum>) -> Result<Option<Number>, Failure> {
    match datum {
        None => Ok(None),
        Some(datum) => Ok(Number::from_datum(&doubles(datum))?),
    }
}

/// A request of `design/1` of JavaScript: its distributions and references as doubles, a seed of
/// the string of its digits as the integer.
fn design_request(datum: Datum) -> Datum {
    let fields = match seed_of_digits(datum) {
        Datum::Map(fields) => fields,
        other => return other,
    };
    Datum::Map(
        fields
            .into_iter()
            .map(|(key, value)| match key.as_str() {
                "distributions" | "references" => {
                    let value = doubles(&value);
                    (key, value)
                }
                _ => (key, value),
            })
            .collect(),
    )
}

/// The largest integer every double up to which holds exactly, `Number.MAX_SAFE_INTEGER`.
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// A record of JavaScript: the seed of its options of the string of its digits the integer.
fn record_request(record: Datum) -> Datum {
    let Datum::Map(fields) = record else {
        return record;
    };
    Datum::Map(
        fields
            .into_iter()
            .map(|(key, value)| match key.as_str() {
                "options" => (key, seed_of_digits(value)),
                _ => (key, value),
            })
            .collect(),
    )
}

/// The entry `seed` of a dictionary of the string of its digits as the integer.
fn seed_of_digits(datum: Datum) -> Datum {
    let Datum::Map(entries) = datum else {
        return datum;
    };
    Datum::Map(
        entries
            .into_iter()
            .map(|(key, value)| match (key.as_str(), value) {
                ("seed", Datum::Text(digits))
                    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) =>
                {
                    let value = digits
                        .parse::<i128>()
                        .map_or(Datum::Text(digits), Datum::Int);
                    (key, value)
                }
                (_, value) => (key, value),
            })
            .collect(),
    )
}

/// The JSON of a record for JavaScript: a seed past `Number.MAX_SAFE_INTEGER` the string of its
/// digits, which a double would round.
fn record_json(record: &Datum) -> Value {
    let mut json = record.to_json();
    if let Some(seed) = json.pointer_mut("/options/seed")
        && let Some(value) = seed.as_u64()
        && value > MAX_SAFE_INTEGER
    {
        *seed = Value::String(value.to_string());
    }
    json
}

/// The quantities of an answer of a design: target to `{values, unit}`, the values doubles.
fn quantities_json(out: &mut Out, entries: Vec<(String, Quantity)>) -> Value {
    Value::Array(
        entries
            .into_iter()
            .map(|(target, q)| json!([target, {"values": out.vector(q.values), "unit": q.unit}]))
            .collect(),
    )
}

/// A domain of the request.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DomainArgument {
    lower: Doubles,
    upper: Doubles,
    values: Option<String>,
}

impl DomainArgument {
    fn domain(&self, v: &Values) -> Result<Domain, Failure> {
        let values = match &self.values {
            None => ValueSet::Continuous,
            Some(name) => ValueSet::from_name(name)?,
        };
        Ok(Domain::new(
            v.number(&self.lower)?,
            v.number(&self.upper)?,
            values,
        )?)
    }
}

/// A domain as the JSON of its dictionary.
fn domain_json(out: &mut Out, domain: &Domain) -> Value {
    json!({
        "lower": out.number(domain.lower()),
        "upper": out.number(domain.upper()),
        "values": domain.values().name(),
    })
}

// The arguments of the functions, by their names of python.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Probabilities {
    distribution: Datum,
    u: Doubles,
    reference: Option<Datum>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Points {
    distribution: Datum,
    x: Doubles,
    reference: Option<Datum>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WithReference {
    distribution: Datum,
    reference: Option<Datum>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfDistribution {
    distribution: Datum,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Formula {
    formula: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewDomain {
    lower: Doubles,
    upper: Doubles,
    values: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sbml {
    sbml: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clip {
    domain: DomainArgument,
    lower: Doubles,
    upper: Option<Doubles>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfValue {
    domain: DomainArgument,
    value: Doubles,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfDomain {
    domain: DomainArgument,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DesignArgument {
    #[allow(dead_code)]
    request: Datum,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnitCube {
    record: Datum,
    d: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    profile: Datum,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DrawProfile {
    x: Doubles,
    density: Doubles,
    u: Doubles,
}

/// Runs a function of `sbmlsim_core.sampling`: the request, its JSON and the bytes of its
/// doubles, see the module.
///
/// # Errors
///
/// The error of the function with the class of its exception and its message, and a
/// `TypeError` of a request the binding cannot read.
pub fn call(request: &[u8], values: &[u8]) -> Result<Answer, Failure> {
    let bytes_of_request = request;
    let request: Value = serde_json::from_slice(request)
        .map_err(|error| type_error(format!("the request is no JSON: {error}")))?;
    let Value::Object(mut request) = request else {
        return Err(type_error("the request is no JSON object"));
    };
    let function = match request.remove("function") {
        Some(Value::String(function)) => function,
        _ => return Err(type_error("the request names no function")),
    };
    let function = function.as_str();
    let v = Values::of(values)?;
    let mut out = Out::default();
    let json = match function {
        "constants" => {
            let urls: Map<String, Value> = ValueSet::ALL
                .into_iter()
                .filter_map(|values| Some((values.name().to_owned(), json!(values.url()?))))
                .collect();
            let arguments: Map<String, Value> = ARGUMENTS
                .iter()
                .map(|(name, counts)| ((*name).to_owned(), json!(counts)))
                .collect();
            json!({
                "EPS": out.number(EPS),
                "MAX_SIGMA": out.number(MAX_SIGMA),
                "UNCERTAINTY_DIMENSION": UNCERTAINTY_DIMENSION,
                "DOMAIN": DOMAIN,
                "TYPES": TYPES,
                "ARGUMENTS": arguments,
                "VALUE_SET_URL": urls,
                "DESIGN_CONTRACT": DESIGN_CONTRACT,
                "GENERATOR": GENERATOR,
                "METHODS": METHODS,
                "CUBE_METHODS": CUBE_METHODS,
                "MAX_REDRAWS": MAX_REDRAWS,
                "TAIL_RISE": out.number(TAIL_RISE),
                "TAIL_POINTS": TAIL_POINTS,
            })
        }
        "design" => {
            // the request read again as a datum, which keeps the order of its dictionaries (the
            // order of the distributions is the order of the columns of the unit cube), which a
            // JSON object of the crate does not
            let _: DesignArgument = arguments(function, request)?;
            let ordered: Datum = serde_json::from_slice(bytes_of_request)
                .map_err(|error| type_error(format!("design(): {error}")))?;
            let request = ordered.get("request").cloned().unwrap_or(Datum::Null);
            let output = design(&design_request(request))?;
            // the dictionaries of targets as pairs, in the order of sbmlsim, which a JSON object
            // of the crate does not keep
            json!({
                "values": quantities_json(&mut out, output.values),
                "labels": output.labels,
                "coordinates": quantities_json(&mut out, output.coordinates),
                "record": record_json(&output.record),
                "warnings": output.warnings,
            })
        }
        "unit_cube" => {
            let a: UnitCube = arguments(function, request)?;
            let points = unit_cube(&record_request(a.record), a.d)?;
            let n = points.len().checked_div(a.d).unwrap_or(0);
            out.array(points, &[n, a.d])
        }
        "profile_density" => {
            let a: Profile = arguments(function, request)?;
            let (x, density) = profile_density(&a.profile)?;
            json!([out.vector(x), out.vector(density)])
        }
        "draw_profile" => {
            let a: DrawProfile = arguments(function, request)?;
            let draws = draw_profile(v.vector(&a.x)?, v.vector(&a.density)?, v.vector(&a.u)?)?;
            out.vector(draws)
        }
        "ppf" => {
            let a: Probabilities = arguments(function, request)?;
            let (u, shape) = v.array(&a.u)?;
            let quantity =
                distribution(&a.distribution)?.ppf(u, reference(a.reference.as_ref())?.as_ref())?;
            json!([out.array(quantity.values, shape), quantity.unit])
        }
        "cdf" => {
            let a: Points = arguments(function, request)?;
            let (x, shape) = v.array(&a.x)?;
            let p =
                distribution(&a.distribution)?.cdf(x, reference(a.reference.as_ref())?.as_ref())?;
            out.array(p, shape)
        }
        "unit" => {
            let a: WithReference = arguments(function, request)?;
            json!(distribution(&a.distribution)?.unit(reference(a.reference.as_ref())?.as_ref())?)
        }
        "is_relative" => {
            let a: OfDistribution = arguments(function, request)?;
            json!(distribution(&a.distribution)?.is_relative())
        }
        "normalize" => {
            let a: OfDistribution = arguments(function, request)?;
            distribution(&a.distribution)?.to_datum().to_json()
        }
        "distribution_text" => {
            let a: OfDistribution = arguments(function, request)?;
            json!(distribution(&a.distribution)?.to_string())
        }
        "parse_distrib" => {
            let a: Formula = arguments(function, request)?;
            let parsed = distrib::parse(&a.formula)?;
            let bounds = parsed
                .bounds()
                .map(|(lower, upper)| json!([out.number(lower), out.number(upper)]));
            let args: Vec<Value> = parsed.args.iter().map(|&a| out.number(a)).collect();
            json!({"name": parsed.name, "args": args, "bounds": bounds})
        }
        "support" => {
            let a: Formula = arguments(function, request)?;
            let (low, high) = distrib::support(&a.formula);
            json!([out.number(low), out.number(high)])
        }
        "distribution_from_formula" => {
            let a: Formula = arguments(function, request)?;
            distrib::distribution(&a.formula)?.to_datum().to_json()
        }
        "domain" => {
            let a: NewDomain = arguments(function, request)?;
            let values = match &a.values {
                None => ValueSet::Continuous,
                Some(name) => ValueSet::from_name(name)?,
            };
            let domain = Domain::new(v.number(&a.lower)?, v.number(&a.upper)?, values)?;
            domain_json(&mut out, &domain)
        }
        "domains" => {
            let a: Sbml = arguments(function, request)?;
            // pairs of an id and its domain, in the order of sbmlsim, which a JSON object of
            // the crate does not keep
            let pairs: Vec<Value> = domains::domains_of(&a.sbml)?
                .iter()
                .map(|(id, domain)| json!([id, domain_json(&mut out, domain)]))
                .collect();
            Value::Array(pairs)
        }
        "clip" => {
            let a: Clip = arguments(function, request)?;
            let domain = a.domain.domain(&v)?;
            let lower = v.number(&a.lower)?;
            match &a.upper {
                None => out.number(domain.clip_value(lower)?),
                Some(upper) => {
                    let clipped = domain.clip_interval(lower, v.number(upper)?);
                    json!({
                        "interval": [out.number(clipped.lower), out.number(clipped.upper)],
                        "warning": clipped.warning,
                    })
                }
            }
        }
        "contains" => {
            let a: OfValue = arguments(function, request)?;
            json!(a.domain.domain(&v)?.contains(v.number(&a.value)?))
        }
        "domain_text" => {
            let a: OfDomain = arguments(function, request)?;
            json!(a.domain.domain(&v)?.to_string())
        }
        _ => {
            return Err(type_error(format!(
                "sbmlsim_core.sampling has no function {function:?}"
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
pub unsafe extern "C" fn sampling_call(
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
