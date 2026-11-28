//! The crate against the oracle fixtures of sbmlsim 0.56 (`testdata/sampling`, written by
//! `scripts/sampling_fixtures.py` of sbmlsim and never written again): every case of
//! `distributions.json`, `distrib.json` and `domains.json` with the rule of its numbers (the
//! bits, or 4 units in the last place where numpy or the C library computed a transcendental
//! function) and the errors with their class and message.
//!
//! The fixtures are compiled in, so the tests run in wasm32-wasip1 as well
//! (`cargo test -p sbmlsim-sampling --target wasm32-wasip1`), where a hash of the bits of every
//! value holds the wasm build to the native one.

use serde_json::{Value, json};

use sbmlsim_sampling::distrib;
use sbmlsim_sampling::domains::{Domain, Values, domains_of};
use sbmlsim_sampling::{Datum, Distribution, Number, SamplingError};

const DISTRIBUTIONS: &str = include_str!("../../../testdata/sampling/distributions.json");
const DISTRIB: &str = include_str!("../../../testdata/sampling/distrib.json");
const DOMAINS: &str = include_str!("../../../testdata/sampling/domains.json");

/// The models of the cases of `domains.json` by their file names.
fn model(name: &str) -> &'static str {
    match name {
        "domains.xml" => include_str!("../../../testdata/sampling/models/domains.xml"),
        "domains_no_integer.xml" => {
            include_str!("../../../testdata/sampling/models/domains_no_integer.xml")
        }
        "chain.xml" => include_str!("../../../testdata/sampling/models/chain.xml"),
        other => panic!("no model {other}"),
    }
}

/// The distributions of the truncated cases whose construction fails: the fixture records no
/// `to_dict` for them, so they are written here as `scripts/sampling_fixtures.py` builds them.
fn truncated_error_case(name: &str) -> Value {
    let normal = json!({"type": "Normal", "mean": 0.0, "sd": 1.0, "cv": null});
    let (inner, lower, upper) = match name {
        "truncated_normal_no_mass" => (normal, json!(40.0), json!(41.0)),
        "truncated_uniform_no_mass" => (
            json!({"type": "Uniform", "lower": 0.0, "upper": 1.0, "relative": null}),
            json!(2.0),
            json!(3.0),
        ),
        "truncated_without_bounds" => (normal, Value::Null, Value::Null),
        "truncated_reversed_bounds" => (normal, json!(2.0), json!(1.0)),
        other => panic!("no truncated error case {other}"),
    };
    json!({"type": "Truncated", "distribution": inner, "lower": lower, "upper": upper})
}

/// A double of a fixture: a number, `null` (NaN) or `"inf"`, `"-inf"`, `"nan"`.
fn number(value: &Value) -> f64 {
    match value {
        Value::Null => f64::NAN,
        Value::Number(n) => n.as_f64().expect("a double"),
        Value::String(s) => s.parse().unwrap_or_else(|_| panic!("no number {s}")),
        other => panic!("no number {other}"),
    }
}

fn numbers(value: &Value) -> Vec<f64> {
    value
        .as_array()
        .expect("an array")
        .iter()
        .map(number)
        .collect()
}

/// The bits of a double as the fixtures write them.
fn hex(x: f64) -> Value {
    Value::String(format!("0x{:016x}", x.to_bits()))
}

fn hexes(values: &[f64]) -> Value {
    Value::Array(values.iter().map(|&x| hex(x)).collect())
}

fn from_hex(text: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(&text[2..], 16).expect("hex digits"))
}

/// The rule of the numbers of a case: `None` the bits, `Some(n)` within `n` units in the last
/// place.
type Rule = Option<u64>;

fn rule_of(compare: &Value, key: &str) -> Rule {
    let rule = compare.get(key).unwrap_or(&compare["default"]);
    match rule["rule"].as_str() {
        Some("bits") => None,
        Some("ulps") => Some(rule["ulps"].as_u64().expect("ulps")),
        other => panic!("no rule {other:?}"),
    }
}

