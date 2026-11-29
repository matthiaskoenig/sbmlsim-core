//! What the fixture tests share: the numbers of the oracle fixtures of sbmlsim (`testdata/sampling`),
//! their rules (the bits or units in the last place), the comparison of a value found with the
//! recorded one and the hash of the bits of values.

#![allow(dead_code)]

use serde_json::Value;

use sbmlsim_sampling::Datum;

/// A double of a fixture: a number, `null` (NaN) or `"inf"`, `"-inf"`, `"nan"`.
pub fn number(value: &Value) -> f64 {
    match value {
        Value::Null => f64::NAN,
        Value::Number(n) => n.as_f64().expect("a double"),
        Value::String(s) => s.parse().unwrap_or_else(|_| panic!("no number {s}")),
        other => panic!("no number {other}"),
    }
}

pub fn numbers(value: &Value) -> Vec<f64> {
    value
        .as_array()
        .expect("an array")
        .iter()
        .map(number)
        .collect()
}

/// The bits of a double as the fixtures write them.
pub fn hex(x: f64) -> Value {
    Value::String(format!("0x{:016x}", x.to_bits()))
}

pub fn hexes(values: &[f64]) -> Value {
    Value::Array(values.iter().map(|&x| hex(x)).collect())
}

pub fn from_hex(text: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(&text[2..], 16).expect("hex digits"))
}

/// The rule of the numbers of a case: `None` the bits, `Some(n)` within `n` units in the last
/// place.
pub type Rule = Option<u64>;

pub fn rule_of(compare: &Value, key: &str) -> Rule {
    let rule = compare.get(key).unwrap_or(&compare["default"]);
    match rule["rule"].as_str() {
        Some("bits") => None,
        Some("ulps") => Some(rule["ulps"].as_u64().expect("ulps")),
        other => panic!("no rule {other:?}"),
    }
}

/// The distance of two doubles in units in the last place, 0 of equal bits and of two NaN.
pub fn ulps(a: f64, b: f64) -> u64 {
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
pub struct Tally {
    pub cases: usize,
    pub bits: usize,
    pub within: usize,
    pub errors: usize,
    pub largest_ulps: u64,
}

/// Compares a value found with the expected one under a rule; the differences are written to
/// `failures` with their path.
pub fn compare(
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

pub fn cases(text: &str) -> Vec<Value> {
    let fixture: Value = serde_json::from_str(text).expect("a fixture");
    assert_eq!(fixture["header"]["format"], "sampling-fixtures/1");
    fixture["cases"].as_array().expect("cases").clone()
}

pub fn datum(value: &Value) -> Datum {
    serde_json::from_value(value.clone()).expect("a datum")
}

/// The hash of the bits of values (FNV-1a), the NaN of every payload one.
pub fn hash(values: &[f64]) -> u64 {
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
