//! Flux balance constraint rules across Core and FBC versions.
use sbmlsim_utils::validate::validate;

const MODEL: &str = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" xmlns:f="http://www.sbml.org/sbml/level3/version1/fbc/version3" level="3" version="2" f:required="false">
<model id="m" f:strict="true">
<listOfCompartments><compartment id="c" constant="true" size="1" units="litre" spatialDimensions="3"/></listOfCompartments>
<listOfSpecies><species id="s" compartment="c" initialAmount="1" substanceUnits="mole" constant="false" boundaryCondition="false" hasOnlySubstanceUnits="true" f:charge="1.5"/></listOfSpecies>
<listOfParameters><parameter id="p" constant="true" value="1" units="dimensionless"/></listOfParameters>
<listOfReactions><reaction id="R" reversible="true" f:lowerFluxBound="p" f:upperFluxBound="p">
<listOfReactants><speciesReference id="sr" species="s" constant="true" stoichiometry="1"/></listOfReactants>
</reaction></listOfReactions>
<f:listOfObjectives f:activeObjective="obj"><f:objective id="obj" f:id="obj" f:type="maximize">
<f:listOfFluxObjectives><f:fluxObjective f:reaction="R" f:coefficient="1" f:variableType="linear"/></f:listOfFluxObjectives>
</f:objective></f:listOfObjectives>
<f:listOfUserDefinedConstraints><f:userDefinedConstraint f:lowerBound="p" f:upperBound="p">
<f:listOfUserDefinedConstraintComponents><f:userDefinedConstraintComponent f:variable="R" f:coefficient="p" f:variableType="linear"/></f:listOfUserDefinedConstraintComponents>
</f:userDefinedConstraint></f:listOfUserDefinedConstraints>
</model></sbml>"#;

fn codes(xml: &str) -> Vec<u32> {
    validate(xml)
        .unwrap()
        .findings
        .into_iter()
        .map(|f| f.code)
        .filter(|c| (2000000..3000000).contains(c))
        .collect()
}

#[test]
fn attributes_and_identifiers() {
    assert_eq!(codes(MODEL), Vec::<u32>::new());
    for (from, to, code) in [
        ("f:charge=\"1.5\"", "f:charge=\"x\"", 2020304),
        ("f:charge", "f:bad", 2020301),
        ("f:activeObjective", "f:id=\"q\" f:activeObjective", 2020206),
        ("f:type", "compartment=\"c\" f:type", 2020501),
        ("f:reaction", "f:id=\"sr\" f:reaction", 2010301),
        ("f:reaction", "f:id=\"1bad\" f:reaction", 2010302),
        ("f:variable=", "f:unknown=\"p\" f:variable=", 2021303),
        (
            "<f:listOfUserDefinedConstraintComponents>",
            "<f:listOfUserDefinedConstraintComponents f:id=\"q\">",
            2021409,
        ),
    ] {
        assert_eq!(codes(&MODEL.replace(from, to)), [code], "{from}");
    }
}

#[test]
fn strict_assignments_and_legacy_flux_lists() {
    let xml=MODEL.replace("<listOfReactions>",r#"<listOfInitialAssignments><initialAssignment symbol="sr"><math xmlns="http://www.w3.org/1998/Math/MathML"><cn>1</cn></math></initialAssignment></listOfInitialAssignments><listOfReactions>"#);
    assert_eq!(codes(&xml), [2020716]);
    assert!(codes(&xml.replace("f:strict=\"true\"", "f:strict=\"false\"")).is_empty());
    let xml = MODEL.replace("listOfFluxObjectives", "listOfFluxes");
    assert!(codes(&xml).is_empty());
    assert_eq!(
        codes(&xml.replace("f:coefficient=\"1\"", "f:coefficient=\"INF\"")),
        [2020608]
    );
}

#[test]
fn sbase_identifiers_resolve_for_version_two_packages() {
    let xml = MODEL.replace(" f:id=\"obj\"", "").replace(
        "</model>",
        r#"<f:listOfGeneProducts><f:geneProduct id="g" name="gene" f:label="g"/></f:listOfGeneProducts></model>"#,
    );
    assert_eq!(codes(&xml), codes(MODEL));
    assert!(codes(&xml.replace("id=\"g\"", "id=\"sr\"")).contains(&2010301));
    assert!(codes(&xml.replace("id=\"g\"", "id=\"2bad\"")).contains(&2010302));
    assert!(codes(&xml.replace(" id=\"g\"", "")).contains(&2021203));
}
