use sbmlsim_utils::comp::{
    CompDocument, Deletion, ExternalModelDefinition, ModelElement, ModelId, Port, ReplacedBy,
    ReplacedElement, SBaseRef, Submodel, Target,
};
use sbmlsim_utils::{Error, validate};
use std::collections::HashMap;

const CORE: &str = "http://www.sbml.org/sbml/level3/version2/core";
const COMP: &str = "http://www.sbml.org/sbml/level3/version1/comp/version1";
const MAIN: ModelId = ModelId::Main;

/// A submodel with ports as a model of the liver has them, as libSBML writes it.
const LIVER: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<!-- a tissue model -->
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" xmlns:comp="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="2" comp:required="true">
  <model metaid="meta_liver" id="liver" name="Liver &amp; &quot;bile&quot;" substanceUnits="mmole" timeUnits="min" volumeUnits="litre" extentUnits="mmole">
    <notes>
      <body xmlns="http://www.w3.org/1999/xhtml"><p>A <b>liver</b> model, the body&apos;s one.</p></body>
    </notes>
    <annotation>
      <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:bqbiol="http://biomodels.net/biology-qualifiers/">
        <rdf:Description rdf:about="#meta_liver">
          <bqbiol:is>
            <rdf:Bag>
              <rdf:li rdf:resource="https://identifiers.org/bto/BTO:0000759"/>
            </rdf:Bag>
          </bqbiol:is>
        </rdf:Description>
      </rdf:RDF>
    </annotation>
    <listOfUnitDefinitions>
      <unitDefinition metaid="meta_min" id="min">
        <listOfUnits>
          <unit kind="second" exponent="1" scale="0" multiplier="60"/>
        </listOfUnits>
      </unitDefinition>
      <unitDefinition id="mmole">
        <listOfUnits>
          <unit kind="mole" exponent="1" scale="-3" multiplier="1"/>
        </listOfUnits>
      </unitDefinition>
    </listOfUnitDefinitions>
    <listOfCompartments>
      <compartment metaid="meta_Vext" id="Vext" spatialDimensions="3" size="1.5" units="litre" constant="true"/>
      <compartment metaid="meta_Vli" id="Vli" spatialDimensions="3" size="1" units="litre" constant="true"/>
    </listOfCompartments>
    <listOfSpecies>
      <species id="glc_ext" name="glucose" compartment="Vext" initialConcentration="5" substanceUnits="mmole" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
      <species id="glc" compartment="Vli" initialConcentration="0" substanceUnits="mmole" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
    </listOfSpecies>
    <listOfParameters>
      <parameter id="k" value="0.1" constant="true"/>
      <parameter id="scale" constant="false"/>
    </listOfParameters>
    <listOfRules>
      <assignmentRule variable="scale">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <apply>
            <times/>
            <cn> 2 </cn>
            <ci> k </ci>
          </apply>
        </math>
      </assignmentRule>
    </listOfRules>
    <listOfReactions>
      <reaction id="IMPORT" reversible="false" compartment="Vli">
        <listOfReactants>
          <speciesReference species="glc_ext" stoichiometry="1" constant="true"/>
        </listOfReactants>
        <listOfProducts>
          <speciesReference species="glc" stoichiometry="1" constant="true"/>
        </listOfProducts>
        <kineticLaw>
          <math xmlns="http://www.w3.org/1998/Math/MathML">
            <apply>
              <times/>
              <ci> scale </ci>
              <ci> glc_ext </ci>
            </apply>
          </math>
        </kineticLaw>
      </reaction>
    </listOfReactions>
    <comp:listOfPorts>
      <comp:port metaid="meta_port_Vext" sboTerm="SBO:0000599" comp:idRef="Vext" comp:id="Vext_port"/>
      <comp:port comp:idRef="glc_ext" comp:id="glc_ext_port"/>
      <comp:port comp:unitRef="min" comp:id="min_port"/>
      <comp:port comp:metaIdRef="meta_Vli" comp:id="meta_port" comp:name="by metaid"/>
    </comp:listOfPorts>
  </model>
</sbml>
"##;

/// A second member of a composition: plain SBML core, no package.
const BLOOD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="blood" substanceUnits="mmole" timeUnits="min">
    <listOfFunctionDefinitions>
      <functionDefinition id="twice">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <lambda>
            <bvar>
              <ci> x </ci>
            </bvar>
            <apply>
              <times/>
              <cn> 2 </cn>
              <ci> x </ci>
            </apply>
          </lambda>
        </math>
      </functionDefinition>
    </listOfFunctionDefinitions>
    <listOfUnitDefinitions>
      <unitDefinition id="min">
        <listOfUnits>
          <unit kind="second" exponent="1" scale="0" multiplier="60"/>
        </listOfUnits>
      </unitDefinition>
      <unitDefinition id="mmole">
        <listOfUnits>
          <unit kind="mole" exponent="1" scale="-3" multiplier="1"/>
        </listOfUnits>
      </unitDefinition>
      <unitDefinition id="per_min">
        <listOfUnits>
          <unit kind="second" exponent="-1" scale="0" multiplier="60"/>
        </listOfUnits>
      </unitDefinition>
    </listOfUnitDefinitions>
    <listOfCompartments>
      <compartment id="Vext" spatialDimensions="3" size="3" constant="true"/>
    </listOfCompartments>
    <listOfSpecies>
      <species id="glc_ext" compartment="Vext" initialConcentration="7" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
    </listOfSpecies>
    <listOfParameters>
      <parameter id="scale" constant="false"/>
      <parameter id="flow" value="2" constant="true"/>
    </listOfParameters>
    <listOfInitialAssignments>
      <initialAssignment symbol="flow">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <cn> 4 </cn>
        </math>
      </initialAssignment>
    </listOfInitialAssignments>
    <listOfRules>
      <assignmentRule variable="scale">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <cn> 3 </cn>
        </math>
      </assignmentRule>
    </listOfRules>
    <listOfReactions>
      <reaction id="CLEAR" reversible="false">
        <listOfReactants>
          <speciesReference species="glc_ext" stoichiometry="1" constant="true"/>
        </listOfReactants>
        <kineticLaw>
          <math xmlns="http://www.w3.org/1998/Math/MathML">
            <apply>
              <times/>
              <ci> flow </ci>
              <ci> glc_ext </ci>
            </apply>
          </math>
        </kineticLaw>
      </reaction>
    </listOfReactions>
  </model>
</sbml>
"#;

fn request(result: sbmlsim_utils::Result<impl std::fmt::Debug>) -> String {
    match result {
        Err(Error::Request(message)) => message,
        other => panic!("expected a refused request, got {other:?}"),
    }
}

fn definition(id: &str) -> ModelId<'_> {
    ModelId::Definition(id)
}

fn submodel(id: &str, model_ref: &str) -> Submodel {
    Submodel {
        id: id.into(),
        model_ref: model_ref.into(),
        ..Submodel::default()
    }
}

/// A document with the models of the liver and the blood as model definitions and a submodel
/// of each.
fn two_members() -> CompDocument {
    let mut doc = CompDocument::new(2).unwrap();
    for (id, text) in [("liver", LIVER), ("blood", BLOOD)] {
        let source = CompDocument::parse(text).unwrap();
        let model = format!("{id}__model");
        doc.add_model_definition(&source, MAIN, &model, Some(&format!("{id}__")))
            .unwrap();
        doc.add_submodel(MAIN, &submodel(id, &model)).unwrap();
    }
    doc
}

