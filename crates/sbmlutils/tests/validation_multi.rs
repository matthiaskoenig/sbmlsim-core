//! Multi reference scope, containment cycles and structured species constraints.
use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};

fn codes(body: &str) -> Vec<u32> {
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:m="http://www.sbml.org/sbml/level3/version1/multi/version1" level="3" version="1" m:required="true"><model id="model">{body}</model></sbml>"#
    );
    validate_with_options(
        &xml,
        &Default::default(),
        ValidationOptions {
            specification: true,
            ..Default::default()
        },
    )
    .unwrap()
    .findings
    .into_iter()
    .map(|f| f.code)
    .filter(|c| (7010000..7030000).contains(c))
    .collect()
}

#[test]
fn compartment_cycles_report_only_participating_edges() {
    let compartments = r#"<listOfCompartments>
    <compartment id="a" constant="true" m:isType="true"><m:listOfCompartmentReferences><m:compartmentReference m:compartment="b"/></m:listOfCompartmentReferences></compartment>
    <compartment id="b" constant="true" m:isType="true"><m:listOfCompartmentReferences><m:compartmentReference m:compartment="c"/></m:listOfCompartmentReferences></compartment>
    <compartment id="c" constant="true" m:isType="true"/>
    </listOfCompartments>"#;
    assert!(codes(compartments).is_empty());
    assert_eq!(
        codes(&compartments.replace("m:compartment=\"c\"", "m:compartment=\"a\"")),
        [7022006, 7022006]
    );
    assert_eq!(
        codes(&compartments.replace("m:compartment=\"c\"", "m:compartment=\"missing\"")),
        [7022004]
    );
}

const SPECIES: &str = r#"<listOfCompartments><compartment id="c" constant="true" m:isType="false"/></listOfCompartments>
<listOfSpecies>
<species id="s" compartment="c" constant="false" boundaryCondition="false" hasOnlySubstanceUnits="false" m:speciesType="protein">
    <m:listOfOutwardBindingSites><m:outwardBindingSite m:component="siteIndex" m:bindingStatus="either"/></m:listOfOutwardBindingSites>
    <m:listOfSpeciesFeatures><m:speciesFeature m:speciesFeatureType="state" m:occur="1">
        <m:listOfSpeciesFeatureValues><m:speciesFeatureValue m:value="on"/></m:listOfSpeciesFeatureValues>
    </m:speciesFeature></m:listOfSpeciesFeatures>
</species></listOfSpecies>
<m:listOfSpeciesTypes>
<m:bindingSiteSpeciesType m:id="site"/>
<m:speciesType m:id="protein">
    <m:listOfSpeciesFeatureTypes><m:speciesFeatureType m:id="state" m:occur="1">
        <m:listOfPossibleSpeciesFeatureValues><m:possibleSpeciesFeatureValue m:id="on"/></m:listOfPossibleSpeciesFeatureValues>
    </m:speciesFeatureType></m:listOfSpeciesFeatureTypes>
    <m:listOfSpeciesTypeInstances><m:speciesTypeInstance m:id="instance" m:speciesType="site"/></m:listOfSpeciesTypeInstances>
    <m:listOfSpeciesTypeComponentIndexes><m:speciesTypeComponentIndex m:id="siteIndex" m:component="instance"/></m:listOfSpeciesTypeComponentIndexes>
</m:speciesType>
</m:listOfSpeciesTypes>"#;

#[test]
fn feature_values_and_occurrences_resolve_against_type() {
    assert_eq!(codes(SPECIES), Vec::<u32>::new());
    assert_eq!(
        codes(&SPECIES.replacen("m:occur=\"1\"", "m:occur=\"2\"", 1)),
        [7021405]
    );
    assert_eq!(
        codes(&SPECIES.replace("m:value=\"on\"", "m:value=\"other\"")),
        [7021504]
    );
}

#[test]
fn outward_binding_requires_a_resolved_site() {
    for (from, to, code) in [
        ("m:bindingStatus=\"either\"", "", 7021303),
        ("either", "open", 7021304),
        (
            "m:component=\"siteIndex\"",
            "m:component=\"protein\"",
            7021305,
        ),
        (
            "m:speciesType=\"site\"",
            "m:speciesType=\"unknown\"",
            7020805,
        ),
        (
            "m:component=\"instance\"",
            "m:component=\"unknown\"",
            7020904,
        ),
        ("m:component=\"instance\"", "m:component=\"0bad\"", 7010315),
    ] {
        assert!(codes(&SPECIES.replace(from, to)).contains(&code), "{code}");
    }
}

