use sbmlsim_utils::validate::validate;

const PARAM: &str = r#"<parameter id="p" constant="true" units="second" value="2"/>"#;
const MATH: &str = r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><cn>2</cn></math>"#;

fn xml(v: u8, body: &str) -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version{v}/core" level="3" version="{v}"><model timeUnits="second" extentUnits="mole">{body}</model></sbml>"#
    )
}
fn errors(source: &str) -> Vec<u32> {
    validate(source)
        .unwrap()
        .findings
        .into_iter()
        .filter(|f| f.severity == "error")
        .map(|f| f.code)
        .collect()
}

#[test]
fn attributes_and_level_specific_rules() {
    let model = xml(2, &format!("<listOfParameters>{PARAM}</listOfParameters>"));
    assert_eq!(
        errors(&model.replace("<sbml ", "<sbml bogus=\"0\" ")),
        [20108]
    );
    assert_eq!(
        errors(&model.replace("<model ", "<model bogus=\"0\" ")),
        [20222]
    );
    assert_eq!(
        errors(&model.replace("<parameter ", "<parameter bogus=\"0\" ")),
        [20706]
    );
    let named = "<listOfParameters name=\"parameters\"><parameter id=\"x\" constant=\"true\" value=\"1\" units=\"second\"/></listOfParameters>";
    assert_eq!(errors(&xml(1, named)), [20227]);
    assert!(errors(&xml(2, named)).is_empty());
    let fast =
        r#"<listOfReactions><reaction id="r" reversible="true" fast="false"/></listOfReactions>"#;
    assert!(errors(&xml(2, fast)).contains(&21110));
    assert!(!errors(&xml(1, fast)).contains(&21110));
}

#[test]
fn grammar_rejects_misplaced_elements_with_parent_specific_codes() {
    assert_eq!(errors(&xml(2, PARAM)), [10102]);
    for (name, code) in [
        ("listOfCompartments", 20208),
        ("listOfUnitDefinitions", 20207),
        ("listOfEvents", 20215),
        ("listOfRules", 20212),
    ] {
        assert!(errors(&xml(2, &format!("<{name}>{PARAM}</{name}>"))).contains(&code));
    }
    let body = "<listOfUnitDefinitions><unitDefinition id=\"u\"><listOfUnits><bad/></listOfUnits></unitDefinition></listOfUnitDefinitions>";
    assert!(errors(&xml(2, body)).contains(&20415));
}

#[test]
fn list_cardinality_uses_version_and_existing_entries() {
    let params = format!("<listOfParameters>{PARAM}</listOfParameters>");
    assert_eq!(
        errors(&xml(2, &format!("{params}<listOfParameters/>"))),
        [20205]
    );
    assert_eq!(errors(&xml(1, "<listOfParameters/>")), [20203]);
    assert!(errors(&xml(2, "<listOfParameters/>")).is_empty());
    let unit = "<unit kind=\"mole\" scale=\"0\" exponent=\"1\" multiplier=\"1\"/>";
    let body = format!(
        "<listOfUnitDefinitions><unitDefinition id=\"u\"><listOfUnits>{unit}</listOfUnits><listOfUnits/></unitDefinition></listOfUnitDefinitions>"
    );
    assert_eq!(errors(&xml(2, &body)), [20414]);
}

#[test]
fn missing_required_attributes() {
    assert!(
        errors(&xml(
            2,
            "<listOfFunctionDefinitions><functionDefinition/></listOfFunctionDefinitions>"
        ))
        .contains(&20307)
    );
    assert!(
        errors(&xml(
            2,
            "<listOfUnitDefinitions><unitDefinition/></listOfUnitDefinitions>"
        ))
        .contains(&20419)
    );
    let body = "<listOfUnitDefinitions><unitDefinition id=\"u\"><listOfUnits><unit kind=\"second\"/></listOfUnits></unitDefinition></listOfUnitDefinitions>";
    assert_eq!(errors(&xml(2, body)), [20421, 20421, 20421]);
}

#[test]
fn math_cardinality_and_namespace() {
    let algebraic = |v, math: &str| {
        errors(&xml(
            v,
            &format!("<listOfRules><algebraicRule>{math}</algebraicRule></listOfRules>"),
        ))
    };
    assert!(algebraic(1, "").contains(&20907));
    assert!(!algebraic(2, "").contains(&20907));
    assert!(algebraic(2, &MATH.repeat(2)).contains(&20907));
    assert!(algebraic(2, "<math><cn>2</cn></math>").contains(&10201));
    assert!(algebraic(2, "<math xmlns=\"urn:wrong\"/>").contains(&10201));
    let body = format!(
        "<listOfEvents><event useValuesFromTriggerTime=\"true\"><delay>{MATH}</delay><delay>{MATH}</delay></event></listOfEvents>"
    );
    assert!(errors(&xml(2, &body)).contains(&21221));
}

#[test]
fn metadata_boundaries_and_extension_trees() {
    assert_eq!(errors(&xml(2, "<annotation/><notes/>")), [10103]);
    assert_eq!(errors(&xml(2, "<notes/><notes/>")), [10805]);
    assert_eq!(errors(&xml(2, "<annotation/><annotation/>")), [10404]);
    assert_eq!(
        errors(&xml(
            2,
            "<annotation xmlns:a=\"urn:example\"><a:x/><a:y/></annotation>"
        )),
        [10402]
    );
    let body = r#"<notes><body xmlns="http://www.w3.org/1999/xhtml"><p>hello</p></body></notes>
        <annotation><parameter id="in-annotation"/></annotation>
        <f:extension xmlns:f="urn:package"><listOfParameters><parameter bad="x"/></listOfParameters></f:extension>"#;
    assert!(errors(&xml(2, body)).is_empty());
}

