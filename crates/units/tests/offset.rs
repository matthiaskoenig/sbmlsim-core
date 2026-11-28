//! The temperatures with an offset against pint (`testdata/units_offset.json`, written by
//! `scripts/units_offset.py` from `sbmlsim.units.ureg`): a temperature alone converts affinely
//! to the bits of `Quantity(values, from).to(to)`, an offset unit in a product, a quotient or a
//! power is a temperature difference with the factor, the dimensions and the name of pint, and
//! what pint refuses is refused.

use std::collections::BTreeMap;
use std::path::PathBuf;

use sbmlsim_units::{DIMENSIONS, Registry, UnitError};
use serde_json::Value;

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/units_offset.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("the fixture is read"))
        .expect("the fixture is JSON")
}

fn numbers(value: &Value) -> Vec<f64> {
    value
        .as_array()
        .expect("numbers")
        .iter()
        .map(|x| x.as_f64().expect("a number"))
        .collect()
}

#[test]
fn a_temperature_converts_to_the_bits_of_pint() {
    let registry = Registry::new();
    let fixture = fixture();
    let conversions = fixture["conversions"].as_array().unwrap();
    assert_eq!(conversions.len(), 38);
    let mut failures = Vec::new();
    for entry in conversions {
        let (from, to) = (
            entry["from"].as_str().unwrap(),
            entry["to"].as_str().unwrap(),
        );
        let mut values = numbers(&entry["values"]);
        let expected = numbers(&entry["converted"]);
        match registry.convert(&mut values, from, to) {
            Ok(()) => {
                for (ours, pint) in values.iter().zip(&expected) {
                    if ours.to_bits() != pint.to_bits() {
                        failures.push(format!("{from} -> {to}: {ours} != pint {pint}"));
                    }
                }
            }
            Err(err) => failures.push(format!("{from} -> {to}: {err}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn an_offset_unit_in_a_product_is_a_temperature_difference() {
    let registry = Registry::new();
    let fixture = fixture();
    let mut failures = Vec::new();
    for entry in fixture["differences"].as_array().unwrap() {
        let expression = entry["expression"].as_str().unwrap();
        let unit = registry.parse(expression).unwrap();
        let dims: BTreeMap<String, f64> = entry["dimensions"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_f64().unwrap()))
            .collect();
        let ours: BTreeMap<String, f64> = DIMENSIONS
            .iter()
            .zip(unit.dims)
            .filter(|(_, e)| *e != 0)
            .map(|(name, e)| (format!("[{name}]"), f64::from(e)))
            .collect();
        let factor = entry["factor_to_root"].as_f64().unwrap();
        let named = registry.named(expression).unwrap().to_string();
        if unit.factor.to_bits() != factor.to_bits() || ours != dims || named != entry["named"] {
            failures.push(format!(
                "{expression}: {} {ours:?} {named}, pint {entry}",
                unit.factor
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn what_pint_refuses_is_refused() {
    let registry = Registry::new();
    let fixture = fixture();
    for entry in fixture["refused"].as_array().unwrap() {
        let (from, to) = (
            entry["from"].as_str().unwrap(),
            entry["to"].as_str().unwrap(),
        );
        let mut values = [1.0, 2.0];
        let err = registry.convert(&mut values, from, to).unwrap_err();
        assert_eq!(values, [1.0, 2.0], "{from} -> {to}");
        let expected = match entry["error"].as_str().unwrap() {
            "OffsetUnitCalculusError" => matches!(err, UnitError::Offset { .. }),
            // other dimensions, or a temperature into a difference of temperatures
            "DimensionalityError" => {
                matches!(err, UnitError::Dimension { .. } | UnitError::Offset { .. })
            }
            other => panic!("an error of pint {other}"),
        };
        assert!(expected, "{from} -> {to}: {err}");
    }
}

#[test]
fn a_temperature_with_an_offset_has_no_factor() {
    let registry = Registry::new();
    for (from, to) in [
        ("degC", "K"),
        ("K", "degC"),
        ("degF", "degC"),
        ("degC", "degC"),
    ] {
        let err = registry.factor(from, to).unwrap_err();
        assert!(
            matches!(err, UnitError::Offset { .. }),
            "{from} {to}: {err}"
        );
    }
    let err = registry.parse("degC").unwrap_err();
    assert_eq!(
        err,
        UnitError::Offset {
            expression: "degC".to_owned(),
            unit: "degree_Celsius".to_owned(),
        }
    );
    // pint names the unit of a temperature alone without `delta_`
    assert_eq!(
        registry.named("degC").unwrap().to_string(),
        "degree_Celsius"
    );
    // a temperature difference has a factor
    assert_eq!(registry.factor("degC/min", "K/hr").unwrap(), 60.0);
}

#[test]
fn a_unit_id_of_a_temperature_is_one_too() {
    let ids = BTreeMap::from([("celsius_id".to_owned(), "degC".to_owned())]);
    let registry = Registry::new().with_model_units(&BTreeMap::new(), &ids);
    let mut values = [37.0];
    registry.convert(&mut values, "celsius_id", "K").unwrap();
    assert_eq!(values, [310.15]);
    registry.convert(&mut values, "K", "celsius_id").unwrap();
    assert_eq!(values, [37.0]);
    // in a quotient the id is a temperature difference
    assert_eq!(registry.factor("celsius_id/min", "K/min").unwrap(), 1.0);
}

#[test]
fn an_offset_unit_cannot_be_defined_or_redefined() {
    let mut registry = Registry::new();
    assert!(matches!(
        registry.define("body_temperature", "degC").unwrap_err(),
        UnitError::Offset { .. }
    ));
    assert!(matches!(
        registry.define("degC", "kelvin").unwrap_err(),
        UnitError::Redefinition { .. }
    ));
    // a rate of a temperature is a unit like any other
    registry.define("warming", "degC/min").unwrap();
    assert_eq!(registry.factor("warming", "K/s").unwrap(), 1.0 / 60.0);
}
