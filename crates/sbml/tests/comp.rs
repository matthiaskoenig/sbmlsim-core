//! The flattening of composed models (the package `comp`): the ids of the submodels, the
//! deletions, the replacements, the conversions and the external model definitions. The cases of
//! the package of the SBML Test Suite are simulated from their composed models by
//! `sbmlsim-core testsuite --comp`.

use sbmlsim_sbml::math::{Node, Op};
use sbmlsim_sbml::{Document, ReadError, Rule, flatten_comp, read, read_with};

/// A document of `comp` around a model and model definitions.
fn composed(model: &str, definitions: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" xmlns:comp="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="2" comp:required="true">
{model}
<comp:listOfModelDefinitions>{definitions}</comp:listOfModelDefinitions>
</sbml>"#
    )
}

fn parameters(doc: &Document) -> Vec<(&str, Option<f64>)> {
    doc.model
        .parameters
        .iter()
        .map(|p| (p.id.as_str(), p.value))
        .collect()
}

fn symbol(id: &str) -> Node {
    Node::Symbol(id.into())
}

fn apply(op: Op, args: Vec<Node>) -> Node {
    Node::Apply { op, args }
}

/// The math of the assignment rule of a variable.
fn rule(doc: &Document, variable: &str) -> Node {
    doc.model
        .rules
        .iter()
        .find_map(|r| match r {
            Rule::Assignment {
                variable: v, math, ..
            } if v == variable => math.clone(),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no assignment rule of {variable}"))
}

const DECAY: &str = r#"<comp:modelDefinition id="decay">
  <listOfParameters>
    <parameter id="k" value="2" constant="true"/>
    <parameter id="x" value="1" constant="false"/>
    <parameter id="y" constant="false"/>
  </listOfParameters>
  <listOfRules>
    <rateRule variable="x"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k</ci><ci>x</ci></apply></math></rateRule>
    <assignmentRule variable="y"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><plus/><ci>x</ci><csymbol definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol></apply></math></assignmentRule>
  </listOfRules>
</comp:modelDefinition>"#;

#[test]
fn a_composed_model_without_submodels_is_its_model() {
    // `Armistead_CellDeathDis2024` of the PEtab benchmark collection requires `comp` and has
    // no submodel; so does a composed model of pkdb_models with `distrib` beside it
    for required in [
        r#"comp:required="true""#,
        r#"comp:required="true" distrib:required="true""#,
        r#"distrib:required="true" comp:required="true""#,
    ] {
        let xml = format!(
            r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" xmlns:comp="http://www.sbml.org/sbml/level3/version1/comp/version1" xmlns:distrib="http://www.sbml.org/sbml/level3/version1/distrib/version1" level="3" version="2" {required}><model id="m"><listOfParameters><parameter id="p" value="1" constant="true"/></listOfParameters></model></sbml>"#
        );
        let doc = read(&xml).unwrap();
        assert_eq!(doc.model.id.as_deref(), Some("m"), "{required}");
        assert_eq!(parameters(&doc), [("p", Some(1.0))]);
    }
}

#[test]
fn the_elements_of_a_submodel_get_its_id_as_prefix() {
    let xml = composed(
        r#"<model id="main">
  <listOfParameters><parameter id="k" value="5" constant="true"/></listOfParameters>
  <comp:listOfSubmodels>
    <comp:submodel comp:id="A" comp:modelRef="decay"/>
    <comp:submodel comp:id="B" comp:modelRef="outer"/>
  </comp:listOfSubmodels>
</model>"#,
        &format!(
            r#"{DECAY}<comp:modelDefinition id="outer">
  <comp:listOfSubmodels><comp:submodel comp:id="inner" comp:modelRef="decay"/></comp:listOfSubmodels>
</comp:modelDefinition>"#
        ),
    );
    let doc = read(&xml).unwrap();
    let ids: Vec<&str> = parameters(&doc).iter().map(|(id, _)| *id).collect();
    assert_eq!(
        ids,
        [
            "k",
            "A__k",
            "A__x",
            "A__y",
            "B__inner__k",
            "B__inner__x",
            "B__inner__y"
        ]
    );
    // the math reads the elements of its own submodel
    assert_eq!(
        doc.model.rules[0],
        Rule::Rate {
            id: None,
            variable: "A__x".into(),
            math: Some(apply(Op::Times, vec![symbol("A__k"), symbol("A__x")])),
        }
    );
    assert_eq!(
        rule(&doc, "B__inner__y"),
        apply(Op::Plus, vec![symbol("B__inner__x"), Node::CsymbolTime])
    );
}

#[test]
fn a_replaced_element_is_its_replacement_divided_by_the_conversion_factor() {
    // `x` of the submodel is `X / f`: the math which reads it reads `X / f`, and the rate
    // rule which assigns it assigns `f` times its math to `X`
    let xml = composed(
        r#"<model id="main">
  <listOfParameters>
    <parameter id="X" value="3" constant="false">
      <comp:listOfReplacedElements>
        <comp:replacedElement comp:submodelRef="A" comp:idRef="x" comp:conversionFactor="f"/>
      </comp:listOfReplacedElements>
    </parameter>
    <parameter id="f" value="10" constant="true"/>
  </listOfParameters>
  <comp:listOfSubmodels><comp:submodel comp:id="A" comp:modelRef="decay"/></comp:listOfSubmodels>
</model>"#,
        DECAY,
    );
    let doc = read(&xml).unwrap();
    let x_over_f = apply(Op::Divide, vec![symbol("X"), symbol("f")]);
    assert_eq!(
        parameters(&doc),
        [
            ("X", Some(3.0)),
            ("f", Some(10.0)),
            ("A__k", Some(2.0)),
            ("A__y", None)
        ]
    );
    assert_eq!(
        doc.model.rules[0],
        Rule::Rate {
            id: None,
            variable: "X".into(),
            math: Some(apply(
                Op::Times,
                vec![
                    apply(Op::Times, vec![symbol("A__k"), x_over_f.clone()]),
                    symbol("f")
                ]
            )),
        }
    );
    assert_eq!(
        rule(&doc, "A__y"),
        apply(Op::Plus, vec![x_over_f, Node::CsymbolTime])
    );
}

#[test]
fn a_replacement_takes_the_id_of_the_element_it_replaces() {
    // `K` of the model is replaced by `k` of the submodel, which becomes `K`; a reference by a
    // port and a deletion by a meta id
    let xml = composed(
        r#"<model id="main">
  <listOfParameters>
    <parameter id="K" value="7" constant="true">
      <comp:replacedBy comp:submodelRef="A" comp:portRef="k_port"/>
    </parameter>
  </listOfParameters>
  <comp:listOfSubmodels>
    <comp:submodel comp:id="A" comp:modelRef="ported">
      <comp:listOfDeletions><comp:deletion comp:metaIdRef="the_y"/></comp:listOfDeletions>
    </comp:submodel>
  </comp:listOfSubmodels>
</model>"#,
        r#"<comp:modelDefinition id="ported">
  <listOfParameters>
    <parameter id="k" value="2" constant="true"/>
    <parameter id="x" value="1" constant="false"/>
    <parameter metaid="the_y" id="y" value="0" constant="true"/>
  </listOfParameters>
  <listOfRules>
    <rateRule variable="x"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k</ci><ci>x</ci></apply></math></rateRule>
  </listOfRules>
  <comp:listOfPorts><comp:port comp:id="k_port" comp:idRef="k"/></comp:listOfPorts>
</comp:modelDefinition>"#,
    );
    let doc = read(&xml).unwrap();
    assert_eq!(parameters(&doc), [("K", Some(2.0)), ("A__x", Some(1.0))]);
    assert_eq!(
        doc.model.rules[0].math(),
        Some(&apply(Op::Times, vec![symbol("K"), symbol("A__x")]))
    );
}

#[test]
fn a_deleted_local_parameter_uncovers_the_parameter_of_the_model() {
    // case 01159 of the SBML Test Suite: the kinetic law reads the global `p1` once its local
    // `p1` is deleted
    let xml = composed(
        r#"<model id="main">
  <comp:listOfSubmodels>
    <comp:submodel comp:id="A" comp:modelRef="local">
      <comp:listOfDeletions><comp:deletion comp:metaIdRef="local_p1"/></comp:listOfDeletions>
    </comp:submodel>
  </comp:listOfSubmodels>
</model>"#,
        r#"<comp:modelDefinition id="local">
  <listOfCompartments><compartment id="C" size="1" constant="true"/></listOfCompartments>
  <listOfSpecies><species id="s" compartment="C" initialAmount="1" hasOnlySubstanceUnits="true" boundaryCondition="false" constant="false"/></listOfSpecies>
  <listOfParameters><parameter id="p1" value="10" constant="true"/></listOfParameters>
  <listOfReactions>
    <reaction id="J" reversible="false">
      <listOfProducts><speciesReference species="s" stoichiometry="1" constant="true"/></listOfProducts>
      <kineticLaw>
        <math xmlns="http://www.w3.org/1998/Math/MathML"><ci> p1 </ci></math>
        <listOfLocalParameters><localParameter metaid="local_p1" id="p1" value="100"/></listOfLocalParameters>
      </kineticLaw>
    </reaction>
  </listOfReactions>
</comp:modelDefinition>"#,
    );
    let doc = read(&xml).unwrap();
    let law = doc.model.reactions[0].kinetic_law.as_ref().unwrap();
    assert!(law.local_parameters.is_empty());
    assert_eq!(law.math, Some(symbol("A__p1")));
    assert_eq!(doc.model.reactions[0].products[0].species, "A__s");
}

#[test]
fn the_time_of_a_submodel_is_converted() {
    // the submodel runs in minutes, the model in seconds: `time` is `time / 60`, a rate rule
    // is divided by 60
    let xml = composed(
        r#"<model id="main">
  <listOfParameters><parameter id="minute" value="60" constant="true"/></listOfParameters>
  <comp:listOfSubmodels>
    <comp:submodel comp:id="A" comp:modelRef="decay" comp:timeConversionFactor="minute"/>
  </comp:listOfSubmodels>
</model>"#,
        DECAY,
    );
    let doc = read(&xml).unwrap();
    assert_eq!(
        doc.model.rules[0].math(),
        Some(&apply(
            Op::Divide,
            vec![
                apply(Op::Times, vec![symbol("A__k"), symbol("A__x")]),
                symbol("minute")
            ]
        ))
    );
    assert_eq!(
        rule(&doc, "A__y"),
        apply(
            Op::Plus,
            vec![
                symbol("A__x"),
                apply(Op::Divide, vec![Node::CsymbolTime, symbol("minute")])
            ]
        )
    );
}

#[test]
fn an_external_model_definition_is_read_with_its_document() {
    let main = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" xmlns:comp="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="2" comp:required="true">
  <model id="main">
    <comp:listOfSubmodels><comp:submodel comp:id="A" comp:modelRef="ext"/></comp:listOfSubmodels>
  </model>
  <comp:listOfExternalModelDefinitions>
    <comp:externalModelDefinition comp:id="ext" comp:source="models/decay.xml" comp:modelRef="decay"/>
  </comp:listOfExternalModelDefinitions>
</sbml>"#;
    // the external document is of SBML L3V1 and names a document of its own directory
    let decay = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:comp="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="1" comp:required="true">
  <model id="decay">
    <listOfParameters><parameter id="k" value="2" constant="true"/></listOfParameters>
    <comp:listOfSubmodels><comp:submodel comp:id="B" comp:modelRef="more"/></comp:listOfSubmodels>
  </model>
  <comp:listOfExternalModelDefinitions>
    <comp:externalModelDefinition comp:id="more" comp:source="more.xml"/>
  </comp:listOfExternalModelDefinitions>
</sbml>"#;
    let more = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="more"><listOfParameters><parameter id="q" value="3" constant="true"/></listOfParameters></model>
</sbml>"#;
    let sources = |source: &str| match source {
        "models/decay.xml" => Ok(decay.to_string()),
        "models/more.xml" => Ok(more.to_string()),
        other => Err(format!("no document {other}")),
    };
    let doc = read_with(main, &sources).unwrap();
    assert_eq!(
        parameters(&doc),
        [("A__k", Some(2.0)), ("A__B__q", Some(3.0))]
    );
    // the flattened document is SBML core of the version of the document which is read
    let flat = flatten_comp(main, &sources).unwrap();
    assert!(!flat.contains("comp"), "{flat}");
    assert!(flat.contains("level3/version2/core"), "{flat}");
    assert_eq!(read(&flat).unwrap(), doc);
    // a read of the text alone has no external document
    let ReadError::Xml(message) = read(main).unwrap_err() else {
        panic!()
    };
    assert!(message.contains("read_with"), "{message}");
}

#[test]
fn a_document_without_comp_is_not_flattened() {
    let xml = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m"/></sbml>"#;
    assert_eq!(
        flatten_comp(xml, &|_: &str| Err("none".to_string())).unwrap(),
        xml
    );
}

#[test]
fn a_model_which_contains_itself_is_refused() {
    let xml = composed(
        r#"<model id="main">
  <comp:listOfSubmodels><comp:submodel comp:id="A" comp:modelRef="loop"/></comp:listOfSubmodels>
</model>"#,
        r#"<comp:modelDefinition id="loop">
  <comp:listOfSubmodels><comp:submodel comp:id="again" comp:modelRef="loop"/></comp:listOfSubmodels>
</comp:modelDefinition>"#,
    );
    let ReadError::Xml(message) = read(&xml).unwrap_err() else {
        panic!()
    };
    assert!(message.contains("contains itself"), "{message}");
}

#[test]
fn the_ids_of_submodels_and_ports_of_level_3_version_2_are_the_ones_of_core() {
    // in a document of SBML Level 3 Version 2 the `id` of every element is an attribute of
    // `SBase` of core, which libSBML writes without the prefix of `comp`
    // (`<comp:submodel id="A" comp:modelRef="m"/>`); the composed models of pkdb_models are
    // written so, e.g. the machine perfusion model with its 20 zones
    let xml = composed(
        r#"<model id="main">
  <listOfParameters>
    <parameter id="k" value="5" constant="true">
      <comp:listOfReplacedElements>
        <comp:replacedElement comp:portRef="k_port" comp:submodelRef="A"/>
      </comp:listOfReplacedElements>
    </parameter>
  </listOfParameters>
  <comp:listOfSubmodels>
    <comp:submodel id="A" comp:modelRef="decay"/>
    <comp:submodel id="B" comp:modelRef="decay"/>
  </comp:listOfSubmodels>
</model>"#,
        &DECAY.replace(
            "</comp:modelDefinition>",
            r#"<comp:listOfPorts><comp:port id="k_port" comp:idRef="k"/></comp:listOfPorts>
</comp:modelDefinition>"#,
        ),
    );
    let doc = read(&xml).unwrap();
    let ids: Vec<&str> = parameters(&doc).iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, ["k", "A__x", "A__y", "B__k", "B__x", "B__y"]);
    // the replaced `k` of `A` is the `k` of the model
    assert_eq!(
        doc.model.rules[0],
        Rule::Rate {
            id: None,
            variable: "A__x".into(),
            math: Some(apply(Op::Times, vec![symbol("k"), symbol("A__x")])),
        }
    );
}

/// A member with an annotated parameter, a nested product and an element of another package.
const ANNOTATED: &str = r##"<comp:modelDefinition id="member">
  <listOfParameters>
    <parameter id="k" metaid="meta_k" value="2" constant="true">
      <annotation>
        <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:bqbiol="http://biomodels.net/biology-qualifiers/">
          <rdf:Description rdf:about="#meta_k">
            <bqbiol:is><rdf:Bag><rdf:li rdf:resource="https://identifiers.org/sbo/SBO:0000009"/></rdf:Bag></bqbiol:is>
          </rdf:Description>
        </rdf:RDF>
      </annotation>
    </parameter>
    <parameter id="x" metaid="meta_x" constant="false">
      <distrib:listOfUncertainties><distrib:uncertainty/></distrib:listOfUncertainties>
    </parameter>
  </listOfParameters>
  <listOfRules>
    <assignmentRule variable="x"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k</ci><ci>k</ci><apply><times/><ci>k</ci><cn sbml:units="dimensionless" xmlns:sbml="http://www.sbml.org/sbml/level3/version2/core">2</cn></apply></apply></math></assignmentRule>
  </listOfRules>
</comp:modelDefinition>"##;

fn annotated(model: &str) -> String {
    composed(model, ANNOTATED).replace(
        r#" level="3""#,
        r#" xmlns:distrib="http://www.sbml.org/sbml/level3/version1/distrib/version1" distrib:required="true" level="3""#,
    )
}

#[test]
fn the_flattened_document_keeps_the_prefixes_of_its_namespaces() {
    let flat = flatten_comp(
        &annotated(
            r#"<model id="top"><comp:listOfSubmodels><comp:submodel comp:id="A" comp:modelRef="member"/></comp:listOfSubmodels></model>"#,
        ),
        &|_| Err("no sources".into()),
    )
    .unwrap();
    // the package of the root and its elements, and the annotation, as the source wrote them
    assert!(flat.contains(
        r#"xmlns:distrib="http://www.sbml.org/sbml/level3/version1/distrib/version1" distrib:required="true""#
    ));
    assert!(flat.contains("<distrib:listOfUncertainties><distrib:uncertainty/>"));
    assert!(flat.contains(
        r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:bqbiol="http://biomodels.net/biology-qualifiers/">"#
    ));
    assert!(flat.contains(r#"<rdf:li rdf:resource="https://identifiers.org/sbo/SBO:0000009"/>"#));
    assert!(flat.contains(r#" sbml:units="dimensionless">2</cn>"#));
    // nothing of the package is left, and no prefix is made up
    assert!(!flat.contains("comp"));
    assert!(!flat.contains("xmlns:a0") && !flat.contains("xmlns:ns0"));
    read(&flat).unwrap();
}

#[test]
fn an_annotation_follows_the_meta_id_of_its_element() {
    let flat = flatten_comp(
        &annotated(
            r#"<model id="top"><comp:listOfSubmodels><comp:submodel comp:id="A" comp:modelRef="member"/></comp:listOfSubmodels></model>"#,
        ),
        &|_| Err("no sources".into()),
    )
    .unwrap();
    assert!(flat.contains(r#"metaid="A__meta_k""#));
    assert!(flat.contains(r##"rdf:about="#A__meta_k""##));
    assert!(!flat.contains(r##"rdf:about="#meta_k""##));

    // the replacement of an element of the model takes its meta id, and its annotation with it
    let flat = flatten_comp(
        &annotated(
            r#"<model id="top">
  <listOfParameters><parameter id="k" metaid="top_k" constant="true"><comp:replacedBy comp:submodelRef="A" comp:idRef="k"/></parameter></listOfParameters>
  <comp:listOfSubmodels><comp:submodel comp:id="A" comp:modelRef="member"/></comp:listOfSubmodels>
</model>"#,
        ),
        &|_| Err("no sources".into()),
    )
    .unwrap();
    assert!(flat.contains(r#"<parameter id="k" metaid="top_k""#));
    assert!(flat.contains(r##"rdf:about="#top_k""##));
}

#[test]
fn the_math_of_a_submodel_is_written_as_its_source_wrote_it() {
    let flat = flatten_comp(
        &annotated(
            r#"<model id="top"><comp:listOfSubmodels><comp:submodel comp:id="A" comp:modelRef="member"/></comp:listOfSubmodels></model>"#,
        ),
        &|_| Err("no sources".into()),
    )
    .unwrap();
    // the nested product stays nested
    assert!(
        flat.contains("<apply><times/><ci>A__k</ci><ci>A__k</ci><apply><times/><ci>A__k</ci><cn ")
    );
}

#[test]
fn a_replacement_of_another_class_is_refused() {
    let replaced = |element: &str| {
        composed(
            &format!(
                r#"<model id="top">
  <listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
  {element}
  <comp:listOfSubmodels><comp:submodel comp:id="A" comp:modelRef="decay"/></comp:listOfSubmodels>
</model>"#
            ),
            DECAY,
        )
    };
    let flatten = |text: String| flatten_comp(&text, &|_| Err("no sources".into()));
    let wrong = [
        // a parameter replaces a parameter, and nothing else
        r#"<listOfReactions><reaction id="r" reversible="false"><listOfReactants><speciesReference species="k" stoichiometry="1" constant="true"/></listOfReactants><comp:replacedBy comp:submodelRef="A" comp:idRef="k"/></reaction></listOfReactions>"#,
        r#"<listOfFunctionDefinitions><functionDefinition id="f"><comp:listOfReplacedElements><comp:replacedElement comp:submodelRef="A" comp:idRef="k"/></comp:listOfReplacedElements></functionDefinition></listOfFunctionDefinitions>"#,
    ];
    for element in wrong {
        let ReadError::Xml(message) = flatten(replaced(element)).unwrap_err() else {
            panic!("an error of the flattening")
        };
        assert!(message.contains("cannot replace"), "{message}");
    }
    // a parameter replaces a local parameter
    flatten(composed(
        r#"<model id="top">
  <listOfParameters><parameter id="p" value="1" constant="true"><comp:listOfReplacedElements><comp:replacedElement comp:submodelRef="A" comp:metaIdRef="local"/></comp:listOfReplacedElements></parameter></listOfParameters>
  <comp:listOfSubmodels><comp:submodel comp:id="A" comp:modelRef="law"/></comp:listOfSubmodels>
</model>"#,
        r#"<comp:modelDefinition id="law"><listOfReactions><reaction id="r" reversible="false"><kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>k</ci></math><listOfLocalParameters><localParameter id="k" metaid="local" value="2"/></listOfLocalParameters></kineticLaw></reaction></listOfReactions></comp:modelDefinition>"#,
    ))
    .unwrap();
    // a species, which has a value, replaces a parameter, and is replaced by none
    let species = |replacement: &str| {
        format!(
            r#"<listOfSpecies><species id="s" compartment="c" initialAmount="1" hasOnlySubstanceUnits="true" boundaryCondition="false" constant="false">{replacement}</species></listOfSpecies>"#
        )
    };
    flatten(replaced(&species(
        r#"<comp:listOfReplacedElements><comp:replacedElement comp:submodelRef="A" comp:idRef="k"/></comp:listOfReplacedElements>"#,
    )))
    .unwrap();
    assert!(
        flatten(replaced(&species(
            r#"<comp:replacedBy comp:submodelRef="A" comp:idRef="k"/>"#
        )))
        .is_err()
    );
}

/// A model definition whose species and compartments inherit from its attributes.
const INHERITING: &str = r#"<comp:modelDefinition id="inheriting" conversionFactor="cf" substanceUnits="amount" volumeUnits="litre" areaUnits="area" lengthUnits="metre">
  <listOfUnitDefinitions>
    <unitDefinition id="amount"><listOfUnits><unit kind="mole" exponent="1" scale="-3" multiplier="1"/></listOfUnits></unitDefinition>
    <unitDefinition id="area"><listOfUnits><unit kind="metre" exponent="2" scale="0" multiplier="1"/></listOfUnits></unitDefinition>
  </listOfUnitDefinitions>
  <listOfCompartments>
    <compartment id="c3" spatialDimensions="3" size="1" constant="true"/>
    <compartment id="c2" spatialDimensions="2" size="1" constant="true"/>
    <compartment id="c1" spatialDimensions="1" size="1" constant="true"/>
    <compartment id="c0" spatialDimensions="0" constant="true"/>
    <compartment id="own" spatialDimensions="3" size="1" units="item" constant="true"/>
  </listOfCompartments>
  <listOfSpecies>
    <species id="S1" compartment="c3" initialAmount="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
    <species id="S2" compartment="c3" initialAmount="1" substanceUnits="item" conversionFactor="own_cf" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
  </listOfSpecies>
  <listOfParameters>
    <parameter id="cf" value="4" constant="true"/>
    <parameter id="own_cf" value="3" constant="true"/>
  </listOfParameters>
</comp:modelDefinition>"#;

/// The model `plain` has no conversion factor and no units; `outer` has both and contains it.
const NESTED: &str = r#"<comp:modelDefinition id="plain">
  <listOfCompartments><compartment id="c" spatialDimensions="3" size="1" constant="true"/></listOfCompartments>
  <listOfSpecies><species id="S" compartment="c" initialAmount="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/></listOfSpecies>
</comp:modelDefinition>
<comp:modelDefinition id="outer" conversionFactor="cf" substanceUnits="mole" volumeUnits="litre">
  <listOfCompartments><compartment id="c" spatialDimensions="3" size="1" constant="true"/></listOfCompartments>
  <listOfSpecies><species id="S" compartment="c" initialAmount="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/></listOfSpecies>
  <listOfParameters><parameter id="cf" value="4" constant="true"/></listOfParameters>
  <comp:listOfSubmodels><comp:submodel comp:id="inner" comp:modelRef="plain"/></comp:listOfSubmodels>
</comp:modelDefinition>"#;

fn species<'a>(doc: &'a Document, id: &str) -> &'a sbmlsim_sbml::Species {
    doc.model
        .species
        .iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("no species {id}"))
}

fn compartment_units<'a>(doc: &'a Document, id: &str) -> Option<&'a str> {
    doc.model
        .compartments
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no compartment {id}"))
        .units
        .as_deref()
}

#[test]
fn the_elements_of_a_submodel_keep_what_they_inherit_from_its_model() {
    let xml = composed(
        r#"<model id="main"><comp:listOfSubmodels><comp:submodel comp:id="A" comp:modelRef="inheriting"/></comp:listOfSubmodels></model>"#,
        INHERITING,
    );
    let doc = read(&xml).unwrap();
    // the inherited references name the renamed elements of the submodel
    let s1 = species(&doc, "A__S1");
    assert_eq!(s1.conversion_factor.as_deref(), Some("A__cf"));
    assert_eq!(s1.substance_units.as_deref(), Some("A__amount"));
    // a value of the element itself is kept
    let s2 = species(&doc, "A__S2");
    assert_eq!(s2.conversion_factor.as_deref(), Some("A__own_cf"));
    assert_eq!(s2.substance_units.as_deref(), Some("item"));
    // the units of a compartment are the ones of the model for its dimensions
    assert_eq!(compartment_units(&doc, "A__c3"), Some("litre"));
    assert_eq!(compartment_units(&doc, "A__c2"), Some("A__area"));
    assert_eq!(compartment_units(&doc, "A__c1"), Some("metre"));
    assert_eq!(compartment_units(&doc, "A__c0"), None);
    assert_eq!(compartment_units(&doc, "A__own"), Some("item"));
}

#[test]
fn a_submodel_of_a_submodel_does_not_inherit_from_the_model_which_contains_it() {
    let xml = composed(
        r#"<model id="main"><comp:listOfSubmodels><comp:submodel comp:id="A" comp:modelRef="outer"/></comp:listOfSubmodels></model>"#,
        NESTED,
    );
    let doc = read(&xml).unwrap();
    let own = species(&doc, "A__S");
    assert_eq!(own.conversion_factor.as_deref(), Some("A__cf"));
    assert_eq!(own.substance_units.as_deref(), Some("mole"));
    assert_eq!(compartment_units(&doc, "A__c"), Some("litre"));
    // the model `plain` of the inner submodel has no conversion factor and no units
    let inner = species(&doc, "A__inner__S");
    assert_eq!(inner.conversion_factor, None);
    assert_eq!(inner.substance_units, None);
    assert_eq!(compartment_units(&doc, "A__inner__c"), None);
}

const PLAIN: &str = r#"<comp:modelDefinition id="plain">
  <listOfCompartments><compartment id="c" spatialDimensions="3" size="1" constant="true"/></listOfCompartments>
  <listOfSpecies><species id="S" compartment="c" initialAmount="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/></listOfSpecies>
</comp:modelDefinition>"#;

/// A model of the document with every attribute its elements inherit and one submodel.
fn document_with_defaults(model_ref: &str) -> String {
    format!(
        r#"<model id="main" conversionFactor="cf" substanceUnits="mole" volumeUnits="litre" areaUnits="area" lengthUnits="metre" timeUnits="second" extentUnits="mole">
  <listOfUnitDefinitions><unitDefinition id="area"><listOfUnits><unit kind="metre" exponent="2" scale="0" multiplier="1"/></listOfUnits></unitDefinition></listOfUnitDefinitions>
  <listOfCompartments>
    <compartment id="c" spatialDimensions="3" size="1" constant="true"/>
    <compartment id="membrane" spatialDimensions="2" size="1" constant="true"/>
  </listOfCompartments>
  <listOfSpecies><species id="T" compartment="c" initialAmount="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/></listOfSpecies>
  <listOfParameters><parameter id="cf" value="4" constant="true"/></listOfParameters>
  <comp:listOfSubmodels><comp:submodel comp:id="A" comp:modelRef="{model_ref}"/></comp:listOfSubmodels>
</model>"#
    )
}

#[test]
fn an_element_of_a_submodel_does_not_take_an_attribute_of_the_model_of_the_document() {
    let doc = read(&composed(&document_with_defaults("plain"), PLAIN)).unwrap();
    // the model `plain` has no conversion factor and no units, and its elements stay so
    let inner = species(&doc, "A__S");
    assert_eq!(inner.conversion_factor, None);
    assert_eq!(inner.substance_units, None);
    assert_eq!(compartment_units(&doc, "A__c"), None);
    // the elements of the model of the document carry the attributes it gave up
    let own = species(&doc, "T");
    assert_eq!(own.conversion_factor.as_deref(), Some("cf"));
    assert_eq!(own.substance_units.as_deref(), Some("mole"));
    assert_eq!(compartment_units(&doc, "c"), Some("litre"));
    assert_eq!(doc.model.conversion_factor, None);
    assert_eq!(doc.model.substance_units, None);
    assert_eq!(doc.model.volume_units, None);
    // no compartment of the submodel has two or one dimensions, and no element inherits the
    // units of time and of extent
    assert_eq!(doc.model.area_units.as_deref(), Some("area"));
    assert_eq!(doc.model.length_units.as_deref(), Some("metre"));
    assert_eq!(doc.model.time_units.as_deref(), Some("second"));
    assert_eq!(doc.model.extent_units.as_deref(), Some("mole"));
}

#[test]
fn the_model_of_the_document_keeps_the_attributes_no_element_of_a_submodel_takes() {
    let doc = read(&composed(&document_with_defaults("inheriting"), INHERITING)).unwrap();
    assert_eq!(doc.model.conversion_factor.as_deref(), Some("cf"));
    assert_eq!(doc.model.substance_units.as_deref(), Some("mole"));
    assert_eq!(doc.model.volume_units.as_deref(), Some("litre"));
    assert_eq!(doc.model.area_units.as_deref(), Some("area"));
    assert_eq!(doc.model.length_units.as_deref(), Some("metre"));
    // its own elements are left as they were
    let own = species(&doc, "T");
    assert_eq!(own.conversion_factor, None);
    assert_eq!(own.substance_units, None);
    assert_eq!(compartment_units(&doc, "c"), None);
    assert_eq!(
        species(&doc, "A__S1").conversion_factor.as_deref(),
        Some("A__cf")
    );
}

/// A model definition whose rules read each of its parameters.
const CHAIN: &str = r#"<comp:modelDefinition id="chain">
  <listOfParameters>
    <parameter id="a" value="1" constant="true"/>
    <parameter id="b" value="2" constant="true"/>
    <parameter id="c" value="3" constant="true"/>
    <parameter metaid="the_d" id="d" value="4" constant="true"/>
    <parameter id="sum" constant="false"/>
  </listOfParameters>
  <listOfRules>
    <assignmentRule variable="sum"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><plus/><ci>a</ci><ci>b</ci><ci>c</ci><ci>d</ci></apply></math></assignmentRule>
  </listOfRules>
  <comp:listOfPorts>
    <comp:port comp:id="a_port" comp:idRef="a"/>
    <comp:port comp:id="b_port" comp:idRef="b"/>
    <comp:port comp:id="c_port" comp:idRef="c"/>
    <comp:port comp:id="d_port" comp:idRef="d"/>
  </comp:listOfPorts>
</comp:modelDefinition>"#;

#[test]
fn the_replacements_of_a_model_are_renamed_together() {
    // every kind of replacement of one model at once: an element which replaces, one which is
    // replaced, one with a conversion factor between them, and a deletion which is replaced.
    // The references are renamed in one pass, which has to give what one pass per replacement
    // gives: `B__a` becomes `X`, which is `A__a` by then, and `B__c` becomes `C / f`
    let xml = composed(
        r#"<model id="main">
  <listOfParameters>
    <parameter id="X" value="10" constant="true">
      <comp:listOfReplacedElements>
        <comp:replacedElement comp:submodelRef="B" comp:portRef="a_port"/>
      </comp:listOfReplacedElements>
      <comp:replacedBy comp:submodelRef="A" comp:portRef="a_port"/>
    </parameter>
    <parameter id="C" value="30" constant="true">
      <comp:listOfReplacedElements>
        <comp:replacedElement comp:submodelRef="A" comp:portRef="c_port"/>
        <comp:replacedElement comp:submodelRef="B" comp:portRef="c_port" comp:conversionFactor="f"/>
      </comp:listOfReplacedElements>
    </parameter>
    <parameter id="D" value="40" constant="true">
      <comp:listOfReplacedElements>
        <comp:replacedElement comp:submodelRef="A" comp:deletion="no_d"/>
        <comp:replacedElement comp:submodelRef="B" comp:portRef="d_port"/>
      </comp:listOfReplacedElements>
    </parameter>
    <parameter id="f" value="2" constant="true"/>
  </listOfParameters>
  <comp:listOfSubmodels>
    <comp:submodel comp:id="A" comp:modelRef="chain">
      <comp:listOfDeletions><comp:deletion comp:id="no_d" comp:metaIdRef="the_d"/></comp:listOfDeletions>
    </comp:submodel>
    <comp:submodel comp:id="B" comp:modelRef="chain"/>
  </comp:listOfSubmodels>
</model>"#,
        CHAIN,
    );
    let doc = read(&xml).unwrap();
    assert_eq!(
        parameters(&doc),
        [
            ("C", Some(30.0)),
            ("D", Some(40.0)),
            ("f", Some(2.0)),
            ("X", Some(1.0)),
            ("A__b", Some(2.0)),
            ("A__sum", None),
            ("B__b", Some(2.0)),
            ("B__sum", None),
        ]
    );
    assert_eq!(
        rule(&doc, "A__sum"),
        apply(
            Op::Plus,
            vec![symbol("X"), symbol("A__b"), symbol("C"), symbol("D")]
        )
    );
    assert_eq!(
        rule(&doc, "B__sum"),
        apply(
            Op::Plus,
            vec![
                symbol("X"),
                symbol("B__b"),
                apply(Op::Divide, vec![symbol("C"), symbol("f")]),
                symbol("D")
            ]
        )
    );
}

#[test]
fn a_replacement_through_two_models_names_the_outer_element() {
    // `a` of the innermost model is replaced by `M` of the model around it, which the model of
    // the document replaces by `T`; `b` goes the other way, `T2` is replaced by the `b` which
    // replaced `N` of the middle model
    let middle = r#"<comp:modelDefinition id="middle">
  <listOfParameters>
    <parameter id="M" value="5" constant="true">
      <comp:listOfReplacedElements>
        <comp:replacedElement comp:submodelRef="I" comp:portRef="a_port"/>
      </comp:listOfReplacedElements>
    </parameter>
    <parameter id="N" value="6" constant="true">
      <comp:replacedBy comp:submodelRef="I" comp:portRef="b_port"/>
    </parameter>
  </listOfParameters>
  <comp:listOfSubmodels><comp:submodel comp:id="I" comp:modelRef="chain"/></comp:listOfSubmodels>
  <comp:listOfPorts>
    <comp:port comp:id="M_port" comp:idRef="M"/>
    <comp:port comp:id="N_port" comp:idRef="N"/>
  </comp:listOfPorts>
</comp:modelDefinition>"#;
    let xml = composed(
        r#"<model id="main">
  <listOfParameters>
    <parameter id="T" value="50" constant="true">
      <comp:listOfReplacedElements>
        <comp:replacedElement comp:submodelRef="S" comp:portRef="M_port"/>
      </comp:listOfReplacedElements>
    </parameter>
    <parameter id="T2" value="60" constant="true">
      <comp:replacedBy comp:submodelRef="S" comp:portRef="N_port"/>
    </parameter>
  </listOfParameters>
  <comp:listOfSubmodels><comp:submodel comp:id="S" comp:modelRef="middle"/></comp:listOfSubmodels>
</model>"#,
        &format!("{CHAIN}{middle}"),
    );
    let doc = read(&xml).unwrap();
    assert_eq!(
        parameters(&doc),
        [
            ("T", Some(50.0)),
            ("T2", Some(2.0)),
            ("S__I__c", Some(3.0)),
            ("S__I__d", Some(4.0)),
            ("S__I__sum", None),
        ]
    );
    assert_eq!(
        rule(&doc, "S__I__sum"),
        apply(
            Op::Plus,
            vec![
                symbol("T"),
                symbol("T2"),
                symbol("S__I__c"),
                symbol("S__I__d")
            ]
        )
    );
}

#[test]
fn a_composed_model_of_many_replacements_is_flattened_in_linear_time() {
    // every parameter of the model replaces one of each submodel: with one walk of the model
    // per replacement this took minutes, see `Pending` and `Parents` of the flattening
    let (submodels, per_submodel) = (30, 300);
    let mut definition = String::from(r#"<comp:modelDefinition id="wide"><listOfParameters>"#);
    for i in 0..per_submodel {
        definition += &format!(r#"<parameter id="p{i}" value="1" constant="true"/>"#);
    }
    definition += r#"<parameter id="sum" constant="false"/></listOfParameters><listOfRules><assignmentRule variable="sum"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><plus/>"#;
    for i in 0..per_submodel {
        definition += &format!("<ci>p{i}</ci>");
    }
    definition += "</apply></math></assignmentRule></listOfRules></comp:modelDefinition>";
    let mut model = String::from(r#"<model id="main"><listOfParameters>"#);
    for i in 0..per_submodel {
        model += &format!(
            r#"<parameter id="P{i}" value="2" constant="true"><comp:listOfReplacedElements>"#
        );
        for s in 0..submodels {
            model +=
                &format!(r#"<comp:replacedElement comp:submodelRef="S{s}" comp:idRef="p{i}"/>"#);
        }
        model += "</comp:listOfReplacedElements></parameter>";
    }
    model += "</listOfParameters><comp:listOfSubmodels>";
    for s in 0..submodels {
        model += &format!(r#"<comp:submodel comp:id="S{s}" comp:modelRef="wide"/>"#);
    }
    model += "</comp:listOfSubmodels></model>";
    let started = std::time::Instant::now();
    let doc = read(&composed(&model, &definition)).unwrap();
    let elapsed = started.elapsed();
    assert_eq!(doc.model.parameters.len(), per_submodel + submodels);
    let args = (0..per_submodel)
        .map(|i| symbol(&format!("P{i}")))
        .collect();
    assert_eq!(rule(&doc, "S29__sum"), apply(Op::Plus, args));
    assert!(
        elapsed < std::time::Duration::from_secs(10),
        "9000 replacements took {elapsed:?}"
    );
}
