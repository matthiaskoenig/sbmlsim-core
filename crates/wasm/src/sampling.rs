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
//! "values": <name>}`. The units a host defines are the argument `units` of `ppf`, `cdf`,
//! `unit`, `is_relative`, `normalize`, `distribution_text` and `uncertain_moments`, the field
//! `units` of a request of `design/1` and `unit_definitions` of `propagation/1`: name to
//! expression, in the order of their definitions. Every number of JavaScript is a double, so an integer of the JSON of a
//! distribution is read as a float (python writes the float `1.0` into a message, the int `1`).
//!
//! The propagation of uncertainty (`propagation/1`, `js/uncertainty.mjs`) keeps its state in
//! the module between the calls of a page: `propagation_open` (`{request}`) gives the handle of
//! a new propagation, `propagation_ask`, `propagation_tell` (`{handle, start, stop, outputs}`,
//! the outputs of one block as doubles), `propagation_state`, `propagation_summary` (`{handle,
//! names, quantiles, level}`) and `propagation_report` work on it, and `propagation_close` drops
//! it; a call carries only its own outputs, so a propagation of many blocks costs the page what
//! it costs natively. `uncertain_moments` (`{distribution, unit}`) and `uncertainty_constants`
//! are calls of their own.
//!
//! The call writes four words to `out`: for a result 1 and the JSON of the answer and the bytes
//! of its doubles in the same form (a tuple of python an array, a dictionary of a distribution
//! its JSON); for an error 0 and the JSON of `{"kind": <the class of the exception of python>,
//! "message": ...}` and no values. The kind of a request the binding cannot read is
//! `TypeError`. `{"function": "constants"}` gives the constants of `sbmlsim_core.sampling`.

use std::cell::RefCell;

use serde::Deserialize;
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
use sbmlsim_sampling::local::{REFERENCE, local_index};
use sbmlsim_sampling::propagation::{
    Ask, DESIGNS, MARGIN, N_MAX, N_START, PROPAGATION_CONTRACT, Propagation, QUANTILES, REL_TOL,
    Tell,
};
use sbmlsim_sampling::uncertain::{MAX_INTERVALS, RTOL, WARN_TOLERANCE, moments};
use sbmlsim_sampling::units::{Units, units_of, with_units};
use sbmlsim_sampling::{Datum, Distribution, EPS, Number, SamplingError};

pub use crate::doubles::{Answer, Failure};
use crate::doubles::{Doubles, Out, Values, arguments, request_of, run_call, type_error};

