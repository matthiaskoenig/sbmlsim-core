use sbmlsim_utils::driving::drive;

const CORE: &str = "http://www.sbml.org/sbml/level3/version2/core";
const COMP: &str = "http://www.sbml.org/sbml/level3/version1/comp/version1";

fn example() -> String {
    format!(
        r#"<s:sbml xmlns:s="{CORE}" level="3" version="2" xmlns:a="urn:annotation">
<s:model id="m"><s:annotation><a:data a:id="p"> keep &amp; preserve </a:data></s:annotation>
<s:listOfParameters><s:parameter id="p" constant="true"/><s:parameter id="q" constant="true"/></s:listOfParameters>
<s:listOfInitialAssignments><s:initialAssignment symbol="p" metaid="start_p"/>
<s:initialAssignment symbol="q" metaid="start_q"/></s:listOfInitialAssignments>
<s:listOfRules/></s:model></s:sbml>"#
    )
}

fn rules() -> Vec<(String, String)> {
    vec![("p".into(), "piecewise(1, time < 5, 2)".into())]
}

#[test]
fn edit_keeps_unrelated_source_and_rejects_repeated_target() {
    let source = example();
    let (xml, removed) = drive(&source, &rules(), "time", false, None).unwrap();
    assert_eq!(removed, ["p"]);
    assert!(xml.contains(r#"<a:data a:id="p"> keep &amp; preserve </a:data>"#));
    assert!(xml.contains(r#"<s:parameter id="p" constant="false"/>"#));
    assert!(xml.contains(r#"<s:initialAssignment symbol="q" metaid="start_q"/>"#));
    assert!(!xml.contains("start_p"));
    let doc = roxmltree::Document::parse(&xml).unwrap();
    assert!(
        doc.descendants()
            .any(|n| n.has_tag_name((CORE, "assignmentRule"))
                && n.attribute("variable") == Some("p"))
    );
    assert!(
        drive(&xml, &rules(), "time", false, None)
            .unwrap_err()
            .to_string()
            .contains("assignment rule")
    );
    assert!(drive(&source, &rules(), "p", false, None).is_err());
    assert!(drive(&source, &[rules(), rules()].concat(), "time", false, None).is_err());
}

#[test]
fn level_two_species_acquires_flags_and_ordered_rule() {
    let source = r#"<sbml xmlns="http://www.sbml.org/sbml/level2/version4" level="2" version="4"><model>
<listOfSpecies><species id="p" compartment="c"/></listOfSpecies><listOfReactions/></model></sbml>"#;
    let (xml, _) = drive(source, &rules(), "time", false, None).unwrap();
    assert!(xml.find("<listOfRules").unwrap() < xml.find("<listOfReactions").unwrap());
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let species = doc
        .descendants()
        .find(|n| n.has_tag_name("species"))
        .unwrap();
    assert_eq!(species.attribute("constant"), Some("false"));
    assert_eq!(species.attribute("boundaryCondition"), Some("true"));
    assert!(drive(source, &rules(), "time", true, None).is_err());
}

#[test]
fn comp_deletes_only_driven_assignments_and_escapes_paths() {
    for file in [None, Some("file with & and \".xml")] {
        let (xml, removed) = drive(&example(), &rules(), "time", true, file).unwrap();
        assert_eq!(removed, ["p"]);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let deletion = doc
            .descendants()
            .find(|n| n.has_tag_name((COMP, "deletion")))
            .unwrap();
        assert_eq!(deletion.attribute((COMP, "metaIdRef")), Some("start_p"));
        if let Some(path) = file {
            let external = doc
                .descendants()
                .find(|n| n.has_tag_name((COMP, "externalModelDefinition")))
                .unwrap();
            assert_eq!(external.attribute((COMP, "source")), Some(path));
        } else {
            assert!(
                doc.descendants()
                    .any(|n| n.has_tag_name((COMP, "modelDefinition")))
            );
            assert!(
                doc.descendants()
                    .any(|n| n.has_tag_name(("urn:annotation", "data")))
            );
        }
    }
}
