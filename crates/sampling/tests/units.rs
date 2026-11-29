//! The units of the host in the requests of the sampling: a unit sbmlsim defines with
//! `define_unit` (`IU_x`) and a unit of a model whose factor is no prefix (`weird`), which the
//! registry of pint of `sbmlsim-units` does not have, convert inside a call which defines them
//! and are refused, naming the unit, outside of it, as sbmlsim 0.56 converted them with pint.

use sbmlsim_sampling::design::design;
use sbmlsim_sampling::propagation::{Ask, Propagation};
use sbmlsim_sampling::uncertain::moments;
use sbmlsim_sampling::units::{Units, with_units};
use sbmlsim_sampling::{Datum, Distribution, ErrorKind, Number};

/// A datum of JSON text, its dictionaries in the order of the text.
fn datum(text: &str) -> Datum {
    serde_json::from_str(text).unwrap()
}

fn units(pairs: &[(&str, &str)]) -> Units {
    pairs
        .iter()
        .map(|(n, e)| ((*n).to_owned(), (*e).to_owned()))
        .collect()
}

/// A normal of a mean in `IU_x` and a standard deviation in `milliIU_x`.
const NORMAL_IU: &str = r#"{"type": "Normal", "mean": {"value": 1.0, "unit": "IU_x"},
    "sd": {"value": 100.0, "unit": "milliIU_x"}, "cv": null}"#;

/// A truncated relative log-normal with a lower bound in seconds, whose reference is in `weird`.
const TRUNCATED_WEIRD: &str = r#"{"type": "Truncated", "distribution": {"type": "LogNormal",
    "median": null, "cv": 0.5}, "lower": {"value": 14.0, "unit": "second"}, "upper": null}"#;

#[test]
fn a_distribution_in_units_of_the_host_converts_with_them() {
    let error = Distribution::from_datum(&datum(NORMAL_IU))
        .and_then(|d| d.ppf(&[0.5], None))
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Value);
    assert!(error.message.contains("'milliIU_x'"), "{}", error.message);
    let host = units(&[("IU_x", "0.6 * microgram")]);
    let quantity = with_units(&host, || {
        Distribution::from_datum(&datum(NORMAL_IU))?.ppf(&[0.5, 0.975], None)
    })
    .unwrap();
    assert_eq!(quantity.unit.as_deref(), Some("IU_x"));
    assert_eq!(quantity.values[0], 1.0);
    assert!((quantity.values[1] - (1.0 + 0.1 * 1.959_963_984_540_054)).abs() < 1e-12);
    let p = with_units(&host, || {
        Distribution::from_datum(&datum(NORMAL_IU))?.cdf(&[1.0], None)
    })
    .unwrap();
    assert_eq!(p, vec![0.5]);
}

#[test]
fn a_truncation_bound_converts_into_a_unit_of_the_model() {
    let weird = Number::from_datum(&datum(r#"{"value": 2.0, "unit": "weird"}"#))
        .unwrap()
        .unwrap();
    let truncated = Distribution::from_datum(&datum(TRUNCATED_WEIRD)).unwrap();
    let error = truncated.ppf(&[0.5], Some(&weird)).unwrap_err();
    assert!(error.message.contains("'weird'"), "{}", error.message);
    let host = units(&[("weird", "7.3 * second")]);
    let quantity = with_units(&host, || truncated.ppf(&[0.0, 0.5, 1.0], Some(&weird))).unwrap();
    assert_eq!(quantity.unit.as_deref(), Some("weird"));
    // 14 s are 14 / 7.3 weird, the lower bound of every draw
    assert!(quantity.values.iter().all(|&v| v >= 14.0 / 7.3 - 1e-12));
}

#[test]
fn a_design_reads_the_units_of_its_request() {
    let request = |units: &str| {
        datum(&format!(
            r#"{{"method": "random", "distributions": {{"k": {TRUNCATED_WEIRD}, "a": {NORMAL_IU}}},
            "options": {{"n": 16}}, "seed": 3, "references": {{"k": {{"value": 2.0,
            "unit": "weird"}}}}{units}}}"#
        ))
    };
    let error = design(&request("")).unwrap_err();
    assert!(
        error.message.contains("is not defined"),
        "{}",
        error.message
    );
    let answer = design(&request(
        r#", "units": {"IU_x": "0.6 * microgram", "weird": "7.3 * second"}"#,
    ))
    .unwrap();
    let (_, k) = &answer.values[0];
    assert_eq!(k.unit.as_deref(), Some("weird"));
    assert!(k.values.iter().all(|&v| v >= 14.0 / 7.3 - 1e-12));
    // the units are no part of the record
    assert!(answer.record.get("units").is_none());
}

#[test]
fn a_definition_of_the_host_the_registry_refuses_names_the_unit() {
    let request = datum(
        r#"{"method": "random", "distributions": {"k": {"type": "Uniform", "lower": 0.0,
        "upper": 1.0, "relative": null}}, "options": {"n": 2}, "seed": 1,
        "units": {"second": "2 * second"}}"#,
    );
    let error = design(&request).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Value);
    assert!(
        error
            .message
            .starts_with("The unit 'second' = '2 * second' of the host:"),
        "{}",
        error.message
    );
    let error = design(&datum(
        r#"{"method": "random", "distributions": {}, "units": ["IU_x"]}"#,
    ))
    .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Type);
}

#[test]
fn the_moments_convert_with_the_units_of_the_host() {
    let host = units(&[("IU_x", "0.6 * microgram")]);
    let found = with_units(&host, || {
        moments(
            &Distribution::from_datum(&datum(NORMAL_IU))?,
            Some("milliIU_x"),
        )
    })
    .unwrap();
    assert!((found.mean - 1000.0).abs() < 1e-9);
    assert!((found.sd - 100.0).abs() < 1e-9);
}

#[test]
fn a_propagation_reads_the_unit_definitions_of_its_request() {
    let request = |definitions: &str| {
        datum(&format!(
            r#"{{"scenarios": ["default"], "variables": [{{"key": "a", "distribution":
            {NORMAL_IU}}}], "seed": 1, "n": 8, "outputs": ["y"]{definitions}}}"#
        ))
    };
    let draws = |mut propagation: Propagation| match propagation.ask().unwrap() {
        Ask::Draws(draws) => draws.values,
        other => panic!("{other:?}"),
    };
    let opened = Propagation::open(&request(""));
    let refused = match opened {
        Err(error) => error,
        Ok(mut propagation) => propagation.ask().unwrap_err(),
    };
    assert!(refused.message.contains("milliIU_x"), "{}", refused.message);
    let values = draws(
        Propagation::open(&request(
            r#", "unit_definitions": {"IU_x": "0.6 * microgram"}"#,
        ))
        .unwrap(),
    );
    assert_eq!(values[0].1.unit.as_deref(), Some("IU_x"));
    assert_eq!(values[0].1.values.len(), 8);
}