#[test]
fn a_document_which_is_read_and_written_keeps_its_text() {
    let doc = CompDocument::parse(LIVER).unwrap();
    assert_eq!(doc.to_xml(), LIVER);
    assert_eq!(doc.version(), 2);
    assert!(doc.has_comp());
    assert_eq!(doc.packages().len(), 1);
    assert_eq!(doc.packages()[0].prefix, "comp");
    assert!(doc.packages()[0].required);
    assert!(doc.check().is_empty());
}

#[test]
fn prefixes_comments_and_other_namespaces_survive() {
    let source = format!(
        r#"<s:sbml xmlns:s="{CORE}" xmlns:c="{COMP}" xmlns:x="urn:x" level="3" version="2" c:required="true"><s:model id="m" x:tag="a &lt; b"><!-- kept --><?keep me?><s:listOfParameters><s:parameter id="p" constant="true" value="1"><x:extra xmlns="urn:default"><inner x:a="1">text &amp; more</inner></x:extra></s:parameter></s:listOfParameters><c:listOfPorts><c:port c:id="p_port" c:idRef="p"/></c:listOfPorts></s:model></s:sbml>"#
    );
    let mut doc = CompDocument::parse(&source).unwrap();
    let expected = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{source}\n");
    assert_eq!(doc.to_xml(), expected);
    // the elements which are added take the prefixes of the document and its compact layout
    doc.add_element(MAIN, "parameter", "q", &[("value", "2")])
        .unwrap();
    doc.add_port(
        MAIN,
        &Port {
            id: "q_port".into(),
            reference: SBaseRef::id("q"),
            ..Port::default()
        },
    )
    .unwrap();
    let text = doc.to_xml();
    assert!(
        text.contains(r#"<s:parameter id="q" value="2" constant="true"/></s:listOfParameters>"#)
    );
    assert!(text.contains(r#"<c:port c:id="q_port" c:idRef="q"/></c:listOfPorts>"#));
    assert_eq!(CompDocument::parse(&text).unwrap().to_xml(), text);
}

#[test]
fn ports_are_listed_added_and_removed() {
    let mut doc = CompDocument::parse(LIVER).unwrap();
    let ports = doc.ports(MAIN).unwrap();
    assert_eq!(
        ports.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        ["Vext_port", "glc_ext_port", "min_port", "meta_port"]
    );
    assert_eq!(ports[0].reference, SBaseRef::id("Vext"));
    assert_eq!(ports[0].meta_id.as_deref(), Some("meta_port_Vext"));
    assert_eq!(ports[2].reference, SBaseRef::unit("min"));
    assert_eq!(ports[3].reference, SBaseRef::meta_id("meta_Vli"));
    assert_eq!(ports[3].name.as_deref(), Some("by metaid"));

    let port = Port {
        id: "k_port".into(),
        name: Some("rate".into()),
        meta_id: Some("meta_k_port".into()),
        reference: SBaseRef::id("k"),
    };
    doc.add_port(MAIN, &port).unwrap();
    assert_eq!(doc.ports(MAIN).unwrap().last(), Some(&port));
    assert!(doc.to_xml().contains(
        "      <comp:port metaid=\"meta_k_port\" comp:id=\"k_port\" comp:name=\"rate\" \
         comp:idRef=\"k\"/>\n    </comp:listOfPorts>\n"
    ));

    assert_eq!(doc.remove_port(MAIN, "k_port").unwrap(), port);
    assert_eq!(doc.to_xml(), LIVER);
    for id in ["Vext_port", "glc_ext_port", "min_port", "meta_port"] {
        doc.remove_port(MAIN, id).unwrap();
    }
    assert!(doc.ports(MAIN).unwrap().is_empty());
    assert!(!doc.to_xml().contains("listOfPorts"));
    assert!(request(doc.remove_port(MAIN, "k_port")).contains("no port 'k_port'"));
}

#[test]
fn a_port_names_an_element_of_its_model() {
    let mut doc = CompDocument::parse(LIVER).unwrap();
    let port = |id: &str, reference: SBaseRef| Port {
        id: id.into(),
        reference,
        ..Port::default()
    };
    let before = doc.to_xml();
    assert!(
        request(doc.add_port(MAIN, &port("p", SBaseRef::id("missing"))))
            .contains("no element with the id 'missing'")
    );
    assert!(
        request(doc.add_port(MAIN, &port("p", SBaseRef::unit("missing"))))
            .contains("no unit definition 'missing'")
    );
    assert!(
        request(doc.add_port(MAIN, &port("p", SBaseRef::meta_id("missing"))))
            .contains("no element with the metaid 'missing'")
    );
    assert!(
        request(doc.add_port(MAIN, &port("p", SBaseRef::port("Vext_port"))))
            .contains("names another port")
    );
    assert!(request(doc.add_port(MAIN, &port("p", SBaseRef::default()))).contains("exactly one"));
    assert!(
        request(doc.add_port(MAIN, &port("Vext_port", SBaseRef::id("k"))))
            .contains("has a port 'Vext_port'")
    );
    assert!(request(doc.add_port(MAIN, &port("1p", SBaseRef::id("k")))).contains("no valid id"));
    assert!(
        request(doc.add_port(MAIN, &port("p", SBaseRef::id("Vext"))))
            .contains("the port 'Vext_port' names the same element")
    );
    // the id of a unit definition is no id of an element, and a local id neither
    assert!(request(doc.add_port(MAIN, &port("p", SBaseRef::id("min")))).contains("'min'"));
    assert_eq!(doc.to_xml(), before);
}

#[test]
fn model_definitions_and_external_model_definitions() {
    let mut doc = CompDocument::new(2).unwrap();
    let liver = CompDocument::parse(LIVER).unwrap();
    doc.add_model_definition(&liver, MAIN, "a__model", Some("a__"))
        .unwrap();
    doc.add_model_definition(&liver, MAIN, "b__model", Some("b__"))
        .unwrap();
    assert_eq!(doc.model_definitions(), ["a__model", "b__model"]);
    assert_eq!(
        doc.model_attribute(definition("a__model"), "name").unwrap(),
        Some("Liver & \"bile\"".into())
    );
    // the meta ids, the annotation and the port which names a metaid follow the prefix
    let text = doc.to_xml();
    assert!(text.contains(r##"<comp:modelDefinition metaid="a__meta_liver" id="a__model""##));
    assert!(text.contains(r##"<rdf:Description rdf:about="#a__meta_liver">"##));
    assert!(text.contains(r#"comp:metaIdRef="b__meta_Vli""#));
    assert!(!text.contains(r#""meta_liver""#));
    assert_eq!(doc.ports(definition("b__model")).unwrap().len(), 4);

    assert!(
        request(doc.add_model_definition(&liver, MAIN, "a__model", Some("c__")))
            .contains("has a model with the id 'a__model'")
    );
    assert!(
        request(doc.add_model_definition(&liver, MAIN, "c__model", Some("a__")))
            .contains("metaid 'a__meta_liver'")
    );
    assert!(
        request(doc.add_model_definition(&liver, definition("x"), "c__model", None))
            .contains("no model definition 'x'")
    );

    let external = ExternalModelDefinition {
        id: "ext".into(),
        name: Some("External".into()),
        source: "other.xml".into(),
        model_ref: Some("m".into()),
        md5: Some("d41d8cd98f00b204e9800998ecf8427e".into()),
    };
    doc.add_external_model_definition(&external).unwrap();
    assert_eq!(
        doc.external_model_definitions(),
        std::slice::from_ref(&external)
    );
    assert!(request(doc.add_external_model_definition(&external)).contains("'ext'"));
    // a submodel may instantiate either kind of definition
    doc.add_submodel(MAIN, &submodel("A", "a__model")).unwrap();
    doc.add_submodel(MAIN, &submodel("E", "ext")).unwrap();
    assert!(doc.check().is_empty());

    let text = doc.to_xml();
    let definitions = text.find("<comp:listOfModelDefinitions>").unwrap();
    let externals = text.find("<comp:listOfExternalModelDefinitions>").unwrap();
    assert!(text.find("</model>").unwrap() < definitions && definitions < externals);
    assert_eq!(CompDocument::parse(&text).unwrap().to_xml(), text);

    doc.remove_model_definition("a__model").unwrap();
    assert_eq!(
        doc.remove_external_model_definition("ext").unwrap(),
        external
    );
    assert_eq!(doc.model_definitions(), ["b__model"]);
    assert!(!doc.to_xml().contains("listOfExternalModelDefinitions"));
    // what named the removed definitions is reported, not removed
    assert_eq!(
        doc.check(),
        [
            "the model of the document: the submodel 'A': the document has no model 'a__model'",
            "the model of the document: the submodel 'E': the document has no model 'ext'",
        ]
    );
    assert!(request(doc.remove_model_definition("a__model")).contains("'a__model'"));
}

#[test]
fn submodels_and_deletions() {
    let mut doc = two_members();
    doc.add_element(MAIN, "parameter", "tcf", &[("value", "60")])
        .unwrap();
    let converted = Submodel {
        id: "liver2".into(),
        name: Some("Second liver".into()),
        meta_id: Some("meta_liver2".into()),
        model_ref: "liver__model".into(),
        time_conversion_factor: Some("tcf".into()),
        extent_conversion_factor: Some("tcf".into()),
        deletions: vec![
            Deletion {
                id: Some("no_import".into()),
                name: Some("Import".into()),
                meta_id: Some("meta_no_import".into()),
                reference: SBaseRef::id("IMPORT"),
            },
            Deletion {
                reference: SBaseRef::port("glc_ext_port"),
                ..Deletion::default()
            },
        ],
    };
    doc.add_submodel(MAIN, &converted).unwrap();
    let by_unit = Deletion {
        reference: SBaseRef::unit("mmole"),
        ..Deletion::default()
    };
    doc.add_deletion(MAIN, "liver2", &by_unit).unwrap();
    let by_meta_id = Deletion {
        reference: SBaseRef::meta_id("blood__m"),
        ..Deletion::default()
    };
    assert!(
        request(doc.add_deletion(MAIN, "blood", &by_meta_id))
            .contains("no element with the metaid 'blood__m'")
    );
    doc.set_attribute(
        definition("blood__model"),
        Target::Rule("scale"),
        "metaid",
        Some("blood__m"),
    )
    .unwrap();
    doc.add_deletion(MAIN, "blood", &by_meta_id).unwrap();

    let submodels = doc.submodels(MAIN).unwrap();
    assert_eq!(submodels.len(), 3);
    assert_eq!(submodels[0], submodel("liver", "liver__model"));
    assert_eq!(submodels[1].deletions, std::slice::from_ref(&by_meta_id));
    let mut expected = converted.clone();
    expected.deletions.push(by_unit.clone());
    assert_eq!(submodels[2], expected);
    let text = doc.to_xml();
    assert!(text.contains(
        "      <comp:submodel comp:id=\"blood\" comp:modelRef=\"blood__model\">\n        \
         <comp:listOfDeletions>\n          <comp:deletion comp:metaIdRef=\"blood__m\"/>\n        \
         </comp:listOfDeletions>\n      </comp:submodel>\n"
    ));
    assert_eq!(
        CompDocument::parse(&text).unwrap().submodels(MAIN).unwrap(),
        submodels
    );
    assert!(doc.check().is_empty());

    // errors leave the document as it was
    assert!(
        request(doc.add_submodel(MAIN, &submodel("liver", "liver__model")))
            .contains("has an element with the id 'liver'")
    );
    assert!(
        request(doc.add_submodel(MAIN, &submodel("tcf", "liver__model")))
            .contains("has an element with the id 'tcf'")
    );
    assert!(
        request(doc.add_submodel(MAIN, &submodel("x", "missing")))
            .contains("no model definition 'missing'")
    );
    assert!(
        request(doc.add_submodel(definition("liver__model"), &submodel("x", "liver__model")))
            .contains("instantiates the model which contains it")
    );
    let mut bad = submodel("x", "liver__model");
    bad.time_conversion_factor = Some("missing".into());
    assert!(request(doc.add_submodel(MAIN, &bad)).contains("no parameter 'missing'"));
    let mut bad = submodel("x", "liver__model");
    bad.deletions.push(Deletion {
        reference: SBaseRef::id("missing"),
        ..Deletion::default()
    });
    assert!(request(doc.add_submodel(MAIN, &bad)).contains("no element with the id 'missing'"));
    assert!(request(doc.add_deletion(MAIN, "missing", &by_unit)).contains("no submodel 'missing'"));
    assert!(
        request(doc.add_deletion(
            MAIN,
            "liver",
            &Deletion {
                id: Some("no_import".into()),
                reference: SBaseRef::id("k"),
                ..Deletion::default()
            }
        ))
        .contains("has an element with the id 'no_import'")
    );
    assert_eq!(doc.to_xml(), text);

    assert_eq!(doc.remove_deletion(MAIN, "liver2", 2).unwrap(), by_unit);
    assert!(request(doc.remove_deletion(MAIN, "liver2", 2)).contains("no deletion at 2"));
    assert_eq!(doc.remove_deletion(MAIN, "blood", 0).unwrap(), by_meta_id);
    assert_eq!(
        doc.submodels(MAIN).unwrap()[1],
        submodel("blood", "blood__model")
    );
    assert_eq!(doc.remove_submodel(MAIN, "liver2").unwrap(), converted);
    assert!(request(doc.remove_submodel(MAIN, "liver2")).contains("no submodel 'liver2'"));
}

#[test]
fn replaced_elements_and_replaced_by() {
    let mut doc = two_members();
    doc.add_element(MAIN, "parameter", "cf", &[("value", "1")])
        .unwrap();
    doc.add_element(MAIN, "compartment", "Vext", &[("metaid", "join__Vext")])
        .unwrap();
    let by_port = ReplacedElement {
        submodel_ref: "liver".into(),
        reference: SBaseRef::port("Vext_port"),
        conversion_factor: Some("cf".into()),
        ..ReplacedElement::default()
    };
    let by_id = ReplacedElement {
        submodel_ref: "blood".into(),
        reference: SBaseRef::id("Vext"),
        ..ReplacedElement::default()
    };
    let vext = Target::Id("Vext");
    doc.add_replaced_element(MAIN, vext, &by_port).unwrap();
    doc.add_replaced_element(MAIN, Target::MetaId("join__Vext"), &by_id)
        .unwrap();
    assert_eq!(
        doc.replaced_elements(MAIN, vext).unwrap(),
        [by_port.clone(), by_id.clone()]
    );
    assert!(doc.to_xml().contains(
        "      <compartment id=\"Vext\" metaid=\"join__Vext\" constant=\"true\">\n        \
         <comp:listOfReplacedElements>\n          <comp:replacedElement \
         comp:submodelRef=\"liver\" comp:conversionFactor=\"cf\" comp:portRef=\"Vext_port\"/>\n          \
         <comp:replacedElement comp:submodelRef=\"blood\" comp:idRef=\"Vext\"/>\n        \
         </comp:listOfReplacedElements>\n      </compartment>\n"
    ));

    doc.add_element(MAIN, "reaction", "CLEAR", &[]).unwrap();
    let clear = Target::Id("CLEAR");
    assert_eq!(doc.replaced_by(MAIN, clear).unwrap(), None);
    let replaced_by = ReplacedBy {
        submodel_ref: "blood".into(),
        reference: SBaseRef::id("CLEAR"),
    };
    doc.set_replaced_by(MAIN, clear, Some(&replaced_by))
        .unwrap();
    assert_eq!(
        doc.replaced_by(MAIN, clear).unwrap(),
        Some(replaced_by.clone())
    );
    // a second one takes the place of the first, and the list of replaced elements comes first
    let other = ReplacedBy {
        submodel_ref: "liver".into(),
        reference: SBaseRef::id("IMPORT"),
    };
    doc.set_replaced_by(MAIN, clear, Some(&other)).unwrap();
    doc.add_replaced_element(
        MAIN,
        clear,
        &ReplacedElement {
            submodel_ref: "blood".into(),
            reference: SBaseRef::id("CLEAR"),
            ..ReplacedElement::default()
        },
    )
    .unwrap();
    let text = doc.to_xml();
    assert_eq!(text.matches("<comp:replacedBy").count(), 1);
    assert!(
        text.find("<comp:replacedElement comp:submodelRef=\"blood\" comp:idRef=\"CLEAR\"")
            .unwrap()
            < text
                .find("<comp:replacedBy comp:submodelRef=\"liver\"")
                .unwrap()
    );
    assert!(doc.check().is_empty());
    let reread = CompDocument::parse(&text).unwrap();
    assert_eq!(reread.replaced_by(MAIN, clear).unwrap(), Some(other));
    assert_eq!(reread.to_xml(), text);

    // a replacement of a deletion
    doc.add_deletion(
        MAIN,
        "liver",
        &Deletion {
            id: Some("no_k".into()),
            reference: SBaseRef::id("k"),
            ..Deletion::default()
        },
    )
    .unwrap();
    let of_deletion = ReplacedElement {
        submodel_ref: "liver".into(),
        deletion: Some("no_k".into()),
        ..ReplacedElement::default()
    };
    doc.add_replaced_element(MAIN, Target::Id("cf"), &of_deletion)
        .unwrap();
    assert_eq!(
        doc.replaced_elements(MAIN, Target::Id("cf")).unwrap(),
        [of_deletion]
    );

    // errors
    let text = doc.to_xml();
    let replaced = |submodel: &str, reference: SBaseRef| ReplacedElement {
        submodel_ref: submodel.into(),
        reference,
        ..ReplacedElement::default()
    };
    assert!(
        request(doc.add_replaced_element(MAIN, vext, &replaced("missing", SBaseRef::id("Vext"))))
            .contains("no submodel 'missing'")
    );
    assert!(
        request(doc.add_replaced_element(MAIN, vext, &replaced("blood", SBaseRef::port("p"))))
            .contains("the model 'blood__model' has no port 'p'")
    );
    assert!(
        request(doc.add_replaced_element(
            MAIN,
            Target::Id("missing"),
            &replaced("blood", SBaseRef::id("Vext"))
        ))
        .contains("has no element with the id 'missing'")
    );
    let mut bad = replaced("blood", SBaseRef::id("Vext"));
    bad.conversion_factor = Some("missing".into());
    assert!(request(doc.add_replaced_element(MAIN, vext, &bad)).contains("no parameter"));
    let mut bad = replaced("liver", SBaseRef::id("Vext"));
    bad.deletion = Some("no_k".into());
    assert!(request(doc.add_replaced_element(MAIN, vext, &bad)).contains("not both"));
    let mut bad = replaced("liver", SBaseRef::default());
    bad.deletion = Some("missing".into());
    assert!(request(doc.add_replaced_element(MAIN, vext, &bad)).contains("no deletion 'missing'"));
    assert!(
        request(doc.set_replaced_by(
            MAIN,
            clear,
            Some(&ReplacedBy {
                submodel_ref: "blood".into(),
                reference: SBaseRef::id("missing"),
            })
        ))
        .contains("no element with the id 'missing'")
    );
    assert_eq!(doc.to_xml(), text);

    assert_eq!(doc.remove_replaced_element(MAIN, vext, 0).unwrap(), by_port);
    assert_eq!(doc.remove_replaced_element(MAIN, vext, 0).unwrap(), by_id);
    assert!(request(doc.remove_replaced_element(MAIN, vext, 0)).contains("no replaced element"));
    doc.set_replaced_by(MAIN, clear, None).unwrap();
    assert_eq!(doc.replaced_by(MAIN, clear).unwrap(), None);
    assert!(
        doc.to_xml()
            .contains("      <compartment id=\"Vext\" metaid=\"join__Vext\" constant=\"true\"/>\n")
    );
}

#[test]
fn nested_references_reach_into_submodels_of_submodels() {
    // the outer model instantiates the liver, the document instantiates the outer model
    let mut outer = CompDocument::new(2).unwrap();
    outer
        .set_model_attribute(MAIN, "id", Some("outer"))
        .unwrap();
    let liver = CompDocument::parse(LIVER).unwrap();
    let mut doc = CompDocument::new(2).unwrap();
    doc.add_model_definition(&liver, MAIN, "liver__model", None)
        .unwrap();
    doc.add_model_definition(&outer, MAIN, "outer__model", None)
        .unwrap();
    let mut inner = submodel("inner", "liver__model");
    inner.meta_id = Some("meta_inner".into());
    doc.add_submodel(definition("outer__model"), &inner)
        .unwrap();
    doc.add_port(
        definition("outer__model"),
        &Port {
            id: "inner_port".into(),
            reference: SBaseRef::id("inner"),
            ..Port::default()
        },
    )
    .unwrap();
    // a port may reach into the submodel as well
    let deep_port = Port {
        id: "k_port".into(),
        reference: SBaseRef::id("inner").nested(SBaseRef::id("k")),
        ..Port::default()
    };
    doc.add_port(definition("outer__model"), &deep_port)
        .unwrap();
    assert_eq!(doc.ports(definition("outer__model")).unwrap()[1], deep_port);
    doc.add_submodel(MAIN, &submodel("O", "outer__model"))
        .unwrap();
    doc.add_element(MAIN, "parameter", "k", &[("value", "1")])
        .unwrap();

    doc.add_element(MAIN, "compartment", "Vext", &[("constant", "true")])
        .unwrap();
    doc.copy_unit_definitions(Some(&liver), MAIN, MAIN, Some("top__"))
        .unwrap();

    // each element replaces one of its class
    let k = Target::Id("k");
    for (target, reference) in [
        (k, SBaseRef::id("inner").nested(SBaseRef::id("k"))),
        (
            Target::Id("Vext"),
            SBaseRef::port("inner_port").nested(SBaseRef::port("Vext_port")),
        ),
        (
            Target::UnitDefinition("min"),
            SBaseRef::meta_id("meta_inner").nested(SBaseRef::unit("min")),
        ),
    ] {
        let replaced = ReplacedElement {
            submodel_ref: "O".into(),
            reference,
            ..ReplacedElement::default()
        };
        doc.add_replaced_element(MAIN, target, &replaced).unwrap();
        assert_eq!(
            doc.replaced_elements(MAIN, target).unwrap().last(),
            Some(&replaced)
        );
    }
    // a parameter replaces no compartment, however deep it is
    let replaced = ReplacedElement {
        submodel_ref: "O".into(),
        reference: SBaseRef::port("inner_port").nested(SBaseRef::port("Vext_port")),
        ..ReplacedElement::default()
    };
    assert!(
        request(doc.add_replaced_element(MAIN, k, &replaced))
            .contains("the parameter 'k' cannot replace the compartment 'Vext'")
    );
    assert!(doc.to_xml().contains(
        "          <comp:replacedElement comp:submodelRef=\"O\" comp:idRef=\"inner\">\n            \
         <comp:sBaseRef comp:idRef=\"k\"/>\n          </comp:replacedElement>\n"
    ));
    assert!(doc.check().is_empty());
    for (reference, problem) in [
        (
            SBaseRef::id("inner").nested(SBaseRef::id("missing")),
            "the model 'liver__model' has no element with the id 'missing'",
        ),
        (
            SBaseRef::id("missing").nested(SBaseRef::id("k")),
            "the model 'outer__model' has no element with the id 'missing'",
        ),
        (
            SBaseRef::id("inner").nested(SBaseRef::id("k").nested(SBaseRef::id("k"))),
            "is no submodel",
        ),
    ] {
        let replaced = ReplacedElement {
            submodel_ref: "O".into(),
            reference,
            ..ReplacedElement::default()
        };
        assert!(request(doc.add_replaced_element(MAIN, k, &replaced)).contains(problem));
    }
}

#[test]
fn elements_of_core_are_listed_copied_edited_and_removed() {
    let mut doc = two_members();
    let liver = definition("liver__model");
    let elements = doc.elements(liver).unwrap();
    assert_eq!(elements.len(), 10);
    assert_eq!(
        elements[2],
        ModelElement {
            kind: "compartment".into(),
            id: Some("Vext".into()),
            meta_id: Some("liver__meta_Vext".into()),
            ..ModelElement::default()
        }
    );
    assert_eq!(elements[4].name.as_deref(), Some("glucose"));
    assert_eq!(
        elements[8],
        ModelElement {
            kind: "assignmentRule".into(),
            variable: Some("scale".into()),
            ..ModelElement::default()
        }
    );
    assert_eq!(doc.element(liver, Target::Id("missing")).unwrap(), None);
    assert_eq!(
        doc.element(
            definition("blood__model"),
            Target::InitialAssignment("flow")
        )
        .unwrap()
        .unwrap()
        .kind,
        "initialAssignment"
    );
    assert_eq!(
        doc.element(liver, Target::UnitDefinition("min"))
            .unwrap()
            .unwrap()
            .meta_id
            .as_deref(),
        Some("liver__meta_min")
    );

    // the annotation of an element follows its metaid
    doc.set_model_attribute(liver, "metaid", Some("renamed"))
        .unwrap();
    assert!(
        doc.to_xml()
            .contains(r##"<rdf:Description rdf:about="#renamed">"##)
    );
    doc.set_model_attribute(liver, "metaid", Some("liver__meta_liver"))
        .unwrap();

    // the model attributes and the unit definitions of the top model
    doc.set_model_attribute(MAIN, "id", Some("body")).unwrap();
    doc.set_model_attribute(MAIN, "metaid", Some("meta_body"))
        .unwrap();
    for name in ["substanceUnits", "timeUnits", "extentUnits", "volumeUnits"] {
        let value = doc.model_attribute(liver, name).unwrap();
        doc.set_model_attribute(MAIN, name, value.as_deref())
            .unwrap();
    }
    assert_eq!(
        doc.model_attribute(MAIN, "volumeUnits").unwrap().as_deref(),
        Some("litre")
    );
    assert_eq!(doc.model_attribute(MAIN, "areaUnits").unwrap(), None);
    doc.set_model_attribute(MAIN, "volumeUnits", None).unwrap();
    assert_eq!(doc.model_attribute(MAIN, "volumeUnits").unwrap(), None);
    assert!(
        request(doc.set_model_attribute(MAIN, "id", Some("liver__model")))
            .contains("has a model with the id")
    );
    assert!(
        request(doc.set_model_attribute(MAIN, "metaid", Some("liver__meta_Vext")))
            .contains("metaid 'liver__meta_Vext'")
    );
    assert!(request(doc.set_model_attribute(liver, "id", None)).contains("needs an id"));
    assert!(request(doc.set_model_attribute(MAIN, "comp:id", Some("x"))).contains("no attribute"));

    assert!(
        request(doc.copy_unit_definitions(None, liver, MAIN, None))
            .contains("metaid 'liver__meta_min'")
    );
    assert_eq!(
        doc.copy_unit_definitions(None, liver, MAIN, Some("top__"))
            .unwrap(),
        ["min", "mmole"]
    );
    let blood = CompDocument::parse(BLOOD).unwrap();
    assert_eq!(
        doc.copy_unit_definitions(Some(&blood), MAIN, MAIN, None)
            .unwrap(),
        ["per_min"]
    );
    assert_eq!(
        doc.copy_unit_definitions(Some(&blood), MAIN, MAIN, None)
            .unwrap(),
        [""; 0]
    );

    // a copy under a new id and metaid, with the compartment of the species set
    doc.copy_element(
        None,
        liver,
        Target::Id("Vext"),
        MAIN,
        Some("V"),
        Some("join__V"),
    )
    .unwrap();
    doc.copy_element(
        None,
        liver,
        Target::Id("glc_ext"),
        MAIN,
        Some("glc"),
        Some("join__glc"),
    )
    .unwrap();
    assert_eq!(
        doc.attribute(MAIN, Target::Id("glc"), "compartment")
            .unwrap()
            .as_deref(),
        Some("Vext")
    );
    doc.set_attribute(MAIN, Target::Id("glc"), "compartment", Some("V"))
        .unwrap();
    doc.copy_element(Some(&blood), MAIN, Target::Id("flow"), MAIN, None, None)
        .unwrap();
    doc.copy_element(Some(&blood), MAIN, Target::Id("twice"), MAIN, None, None)
        .unwrap();
    doc.copy_element(
        Some(&blood),
        MAIN,
        Target::InitialAssignment("flow"),
        MAIN,
        None,
        None,
    )
    .unwrap();
    let text = doc.to_xml();
    assert!(text.contains(
        "      <compartment metaid=\"join__V\" id=\"V\" spatialDimensions=\"3\" size=\"1.5\" \
         units=\"litre\" constant=\"true\"/>\n"
    ));
    assert!(text.contains("      <species id=\"glc\" name=\"glucose\" compartment=\"V\""));
    // the lists are in the order of SBML, whatever the order they were added in
    let top = &text[..text.find("</model>").unwrap()];
    let order: Vec<usize> = [
        "<listOfFunctionDefinitions>",
        "<listOfUnitDefinitions>",
        "<listOfCompartments>",
        "<listOfSpecies>",
        "<listOfParameters>",
        "<listOfInitialAssignments>",
        "<comp:listOfSubmodels>",
    ]
    .iter()
    .map(|list| top.find(list).unwrap_or_else(|| panic!("{list}")))
    .collect();
    assert!(order.is_sorted());
    assert_eq!(CompDocument::parse(&text).unwrap().to_xml(), text);

    // errors
    assert!(
        request(doc.copy_element(None, liver, Target::Id("Vext"), MAIN, Some("V"), Some("m")))
            .contains("has an element with the id 'V'")
    );
    assert!(
        request(doc.copy_element(None, liver, Target::Id("Vext"), MAIN, Some("W"), None))
            .contains("give the copy a metaid of its own")
    );
    assert!(
        request(doc.copy_element(None, liver, Target::Id("missing"), MAIN, None, None))
            .contains("has no element with the id 'missing'")
    );
    assert!(matches!(
        doc.copy_element(
            None,
            definition("blood__model"),
            Target::MetaId("blood__m"),
            MAIN,
            None,
            None
        ),
        Err(Error::Request(_))
    ));
    assert!(
        request(doc.set_attribute(MAIN, Target::Id("glc"), "id", Some("V")))
            .contains("has an element with the id 'V'")
    );
    assert!(
        request(doc.set_attribute(MAIN, Target::Id("glc"), "metaid", Some("join__V")))
            .contains("metaid 'join__V'")
    );
    assert!(
        request(doc.set_attribute(MAIN, Target::Id("glc"), "metaid", Some("1 2")))
            .contains("no valid metaid")
    );
    assert!(request(doc.add_element(MAIN, "parameter", "V", &[])).contains("the id 'V'"));
    assert!(request(doc.add_element(MAIN, "species", "s", &[])).contains("'compartment'"));
    assert!(matches!(
        doc.add_element(MAIN, "event", "e", &[]),
        Err(Error::Unsupported(_))
    ));
    assert_eq!(doc.to_xml(), text);

    // an id can be changed, and an attribute removed
    doc.set_attribute(MAIN, Target::Id("glc"), "id", Some("glucose"))
        .unwrap();
    doc.set_attribute(MAIN, Target::Id("glucose"), "name", None)
        .unwrap();
    assert_eq!(
        doc.element(MAIN, Target::Id("glucose"))
            .unwrap()
            .unwrap()
            .name,
        None
    );
    doc.set_attribute(
        MAIN,
        Target::UnitDefinition("per_min"),
        "id",
        Some("per_minute"),
    )
    .unwrap();
    assert!(
        request(doc.set_attribute(
            MAIN,
            Target::UnitDefinition("per_minute"),
            "id",
            Some("min")
        ))
        .contains("unit definition with the id 'min'")
    );

    // removing the last element of a list removes the list
    doc.remove_element(MAIN, Target::Id("glucose")).unwrap();
    doc.remove_element(MAIN, Target::InitialAssignment("flow"))
        .unwrap();
    let text = doc.to_xml();
    assert!(!text[..text.find("</model>").unwrap()].contains("<listOfSpecies>"));
    assert!(!text[..text.find("</model>").unwrap()].contains("<listOfInitialAssignments>"));
    assert!(request(doc.remove_element(MAIN, Target::Id("glucose"))).contains("'glucose'"));
    assert_eq!(CompDocument::parse(&text).unwrap().to_xml(), text);
}

#[test]
fn elements_from_a_document_with_other_prefixes_and_packages_stay_in_their_namespaces() {
    let source = format!(
        r#"<s:sbml xmlns:s="{CORE}" xmlns:fbc="http://www.sbml.org/sbml/level3/version1/fbc/version2" xmlns:c="{COMP}" level="3" version="2" fbc:required="false" c:required="true"><s:model id="m" fbc:strict="false"><s:listOfCompartments><s:compartment id="c" constant="true"/></s:listOfCompartments><s:listOfSpecies><s:species id="x" compartment="c" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false" fbc:charge="0"/></s:listOfSpecies><c:listOfPorts><c:port c:id="x_port" c:idRef="x"/></c:listOfPorts></s:model></s:sbml>"#
    );
    let source = CompDocument::parse(&source).unwrap();
    let mut doc = CompDocument::new(2).unwrap();
    doc.add_model_definition(&source, MAIN, "m__model", None)
        .unwrap();
    doc.add_submodel(MAIN, &submodel("m", "m__model")).unwrap();
    doc.copy_element(Some(&source), MAIN, Target::Id("c"), MAIN, None, None)
        .unwrap();
    doc.copy_element(Some(&source), MAIN, Target::Id("x"), MAIN, None, None)
        .unwrap();
    doc.add_replaced_element(
        MAIN,
        Target::Id("x"),
        &ReplacedElement {
            submodel_ref: "m".into(),
            reference: SBaseRef::port("x_port"),
            ..ReplacedElement::default()
        },
    )
    .unwrap();
    // the package of the source is declared once, on the root
    assert_eq!(
        doc.packages()
            .iter()
            .map(|p| (p.prefix.as_str(), p.required))
            .collect::<Vec<_>>(),
        [("comp", true), ("fbc", false)]
    );
    let text = doc.to_xml();
    assert_eq!(text.matches("xmlns:fbc=").count(), 1);
    let reread = CompDocument::parse(&text).unwrap();
    assert_eq!(reread.to_xml(), text);
    assert_eq!(reread.ports(definition("m__model")).unwrap().len(), 1);
    assert_eq!(reread.elements(MAIN).unwrap().len(), 2);
    assert!(reread.check().is_empty());
    // the flattened model keeps the prefix the source gave its elements
    let flat = doc.flatten(&HashMap::new()).unwrap();
    assert_eq!(flat.matches(r#"species id="x""#).count(), 1);
    assert!(flat.contains(r#"<s:species id="x""#) && flat.contains(r#"fbc:charge="0""#));

    // a document of another version of SBML is refused
    let mut old = CompDocument::new(1).unwrap();
    assert!(matches!(
        old.add_model_definition(&source, MAIN, "m__model", None),
        Err(Error::Unsupported(_))
    ));
    old.add_element(MAIN, "reaction", "R", &[]).unwrap();
    old.add_element(MAIN, "functionDefinition", "f", &[])
        .unwrap();
    let text = old.to_xml();
    assert!(text.contains(r#"<reaction id="R" reversible="false" fast="false"/>"#));
    assert!(text.contains("<lambda>"));
    assert!(matches!(CompDocument::new(3), Err(Error::Unsupported(_))));
    assert!(matches!(
        CompDocument::parse(
            "<sbml xmlns='http://www.sbml.org/sbml/level2/version4' level='2' version='4'/>"
        ),
        Err(Error::Unsupported(_))
    ));
    assert!(matches!(
        CompDocument::parse("<sbml"),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn a_package_is_enabled_once() {
    let mut doc = CompDocument::parse(BLOOD).unwrap();
    assert!(!doc.has_comp());
    assert!(doc.packages().is_empty());
    let fbc = "http://www.sbml.org/sbml/level3/version1/fbc/version2";
    doc.enable_package("fbc", fbc, false).unwrap();
    doc.enable_package("other", fbc, true).unwrap();
    assert_eq!(doc.packages().len(), 1);
    assert!(doc.packages()[0].required);
    assert!(request(doc.enable_package("fbc", "urn:other", true)).contains("another namespace"));
    // the first element of the package enables it
    doc.add_port(
        MAIN,
        &Port {
            id: "flow_port".into(),
            reference: SBaseRef::id("flow"),
            ..Port::default()
        },
    )
    .unwrap();
    assert!(doc.has_comp());
    assert!(doc.to_xml().contains(r#"comp:required="true""#));
}

#[test]
fn check_reports_what_does_not_resolve() {
    let text = format!(
        r#"<sbml xmlns="{CORE}" xmlns:comp="{COMP}" level="3" version="2" comp:required="true">
  <model id="top">
    <listOfParameters>
      <parameter id="p" constant="true">
        <comp:listOfReplacedElements>
          <comp:replacedElement comp:submodelRef="A" comp:idRef="missing"/>
          <comp:replacedElement comp:submodelRef="B" comp:idRef="q"/>
          <comp:replacedElement comp:submodelRef="A" comp:deletion="missing"/>
        </comp:listOfReplacedElements>
        <comp:replacedBy comp:submodelRef="A" comp:portRef="missing"/>
      </parameter>
      <parameter id="p" constant="true"/>
    </listOfParameters>
    <comp:listOfSubmodels>
      <comp:submodel comp:id="A" comp:modelRef="def">
        <comp:listOfDeletions>
          <comp:deletion comp:unitRef="missing"/>
        </comp:listOfDeletions>
      </comp:submodel>
      <comp:submodel comp:id="C" comp:modelRef="missing"/>
    </comp:listOfSubmodels>
    <comp:listOfPorts>
      <comp:port comp:id="port" comp:idRef="missing"/>
      <comp:port comp:id="port" comp:idRef="p"/>
      <comp:port comp:id="other" comp:idRef="p"/>
    </comp:listOfPorts>
  </model>
  <comp:listOfModelDefinitions>
    <comp:modelDefinition id="def">
      <listOfParameters>
        <parameter id="q" constant="true"/>
      </listOfParameters>
    </comp:modelDefinition>
    <comp:modelDefinition id="top"/>
  </comp:listOfModelDefinitions>
</sbml>"#
    );
    let doc = CompDocument::parse(&text).unwrap();
    assert_eq!(
        doc.check(),
        [
            "the document has two models with the id 'top'",
            "the model of the document states the id 'p' twice",
            "the model of the document states the port 'port' twice",
            "the model of the document: a deletion of the submodel 'A': the model 'def' has no \
             unit definition 'missing'",
            "the model of the document: a replacement in the submodel 'A': the model 'def' has \
             no element with the id 'missing'",
            "the model of the document: a replacement in the submodel 'A': the model 'def' has \
             no port 'missing'",
            "the model of the document: a replacement names the submodel 'B', which does not \
             exist",
            "the model of the document: a replacement: the submodel 'A' has no deletion \
             'missing'",
            "the model of the document: the port 'other' names an element another port names",
            "the model of the document: the submodel 'C': the document has no model 'missing'",
        ]
    );
}

/// The composition of the two members as equal submodels of a top model: the shared
/// compartment, species and parameter are copies in the top model which replace the elements
/// of both members, the rule of the parameter is kept in the liver and deleted in the blood,
/// and the reaction of the blood replaces its placeholder.
fn composition() -> CompDocument {
    let sources = [
        ("liver", CompDocument::parse(LIVER).unwrap()),
        ("blood", CompDocument::parse(BLOOD).unwrap()),
    ];
    let mut doc = CompDocument::new(2).unwrap();
    doc.set_model_attribute(MAIN, "id", Some("body")).unwrap();
    doc.set_model_attribute(MAIN, "metaid", Some("meta_body"))
        .unwrap();
    doc.set_model_attribute(MAIN, "name", Some("Body")).unwrap();
    for name in ["timeUnits", "substanceUnits", "extentUnits", "volumeUnits"] {
        let value = sources[0].1.model_attribute(MAIN, name).unwrap();
        doc.set_model_attribute(MAIN, name, value.as_deref())
            .unwrap();
    }
    for (id, source) in &sources {
        doc.copy_unit_definitions(Some(source), MAIN, MAIN, None)
            .unwrap();
        let model = format!("{id}__model");
        doc.add_model_definition(source, MAIN, &model, Some(&format!("{id}__")))
            .unwrap();
        doc.add_submodel(MAIN, &submodel(id, &model)).unwrap();
    }
    // a member is named by its port where it has one, by its id otherwise
    let reference = |doc: &CompDocument, member: &str, id: &str| {
        let ports = doc.ports(definition(&format!("{member}__model"))).unwrap();
        match ports
            .iter()
            .find(|p| p.reference.id_ref.as_deref() == Some(id))
        {
            Some(port) => SBaseRef::port(&port.id),
            None => SBaseRef::id(id),
        }
    };
    let liver = definition("liver__model");
    for (id, kept) in [("Vext", "Vext"), ("glc_ext", "glc_ext"), ("scale", "scale")] {
        let meta_id = format!("join__{id}");
        doc.copy_element(
            None,
            liver,
            Target::Id(kept),
            MAIN,
            Some(id),
            Some(&meta_id),
        )
        .unwrap();
        for member in ["liver", "blood"] {
            let replaced = ReplacedElement {
                submodel_ref: member.into(),
                reference: reference(&doc, member, id),
                ..ReplacedElement::default()
            };
            doc.add_replaced_element(MAIN, Target::Id(id), &replaced)
                .unwrap();
        }
    }
    doc.set_attribute(MAIN, Target::Id("glc_ext"), "compartment", Some("Vext"))
        .unwrap();
    // the rules and initial assignments of the parameter in the member which is not kept
    let blood = definition("blood__model");
    let doomed: Vec<ModelElement> = doc
        .elements(blood)
        .unwrap()
        .into_iter()
        .filter(|e| e.variable.as_deref() == Some("scale"))
        .collect();
    assert_eq!(doomed.len(), 1);
    assert_eq!(doomed[0].kind, "assignmentRule");
    doc.set_attribute(
        blood,
        Target::Rule("scale"),
        "metaid",
        Some("blood__deleted_1"),
    )
    .unwrap();
    doc.add_deletion(
        MAIN,
        "blood",
        &Deletion {
            reference: SBaseRef::meta_id("blood__deleted_1"),
            ..Deletion::default()
        },
    )
    .unwrap();
    // a reaction and a function definition are placeholders the member replaces
    for (kind, id) in [("reaction", "CLEAR"), ("functionDefinition", "twice")] {
        doc.add_element(MAIN, kind, id, &[("metaid", &format!("join__{id}"))])
            .unwrap();
        doc.set_replaced_by(
            MAIN,
            Target::Id(id),
            Some(&ReplacedBy {
                submodel_ref: "blood".into(),
                reference: SBaseRef::id(id),
            }),
        )
        .unwrap();
    }
    doc
}

/// The composition as it is written by hand, which the document of the API must flatten as.
const COMPOSED: &str = r#"
    <listOfFunctionDefinitions>
      <functionDefinition id="twice" metaid="join__twice">
        <comp:replacedBy comp:submodelRef="blood" comp:idRef="twice"/>
      </functionDefinition>
    </listOfFunctionDefinitions>
    UNITS
    <listOfCompartments>
      <compartment metaid="join__Vext" id="Vext" spatialDimensions="3" size="1.5" units="litre" constant="true">
        <comp:listOfReplacedElements>
          <comp:replacedElement comp:submodelRef="liver" comp:portRef="Vext_port"/>
          <comp:replacedElement comp:submodelRef="blood" comp:idRef="Vext"/>
        </comp:listOfReplacedElements>
      </compartment>
    </listOfCompartments>
    <listOfSpecies>
      <species id="glc_ext" name="glucose" compartment="Vext" initialConcentration="5" substanceUnits="mmole" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false" metaid="join__glc_ext">
        <comp:listOfReplacedElements>
          <comp:replacedElement comp:submodelRef="liver" comp:portRef="glc_ext_port"/>
          <comp:replacedElement comp:submodelRef="blood" comp:idRef="glc_ext"/>
        </comp:listOfReplacedElements>
      </species>
    </listOfSpecies>
    <listOfParameters>
      <parameter id="scale" constant="false" metaid="join__scale">
        <comp:listOfReplacedElements>
          <comp:replacedElement comp:submodelRef="liver" comp:idRef="scale"/>
          <comp:replacedElement comp:submodelRef="blood" comp:idRef="scale"/>
        </comp:listOfReplacedElements>
      </parameter>
    </listOfParameters>
    <listOfReactions>
      <reaction id="CLEAR" metaid="join__CLEAR" reversible="false">
        <comp:replacedBy comp:submodelRef="blood" comp:idRef="CLEAR"/>
      </reaction>
    </listOfReactions>
    <comp:listOfSubmodels>
      <comp:submodel comp:id="liver" comp:modelRef="liver__model"/>
      <comp:submodel comp:id="blood" comp:modelRef="blood__model">
        <comp:listOfDeletions>
          <comp:deletion comp:metaIdRef="blood__deleted_1"/>
        </comp:listOfDeletions>
      </comp:submodel>
    </comp:listOfSubmodels>
  </model>
"#;

#[test]
fn a_composition_is_built_and_flattened() {
    let doc = composition();
    assert!(doc.check().is_empty(), "{:?}", doc.check());
    let text = doc.to_xml();
    assert_eq!(CompDocument::parse(&text).unwrap().to_xml(), text);

    // the same document written by hand: the top model above, the model definitions as the
    // text of the members with the prefixed meta ids
    let body = |text: &str, id: &str| {
        let start = text.find("<model").unwrap();
        let end = text.find("</model>").unwrap();
        text[start..end]
            .replacen("<model", "<comp:modelDefinition", 1)
            .replacen(&format!("id=\"{id}\""), &format!("id=\"{id}__model\""), 1)
            .replace("\"meta_", &format!("\"{id}__meta_"))
            .replace("\"#meta_", &format!("\"#{id}__meta_"))
            .replace(
                "<assignmentRule variable=\"scale\">\n        <math xmlns=\"http://www.w3.org/1998/Math/MathML\">\n          <cn> 3",
                "<assignmentRule variable=\"scale\" metaid=\"blood__deleted_1\">\n        <math xmlns=\"http://www.w3.org/1998/Math/MathML\">\n          <cn> 3",
            )
            + "</comp:modelDefinition>"
    };
    let units = |text: &str, skip: &str| {
        let start = text.find("<unitDefinition").unwrap();
        let end = text.find("</listOfUnitDefinitions>").unwrap();
        let all = &text[start..end];
        match all.find(skip) {
            Some(_) => all[all.find("<unitDefinition id=\"per_min\"").unwrap()..].to_owned(),
            None => all.to_owned(),
        }
    };
    let by_hand = format!(
        "<sbml xmlns=\"{CORE}\" xmlns:comp=\"{COMP}\" level=\"3\" version=\"2\" \
         comp:required=\"true\">\n  <model id=\"body\" metaid=\"meta_body\" name=\"Body\" \
         timeUnits=\"min\" substanceUnits=\"mmole\" extentUnits=\"mmole\" volumeUnits=\"litre\">{}\
         <comp:listOfModelDefinitions>{}{}</comp:listOfModelDefinitions></sbml>",
        COMPOSED.replace(
            "UNITS",
            &format!(
                "<listOfUnitDefinitions>{}{}</listOfUnitDefinitions>",
                units(LIVER, "\u{0}"),
                units(BLOOD, "<unitDefinition id=\"min\"")
            )
        ),
        body(LIVER, "liver"),
        body(BLOOD, "blood"),
    );
    let sources = HashMap::new();
    let flat = doc.flatten(&sources).unwrap();
    // the layout of the two documents differs, their flat models do not
    let content = |text: &str| -> String {
        text.split('<')
            .map(|part| match part.split_once('>') {
                Some((tag, text)) if text.trim().is_empty() => format!("<{tag}>"),
                Some(_) => format!("<{part}"),
                None => part.to_owned(),
            })
            .collect()
    };
    assert_eq!(
        content(&flat),
        content(&sbmlsim_utils::flatten(&by_hand, &sources).unwrap())
    );

    // the flat model: one compartment, species and parameter for both members, the rule of
    // the liver, the reactions of both and no trace of the package
    let model = sbmlsim_utils::inspect::inspect(&flat).unwrap();
    let ids = |list: &str| -> Vec<String> {
        model[list]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    assert_eq!(ids("compartments"), ["Vext", "liver__Vli"]);
    assert_eq!(ids("species"), ["glc_ext", "liver__glc"]);
    assert_eq!(ids("parameters"), ["scale", "liver__k", "blood__flow"]);
    assert_eq!(ids("reactions"), ["liver__IMPORT", "CLEAR"]);
    assert_eq!(flat.matches("<assignmentRule").count(), 1);
    assert!(flat.contains("<assignmentRule variable=\"scale\""));
    assert!(flat.contains("<ci>liver__k</ci>") || flat.contains("<ci> liver__k </ci>"));
    assert!(!flat.contains("comp:"));
    // the members state no units, which is all the validation finds
    for document in [&flat, &text] {
        let report = validate::validate(document).unwrap();
        let findings: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.severity == "error" && !f.message.contains("units"))
            .collect();
        assert!(findings.is_empty(), "{findings:?}");
    }
}
