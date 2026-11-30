//! DAE and DDE display must retain residuals, delays and independently defined equations.
use sbmlsim_ode::{Links, OdeSystem, RenderOptions};
use serde_json::Value;

fn source(body: &str) -> Vec<u8> {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">{body}</model></sbml>"#
    ).replace("<math $>", r#"<math xmlns="http://www.w3.org/1998/Math/MathML">"#).into_bytes()
}
fn typeset(body: &str) -> Value {
    let mut links = Links::default();
    for sid in ["x", "y", "z", "V", "p", "S"] {
        links.symbols.insert(sid.into(), format!("m/{sid}"));
    }
    links.rules.insert(0, "m/algebraicRule.0".into());
    OdeSystem::read(&source(body))
        .unwrap()
        .typeset(&links)
        .unwrap()
}

const MIXED: &str = r#"
<listOfParameters><parameter id="x" value="1" constant="false"/><parameter id="y" value="2" constant="false"/><parameter id="z" constant="false"/></listOfParameters>
<listOfRules>
<algebraicRule><math $><apply><minus/><ci>z</ci><ci>x</ci></apply></math></algebraicRule>
<rateRule variable="x"><math $><apply><minus/><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/delay">delay</csymbol><apply><plus/><ci>x</ci><ci>y</ci></apply><cn>1</cn></apply></apply></math></rateRule>
<rateRule variable="y"><math $><cn>2</cn></math></rateRule>
</listOfRules>"#;

#[test]
fn dae_and_dde_math_retains_all_equations_and_source_links() {
    let math = typeset(MIXED);
    assert_eq!(math["odes"].as_array().unwrap().len(), 2);
    assert_eq!(math["algebraic"][0]["lhs"], "0");
    assert_eq!(math["algebraic"][0]["variable"], "m/algebraicRule.0");
    assert_eq!(math["algebraic"][0]["origin"], "algebraic_rule");
    let delayed = math["odes"][0]["lines"][0].as_str().unwrap();
    assert!(delayed.contains(r"\operatorname{delay}"), "{delayed}");
    assert!(delayed.contains(r"\htmlData{pk=m/x}"));
    assert!(delayed.contains(r"\htmlData{pk=m/y}"));
    assert_eq!(math["unsupported"], serde_json::json!([]));
    assert_eq!(math["exportWarnings"].as_array().unwrap().len(), 2);
}

#[test]
fn documents_include_residuals_and_delays_but_executable_templates_refuse() {
    let model = OdeSystem::read(&source(MIXED)).unwrap();
    for fmt in ["markdown", "latex", "typst"] {
        let output = model
            .render(fmt, &RenderOptions::default())
            .unwrap()
            .content;
        assert!(output.contains("Algebraic rules"), "{fmt}");
        assert!(output.contains("delay"), "{fmt}");
        assert!(!output.contains("Unsupported constructs"), "{fmt}");
    }
    for fmt in ["python", "diffrax", "julia", "r"] {
        let error = model.render(fmt, &RenderOptions::default()).unwrap_err();
        assert!(
            error.contains("algebraic rule") && error.contains("delay"),
            "{fmt}: {error}"
        );
    }
}

#[test]
fn coupled_algebraic_species_has_no_fabricated_dilution_ode() {
    let math = typeset(
        r#"
<listOfCompartments><compartment id="V" size="1" constant="false"/></listOfCompartments>
<listOfSpecies><species id="x" compartment="V" initialConcentration="2" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/><species id="y" compartment="V" initialConcentration="1" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/></listOfSpecies>
<listOfParameters><parameter id="p" constant="false"/></listOfParameters>
<listOfRules>
<algebraicRule><math $><apply><plus/><ci>p</ci><ci>x</ci></apply></math></algebraicRule>
<algebraicRule><math $><ci>p</ci></math></algebraicRule>
<rateRule variable="V"><math $><cn>1</cn></math></rateRule>
</listOfRules>"#,
    );
    let rows = math["odes"].as_array().unwrap();
    assert!(rows.iter().any(|row| row["variable"] == "m/y"));
    assert!(!rows.iter().any(|row| row["variable"] == "m/x"));
    assert_eq!(math["algebraic"].as_array().unwrap().len(), 2);
    assert_eq!(math["unsupported"], serde_json::json!([]));
}

#[test]
fn algebraic_volume_keeps_its_symbolic_derivative_in_reaction_balances() {
    let math = typeset(
        r#"
<listOfCompartments><compartment id="V" size="1" constant="false"/></listOfCompartments>
<listOfSpecies><species id="S" compartment="V" initialConcentration="1" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/></listOfSpecies>
<listOfRules><algebraicRule><math $><apply><minus/><ci>V</ci><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">time</csymbol></apply></math></algebraicRule></listOfRules>
<listOfReactions><reaction id="r" reversible="false"><listOfProducts><speciesReference species="S" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math $><cn>1</cn></math></kineticLaw></reaction></listOfReactions>"#,
    );
    assert_eq!(math["odes"].as_array().unwrap().len(), 1);
    assert!(math["odes"][0]["lines"].to_string().contains("mathrm{d}"));
    assert_eq!(math["assignments"], serde_json::json!([]));
    assert_eq!(math["unsupported"], serde_json::json!([]));
}

#[test]
fn algebraic_only_model_and_unmatched_residuals_remain_visible() {
    let math = typeset(
        r#"<listOfParameters><parameter id="p" constant="false"/></listOfParameters><listOfRules><algebraicRule><math $><ci>p</ci></math></algebraicRule></listOfRules>"#,
    );
    assert_eq!(math["algebraic"].as_array().unwrap().len(), 1);
    assert_eq!(math["odes"], serde_json::json!([]));
    let invalid = typeset(
        r#"<listOfParameters><parameter id="p" value="1" constant="true"/></listOfParameters><listOfRules><algebraicRule><math $><ci>p</ci></math></algebraicRule></listOfRules>"#,
    );
    assert_eq!(invalid["algebraic"].as_array().unwrap().len(), 1);
    assert_eq!(
        invalid["unsupported"][0]["kind"],
        "algebraic variable matching"
    );
}