/// The distance of two doubles in units in the last place, 0 of equal bits and of two NaN.
fn ulps(a: f64, b: f64) -> u64 {
    if a.is_nan() && b.is_nan() {
        return 0;
    }
    if a.is_nan() || b.is_nan() {
        return u64::MAX;
    }
    // the doubles in the order of their values as integers
    let ordered = |x: f64| -> i128 {
        let bits = x.to_bits() as i64;
        i128::from(if bits < 0 { i64::MIN - bits } else { bits })
    };
    u64::try_from((ordered(a) - ordered(b)).abs()).unwrap_or(u64::MAX)
}

/// The tally of the numbers of a file: equal bits, within the units in the last place of the
/// rule, and the errors matched.
#[derive(Default, Debug)]
struct Tally {
    cases: usize,
    bits: usize,
    within: usize,
    errors: usize,
    largest_ulps: u64,
}

/// Compares a value found with the expected one under a rule; the differences are written to
/// `failures` with their path.
fn compare(
    found: &Value,
    expected: &Value,
    rule: Rule,
    path: &str,
    tally: &mut Tally,
    failures: &mut Vec<String>,
) {
    let double = |value: &Value| -> Option<f64> {
        match value {
            Value::String(s) if s.starts_with("0x") => Some(from_hex(s)),
            Value::String(s) if matches!(s.as_str(), "inf" | "-inf" | "nan") => s.parse().ok(),
            Value::Number(n) => n.as_f64(),
            _ => None,
        }
    };
    match (double(found), double(expected)) {
        (Some(a), Some(b)) => {
            let distance = ulps(a, b);
            if distance == 0 {
                tally.bits += 1;
            } else if rule.is_some_and(|n| distance <= n) {
                tally.within += 1;
                tally.largest_ulps = tally.largest_ulps.max(distance);
            } else {
                failures.push(format!("{path}: {a:e} instead of {b:e} ({distance} ulps)"));
            }
            return;
        }
        (None, None) => {}
        _ => {
            failures.push(format!("{path}: {found} instead of {expected}"));
            return;
        }
    }
    match (found, expected) {
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (k, (a, b)) in a.iter().zip(b).enumerate() {
                compare(a, b, rule, &format!("{path}[{k}]"), tally, failures);
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            let mut keys_a: Vec<&String> = a.keys().collect();
            let mut keys_b: Vec<&String> = b.keys().collect();
            keys_a.sort();
            keys_b.sort();
            if keys_a != keys_b {
                failures.push(format!("{path}: the keys {keys_a:?} instead of {keys_b:?}"));
                return;
            }
            for key in keys_b {
                compare(
                    &a[key],
                    &b[key],
                    rule,
                    &format!("{path}.{key}"),
                    tally,
                    failures,
                );
            }
        }
        (a, b) if a == b => {}
        (a, b) => failures.push(format!("{path}: {a} instead of {b}")),
    }
}

/// Compares the outcome of a case with its record: the output under the rule of every key, or
/// the error with its class and message.
fn check_case(
    case: &Value,
    outcome: Result<Value, SamplingError>,
    tally: &mut Tally,
    failures: &mut Vec<String>,
) {
    let name = case["case"].as_str().expect("a name");
    tally.cases += 1;
    match (outcome, &case["error"]) {
        (Err(error), Value::Object(expected)) => {
            let found = json!({"type": error.kind.name(), "message": error.message});
            if found == Value::Object(expected.clone()) {
                tally.errors += 1;
            } else {
                failures.push(format!("{name}: {found} instead of {}", case["error"]));
            }
        }
        (Err(error), _) => failures.push(format!("{name}: {error:?} instead of the output")),
        (Ok(output), Value::Object(expected)) => {
            failures.push(format!(
                "{name}: {output} instead of the error {expected:?}"
            ));
        }
        (Ok(output), _) => {
            let expected = case["output"].as_object().expect("an output");
            let found = output.as_object().expect("an output");
            let mut keys: Vec<&String> = found.keys().collect();
            keys.sort();
            let mut wanted: Vec<&String> = expected.keys().collect();
            wanted.sort();
            if keys != wanted {
                failures.push(format!("{name}: the keys {keys:?} instead of {wanted:?}"));
                return;
            }
            for (key, value) in expected {
                let rule = rule_of(&case["compare"], key);
                compare(
                    &found[key],
                    value,
                    rule,
                    &format!("{name}.{key}"),
                    tally,
                    failures,
                );
            }
        }
    }
}

