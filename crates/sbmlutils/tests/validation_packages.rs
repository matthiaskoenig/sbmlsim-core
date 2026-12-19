//! Package diagnostics cross-checked against libSBML 5.22.0.
use sbmlsim_utils::validate::validate;

const FBC: &str = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
 xmlns:f="http://www.sbml.org/sbml/level3/version1/fbc/version2" level="3" version="2" f:required="false">
<model id="m" f:strict="true">
<listOfParameters><parameter id="lo" constant="true" value="0" units="dimensionless"/>
<parameter id="hi" constant="true" value="10" units="dimensionless"/></listOfParameters>
<listOfReactions><reaction id="R" reversible="true" f:lowerFluxBound="lo" f:upperFluxBound="hi">
<f:geneProductAssociation><f:geneProductRef f:geneProduct="g"/></f:geneProductAssociation>
</reaction></listOfReactions>
<f:listOfObjectives f:activeObjective="obj"><f:objective f:id="obj" f:type="maximize">
<f:listOfFluxObjectives><f:fluxObjective f:reaction="R" f:coefficient="1"/></f:listOfFluxObjectives>
</f:objective></f:listOfObjectives>
<f:listOfGeneProducts><f:geneProduct f:id="g" f:label="g"/></f:listOfGeneProducts>
</model></sbml>"#;

const COMP: &str = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:c="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="1" c:required="true"><model id="m">
<listOfParameters><parameter id="p" constant="true" value="1" units="dimensionless"/></listOfParameters>
<c:listOfSubmodels><c:submodel c:id="s" c:modelRef="def"/></c:listOfSubmodels>
<c:listOfPorts><c:port c:id="pt" c:idRef="p"/></c:listOfPorts>
</model>
<c:listOfModelDefinitions><c:modelDefinition id="def"/></c:listOfModelDefinitions></sbml>"#;

fn codes(xml: &str) -> Vec<u32> {
    validate(xml)
        .unwrap()
        .findings
        .into_iter()
        .filter(|f| f.code >= 1000000 && f.code != 1090106)
        .map(|f| f.code)
        .collect()
}

fn cases(xml: &str, changes: &[(&str, &str, u32)]) {
    assert!(codes(xml).is_empty());
    for &(old, new, expected) in changes {
        assert_eq!(
            codes(&xml.replacen(old, new, 1)),
            vec![expected],
            "{old} -> {new}"
        );
    }
}

