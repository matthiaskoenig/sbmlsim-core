//! The crate against the oracle fixture of sbmlsim 0.56 (`testdata/sampling/chaos.json`, written
//! by `scripts/sampling_fixtures.py` of sbmlsim): the multi-indices of every expansion bitwise,
//! and every fit of `sbmlsim.sensitivity.chaos.fit_chaos` with the rule of its numbers, the
//! coefficients, the leave-one-out errors of every candidate degree, the indices, the mean, the
//! variance and the predictions within `1e-10` of the largest magnitude of their field (the
//! decomposition is a QR of Householder of this crate, numpy's the blocked QR of LAPACK), the
//! degrees, the counts and the multi-indices equal, and the errors with their messages.
//!
//! The fixture is compiled in, so the tests run in wasm32-wasip1 as well
//! (`cargo test -p sbmlsim-chaos --target wasm32-wasip1`), where a hash of the bits of every fit
//! holds the wasm build to the native one.

use serde_json::Value;

use sbmlsim_chaos::{ChaosFit, FitOptions, Shape, expansion, fit};

const CHAOS: &str = include_str!("../../../testdata/sampling/chaos.json");

fn cases() -> Vec<Value> {
    let fixture: Value = serde_json::from_str(CHAOS).expect("a fixture");
    assert_eq!(fixture["header"]["format"], "sampling-fixtures/1");
    fixture["cases"].as_array().expect("cases").clone()
}

fn from_hex(text: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(&text[2..], 16).expect("hex digits"))
}

/// The doubles of a field of the fixture, nested arrays flattened in their order.
fn doubles(value: &Value, out: &mut Vec<f64>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| doubles(item, out)),
        Value::String(text) if text.starts_with("0x") => out.push(from_hex(text)),
        Value::String(text) => out.push(text.parse().expect("a double")),
        Value::Number(n) => out.push(n.as_f64().expect("a double")),
        Value::Null => out.push(f64::NAN),
        other => panic!("no double {other}"),
    }
}

fn flat(value: &Value) -> Vec<f64> {
    let mut out = Vec::new();
    doubles(value, &mut out);
    out
}

/// A matrix of the fixture as its rows of doubles: its row-major values and its columns.
fn matrix(value: &Value) -> Option<(Vec<f64>, usize, usize)> {
    let rows = value.as_array()?;
    let columns = rows.first()?.as_array()?.len();
    if rows
        .iter()
        .any(|row| row.as_array().map(Vec::len) != Some(columns))
    {
        return None;
    }
    Some((flat(value), rows.len(), columns))
}

/// The tally of a field: the largest difference relative to its largest finite magnitude.
#[derive(Default)]
struct Deviation {
    largest: f64,
}

/// Compares the doubles of a field under the rule `rtol` relative to the field: every pair
/// within `rtol` times the largest finite magnitude of the expected values, a value which is
/// not finite equal (an infinity the same, a NaN a NaN).
fn compare(
    name: &str,
    field: &str,
    found: &[f64],
    expected: &[f64],
    rtol: f64,
    deviation: &mut Deviation,
    failures: &mut Vec<String>,
) {
    if found.len() != expected.len() {
        failures.push(format!(
            "{name}.{field}: {} values instead of {}",
            found.len(),
            expected.len()
        ));
        return;
    }
    let scale = expected
        .iter()
        .filter(|x| x.is_finite())
        .fold(0.0_f64, |m, x| m.max(x.abs()));
    for (k, (&a, &b)) in found.iter().zip(expected).enumerate() {
        if !b.is_finite() {
            let same = (a.is_nan() && b.is_nan()) || a == b;
            if !same {
                failures.push(format!("{name}.{field}[{k}]: {a:e} instead of {b:e}"));
            }
            continue;
        }
        let difference = (a - b).abs();
        if scale > 0.0 {
            deviation.largest = deviation.largest.max(difference / scale);
        }
        if difference.is_nan() || difference > rtol * scale {
            failures.push(format!(
                "{name}.{field}[{k}]: {a:e} instead of {b:e} ({:e} of {scale:e})",
                difference / scale
            ));
        }
    }
}

fn integers(value: &Value) -> Vec<i64> {
    let mut out = Vec::new();
    fn walk(value: &Value, out: &mut Vec<i64>) {
        match value {
            Value::Array(items) => items.iter().for_each(|item| walk(item, out)),
            Value::Number(n) => out.push(n.as_i64().expect("an integer")),
            other => panic!("no integer {other}"),
        }
    }
    walk(value, &mut out);
    out
}

/// The options of a case: its degree (5 without), q, the cap and the parameters.
fn options(input: &Value, threads: usize) -> FitOptions {
    FitOptions {
        degree: input.get("degree").and_then(Value::as_i64).unwrap_or(5),
        q: input.get("q").and_then(Value::as_f64).unwrap_or(1.0),
        max_interaction: input.get("max_interaction").and_then(Value::as_i64),
        parameters: input
            .get("parameters")
            .and_then(Value::as_array)
            .map(|names| {
                names
                    .iter()
                    .map(|name| name.as_str().expect("a name").to_owned())
                    .collect()
            }),
        threads,
    }
}

/// The fit of a case, `None` for the points or values the fixture gives as a vector, whose
/// dimensions the bindings check.
fn run(case: &Value, threads: usize) -> Option<Result<ChaosFit, String>> {
    let input = &case["input"];
    let (points, n, d) = matrix(&input["points"])?;
    let (values, rows, elements) = matrix(&input["values"])?;
    let shape = Shape {
        points: n,
        inputs: d,
        rows,
        elements,
    };
    Some(fit(&points, &values, shape, &options(input, threads)).map_err(|error| error.to_string()))
}

