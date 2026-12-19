//! Namespace aliases and model-local reference resolution for Groups and Qual.
use sbmlsim_utils::validate::validate;

fn codes(pkg: &str, body: &str) -> Vec<u32> {
    let required = pkg == "qual";
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:p="http://www.sbml.org/sbml/level3/version1/{pkg}/version1" p:required="{required}" level="3" version="1"><model id="m"><listOfCompartments><compartment id="c" units="litre" size="1" spatialDimensions="3" constant="true"/></listOfCompartments>{body}</model></sbml>"#
    );
    validate(&xml)
        .unwrap()
        .findings
        .into_iter()
        .map(|f| f.code)
        .collect()
}

const GROUPS: &str = r#"<p:listOfGroups>
 <p:group p:id="a" p:kind="collection"><p:listOfMembers sboTerm="SBO:0000002"><p:member p:metaIdRef="second"/></p:listOfMembers></p:group>
 <p:group p:id="b" p:kind="partonomy"><p:listOfMembers sboTerm="SBO:0000002" metaid="second"><p:member p:idRef="c"/></p:listOfMembers></p:group>
</p:listOfGroups>"#;

#[test]
fn nested_membership() {
    assert!(codes("groups", GROUPS).is_empty());
    for (from, to, code) in [
        ("p:idRef=\"c\"", "p:idRef=\"a\"", 4020313),
        ("p:idRef=\"c\"", "p:idRef=\"missing\"", 4020405),
        ("p:metaIdRef=\"second\"", "p:metaIdRef=\"missing\"", 4020406),
        (
            "p:idRef=\"c\"",
            "p:idRef=\"c\" p:metaIdRef=\"second\"",
            4020403,
        ),
        ("p:id=\"b\"", "p:id=\"c\"", 4010301),
        ("collection", "other", 4020305),
        ("SBO:0000002", "SBO:0000003", 4020312),
    ] {
        assert!(
            codes("groups", &GROUPS.replacen(from, to, 1)).contains(&code),
            "{code}"
        );
    }
}

const QUAL: &str = r#"<p:listOfQualitativeSpecies>
<p:qualitativeSpecies p:id="q" p:compartment="c" p:constant="false" p:initialLevel="0" p:maxLevel="1"/>
</p:listOfQualitativeSpecies><p:listOfTransitions><p:transition p:id="t">
<p:listOfOutputs><p:output p:transitionEffect="assignmentLevel" p:qualitativeSpecies="q"/></p:listOfOutputs>
<p:listOfFunctionTerms><p:functionTerm p:resultLevel="1"><math xmlns="http://www.w3.org/1998/Math/MathML"><true/></math></p:functionTerm><p:defaultTerm p:resultLevel="0"/></p:listOfFunctionTerms>
</p:transition></p:listOfTransitions>"#;

#[test]
fn transition_levels_and_types() {
    assert!(codes("qual", QUAL).is_empty());
    for (from, to, code) in [
        ("constant=\"false\"", "constant=\"true\"", 3020608),
        ("initialLevel=\"0\"", "initialLevel=\"2\"", 3020309),
        ("assignmentLevel", "production", 3020609),
        ("resultLevel=\"1\"", "resultLevel=\"2\"", 3020413),
        ("resultLevel=\"1\"", "resultLevel=\"-1\"", 3020414),
        ("<true/>", "<cn>1</cn>", 3010201),
        (
            "<true/>",
            r#"<csymbol definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol>"#,
            3010202,
        ),
        (
            "p:qualitativeSpecies=\"q\"",
            "p:qualitativeSpecies=\"unknown\"",
            3020607,
        ),
        ("<p:defaultTerm p:resultLevel=\"0\"/>", "", 3020409),
    ] {
        assert!(
            codes("qual", &QUAL.replacen(from, to, 1)).contains(&code),
            "{code}"
        );
    }
}