#[test]
fn reaction_and_objective_refs() {
    let fbc3 = FBC
        .replace("/fbc/version2", "/fbc/version3")
        .replace("f:coefficient", "f:variableType=\"linear\" f:coefficient");
    for xml in [FBC, &fbc3] {
        cases(
            xml,
            &[
                ("lowerFluxBound=\"lo\"", "lowerFluxBound=\"x\"", 2020705),
                ("upperFluxBound=\"hi\"", "upperFluxBound=\"x\"", 2020706),
                ("f:upperFluxBound=\"hi\"", "", 2020707),
                ("constant=\"true\"", "constant=\"false\"", 2020708),
                ("value=\"0\"", "", 2020709),
                ("value=\"0\"", "value=\"INF\"", 2020711),
                ("value=\"10\"", "value=\"-INF\"", 2020712),
                ("value=\"0\"", "value=\"20\"", 2020713),
                ("activeObjective=\"obj\"", "activeObjective=\"x\"", 2020208),
                ("reaction=\"R\"", "reaction=\"x\"", 2020606),
                ("geneProduct=\"g\"", "geneProduct=\"x\"", 2020908),
                ("f:label", "f:associatedSpecies=\"x\" f:label", 2021207),
                (
                    "</f:listOfGeneProducts>",
                    "<f:geneProduct f:id=\"q\" f:label=\"g\"/></f:listOfGeneProducts>",
                    2021205,
                ),
            ],
        );
        let variable_bounds = xml.replace("constant=\"true\"", "constant=\"false\"");
        assert_eq!(codes(&variable_bounds), vec![2020708]);
        assert_eq!(
            codes(&variable_bounds.replace("f:lowerFluxBound=\"lo\"", "")),
            vec![2020707]
        );
        assert!(
            codes(
                &xml.replace("strict=\"true\"", "strict=\"false\"")
                    .replace("value=\"0\"", "value=\"20\"")
            )
            .is_empty()
        );
    }
    let constraints=fbc3.replace("</model>",r#"<f:listOfUserDefinedConstraints><f:userDefinedConstraint f:id="u" f:lowerBound="lo" f:upperBound="hi">
<f:listOfUserDefinedConstraintComponents><f:userDefinedConstraintComponent f:coefficient="lo" f:variable="R" f:variableType="linear"/></f:listOfUserDefinedConstraintComponents>
</f:userDefinedConstraint></f:listOfUserDefinedConstraints></model>"#);
    cases(
        &constraints,
        &[
            ("f:reaction=", "f:reaction2=\"x\" f:reaction=", 2020611),
            ("lowerBound=\"lo\"", "lowerBound=\"x\"", 2021405),
            ("upperBound=\"hi\"", "upperBound=\"x\"", 2021406),
            ("coefficient=\"lo\"", "coefficient=\"x\"", 2021304),
            ("variable=\"R\"", "variable=\"x\"", 2021305),
            ("f:variable=", "f:variable2=\"x\" f:variable=", 2021308),
        ],
    );
}

#[test]
fn comp_local_only() {
    cases(
        COMP,
        &[
            ("modelRef=\"def\"", "modelRef=\"x\"", 1020615),
            ("modelRef=\"def\"", "modelRef=\"m\"", 1020616),
            (
                "c:modelRef",
                "c:timeConversionFactor=\"x\" c:modelRef",
                1020622,
            ),
            (
                "c:modelRef",
                "c:extentConversionFactor=\"x\" c:modelRef",
                1020623,
            ),
            ("idRef=\"p\"", "idRef=\"x\"", 1020702),
            ("idRef=\"p\"", "unitRef=\"x\"", 1020703),
            ("idRef=\"p\"", "metaIdRef=\"x\"", 1020704),
            ("c:idRef=\"p\"", "", 1020801),
        ],
    );
    let external=COMP.replace("<c:listOfModelDefinitions><c:modelDefinition id=\"def\"/></c:listOfModelDefinitions>",r#"<c:listOfExternalModelDefinitions><c:externalModelDefinition c:id="def" c:source="missing.xml"/></c:listOfExternalModelDefinitions>"#);
    assert!(codes(&external).is_empty());
}

#[test]
fn distrib_types_and_annotations() {
    let xml = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:d="http://www.sbml.org/sbml/level3/version1/distrib/version1" level="3" version="1" d:required="true"><model id="m">
<annotation><d:uncertSpan d:type="ignore"/></annotation>
<listOfParameters><parameter id="p" constant="true" value="1" units="dimensionless">
<d:listOfUncertainties><d:uncertainty><d:uncertParameter d:type="mean" d:value="2"/></d:uncertainty></d:listOfUncertainties>
</parameter></listOfParameters></model></sbml>"#;
    assert_eq!(
        codes(&xml.replace("mean", "invalid")),
        vec![1520308, 1520303]
    );
    cases(
        xml,
        &[
            (r#"d:required="true""#, "", 1520101),
            (r#"d:required="true""#, r#"d:required="false""#, 1520103),
            (r#"d:value="2""#, r#"d:value="bad""#, 1520305),
            (r#"d:value="2""#, r#"d:var="bad id""#, 1520306),
            (r#"d:value="2""#, r#"d:units="bad id""#, 1520307),
            ("d:type=\"mean\"", "", 1520303),
        ],
    );
}

fn hierarchy() -> String {
    COMP.replace(r#"<c:modelDefinition id="def"/>"#, r#"<c:modelDefinition id="def">
<listOfParameters><parameter id="q" metaid="q_meta" units="dimensionless" constant="true" value="2"/></listOfParameters>
<c:listOfPorts><c:port c:id="pt" c:idRef="q"/></c:listOfPorts>
</c:modelDefinition>"#)
}

#[test]
fn nested_port_in_child_scope() {
    // The port ID is local to each definition. The child has q while the parent has p.
    let xml = hierarchy().replace(
        r#"c:idRef="p"/>"#,
        r#"c:idRef="s"><c:sBaseRef c:portRef="pt"/></c:port>"#,
    );
    cases(
        &xml,
        &[
            (r#"c:portRef="pt""#, r#"c:portRef="missing""#, 1020701),
            (r#"c:portRef="pt""#, r#"c:idRef="p""#, 1020702),
            (r#"c:idRef="s""#, r#"c:idRef="p""#, 1020705),
            (r#"c:portRef="pt""#, "", 1020712),
            (
                r#"c:portRef="pt""#,
                r#"c:portRef="pt" c:idRef="q""#,
                1020713,
            ),
            (
                "</c:port>",
                r#"<c:sBaseRef c:idRef="q"/></c:port>"#,
                1020710,
            ),
        ],
    );
    for target in [r#"c:metaIdRef="q_meta""#, r#"c:idRef="q""#] {
        assert!(codes(&xml.replace(r#"c:portRef="pt""#, target)).is_empty());
    }
}

#[test]
fn component_ids_and_cycles() {
    // The submodel in cases 01472 and 01473 repeats its id in Core and comp.
    let aliases = COMP.replace(r#"c:id="s""#, r#"id="s" c:id="s""#);
    assert!(codes(&aliases).is_empty());
    cases(
        &hierarchy(),
        &[
            (r#"c:id="s""#, r#"c:id="p""#, 1010301),
            (
                "</c:listOfModelDefinitions>",
                r#"<c:modelDefinition id="m"/></c:listOfModelDefinitions>"#,
                1010302,
            ),
            (
                "</c:listOfPorts>",
                r#"<c:port c:id="pt" c:idRef="s"/></c:listOfPorts>"#,
                1010303,
            ),
            (
                "</c:listOfPorts>",
                r#"<c:port c:id="extra" c:idRef="p"/></c:listOfPorts>"#,
                1020804,
            ),
            (r#"c:modelRef="def""#, "", 1020607),
            (r#"c:id="pt""#, "", 1020803),
        ],
    );
    let chain=COMP.replace(r#"<c:modelDefinition id="def"/>"#,r#"
<c:modelDefinition id="def"><c:listOfSubmodels><c:submodel c:id="s" c:modelRef="end"/></c:listOfSubmodels></c:modelDefinition>
<c:modelDefinition id="end"/>"#);
    cases(
        &chain,
        &[(
            r#"<c:modelDefinition id="end"/>"#,
            r#"<c:modelDefinition id="end"><c:listOfSubmodels><c:submodel c:id="back" c:modelRef="m"/></c:listOfSubmodels></c:modelDefinition>"#,
            1020617,
        )],
    );
}

#[test]
fn replacement_and_deletion_scopes() {
    let xml=hierarchy().replace(r#"c:modelRef="def"/>"#,r#"c:modelRef="def"><c:listOfDeletions><c:deletion c:id="d" c:portRef="pt"/></c:listOfDeletions></c:submodel>"#)
        .replace(r#"units="dimensionless"/>"#,r#"units="dimensionless"><c:listOfReplacedElements><c:replacedElement c:submodelRef="s" c:deletion="d"/></c:listOfReplacedElements></parameter>"#);
    cases(
        &xml,
        &[
            (r#"c:portRef="pt""#, "", 1020901),
            (
                r#"c:portRef="pt""#,
                r#"c:portRef="pt" c:idRef="q""#,
                1020902,
            ),
            (r#"c:deletion="d""#, "", 1021001),
            (
                r#"c:deletion="d""#,
                r#"c:idRef="q" c:portRef="pt""#,
                1021002,
            ),
            (
                r#"c:submodelRef="s""#,
                r#"c:submodelRef="missing""#,
                1021004,
            ),
            (r#"c:deletion="d""#, r#"c:deletion="other""#, 1021005),
            (
                r#"c:deletion="d""#,
                r#"c:idRef="q" c:conversionFactor="q""#,
                1021006,
            ),
            (
                r#"c:deletion="d""#,
                r#"c:deletion="d" c:conversionFactor="p""#,
                1021011,
            ),
        ],
    );
    let by = hierarchy().replace(
        r#"units="dimensionless"/>"#,
        r#"units="dimensionless"><c:replacedBy c:submodelRef="s" c:idRef="q"/></parameter>"#,
    );
    cases(
        &by,
        &[
            (r#"c:idRef="q""#, "", 1021101),
            (
                r#"c:idRef="q""#,
                r#"c:idRef="q" c:metaIdRef="q_meta""#,
                1021102,
            ),
            (r#"c:submodelRef="s""#, r#"c:submodelRef="p""#, 1021104),
        ],
    );
}

#[test]
fn external_targets_remain_unresolved() {
    let xml=COMP.replace(r#"<c:listOfModelDefinitions><c:modelDefinition id="def"/></c:listOfModelDefinitions>"#,r#"<c:listOfExternalModelDefinitions><c:externalModelDefinition c:id="def" c:source="missing.xml"/></c:listOfExternalModelDefinitions>"#)
        .replace(r#"c:idRef="p"/>"#,r#"c:idRef="s"><c:sBaseRef c:portRef="outside"/></c:port>"#);
    cases(
        &xml,
        &[
            (r#"c:source="missing.xml""#, "", 1020303),
            ("c:source", r#"c:modelRef="bad id" c:source"#, 1020308),
        ],
    );
}

#[test]
fn direct_replacement_targets() {
    let xml=hierarchy().replace(r#"units="dimensionless"/>"#,r#"units="dimensionless"><c:listOfReplacedElements><c:replacedElement c:submodelRef="s" c:idRef="q"/></c:listOfReplacedElements></parameter>"#)
        .replace(r#"<c:modelDefinition id="def">"#,r#"<c:modelDefinition id="def"><listOfCompartments><compartment id="cell" constant="true"/></listOfCompartments>"#);
    cases(
        &xml,
        &[
            (r#"c:idRef="q""#, r#"c:idRef="cell""#, 1021201),
            (
                "</c:listOfReplacedElements>",
                r#"<c:replacedElement c:submodelRef="s" c:idRef="q"/></c:listOfReplacedElements>"#,
                1021010,
            ),
        ],
    );
}

#[test]
fn package_declarations() {
    cases(
        FBC,
        &[
            (r#"f:required="false""#, "", 2020101),
            (r#"f:required="false""#, r#"f:required="true""#, 2020103),
            (r#"f:strict="true""#, "", 2020209),
        ],
    );
    cases(
        COMP,
        &[
            (r#"c:required="true""#, "", 1020201),
            (r#"c:required="true""#, r#"c:required="false""#, 1020212),
            (
                "</sbml>",
                r#"<c:listOfModelDefinitions><c:modelDefinition id="def2"/></c:listOfModelDefinitions></sbml>"#,
                1020205,
            ),
        ],
    );
    assert_eq!(
        codes(&FBC.replace(r#"f:strict="true""#, r#"f:strict="invalid""#)),
        vec![2020210, 2020209]
    );
}

#[test]
fn fbc_objectives_and_associations() {
    cases(
        FBC,
        &[
            (r#"f:activeObjective="obj""#, "", 2020207),
            (r#"f:coefficient="1""#, "", 2020603),
            (r#"f:coefficient="1""#, r#"f:coefficient="INF""#, 2020608),
            (r#"f:label="g""#, "", 2021203),
            (r#"<f:geneProductRef f:geneProduct="g"/>"#, "", 2020805),
            (
                r#"<f:geneProductRef f:geneProduct="g"/>"#,
                r#"<f:and><f:geneProductRef f:geneProduct="g"/></f:and>"#,
                2021003,
            ),
            (
                r#"<f:geneProductRef f:geneProduct="g"/>"#,
                "<f:or/>",
                2021103,
            ),
        ],
    );
    assert_eq!(
        codes(&FBC.replace("maximize", "unknown")),
        vec![2020505, 2020503]
    );
    assert_eq!(
        codes(&FBC.replace(r#"f:coefficient="1""#, r#"f:coefficient="bad""#)),
        vec![2020607, 2020603]
    );
}

#[test]
fn strict_bounds_and_species() {
    let xml=FBC.replace("<listOfParameters>",r#"<listOfCompartments><compartment id="c" units="litre" constant="true" size="1" spatialDimensions="3"/></listOfCompartments>
<listOfSpecies><species id="s" compartment="c" substanceUnits="mole" constant="false" initialAmount="1" boundaryCondition="false" hasOnlySubstanceUnits="true" f:chemicalFormula="H2O" f:charge="0"/></listOfSpecies>
<listOfParameters>"#).replace("<f:geneProductAssociation>",r#"<listOfReactants><speciesReference species="s" stoichiometry="1" constant="true"/></listOfReactants><f:geneProductAssociation>"#);
    for model in [
        &xml,
        &xml.replace("version2/core", "version1/core")
            .replace(r#"version="2""#, r#"version="1""#)
            .replace(r#"reversible="true""#, r#"reversible="true" fast="false""#),
    ] {
        cases(
            model,
            &[
                ("H2O", "H2o", 2020303),
                (r#"f:charge="0""#, r#"f:charge="1.5""#, 2020302),
                (r#"stoichiometry="1""#, "", 2020715),
                (
                    r#"stoichiometry="1" constant="true""#,
                    r#"stoichiometry="1" constant="false""#,
                    2020714,
                ),
                (r#"value="0""#, r#"value="NaN""#, 2020709),
                (r#"value="0""#, r#"value="1e500""#, 2020709),
            ],
        );
        assert!(
            codes(
                &model
                    .replace(r#"f:strict="true""#, r#"f:strict="false""#)
                    .replace(r#"stoichiometry="1""#, "")
            )
            .is_empty()
        );
    }
}

#[test]
fn legacy_flux_bound_direction() {
    let xml = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
 xmlns:f="http://www.sbml.org/sbml/level3/version1/fbc/version1" level="3" version="2" f:required="false">
<model id="m"><listOfReactions><reaction id="R" reversible="true"/></listOfReactions>
<f:listOfFluxBounds><f:fluxBound f:reaction="R" f:operation="lessEqual" f:value="10"/>
<f:fluxBound f:reaction="R" f:operation="greaterEqual" f:value="1"/></f:listOfFluxBounds></model></sbml>"#;
    cases(
        xml,
        &[
            (r#"f:value="10""#, "", 2020403),
            (r#"f:reaction="R""#, r#"f:reaction="x""#, 2020408),
            ("greaterEqual", "lessEqual", 2020409),
            ("greaterEqual", "equal", 2020409),
        ],
    );
    assert_eq!(
        codes(&xml.replace("lessEqual", "invalid")),
        vec![2020406, 2020403]
    );
    assert_eq!(
        codes(&xml.replace(r#"f:value="10""#, r#"f:value="bad""#)),
        vec![2020407, 2020403]
    );
}

#[test]
fn package_attributes_and_scoped_definitions() {
    cases(
        FBC,
        &[
            (
                r#"f:strict="true""#,
                r#"f:strict="true" f:typo="x""#,
                2010100,
            ),
            (
                r#"f:lowerFluxBound="lo""#,
                r#"f:lowerFluxBound="lo" f:typo="x""#,
                2020702,
            ),
            (
                r#"f:type="maximize""#,
                r#"f:type="maximize" f:typo="x""#,
                2020503,
            ),
            (
                r#"f:coefficient="1""#,
                r#"f:coefficient="1" f:reaction2="R""#,
                2020603,
            ),
        ],
    );
    assert_eq!(
        codes(&COMP.replace("c:idRef=\"p\"", "c:metaIdRef=\"bad id\"")),
        [1020709, 1020704]
    );
    let doc=COMP.replace("<sbml ",r#"<sbml xmlns:f="http://www.sbml.org/sbml/level3/version1/fbc/version2" f:required="false" "#)
        .replace("<model ",r#"<model f:strict="false" "#);
    assert!(codes(&doc).contains(&2020209));
    let definition=doc.replace("id=\"def\"/>",r#"id="def" f:strict="true"><listOfReactions><reaction id="r" reversible="true" fast="false" f:lowerFluxBound="p" f:upperFluxBound="p"/></listOfReactions></c:modelDefinition>"#);
    // p belongs only to the parent model.
    let errors = codes(&definition);
    assert!(
        errors.contains(&2020705) && errors.contains(&2020706),
        "{errors:?}"
    );
}