fn cases(text: &str) -> Vec<Value> {
    let fixture: Value = serde_json::from_str(text).expect("a fixture");
    assert_eq!(fixture["header"]["format"], "sampling-fixtures/1");
    fixture["cases"].as_array().expect("cases").clone()
}

fn datum(value: &Value) -> Datum {
    serde_json::from_value(value.clone()).expect("a datum")
}

/// The distribution of a case of `distributions.json`, as the dictionary it is built from.
fn distribution_dict(case: &Value) -> Value {
    let input = &case["input"];
    if !input["to_dict"].is_null() {
        input["to_dict"].clone()
    } else if let Some(arguments) = input["arguments"].as_object() {
        let mut dict = arguments.clone();
        dict.insert("type".into(), input["class"].clone());
        Value::Object(dict)
    } else {
        truncated_error_case(case["case"].as_str().unwrap())
    }
}

/// The values of a case of `distributions.json` as `scripts/sampling_fixtures.py` computes
/// them: `to_dict` (which reads back as itself), `ppf` on the grids of probabilities and `cdf`
/// on the values, with the reference of the case.
fn distribution_outcome(case: &Value, values: &mut Vec<f64>) -> Result<Value, SamplingError> {
    let input = &case["input"];
    let distribution = Distribution::from_datum(&datum(&distribution_dict(case)))?;
    let to_dict = distribution.to_datum();
    let again = Distribution::from_datum(&to_dict)?.to_datum();
    assert_eq!(
        again, to_dict,
        "{}: to_dict reads back as itself",
        case["case"]
    );
    let reference = Number::from_datum(&datum(&input["reference"]))?;
    let ppf = distribution.ppf(&numbers(&input["u"]), reference.as_ref())?;
    let outside = distribution.ppf(&numbers(&input["u_outside"]), reference.as_ref())?;
    let cdf = distribution.cdf(&numbers(&input["x"]), reference.as_ref())?;
    values.extend(ppf.values.iter().chain(&outside.values).chain(&cdf));
    Ok(json!({
        "to_dict": to_dict.to_json(),
        "is_relative": distribution.is_relative(),
        "unit": ppf.unit,
        "ppf": hexes(&ppf.values),
        "ppf_outside": hexes(&outside.values),
        "cdf": hexes(&cdf),
    }))
}

fn distrib_outcome(case: &Value, values: &mut Vec<f64>) -> Result<Value, SamplingError> {
    let name = case["case"].as_str().unwrap();
    let formula = case["input"]["formula"].as_str().unwrap();
    if name.starts_with("parse_") {
        let parsed = distrib::parse(formula)?;
        values.extend(&parsed.args);
        Ok(json!({
            "name": parsed.name,
            "args": hexes(&parsed.args),
            "bounds": parsed.bounds().map(|(a, b)| hexes(&[a, b])),
        }))
    } else if name.starts_with("support_") {
        let (low, high) = distrib::support(formula);
        values.extend([low, high]);
        Ok(json!({"support": hexes(&[low, high])}))
    } else {
        let distribution = distrib::distribution(formula)?;
        Ok(json!({"to_dict": distribution.to_datum().to_json()}))
    }
}

/// A domain of the JSON of the fixtures, `{lower, upper, values}`.
fn domain_json(domain: &Domain) -> Value {
    let bound = |x: f64| -> Value {
        if x.is_finite() {
            json!(x)
        } else {
            json!(if x > 0.0 { "inf" } else { "-inf" })
        }
    };
    json!({
        "lower": bound(domain.lower()),
        "upper": bound(domain.upper()),
        "values": domain.values().name(),
    })
}