#[test]
fn the_multi_indices_are_those_of_sbmlsim() {
    let mut seen = 0;
    for case in cases() {
        let name = case["case"].as_str().unwrap();
        if !name.starts_with("expansion_") {
            continue;
        }
        let input = &case["input"];
        let basis = expansion(
            input["d"].as_u64().unwrap() as usize,
            input["degree"].as_u64().unwrap() as u32,
            input["q"].as_f64().unwrap(),
            input["max_interaction"].as_u64().map(|cap| cap as usize),
        )
        .unwrap();
        let expected: Vec<u32> = integers(&case["output"]["multi_indices"])
            .into_iter()
            .map(|x| x as u32)
            .collect();
        assert_eq!(basis.multi_indices(), expected, "{name}");
        seen += 1;
    }
    assert_eq!(seen, 5);
}

#[test]
fn every_fit_is_the_one_of_sbmlsim() {
    let mut failures = Vec::new();
    let mut deviations: Vec<(String, f64)> = Vec::new();
    let (mut fits, mut errors) = (0, 0);
    for case in cases() {
        let name = case["case"].as_str().unwrap();
        if name.starts_with("expansion_") {
            continue;
        }
        let rule = &case["compare"]["default"];
        assert_eq!(rule["rule"], "rtol");
        assert_eq!(rule["relative_to"], "field");
        let rtol = rule["rtol"].as_f64().unwrap();
        let Some(found) = run(&case, 1) else {
            // the vectors of the points or the values, which the bindings refuse
            assert!(
                name.ends_with("one_dimensional"),
                "{name} has no matrices of points and values"
            );
            continue;
        };
        if let Some(error) = case["error"].as_object() {
            match found {
                Err(message) => {
                    assert_eq!(error["type"], "ValueError", "{name}");
                    assert_eq!(message, error["message"].as_str().unwrap(), "{name}");
                    errors += 1;
                }
                Ok(_) => failures.push(format!("{name}: no error {}", error["message"])),
            }
            continue;
        }
        let chaos = match found {
            Ok(chaos) => chaos,
            Err(message) => {
                failures.push(format!("{name}: {message}"));
                continue;
            }
        };
        fits += 1;
        let output = &case["output"];
        let multi: Vec<u32> = integers(&output["multi_indices"])
            .into_iter()
            .map(|x| x as u32)
            .collect();
        assert_eq!(chaos.basis.multi_indices(), multi, "{name}");
        let counts: Vec<usize> = integers(&output["counts"])
            .into_iter()
            .map(|x| x as usize)
            .collect();
        assert_eq!(chaos.counts, counts, "{name}");
        let degrees: Vec<u32> = integers(&output["degree"])
            .into_iter()
            .map(|x| x as u32)
            .collect();
        assert_eq!(chaos.degree, degrees, "{name}: the degrees");
        let probe = flat(&output["probe"]);
        let predicted = chaos.predict(&probe, 1).unwrap();
        let fields: [(&str, Vec<f64>); 10] = [
            ("loo", chaos.loo.clone()),
            ("candidate_loo", chaos.candidate_loo.clone()),
            ("coefficients", chaos.coefficients.clone()),
            ("first_order", chaos.first_order()),
            ("total_order", chaos.total_order()),
            ("second_order", chaos.second_order()),
            ("mean", chaos.mean()),
            ("variance", chaos.variance()),
            ("predict", predicted),
            ("probe", probe.clone()),
        ];
        for (field, values) in fields {
            let mut deviation = Deviation::default();
            compare(
                name,
                field,
                &values,
                &flat(&output[field]),
                rtol,
                &mut deviation,
                &mut failures,
            );
            deviations.push((format!("{name}.{field}"), deviation.largest));
        }
    }
    let largest = deviations
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .cloned()
        .unwrap_or_default();
    println!("{fits} fits, {errors} errors, largest relative deviation {largest:?}");
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!((fits, errors), (5, 5));
}

/// The fits do not depend on the threads.
#[cfg(not(target_family = "wasm"))]
#[test]
fn the_threads_do_not_change_a_bit() {
    for case in cases() {
        let Some(Ok(one)) = run(&case, 1) else {
            continue;
        };
        for threads in [2, 3, 8] {
            let Some(Ok(many)) = run(&case, threads) else {
                panic!("{} fails on {threads} threads", case["case"]);
            };
            assert_eq!(many, one, "{} on {threads} threads", case["case"]);
        }
    }
}

/// The hash of the bits of every fit of the fixture (FNV-1a): the same natively and in
/// wasm32-wasip1.
#[test]
fn the_fits_have_the_same_bits_on_every_target() {
    let mut values = Vec::new();
    for case in cases() {
        let Some(Ok(chaos)) = run(&case, 1) else {
            continue;
        };
        values.extend(&chaos.coefficients);
        values.extend(&chaos.loo);
        values.extend(&chaos.candidate_loo);
        values.extend(chaos.first_order());
        values.extend(chaos.total_order());
        values.extend(chaos.second_order());
        values.extend(chaos.variance());
    }
    let found = values
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |state, value| {
            let value = if value.is_nan() { f64::NAN } else { *value };
            value
                .to_bits()
                .to_le_bytes()
                .iter()
                .fold(state, |s, &byte| {
                    (s ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
                })
        });
    println!("hash: {found:#018x}");
    assert_eq!(found, 0x56d7_8fb7_1d4b_b684);
}