impl From<SamplingError> for Failure {
    fn from(error: SamplingError) -> Self {
        Self {
            kind: error.kind.name(),
            message: error.message,
        }
    }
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

/// A value of a request of JavaScript at a position where its contract has a double: the string
/// of a double JSON cannot hold is that double, every other value is itself. Only the positions of
/// the doubles are read so, an SId, a label or a target `"inf"` stays the text it is.
fn double_at(datum: Datum) -> Datum {
    match datum.as_f64() {
        Some(x) if matches!(datum, Datum::Text(_)) => Datum::Float(x),
        _ => datum,
    }
}

/// A number of a distribution or of a reference: a double, a quantity `{value, unit}` or a list
/// of them (the `values` of an `Empirical`, the rows of a matrix).
fn number_at(datum: Datum) -> Datum {
    match datum {
        Datum::List(items) => Datum::List(items.into_iter().map(number_at).collect()),
        Datum::Map(entries) => Datum::Map(
            entries
                .into_iter()
                .map(|(key, value)| match key.as_str() {
                    "value" => (key, double_at(value)),
                    _ => (key, value),
                })
                .collect(),
        ),
        other => double_at(other),
    }
}

/// The fields of a distribution which hold a number, a quantity or a list of them (the fields of
/// `Distribution::from_datum`).
const NUMBER_FIELDS: [&str; 10] = [
    "lower", "upper", "relative", "factor", "mean", "sd", "cv", "median", "values", "value",
];

/// A distribution of a request of JavaScript: a nested `distribution` a distribution, the fields
/// of its numbers numbers of it and every other field (its `type`, a field the distribution does
/// not have) the value it is, so a text `"inf"` there stays text.
fn distribution_at(datum: Datum) -> Datum {
    let Datum::Map(entries) = datum else {
        return datum;
    };
    Datum::Map(
        entries
            .into_iter()
            .map(|(key, value)| match key.as_str() {
                "distribution" => (key, distribution_at(value)),
                name if NUMBER_FIELDS.contains(&name) => (key, number_at(value)),
                _ => (key, value),
            })
            .collect(),
    )
}

/// The entries of a dictionary through a function, another value as it is.
fn map_values(datum: Datum, f: impl Fn(Datum) -> Datum) -> Datum {
    match datum {
        Datum::Map(entries) => Datum::Map(entries.into_iter().map(|(k, v)| (k, f(v))).collect()),
        other => other,
    }
}

/// A list of dictionaries with every field through a function of its name and its value.
fn list_fields(datum: Datum, f: impl Fn(&str, Datum) -> Datum) -> Datum {
    match datum {
        Datum::List(items) => Datum::List(
            items
                .into_iter()
                .map(|item| match item {
                    Datum::Map(entries) => Datum::Map(
                        entries
                            .into_iter()
                            .map(|(key, value)| {
                                let value = f(&key, value);
                                (key, value)
                            })
                            .collect(),
                    ),
                    other => other,
                })
                .collect(),
        ),
        other => other,
    }
}

/// A distribution of its JSON, checked with the units of the host of the request.
fn checked(datum: &Datum, bytes: &[u8]) -> Result<Distribution, Failure> {
    let d = doubles(datum);
    Ok(with_units(&host_units(bytes)?, || {
        Distribution::from_datum(&d)
    })?)
}

/// The units of the host of a call, its argument `units` (name to expression), read from the
/// bytes of the request, which keep the order of their definitions.
fn host_units(bytes: &[u8]) -> Result<Units, Failure> {
    let ordered: Datum = serde_json::from_slice(bytes)
        .map_err(|error| type_error(format!("the units of the host: {error}")))?;
    Ok(units_of(ordered.get("units"))?)
}

/// A reference of its JSON, `None` without one.
fn reference(datum: Option<&Datum>) -> Result<Option<Number>, Failure> {
    match datum {
        None => Ok(None),
        Some(datum) => Ok(Number::from_datum(&doubles(datum))?),
    }
}

/// A request of `design/1` of JavaScript: its distributions and references as doubles (the
/// strings of the doubles JSON cannot hold at their positions only), a seed of the string of its
/// digits as the integer.
fn design_request(datum: Datum) -> Datum {
    let fields = match seed_of_digits(datum) {
        Datum::Map(fields) => fields,
        other => return other,
    };
    Datum::Map(
        fields
            .into_iter()
            .map(|(key, value)| match key.as_str() {
                "distributions" => (key, map_values(doubles(&value), distribution_at)),
                "references" => (key, map_values(doubles(&value), number_at)),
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

/// A request of `propagation/1` of JavaScript: its distributions, references, covariances and
/// bounds as doubles (the strings of the doubles JSON cannot hold at their positions only), a seed
/// of the string of its digits as the integer.
fn propagation_request(datum: Datum) -> Datum {
    let fields = match seed_of_digits(datum) {
        Datum::Map(fields) => fields,
        other => return other,
    };
    Datum::Map(
        fields
            .into_iter()
            .map(|(key, value)| match key.as_str() {
                "variables" => {
                    let value = list_fields(doubles(&value), |field, value| match field {
                        "distribution" => distribution_at(value),
                        "by_scenario" => map_values(value, distribution_at),
                        _ => value,
                    });
                    (key, value)
                }
                "references" => (
                    key,
                    map_values(doubles(&value), |keys| map_values(keys, number_at)),
                ),
                "covariance" => {
                    let value = list_fields(doubles(&value), |field, value| match field {
                        "matrix" => number_at(value),
                        _ => value,
                    });
                    (key, value)
                }
                "hypotheses" => {
                    let value = list_fields(doubles(&value), |field, value| match field {
                        "greater" | "less" | "between" | "at_least" | "margin" | "level" => {
                            number_at(value)
                        }
                        _ => value,
                    });
                    (key, value)
                }
                _ => (key, value),
            })
            .collect(),
    )
}

/// The doubles of a value of a request which refers to them, `{"at", "shape"}`.
fn doubles_of(v: &Values, datum: &Datum, what: &str) -> Result<Vec<f64>, Failure> {
    let (Some(Datum::Int(at)), Some(Datum::List(shape))) = (datum.get("at"), datum.get("shape"))
    else {
        return Err(type_error(format!(
            "{what} are doubles {{at, shape}}, not {}",
            datum.repr()
        )));
    };
    let shape = shape
        .iter()
        .map(|n| match n {
            Datum::Int(n) => usize::try_from(*n).map_err(|_| type_error("a negative dimension")),
            _ => Err(type_error("a dimension is an integer")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let at = usize::try_from(*at).map_err(|_| type_error("a negative index of doubles"))?;
    Ok(v.vector(&Doubles { at, shape })?.to_vec())
}

/// A tell of JavaScript: `{start, stop, outputs: {scenario: {output: doubles}}}`, in the order
/// of the dictionaries.
fn tell_of(v: &Values, tell: &Datum) -> Result<Tell, Failure> {
    let index = |datum: Option<&Datum>, what: &str| match datum {
        Some(Datum::Int(i)) => {
            usize::try_from(*i).map_err(|_| type_error(format!("a negative {what}")))
        }
        _ => Err(type_error(format!("the {what} of a tell is an integer"))),
    };
    let start = index(tell.get("start"), "start")?;
    let stop = index(tell.get("stop"), "stop")?;
    let Some(Datum::Map(scenarios)) = tell.get("outputs") else {
        return Err(type_error(
            "the outputs of a tell are an object of the scenarios",
        ));
    };
    let outputs = scenarios
        .iter()
        .map(|(scenario, by_output)| {
            let Datum::Map(by_output) = by_output else {
                return Err(type_error(format!(
                    "the outputs of the scenario '{scenario}' are an object of the outputs"
                )));
            };
            let values = by_output
                .iter()
                .map(|(output, values)| {
                    Ok((
                        output.clone(),
                        doubles_of(v, values, "the values of an output")?,
                    ))
                })
                .collect::<Result<Vec<_>, Failure>>()?;
            Ok((scenario.clone(), values))
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    Ok((start, stop, outputs))
}

thread_local! {
    /// The open propagations of a page, by their handle, their index: a page keeps its
    /// propagation in the module between its calls, so a call carries only its own outputs.
    static PROPAGATIONS: RefCell<Vec<Option<Propagation>>> = const { RefCell::new(Vec::new()) };
}

/// The fields every call of a propagation may have.
const PROPAGATION_FIELDS: [&str; 9] = [
    "function",
    "request",
    "handle",
    "start",
    "stop",
    "outputs",
    "quantiles",
    "level",
    "names",
];

/// Runs a call `propagation_*` of an open propagation, see the module: `open` gives the handle
/// of a new propagation, `ask`, `tell`, `state`, `summary` and `report` work on it and `close`
/// drops it.
fn propagation_call(function: &str, ordered: &Datum, v: &Values) -> Result<Answer, Failure> {
    let Datum::Map(entries) = ordered else {
        return Err(type_error(format!(
            "{function}(): the request is an object"
        )));
    };
    if let Some((key, _)) = entries
        .iter()
        .find(|(key, _)| !PROPAGATION_FIELDS.contains(&key.as_str()))
    {
        return Err(type_error(format!("{function}() has no argument {key:?}")));
    }
    let field = |name: &str| ordered.get(name).filter(|d| !matches!(d, Datum::Null));
    let mut out = Out::default();
    if function == "propagation_open" {
        let request = propagation_request(field("request").cloned().unwrap_or(Datum::Null));
        let propagation = Propagation::open(&request)?;
        let handle = PROPAGATIONS.with(|all| {
            let mut all = all.borrow_mut();
            match all.iter().position(Option::is_none) {
                Some(free) => {
                    all[free] = Some(propagation);
                    free
                }
                None => {
                    all.push(Some(propagation));
                    all.len() - 1
                }
            }
        });
        return Ok(Answer {
            json: json!({ "handle": handle }).to_string(),
            values: Vec::new(),
        });
    }
    let handle = match field("handle") {
        Some(Datum::Int(h)) => usize::try_from(*h)
            .map_err(|_| type_error(format!("{function}(): a handle is not negative")))?,
        _ => {
            return Err(type_error(format!(
                "{function}(): the handle is an integer"
            )));
        }
    };
    if function == "propagation_close" {
        PROPAGATIONS.with(|all| {
            if let Some(slot) = all.borrow_mut().get_mut(handle) {
                *slot = None;
            }
        });
        return Ok(Answer {
            json: "null".to_owned(),
            values: Vec::new(),
        });
    }
    PROPAGATIONS.with(|all| {
        let mut all = all.borrow_mut();
        let propagation = all
            .get_mut(handle)
            .and_then(Option::as_mut)
            .ok_or_else(|| {
                Failure::from(SamplingError::value(format!(
                    "There is no open propagation {handle}, it was closed."
                )))
            })?;
        match function {
            "propagation_ask" => {
                let json = match propagation.ask()? {
                    Ask::Draws(draws) => json!({
                        "kind": "draws",
                        "scenario": draws.scenario,
                        "start": draws.start,
                        "stop": draws.stop,
                        "values": quantities_json(&mut out, draws.values),
                    }),
                    Ask::Pending(blocks) => json!({"kind": "pending", "blocks": blocks}),
                    Ask::Done => json!({"kind": "done"}),
                };
                Ok(Answer {
                    json: json.to_string(),
                    values: out.0,
                })
            }
            "propagation_tell" => {
                let (start, stop, outputs) = tell_of(v, ordered)?;
                propagation.tell(start, stop, &outputs)?;
                Ok(Answer {
                    json: "null".to_owned(),
                    values: Vec::new(),
                })
            }
            "propagation_state" => {
                let texts = |items: &[String]| {
                    Datum::List(items.iter().cloned().map(Datum::Text).collect())
                };
                let state = Datum::Map(vec![
                    ("n".into(), Datum::Int(propagation.n() as i128)),
                    ("outputs".into(), texts(propagation.outputs())),
                    ("warnings".into(), texts(propagation.warnings())),
                    (
                        "rounds".into(),
                        Datum::List(propagation.rounds().iter().map(|r| r.to_datum()).collect()),
                    ),
                    ("record".into(), propagation.record()),
                ]);
                ordered_answer(out, &state)
            }
            "propagation_summary" => {
                let names = match field("names") {
                    None => None,
                    Some(Datum::List(names)) => Some(
                        names
                            .iter()
                            .map(|n| match n {
                                Datum::Text(t) => Ok(t.clone()),
                                _ => Err(type_error("summary(): an output is a string")),
                            })
                            .collect::<Result<Vec<_>, _>>()?,
                    ),
                    Some(_) => return Err(type_error("summary(): the outputs are a list")),
                };
                let quantiles = match field("quantiles") {
                    None => QUANTILES.to_vec(),
                    Some(d) => doubles_of(v, d, "the quantiles")?,
                };
                let level = match field("level") {
                    None => 0.95,
                    Some(d) => match doubles_of(v, d, "the level")?.as_slice() {
                        [level] => *level,
                        _ => return Err(type_error("summary(): the level is one number")),
                    },
                };
                let rows = propagation.summary(names.as_deref(), &quantiles, level)?;
                ordered_answer(
                    out,
                    &Datum::List(rows.iter().map(|r| r.to_datum()).collect()),
                )
            }
            "propagation_report" => {
                let rows = propagation.report()?;
                ordered_answer(
                    out,
                    &Datum::List(rows.iter().map(|r| r.to_datum()).collect()),
                )
            }
            other => Err(type_error(format!(
                "sbmlsim_core.sampling has no function {other:?}"
            ))),
        }
    })
}

/// A value of the answer of a propagation for JavaScript: every float a double of the answer
/// (`{"at", "shape"}`), an integer past `Number.MAX_SAFE_INTEGER` (a seed) the string of its
/// digits; serialized as a datum, its dictionaries keep their order, which a JSON object of the
/// crate does not.
fn datum_doubles(out: &mut Out, datum: &Datum) -> Datum {
    match datum {
        Datum::Float(x) => {
            let at = out.0.len();
            out.0.push(*x);
            Datum::Map(vec![
                ("at".into(), Datum::Int(at as i128)),
                ("shape".into(), Datum::List(Vec::new())),
            ])
        }
        Datum::Int(i) if u64::try_from(*i).is_ok_and(|u| u > MAX_SAFE_INTEGER) => {
            Datum::Text(i.to_string())
        }
        Datum::List(items) => Datum::List(items.iter().map(|d| datum_doubles(out, d)).collect()),
        Datum::Map(entries) => Datum::Map(
            entries
                .iter()
                .map(|(k, d)| (k.clone(), datum_doubles(out, d)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The answer of a datum whose dictionaries keep their order, see [`datum_doubles`].
fn ordered_answer(mut out: Out, datum: &Datum) -> Result<Answer, Failure> {
    let datum = datum_doubles(&mut out, datum);
    Ok(Answer {
        json: serde_json::to_string(&datum)
            .map_err(|error| type_error(format!("propagation(): {error}")))?,
        values: out.0,
    })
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
    #[allow(dead_code)]
    units: Option<Datum>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Points {
    distribution: Datum,
    x: Doubles,
    reference: Option<Datum>,
    #[allow(dead_code)]
    units: Option<Datum>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WithReference {
    distribution: Datum,
    reference: Option<Datum>,
    #[allow(dead_code)]
    units: Option<Datum>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfDistribution {
    distribution: Datum,
    #[allow(dead_code)]
    units: Option<Datum>,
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
struct LocalIndex {
    record: Datum,
    labels: Vec<String>,
    values: Doubles,
    dim: Option<String>,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Moments {
    distribution: Datum,
    unit: Option<String>,
    #[allow(dead_code)]
    units: Option<Datum>,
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
    let (function, request) = request_of(request)?;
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
                "REFERENCE": REFERENCE,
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
        "local_index" => {
            let a: LocalIndex = arguments(function, request)?;
            let (values, shape) = v.array(&a.values)?;
            let dim = a.dim.as_deref().unwrap_or("local");
            let index = local_index(&doubles(&a.record), &a.labels, values, shape, dim)?;
            let mut indices_shape = vec![index.parameters.len()];
            indices_shape.extend(&shape[1..]);
            json!({
                "parameters": index.parameters,
                "raw": out.array(index.raw, &indices_shape),
                "normalized": out.array(index.normalized, &indices_shape),
                "failed": index.failed,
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
            let r = reference(a.reference.as_ref())?;
            let d = doubles(&a.distribution);
            let quantity = with_units(&host_units(bytes_of_request)?, || {
                Distribution::from_datum(&d)?.ppf(u, r.as_ref())
            })?;
            json!([out.array(quantity.values, shape), quantity.unit])
        }
        "cdf" => {
            let a: Points = arguments(function, request)?;
            let (x, shape) = v.array(&a.x)?;
            let r = reference(a.reference.as_ref())?;
            let d = doubles(&a.distribution);
            let p = with_units(&host_units(bytes_of_request)?, || {
                Distribution::from_datum(&d)?.cdf(x, r.as_ref())
            })?;
            out.array(p, shape)
        }
        "unit" => {
            let a: WithReference = arguments(function, request)?;
            let r = reference(a.reference.as_ref())?;
            let d = doubles(&a.distribution);
            json!(with_units(&host_units(bytes_of_request)?, || {
                Distribution::from_datum(&d)?.unit(r.as_ref())
            })?)
        }
        "is_relative" => {
            let a: OfDistribution = arguments(function, request)?;
            json!(checked(&a.distribution, bytes_of_request)?.is_relative())
        }
        "normalize" => {
            let a: OfDistribution = arguments(function, request)?;
            checked(&a.distribution, bytes_of_request)?
                .to_datum()
                .to_json()
        }
        "distribution_text" => {
            let a: OfDistribution = arguments(function, request)?;
            json!(checked(&a.distribution, bytes_of_request)?.to_string())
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
        "uncertainty_constants" => json!({
            "PROPAGATION_CONTRACT": PROPAGATION_CONTRACT,
            "DESIGNS": DESIGNS,
            "QUANTILES": out.vector(QUANTILES.to_vec()),
            "REL_TOL": out.number(REL_TOL),
            "N_START": N_START,
            "N_MAX": N_MAX,
            "MARGIN": out.number(MARGIN),
            "MOMENTS_RTOL": out.number(RTOL),
            "MOMENTS_MAX_INTERVALS": MAX_INTERVALS,
            "MOMENTS_WARN_TOLERANCE": out.number(WARN_TOLERANCE),
        }),
        "uncertain_moments" => {
            let a: Moments = arguments(function, request)?;
            let d = doubles(&a.distribution);
            let found = with_units(&host_units(bytes_of_request)?, || {
                moments(&Distribution::from_datum(&d)?, a.unit.as_deref())
            })?;
            json!({
                "moments": [out.number(found.mean), out.number(found.sd)],
                "warnings": found.warnings,
            })
        }
        name if name.starts_with("propagation_") => {
            // the request read again as a datum, which keeps the order of its dictionaries (the
            // outputs of the first tell are the order of the summary)
            let ordered: Datum = serde_json::from_slice(bytes_of_request)
                .map_err(|error| type_error(format!("{name}(): {error}")))?;
            return propagation_call(name, &ordered, &v);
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
    unsafe { run_call(call, request, request_len, values, values_len, out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_number_fields_of_a_distribution_are_read_as_numbers() {
        let datum = Datum::Map(vec![
            ("type".to_owned(), Datum::Text("Normal".to_owned())),
            ("mean".to_owned(), Datum::Text("inf".to_owned())),
            (
                "sd".to_owned(),
                Datum::Map(vec![
                    ("value".to_owned(), Datum::Text("nan".to_owned())),
                    ("unit".to_owned(), Datum::Text("inf".to_owned())),
                ]),
            ),
            ("unit".to_owned(), Datum::Text("inf".to_owned())),
        ]);
        let Datum::Map(entries) = distribution_at(datum) else {
            panic!("a distribution stays a dictionary");
        };
        let field = |name: &str| entries.iter().find(|(k, _)| k == name).unwrap().1.clone();
        assert!(matches!(field("type"), Datum::Text(t) if t == "Normal"));
        assert!(matches!(field("mean"), Datum::Float(x) if x == f64::INFINITY));
        assert!(matches!(field("unit"), Datum::Text(t) if t == "inf"));
        let Datum::Map(sd) = field("sd") else {
            panic!("a quantity stays a dictionary");
        };
        assert!(matches!(&sd[0].1, Datum::Float(x) if x.is_nan()));
        assert!(matches!(&sd[1].1, Datum::Text(t) if t == "inf"));
    }
}
