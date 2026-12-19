use sbmlsim_utils::unit_expression::parse;

fn check(input: &str, expected: &[(&str, f64, f64)]) {
    let factors = parse(input).unwrap();
    assert_eq!(factors.len(), expected.len(), "{input}");
    for (f, &(kind, multiplier, exponent)) in factors.iter().zip(expected) {
        assert_eq!(f.kind, kind, "{input}");
        assert_eq!(f.scale, 0);
        assert_eq!(f.exponent, exponent, "{input}");
        assert!(
            (f.multiplier / multiplier - 1.0).abs() < 1e-12,
            "{input}: {f:?}"
        );
    }
}

#[test]
fn prefixed_and_derived_units() {
    check(
        "0.5 mmole/cm**3",
        &[("mole", 0.0005, 1.0), ("metre", 0.01, -3.0)],
    );
    check(
        "ml/(min*kg)",
        &[
            ("litre", 0.001, 1.0),
            ("second", 60.0, -1.0),
            ("gram", 1000.0, -1.0),
        ],
    );
    check(
        "µmol per litre",
        &[("mole", 1e-6, 1.0), ("litre", 1.0, -1.0)],
    );
    check("mg/g", &[("gram", 1e-3, 1.0), ("gram", 1.0, -1.0)]);
    check(
        "2 micrograms / day",
        &[("gram", 2e-6, 1.0), ("second", 86400.0, -1.0)],
    );
}

#[test]
fn magnitude_uses_the_signed_exponent() {
    check("mm**2", &[("metre", 0.001, 2.0)]);
    check("10/l", &[("litre", 0.1, -1.0)]);
    check("1e-3/min", &[("second", 60000.0, -1.0)]);
    check("4 / hr^2", &[("second", 1800.0, -2.0)]);
    check("(2 m/s)^2", &[("metre", 2.0, 2.0), ("second", 1.0, -2.0)]);
}

#[test]
fn cancellation_and_order() {
    check("m/m*s*m", &[("second", 1.0, 1.0), ("metre", 1.0, 1.0)]);
    check("2 mL/millilitre", &[("dimensionless", 2.0, 1.0)]);
    check("dimensionless/s", &[("second", 1.0, -1.0)]);
    check("s^-1 * s", &[("dimensionless", 1.0, 1.0)]);
    check("m^0", &[("dimensionless", 1.0, 1.0)]);
}

#[test]
fn rejects_unsupported_or_malformed_input() {
    for text in [
        "",
        "mM",
        "notAUnit",
        "-1/m**2",
        "0 m",
        "1/0",
        "NaN",
        "1e999 m",
        "m^",
        "m^2^3",
        "2.4.5 m",
        "(mg/s",
        "m)",
        "m//s",
        "m + s",
        "s^1e200 * (s^1e200)^1e200",
    ] {
        assert!(parse(text).is_err(), "{text}");
    }
    assert!(parse(&"m".repeat(4097)).is_err());
    assert!(parse(&format!("{}s{}", "(".repeat(17), ")".repeat(17))).is_err());
}

#[test]
fn build_writes_inverse_minute_with_magnitude() {
    let model = serde_json::from_value(serde_json::json!({
        "id":"rate",
        "units":[{"id":"per_min","expression":"1e-3/min"}]
    }))
    .unwrap();
    let xml = sbmlsim_utils::build::write(&model).unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let unit = doc
        .descendants()
        .find(|n| n.tag_name().name() == "unit")
        .unwrap();
    assert_eq!(unit.attribute("kind"), Some("second"));
    assert_eq!(unit.attribute("multiplier"), Some("60000"));
    assert_eq!(unit.attribute("exponent"), Some("-1"));
    assert_eq!(unit.attribute("scale"), Some("0"));
}
