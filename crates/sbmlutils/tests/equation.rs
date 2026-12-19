use sbmlsim_utils::equation::{parse, parse_factory};

#[test]
fn sides_modifiers_and_coefficients() {
    let eq = parse("1e-3 A+2.5E+2 B <-> f * C + D [M1, M2; M3]").unwrap();
    assert!(eq.reversible);
    assert_eq!(eq.reactants[0].stoichiometry, Some(0.001));
    assert_eq!(eq.reactants[1].stoichiometry, Some(250.0));
    assert!(eq.reactants[1].constant);
    let variable = &eq.products[0];
    assert_eq!(variable.id.as_deref(), Some("f"));
    assert_eq!(variable.species, "C");
    assert!(!variable.constant);
    assert_eq!(variable.stoichiometry, None);
    assert_eq!(eq.products[1].stoichiometry, Some(1.0));
    assert_eq!(
        eq.modifiers
            .iter()
            .map(|m| m.species.as_str())
            .collect::<Vec<_>>(),
        ["M1", "M2", "M3"]
    );
}

#[test]
fn empty_sides_and_alternative_arrows() {
    assert!(parse("").unwrap().reversible);
    assert!(parse("=> cit").unwrap().reactants.is_empty());
    assert!(parse("f acoa -> []").unwrap().products.is_empty());
    assert!(!parse("A+2 B => C").unwrap().reversible);
    assert!(parse("A <=> B").unwrap().reversible);
    assert_eq!(parse("S1e+2 B -> C").unwrap().reactants.len(), 2);
}

#[test]
fn rejects_malformed_equations_and_invalid_sbml_ids() {
    for s in [
        "A => B => C",
        "A <=> B -> C",
        "A -> B [M1][M2]",
        "A -> B [M1] C",
        "A [M] => B",
        "A -> B [M",
        "A => B ]",
        "A + => B",
        "A => + B",
        "A++B => C",
        "A - B => C",
        "-1 A => B",
        "A => 2 B - C",
        "2 ** A => B",
        "A -> 3",
        "NaN A -> B",
        "1e999 A -> B",
        "A -> B [bad id]",
    ] {
        assert!(parse(s).is_err(), "{s}");
    }
    assert!(parse(&"A".repeat(65_537)).is_err());
}

#[test]
fn build_preserves_unset_stoichiometry_for_symbolic_coefficients() {
    let model = serde_json::from_value(serde_json::json!({
        "id":"conversion",
        "reactions":[{"id":"r","equation":"A => f B [E]"}]
    }))
    .unwrap();
    let xml = sbmlsim_utils::build::write(&model).unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let product = doc
        .descendants()
        .find(|n| n.attribute("id") == Some("f"))
        .unwrap();
    assert_eq!(product.attribute("species"), Some("B"));
    assert_eq!(product.attribute("constant"), Some("false"));
    assert_eq!(product.attribute("stoichiometry"), None);
    assert!(
        doc.descendants()
            .any(|n| n.tag_name().name() == "modifierSpeciesReference"
                && n.attribute("species") == Some("E"))
    );
}

#[test]
fn factory_defers_identifier_validation_but_keeps_coefficients() {
    let text = "2*A + 1e-3 2B + nu? * a  label <=> 3C [M 1; M?]";
    assert!(parse(text).is_err());
    let eq = parse_factory(text).unwrap();
    assert!(eq.reversible);
    assert_eq!(eq.reactants[0].species, "A");
    assert_eq!(eq.reactants[0].stoichiometry, Some(2.0));
    assert_eq!(eq.reactants[1].species, "2B");
    assert_eq!(eq.reactants[1].stoichiometry, Some(0.001));
    assert_eq!(eq.reactants[2].id.as_deref(), Some("nu?"));
    assert_eq!(eq.reactants[2].species, "a label");
    assert!(!eq.reactants[2].constant);
    assert_eq!(eq.products[0].species, "3C");
    assert_eq!(eq.modifiers[0].species, "M 1");
    assert_eq!(eq.modifiers[1].species, "M?");
    assert!(parse_factory("").unwrap().reversible);
}

#[test]
fn factory_reports_structural_errors_and_rejects_nonfinite_stoichiometry() {
    for (text, detail) in [
        ("A => B [M][N]", "Modifier list"),
        ("A => B [M[Z]]", "Modifier list"),
        ("A => B ]", "Modifier list"),
        ("A => B -> C", "left and right side"),
        ("A + => B", "must separate two species"),
        ("A => -2 B", "negative stoichiometries"),
        ("NaN A => B", "finite nonnegative"),
        ("1e999 A => B", "finite nonnegative"),
        ("A => INF*B", "finite nonnegative"),
    ] {
        let error = parse_factory(text).unwrap_err().to_string();
        assert!(error.contains(detail), "{text}: {error}");
    }
    assert!(parse_factory(&"A".repeat(65_537)).is_err());
}

#[test]
fn factory_distinguishes_numeric_separators_from_identifiers() {
    let eq = parse_factory("S1e+1_2e+3 Y => _12 Z").unwrap();
    assert_eq!(eq.reactants[0].species, "S1e");
    assert_eq!(eq.reactants[1].stoichiometry, Some(12_000.0));
    assert_eq!(eq.products[0].id.as_deref(), Some("_12"));
    assert!(parse("1_000 Y => Z").is_err());
}