fn domain_outcome(case: &Value, values: &mut Vec<f64>) -> Result<Value, SamplingError> {
    let name = case["case"].as_str().unwrap();
    let input = &case["input"];
    if name.starts_with("domains_of_") {
        let sbml = match input["model"].as_str() {
            Some(file) => model(file),
            None => input["sbml"].as_str().unwrap(),
        };
        let domains = domains_of(sbml)?;
        let map: serde_json::Map<String, Value> = domains
            .iter()
            .map(|(id, domain)| (id.clone(), domain_json(domain)))
            .collect();
        return Ok(json!({"domains": map}));
    }
    let domain = Domain::new(
        number(&input["lower"]),
        number(&input["upper"]),
        Values::from_name(input["values"].as_str().unwrap())?,
    )?;
    if name == "clip_nan" {
        let clipped = domain.clip_value(number(&input["value"]))?;
        return Ok(json!({"clip": hex(clipped)}));
    }
    let clipped_values = numbers(&input["values_clipped"]);
    let clip = clipped_values
        .iter()
        .map(|&x| domain.clip_value(x))
        .collect::<Result<Vec<f64>, _>>()?;
    let intervals: Vec<(f64, f64)> = input["intervals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| (number(&pair[0]), number(&pair[1])))
        .collect();
    let clipped: Vec<Value> = intervals
        .iter()
        .map(|&(a, b)| {
            let interval = domain.clip_interval(a, b);
            values.extend([interval.lower, interval.upper]);
            hexes(&[interval.lower, interval.upper])
        })
        .collect();
    values.extend(&clip);
    let contains: Vec<bool> = clipped_values
        .iter()
        .chain(&[f64::NAN])
        .map(|&x| domain.contains(x))
        .collect();
    Ok(json!({
        "text": domain.to_string(),
        "clip": hexes(&clip),
        "clip_intervals": clipped,
        "contains": contains,
    }))
}

type Outcome = fn(&Value, &mut Vec<f64>) -> Result<Value, SamplingError>;

/// Runs every case of a fixture and gives its tally and the bits of the values found.
fn run(text: &str, outcome: Outcome) -> (Tally, Vec<f64>) {
    let mut tally = Tally::default();
    let mut failures = Vec::new();
    let mut values = Vec::new();
    for case in cases(text) {
        let found = outcome(&case, &mut values);
        check_case(&case, found, &mut tally, &mut failures);
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
    (tally, values)
}

/// The hash of the bits of values (FNV-1a), the NaN of every payload one.
fn hash(values: &[f64]) -> u64 {
    values.iter().fold(0xcbf2_9ce4_8422_2325, |state, value| {
        let value = if value.is_nan() { f64::NAN } else { *value };
        value
            .to_bits()
            .to_le_bytes()
            .iter()
            .fold(state, |s, &byte| {
                (s ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            })
    })
}

#[test]
fn every_distribution_gives_the_values_and_the_errors_of_sbmlsim() {
    let (tally, _) = run(DISTRIBUTIONS, distribution_outcome);
    println!("distributions.json: {tally:?}");
    assert_eq!(tally.cases, 64);
}

#[test]
fn the_distrib_grammar_gives_the_values_and_the_errors_of_sbmlsim() {
    let (tally, _) = run(DISTRIB, distrib_outcome);
    println!("distrib.json: {tally:?}");
    assert_eq!(tally.cases, 63);
}

#[test]
fn the_domains_give_the_values_and_the_errors_of_sbmlsim() {
    let (tally, _) = run(DOMAINS, domain_outcome);
    println!("domains.json: {tally:?}");
    assert_eq!(tally.cases, 15);
}

#[test]
fn the_domains_of_a_model_are_in_the_order_of_sbmlsim() {
    // parameters, compartments and species, each in the order of the document
    let ids: Vec<String> = domains_of(model("domains.xml"))
        .unwrap()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(ids, ["a", "stage", "flag", "frac", "open", "V", "C"]);
}

#[test]
fn the_values_have_the_same_bits_on_every_target() {
    let (_, distributions) = run(DISTRIBUTIONS, distribution_outcome);
    let (_, distrib) = run(DISTRIB, distrib_outcome);
    let (_, domains) = run(DOMAINS, domain_outcome);
    let hashes = [hash(&distributions), hash(&distrib), hash(&domains)];
    println!("hashes: {hashes:#018x?}");
    assert_eq!(
        hashes,
        [
            0xb6d9_0243_a533_8941,
            0xc8b8_90e3_6af0_8ea8,
            0x8f0e_eb6b_fbdd_5f85
        ]
    );
}
