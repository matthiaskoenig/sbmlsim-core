use sbmlsim_utils::clamp::{clamp, rate_id, slope_id, switch_id};

const CORE: &str = "http://www.sbml.org/sbml/level3/version2/core";
const MATHML: &str = "http://www.w3.org/1998/Math/MathML";

fn example(species: &str, compartment: &str) -> String {
    format!(
        r#"<sbml xmlns="{CORE}" level="3" version="2" xmlns:a="urn:annotation">
<model id="m" substanceUnits="mmole" timeUnits="min" volumeUnits="litre" extentUnits="mmole">
<annotation><a:data> keep &amp; preserve </a:data></annotation>
<listOfUnitDefinitions>
<unitDefinition id="mmole"><listOfUnits><unit kind="mole" exponent="1" scale="-3" multiplier="1"/></listOfUnits></unitDefinition>
<unitDefinition id="min"><listOfUnits><unit kind="second" exponent="1" scale="0" multiplier="60"/></listOfUnits></unitDefinition>
</listOfUnitDefinitions>
<listOfCompartments><compartment id="V" size="2" spatialDimensions="3" {compartment}/></listOfCompartments>
<listOfSpecies>
<species id="A" compartment="V" initialConcentration="1" hasOnlySubstanceUnits="false" {species}/>
<species id="B" compartment="V" initialConcentration="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
</listOfSpecies>
<listOfReactions>
<reaction id="R1" reversible="false"><listOfReactants><speciesReference species="A" stoichiometry="1" constant="true"/></listOfReactants>
<listOfProducts><speciesReference species="B" stoichiometry="1" constant="true"/></listOfProducts>
<kineticLaw><math xmlns="{MATHML}"><ci>A</ci></math></kineticLaw></reaction>
<reaction id="R2" reversible="false"><listOfProducts><speciesReference id="n" species="A" constant="false"/><speciesReference species="A" stoichiometry="2" constant="true"/></listOfProducts>
<kineticLaw><math xmlns="{MATHML}"><ci>B</ci></math></kineticLaw></reaction>
<reaction id="R3" reversible="false"><listOfReactants><speciesReference species="A" stoichiometry="1" constant="true"/></listOfReactants></reaction>
</listOfReactions>
</model></sbml>"#
    )
}

fn free() -> String {
    example(
        r#"boundaryCondition="false" constant="false""#,
        r#"constant="true""#,
    )
}