#[test]
fn nested_aliases_can_be_deep_but_cannot_be_cyclic() {
    let mut previous = "siteIndex".to_owned();
    let mut aliases = String::new();
    for i in 0..250 {
        aliases.push_str(&format!(
            r#"<m:speciesTypeComponentIndex m:id="idx{i}" m:component="{previous}"/>"#
        ));
        previous = format!("idx{i}");
    }
    let xml = SPECIES
        .replace(
            "</m:listOfSpeciesTypeComponentIndexes>",
            &format!("{aliases}</m:listOfSpeciesTypeComponentIndexes>"),
        )
        .replace(
            "m:component=\"siteIndex\" m:bindingStatus",
            "m:component=\"idx249\" m:bindingStatus",
        );
    assert!(codes(&xml).is_empty());
    assert!(
        codes(&xml.replace("m:component=\"idx248\"", "m:component=\"idx249\"")).contains(&7020904)
    );
}

#[test]
fn inherited_core_reaction_attributes_and_math_references() {
    let xml = r#"<listOfReactions><m:intraSpeciesReaction id="r" reversible="false" fast="false">
    <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><ci m:speciesReference="missing" m:representationType="illegal"> s </ci></math></kineticLaw>
    </m:intraSpeciesReaction></listOfReactions>"#;
    assert_eq!(codes(xml), [7010202, 7010203]);
}

#[test]
fn specification_requires_the_feature_value_list() {
    // Multi 21407 applies even when the reference reader accepts an omission.
    let values = r#"<m:listOfSpeciesFeatureValues><m:speciesFeatureValue m:value="on"/></m:listOfSpeciesFeatureValues>"#;
    assert!(codes(&SPECIES.replace(values, "")).contains(&7021407));
}

#[test]
fn intra_species_reactions_inherit_core_semantics() {
    let xml = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" level="3" version="1" xmlns:m="http://www.sbml.org/sbml/level3/version1/multi/version1" m:required="true">
        <model><listOfReactions><m:intraSpeciesReaction id="r" reversible="false" fast="false">
        <listOfReactants><speciesReference species="absent" constant="true"/></listOfReactants>
        <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>missing</ci></math></kineticLaw>
        </m:intraSpeciesReaction></listOfReactions></model></sbml>"#;
    let check = |xml: &str| {
        validate_with_options(xml, &Default::default(), ValidationOptions::specification())
            .unwrap()
            .findings
            .into_iter()
            .map(|f| f.code)
            .collect::<Vec<_>>()
    };
    assert_eq!(check(xml), [21111, 10215]);
    for test in [
        xml.to_owned(),
        xml.replace(" fast=\"false\"", ""),
        xml.replace("missing", "r"),
        xml.replace("true\"/>", "bad\"/>"),
    ] {
        assert_eq!(
            check(&test),
            check(&test.replace("m:intraSpeciesReaction", "reaction"))
        );
    }
}

#[test]
fn sibling_feature_types_require_a_component_regardless_of_order() {
    let a = r#"<m:speciesTypeInstance m:id="first" m:speciesType="alpha"/>"#;
    let b = r#"<m:speciesTypeInstance m:id="second" m:speciesType="beta"/>"#;
    let start = SPECIES.find("<m:listOfSpeciesFeatureTypes>").unwrap();
    let end = SPECIES.find("<m:listOfSpeciesTypeInstances>").unwrap();
    let feature = &SPECIES[start..end];
    let alpha = format!(r#"<m:speciesType m:id="alpha">{feature}</m:speciesType>"#);
    let beta = alpha.replace("alpha", "beta").replace("\"on\"", "\"off\"");
    for instances in [format!("{a}{b}"), format!("{b}{a}")] {
        let xml = SPECIES
            .replace(feature, "")
            .replace(
                "</m:listOfSpeciesTypes>",
                &format!("{alpha}{beta}</m:listOfSpeciesTypes>"),
            )
            .replace(
                "</m:listOfSpeciesTypeInstances>",
                &format!("{instances}</m:listOfSpeciesTypeInstances>"),
            );
        assert!(codes(&xml).contains(&7021404));
        let qualified = xml.replace(
            "m:speciesFeatureType=",
            "m:component=\"first\" m:speciesFeatureType=",
        );
        assert!(codes(&qualified).is_empty());
        assert_eq!(
            codes(&qualified.replace(
                "\"first\" m:speciesFeatureType",
                "\"second\" m:speciesFeatureType"
            )),
            [7021504]
        );
    }
}
