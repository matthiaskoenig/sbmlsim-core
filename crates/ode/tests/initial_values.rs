//! Initial equations show the values set by the model for its states.
use sbmlsim_ode::{Links, OdeSystem};
use serde_json::{Value, json};

fn typeset(source: &[u8], symbols: &[&str]) -> Value {
    let links = Links {
        symbols: symbols
            .iter()
            .map(|&id| (id.into(), format!("model/{id}")))
            .collect(),
        ..Links::default()
    };
    OdeSystem::read(source).unwrap().typeset(&links).unwrap()
}

fn initial_row<'a>(math: &'a Value, pk: &str) -> Option<&'a Value> {
    math["initial"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["variable"] == pk)
}

#[test]
fn a_variable_compartment_and_its_species_have_initial_equations() {
    let math = typeset(
        include_bytes!("../../../testdata/ode/variable_compartment.xml"),
        &["Vc", "Va", "S1", "S2", "S3", "B"],
    );
    for id in ["Vc", "S1", "S3", "B"] {
        let pk = format!("model/{id}");
        assert!(
            math["odes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["variable"] == pk)
        );
        let initial = initial_row(&math, &pk).expect("state with an authored initial value");
        assert_eq!(initial["origin"], "initial_value");
        assert_eq!(initial["lines"], json!(["1"]));
    }
    let converted = initial_row(&math, "model/S2").unwrap();
    assert_eq!(converted["origin"], "initial_value");
    assert_eq!(
        converted["lines"],
        json!([r"\frac{1}{\htmlData{pk=model/Va}{\mathrm{Va}}}"])
    );
}

#[test]
fn initial_equations_distinguish_declarations_assignments_and_unset_values() {
    let math = typeset(
        include_bytes!("initial_values.xml"),
        &[
            "V", "W", "P", "N", "S", "A", "x", "y", "z", "k", "a", "rSet", "rUnset",
        ],
    );
    let initial = |id| initial_row(&math, &format!("model/{id}"));
    let state = |id| {
        let pk = format!("model/{id}");
        math["odes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["variable"] == pk)
    };
    for (id, value) in [("V", "2"), ("P", "0"), ("x", "0"), ("rSet", "2")] {
        assert!(state(id));
        let row = initial(id).unwrap();
        assert_eq!(row["origin"], "initial_value");
        assert_eq!(row["lines"], json!([value]));
    }
    for id in ["W", "N", "y", "rUnset"] {
        assert!(state(id));
        assert!(initial(id).is_none(), "{id} has no declared initial value");
    }
    assert!(state("z"));
    assert_eq!(initial("z").unwrap()["origin"], "initial_assignment");
    assert_eq!(initial("z").unwrap()["lines"], json!(["5"]));
    assert!(!state("k"));
    assert_eq!(initial("k").unwrap()["origin"], "initial_assignment");
    assert_eq!(
        initial("k").unwrap()["lines"],
        json!([r"\htmlData{pk=model/z}{z} + 1"])
    );
    assert!(!state("a"));
    assert!(initial("a").is_none());
    for id in ["S", "A"] {
        assert_eq!(initial(id).unwrap()["origin"], "initial_value");
        assert!(
            initial(id).unwrap()["lines"][0]
                .as_str()
                .unwrap()
                .contains(r"\htmlData{pk=model/W}")
        );
    }
}
