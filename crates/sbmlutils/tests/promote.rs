//! Expectations verified with libSBML's promoteLocalParameters converter.
use roxmltree::Document;
use sbmlsim_utils::{Error, promote::promote_local_variables as promote};

const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="m">
<listOfParameters><parameter id="k" value="4" constant="true"/></listOfParameters>
<listOfReactions><reaction id="R" reversible="false">
<kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML">
<apply><times/><ci> k </ci><ci>K</ci></apply></math>
<listOfLocalParameters>
<localParameter metaid="lp" sboTerm="SBO:0000002" id="k" value="2" name="Rate &amp; speed" units="dimensionless">
<notes><body xmlns="http://www.w3.org/1999/xhtml"><p>hello</p></body></notes>
<annotation><d xmlns="urn:x">metadata</d></annotation></localParameter>
<localParameter id="K"/>
</listOfLocalParameters></kineticLaw>
</reaction></listOfReactions></model></sbml>"#;

fn v1() -> String {
    XML.replace("version2/core", "version1/core")
        .replace("version=\"2\"", "version=\"1\"")
        .replace(
            "reversible=\"false\"",
            "reversible=\"false\" fast=\"false\"",
        )
}

#[test]
fn reverse_local_order_metadata_and_math() {
    for (xml, retain) in [(XML.to_owned(), true), (v1(), false)] {
        let out = promote(&xml, "_promoted").unwrap();
        let doc = Document::parse(&out).unwrap();
        assert_eq!(
            doc.descendants()
                .find(|n| n.has_tag_name("model"))
                .unwrap()
                .attribute("id"),
            Some("m_promoted")
        );
        let parameters: Vec<_> = doc
            .descendants()
            .filter(|n| n.has_tag_name("parameter"))
            .collect();
        assert_eq!(
            parameters
                .iter()
                .map(|p| p.attribute("id").unwrap())
                .collect::<Vec<_>>(),
            ["k", "R_K", "R_k"]
        );
        assert!(
            parameters
                .iter()
                .all(|n| n.attribute("constant") == Some("true"))
        );
        assert_eq!(parameters[1].attribute("value"), None);
        for (attr, value) in [
            ("metaid", "lp"),
            ("sboTerm", "SBO:0000002"),
            ("value", "2"),
            ("units", "dimensionless"),
            ("name", "Rate & speed"),
        ] {
            assert_eq!(parameters[2].attribute(attr), Some(value));
        }
        assert!(
            parameters[2]
                .descendants()
                .any(|n| n.has_tag_name(("urn:x", "d")) && n.text() == Some("metadata"))
        );
        assert!(out.contains("<ci> R_k </ci><ci>R_K</ci>"));
        assert!(!doc.descendants().any(|n| n.has_tag_name("localParameter")));
        assert_eq!(
            doc.descendants()
                .any(|n| n.has_tag_name("listOfLocalParameters")),
            retain
        );
    }
}

#[test]
fn only_rename_within_the_declaring_law() {
    let second = r#"<reaction id="R2" reversible="false"><kineticLaw>
<math xmlns="http://www.w3.org/1998/Math/MathML"><semantics>
<ci>k</ci><annotation-xml><ci>k</ci></annotation-xml></semantics></math>
<listOfLocalParameters><localParameter id="k" value="10"/></listOfLocalParameters>
</kineticLaw></reaction>
<reaction id="R3" reversible="false"><kineticLaw>
<math xmlns="http://www.w3.org/1998/Math/MathML"><ci>k</ci></math>
</kineticLaw></reaction></listOfReactions>"#;
    let out = promote(&XML.replace("</listOfReactions>", second), "").unwrap();
    assert!(out.contains("<ci>R2_k</ci><annotation-xml><ci>k</ci>"));
    assert!(out.contains("<ci>k</ci></math>"));
    assert!(out.contains("id=\"R2_k\" value=\"10\""));
    assert_eq!(promote(&out, "").unwrap(), out);
}

#[test]
fn insert_global_list_before_rules_and_support_prefixed_core() {
    let xml = r#"<s:sbml xmlns:s="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><s:model>
<s:listOfRules/><s:listOfReactions><s:reaction id="r" reversible="false"><s:kineticLaw>
<s:listOfLocalParameters><s:localParameter id="k"/></s:listOfLocalParameters>
</s:kineticLaw></s:reaction></s:listOfReactions></s:model></s:sbml>"#;
    let out = promote(xml, "_promoted").unwrap();
    assert!(out.contains("<s:listOfParameters><s:parameter constant=\"true\" id=\"r_k\"/></s:listOfParameters><s:listOfRules/>"));
    assert!(!out.contains("_promoted"));
    let empty = xml.replace("<s:listOfRules/>", "<s:listOfParameters/><s:listOfRules/>");
    assert_eq!(out, promote(&empty, "").unwrap());
}

#[test]
fn reject_ambiguous_scopes_and_unsupported_packages() {
    for (from, to) in [
        ("<parameter id=\"k\"", "<parameter id=\"R_k\""),
        ("id=\"K\"", "id=\"k\""),
        ("id=\"K\"", "id=\"R_k\""),
        ("<ci>K</ci>", "<ci>R_k</ci>"),
        ("<times/>", "<ci>k</ci>"),
        ("<times/>", "<lambda/>"),
        (
            "<model id=\"m\">",
            "<model id=\"m\" xmlns:e=\"urn:test\" e:extension=\"x\">",
        ),
        ("<reaction id=\"R\"", "<reaction"),
        (
            "<listOfLocalParameters>",
            "<listOfLocalParameters xmlns:other=\"urn:x\">",
        ),
    ] {
        let xml = XML.replace(from, to);
        assert!(
            matches!(promote(&xml, ""), Err(Error::Unsupported(_))),
            "{to}"
        );
    }
    assert!(promote(XML, "-invalid").is_err());
    assert!(promote("<not-xml", "").is_err());
}

#[test]
fn model_suffix_is_independent_of_local_parameters() {
    let xml = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m"/></sbml>"#;
    assert_eq!(
        promote(xml, "_test").unwrap(),
        xml.replace("\"m\"", "\"m_test\"")
    );
    let empty = xml.replace("<model id=\"m\"/>", "");
    assert_eq!(promote(&empty, "_test").unwrap(), empty);
}

#[test]
fn no_silent_loss_on_unsupported_scopes() {
    for xml in [
        XML.replace("<ci> k </ci>", "<ci><!-- prefix -->k</ci>"),
        XML.replace("<model id=\"m\">", "<model id=\"m\"><listOfLocalParameters><localParameter id=\"x\"/></listOfLocalParameters>"),
        XML.replace("<reaction id=\"R\"", "<reaction id=\"k\""),
        v1().replace("<listOfLocalParameters>", "<listOfLocalParameters metaid=\"locals\">"),
    ] {
        assert!(matches!(promote(&xml, ""),Err(Error::Unsupported(_))));
    }
}