fn targets(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

fn error(xml: &str, ids: &[&str]) -> String {
    clamp(xml, &targets(ids)).unwrap_err().to_string()
}

#[test]
fn ids_of_a_clamp() {
    assert_eq!(switch_id("A"), "A__clamp");
    assert_eq!(slope_id("A"), "A__clamp_slope");
    assert_eq!(rate_id("A"), "A__clamp_rate");
}

#[test]
fn no_targets_keep_the_document() {
    let source = free();
    assert_eq!(clamp(&source, &[]).unwrap(), source);
}

#[test]
fn concentration_clamp_adds_switch_slope_and_reaction() {
    let source = free();
    let xml = clamp(&source, &targets(&["[A]"])).unwrap();
    // the source is kept around the additions
    assert!(xml.contains("<a:data> keep &amp; preserve </a:data>"));
    assert!(xml.len() > source.len());
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let by_id = |id: &str| {
        doc.descendants()
            .find(|n| n.attribute("id") == Some(id))
            .unwrap_or_else(|| panic!("no element '{id}'"))
    };
    let switch = by_id("A__clamp");
    assert!(switch.has_tag_name((CORE, "parameter")));
    assert_eq!(switch.attribute("value"), Some("0"));
    assert_eq!(switch.attribute("units"), Some("dimensionless"));
    let slope = by_id("A__clamp_slope");
    assert_eq!(slope.attribute("units"), Some("A__clamp_slope_unit"));
    // mmole / litre / min
    let unit = by_id("A__clamp_slope_unit");
    let factors: Vec<_> = unit
        .descendants()
        .filter(|n| n.has_tag_name((CORE, "unit")))
        .map(|n| {
            (
                n.attribute("kind").unwrap(),
                n.attribute("exponent").unwrap(),
                n.attribute("scale").unwrap(),
                n.attribute("multiplier").unwrap(),
            )
        })
        .collect();
    assert_eq!(
        factors,
        [
            ("mole", "1", "-3", "1"),
            ("litre", "-1", "0", "1"),
            ("second", "-1", "0", "60")
        ]
    );
    let reaction = by_id("A__clamp_rate");
    assert!(reaction.has_tag_name((CORE, "reaction")));
    assert_eq!(reaction.attribute("reversible"), Some("true"));
    assert_eq!(reaction.attribute("fast"), None);
    let product = reaction
        .descendants()
        .find(|n| n.has_tag_name((CORE, "speciesReference")))
        .unwrap();
    assert_eq!(product.attribute("species"), Some("A"));
    // A__clamp * (A__clamp_slope * V - (-R1 + n * R2 + 2 * R2)), R3 has no kinetic law
    let math = reaction
        .descendants()
        .find(|n| n.has_tag_name((MATHML, "math")))
        .unwrap();
    let text = &xml[math.range()];
    assert!(text.ends_with(concat!(
        "<apply><times/><ci>A__clamp</ci><apply><minus/>",
        "<apply><times/><ci>A__clamp_slope</ci><ci>V</ci></apply>",
        "<apply><plus/><apply><minus/><ci>R1</ci></apply>",
        "<apply><times/><ci>n</ci><ci>R2</ci></apply>",
        "<apply><times/><cn>2</cn><ci>R2</ci></apply></apply>",
        "</apply></apply></math>"
    )));
    assert!(!text.contains("R3"));
    // a second clamp of the same species is refused by its ids
    assert!(error(&xml, &["A"]).contains("'A__clamp' already"));
}

#[test]
fn amount_clamp_has_no_compartment_in_its_slope() {
    let xml = clamp(&free(), &targets(&["A", "[B]"])).unwrap();
    assert!(xml.contains("<apply><minus/><ci>A__clamp_slope</ci><apply><plus/>"));
    // mmole / min
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let unit = doc
        .descendants()
        .find(|n| n.attribute("id") == Some("A__clamp_slope_unit"))
        .unwrap();
    assert_eq!(
        unit.descendants()
            .filter(|n| n.has_tag_name((CORE, "unit")))
            .count(),
        2
    );
    // B: one reaction with the stoichiometry one
    assert!(xml.contains(
        "<apply><minus/><apply><times/><ci>B__clamp_slope</ci><ci>V</ci></apply><ci>R1</ci></apply>"
    ));
}

#[test]
fn lists_are_created_in_the_order_of_the_schema() {
    const CORE: &str = "http://www.sbml.org/sbml/level3/version1/core";
    let source = format!(
        r#"<s:sbml xmlns:s="{CORE}" level="3" version="1"><s:model id="m">
<s:listOfCompartments><s:compartment id="V" size="1" constant="true"/></s:listOfCompartments>
<s:listOfSpecies><s:species id="A" compartment="V" initialAmount="1" hasOnlySubstanceUnits="true" boundaryCondition="false" constant="false"/></s:listOfSpecies>
<s:listOfEvents/></s:model></s:sbml>"#
    );
    let xml = clamp(&source, &targets(&["A"])).unwrap();
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let model = doc
        .descendants()
        .find(|n| n.has_tag_name((CORE, "model")))
        .unwrap();
    let lists: Vec<_> = model
        .children()
        .filter(|n| n.is_element())
        .map(|n| {
            assert_eq!(n.tag_name().namespace(), Some(CORE));
            n.tag_name().name()
        })
        .collect();
    assert_eq!(
        lists,
        [
            "listOfCompartments",
            "listOfSpecies",
            "listOfParameters",
            "listOfReactions",
            "listOfEvents"
        ]
    );
    // no units of the model, so the slope has none; no reaction, so the rate is the slope
    assert!(!xml.contains("A__clamp_slope_unit"));
    assert!(xml.contains(r#"fast="false""#));
    assert!(xml.contains("<apply><times/><ci>A__clamp</ci><ci>A__clamp_slope</ci></apply>"));
}

#[test]
fn conversion_factor_scales_the_target() {
    let source = free().replace(
        r#"<species id="A""#,
        r#"<species conversionFactor="cf" id="A""#,
    );
    let xml = clamp(&source, &targets(&["A"])).unwrap();
    assert!(xml.contains("<apply><divide/><ci>A__clamp_slope</ci><ci>cf</ci></apply>"));
}

#[test]
fn refusals_name_the_species() {
    let source = free();
    assert!(error(&source, &["X"]).contains("'X' is no species"));
    assert!(error(&source, &["V"]).contains("'V' is no species"));
    assert!(error(&source, &["[A"]).contains("'[A'"));
    assert!(error(&source, &["A", "[A]"]).contains("'A' is clamped twice"));
    let boundary = example(
        r#"boundaryCondition="true" constant="false""#,
        r#"constant="true""#,
    );
    assert!(error(&boundary, &["A"]).contains("'A' is a boundary condition"));
    let ruled = free().replace(
        "<listOfReactions>",
        r#"<listOfRules><rateRule variable="V"/></listOfRules><listOfReactions>"#,
    );
    assert!(error(&ruled, &["[A]"]).contains("compartment 'V' of 'A' changes in time"));
    assert!(clamp(&ruled, &targets(&["A"])).is_ok());
    // a size of an assignment rule is fixed unless the rule reads what changes in time
    let rule = |math: &str| {
        free()
            .replace(r#"<compartment id="V" size="2" spatialDimensions="3" constant="true"/>"#, r#"<compartment id="V" spatialDimensions="3" constant="false"/>"#)
            .replace(
                "<listOfReactions>",
                &format!(
                    r#"<listOfParameters><parameter id="f" value="2" constant="false"/><parameter id="g" constant="false"/></listOfParameters><listOfRules><assignmentRule variable="V"><math xmlns="{MATHML}">{math}</math></assignmentRule><assignmentRule variable="g"><math xmlns="{MATHML}"><apply><times/><ci>f</ci><ci>B</ci></apply></math></assignmentRule></listOfRules><listOfReactions>"#
                ),
            )
    };
    assert!(
        clamp(
            &rule("<apply><times/><cn>2</cn><ci> f </ci></apply>"),
            &targets(&["[A]"])
        )
        .is_ok()
    );
    for math in [
        "<ci>g</ci>",
        "<ci>R1</ci>",
        r#"<csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol>"#,
    ] {
        assert!(
            error(&rule(math), &["[A]"]).contains("compartment 'V' of 'A' changes in time"),
            "{math}"
        );
    }
    let level2 = r#"<sbml xmlns="http://www.sbml.org/sbml/level2/version4" level="2" version="4"><model>
<listOfSpecies><species id="A" compartment="c"/></listOfSpecies></model></sbml>"#;
    assert!(error(level2, &["A"]).contains("Level 3"));
}