#[test]
fn comp_definition_uses_core_body_and_ignores_package_payloads() {
    let source = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:c="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="1" c:required="true">
        <model id="m"/>
        <c:listOfModelDefinitions><c:modelDefinition id="def">
            <listOfParameters><parameter id="k" units="second" constant="true" value="2"/></listOfParameters>
        </c:modelDefinition></c:listOfModelDefinitions>
    </sbml>"#;
    assert!(errors(source).is_empty());
    assert_eq!(
        errors(&source.replace("value=\"2\"", "value=\"2\" bogus=\"0\"")),
        [20706]
    );
    assert!(
        errors(&source.replace(
            "<listOfParameters>",
            "<listOfParameters/><listOfParameters>"
        ))
        .contains(&20203)
    );
}

#[test]
fn notes_use_xhtml_and_do_not_parse_nested_sbml() {
    assert_eq!(
        errors(&xml(2, "<notes><p>Unqualified content</p></notes>")),
        [10801]
    );
    assert!(errors(&xml(2,"<notes><body xmlns=\"http://www.w3.org/1999/xhtml\"><div><p>Text</p></div></body></notes>")).is_empty());
}

fn expression(v: u8, expression: &str) -> Vec<u32> {
    let source = xml(
        v,
        &format!(
            r#"<listOfParameters>{PARAM}</listOfParameters>
        <listOfInitialAssignments><initialAssignment symbol="p">
        <math xmlns="http://www.w3.org/1998/Math/MathML">{expression}</math>
        </initialAssignment></listOfInitialAssignments>"#
        ),
    );
    errors(&source)
}

#[test]
fn operator_arity_and_vocabulary() {
    for version in [1, 2] {
        for body in [
            "<divide/><ci>p</ci>",
            "<sin/><ci>p</ci><ci>p</ci>",
            "<apply><sin/><ci>p</ci></apply><ci>p</ci>",
            "<lt/><ci>p</ci>",
            "<minus/><ci>p</ci><ci>p</ci><ci>p</ci>",
        ] {
            assert!(expression(version, &format!("<apply>{body}</apply>")).contains(&10218));
        }
        assert!(expression(version, "<apply><bogus/><ci>p</ci></apply>").contains(&10202));
        assert!(expression(version, "<apply><cn>2</cn><ci>p</ci></apply>").contains(&99219));
        assert!(!expression(version, "<apply><times/></apply>").contains(&10218));
    }
    let minimum = "<apply><min/><ci>p</ci></apply>";
    assert!(expression(1, minimum).contains(&10202));
    assert!(!expression(2, minimum).contains(&10202));
}

#[test]
fn math_attribute_locations_and_csymbols() {
    for (body, code) in [
        ("<ci>p</ci><ci>p</ci>", 10201),
        ("<ci encoding='text'>p</ci>", 10203),
        ("<cn definitionURL='urn:a'>1</cn>", 10204),
        ("<csymbol definitionURL='urn:x'>x</csymbol>", 10205),
        ("<ci type='real'>p</ci>", 10206),
        ("<ci units='second'>p</ci>", 10220),
        ("<lambda><ci>p</ci></lambda>", 10208),
        (
            "<apply><csymbol definitionURL='http://www.sbml.org/sbml/symbols/delay'>delay</csymbol><ci>p</ci></apply>",
            10218,
        ),
    ] {
        assert!(expression(2, body).contains(&code), "{body}");
    }
    assert!(expression(2,"<semantics><csymbol encoding='text' definitionURL='http://www.sbml.org/sbml/symbols/time'>t</csymbol><annotation-xml><foo xmlns='urn:app'/></annotation-xml></semantics>").is_empty());
}

#[test]
fn boolean_types_in_version_one() {
    for (body, code) in [
        ("<apply><not/><ci>p</ci></apply>", 10209),
        ("<apply><plus/><true/><ci>p</ci></apply>", 10210),
        ("<apply><eq/><true/><ci>p</ci></apply>", 10211),
        (
            "<piecewise><piece><ci>p</ci><true/></piece><otherwise><false/></otherwise></piecewise>",
            10212,
        ),
        (
            "<piecewise><piece><ci>p</ci><ci>p</ci></piece></piecewise>",
            10213,
        ),
        ("<true/>", 10217),
    ] {
        assert!(expression(1, body).contains(&code), "{body}");
        assert!(!expression(2, body).contains(&code), "{body}");
    }
    let constraint =
        format!("<listOfConstraints><constraint>{MATH}</constraint></listOfConstraints>");
    let event = format!(
        "<listOfEvents><event useValuesFromTriggerTime='true'><trigger persistent='true' initialValue='true'>{MATH}</trigger></event></listOfEvents>"
    );
    for (body, code) in [(constraint, 21001), (event, 21202)] {
        assert!(errors(&xml(1, &body)).contains(&code));
        assert!(!errors(&xml(2, &body)).contains(&code));
    }
}

#[test]
fn math_inside_comp_definition() {
    let doc = xml(2, &format!("<listOfParameters>{PARAM}</listOfParameters>"));
    let source = doc.replace("<sbml ", "<sbml xmlns:c='http://www.sbml.org/sbml/level3/version1/comp/version1' c:required='true' ")
      .replace("</sbml>",r#"<c:listOfModelDefinitions><c:modelDefinition id="def">
        <listOfConstraints><constraint><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><not/><true/><false/></apply></math></constraint></listOfConstraints>
      </c:modelDefinition></c:listOfModelDefinitions></sbml>"#);
    assert!(errors(&source).contains(&10218));
}
