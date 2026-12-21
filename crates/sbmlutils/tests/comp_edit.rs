//! Editing a model through its references: renaming, removing the prefixes of a flattening,
//! removing elements with their dependents, the version of a document and the parts of an
//! element (notes, annotation, history, math).

use sbmlsim_utils::annotation::{Creator, History};
use sbmlsim_utils::comp::{
    CompDocument, Deletion, ModelId, Port, ReplacedElement, SBaseRef, Submodel, Target,
};
use sbmlsim_utils::{Error, validate};
use std::collections::HashMap;

const MAIN: ModelId = ModelId::Main;

/// A liver with an excretion into the feces, as a model of a physiological model has it.
const LIVER: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:comp="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="1" comp:required="true">
  <model metaid="meta_liver" id="liver" timeUnits="min" extentUnits="mmole" conversionFactor="cf">
    <listOfFunctionDefinitions>
      <functionDefinition id="scaled">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <lambda>
            <bvar>
              <ci> k </ci>
            </bvar>
            <apply>
              <times/>
              <ci> k </ci>
              <cn xmlns:sbml="http://www.sbml.org/sbml/level3/version1/core" sbml:units="min"> 2 </cn>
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
    </listOfUnitDefinitions>
    <listOfCompartments>
      <compartment metaid="meta_Vli" id="Vli" spatialDimensions="3" size="1" units="litre" constant="true"/>
      <compartment metaid="meta_Vfeces" id="Vfeces" spatialDimensions="3" size="1" units="litre" constant="true"/>
    </listOfCompartments>
    <listOfSpecies>
      <species metaid="meta_A" id="A" compartment="Vli" initialConcentration="5" substanceUnits="mmole" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false" conversionFactor="cf"/>
      <species id="A_feces" compartment="Vfeces" initialConcentration="0" substanceUnits="mmole" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
    </listOfSpecies>
    <listOfParameters>
      <parameter id="k" value="0.1" units="min" constant="true"/>
      <parameter id="cf" value="1" constant="true"/>
      <parameter id="k_ex" value="0.5" constant="true"/>
      <parameter id="f_ex" constant="false"/>
      <parameter id="total" constant="false"/>
      <parameter id="kept" constant="false"/>
      <parameter id="start" value="1" constant="true"/>
      <parameter id="v_ex" constant="true"/>
    </listOfParameters>
    <listOfInitialAssignments>
      <initialAssignment symbol="v_ex">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <ci> start </ci>
        </math>
      </initialAssignment>
    </listOfInitialAssignments>
    <listOfRules>
      <assignmentRule variable="f_ex">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <apply>
            <times/>
            <ci> k_ex </ci>
            <cn> 2 </cn>
          </apply>
        </math>
      </assignmentRule>
      <assignmentRule variable="total">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <apply>
            <plus/>
            <ci> A </ci>
            <ci> A_feces </ci>
          </apply>
        </math>
      </assignmentRule>
      <assignmentRule metaid="meta_rule_kept" variable="kept">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <apply>
            <times/>
            <ci> k </ci>
            <apply>
              <times/>
              <ci> A </ci>
              <ci> k </ci>
            </apply>
          </apply>
        </math>
      </assignmentRule>
    </listOfRules>
    <listOfReactions>
      <reaction id="UPTAKE" reversible="false" fast="false" compartment="Vli">
        <listOfProducts>
          <speciesReference id="A_product" species="A" stoichiometry="1" constant="true"/>
        </listOfProducts>
        <kineticLaw>
          <math xmlns="http://www.w3.org/1998/Math/MathML">
            <apply>
              <times/>
              <apply>
                <ci> scaled </ci>
                <ci> k </ci>
              </apply>
              <ci> Vli </ci>
            </apply>
          </math>
          <listOfLocalParameters>
            <localParameter id="k" value="3"/>
          </listOfLocalParameters>
        </kineticLaw>
      </reaction>
      <reaction id="EXCRETION" reversible="false" fast="false">
        <listOfReactants>
          <speciesReference species="A" stoichiometry="1" constant="true"/>
        </listOfReactants>
        <listOfProducts>
          <speciesReference species="A_feces" stoichiometry="1" constant="true"/>
        </listOfProducts>
        <kineticLaw>
          <math xmlns="http://www.w3.org/1998/Math/MathML">
            <apply>
              <times/>
              <ci> f_ex </ci>
              <ci> A </ci>
              <ci> v_ex </ci>
            </apply>
          </math>
        </kineticLaw>
      </reaction>
    </listOfReactions>
    <listOfEvents>
      <event id="dose" useValuesFromTriggerTime="true">
        <trigger initialValue="true" persistent="true">
          <math xmlns="http://www.w3.org/1998/Math/MathML">
            <apply>
              <gt/>
              <ci> kept </ci>
              <cn> 1 </cn>
            </apply>
          </math>
        </trigger>
        <listOfEventAssignments>
          <eventAssignment variable="A">
            <math xmlns="http://www.w3.org/1998/Math/MathML">
              <ci> k </ci>
            </math>
          </eventAssignment>
        </listOfEventAssignments>
      </event>
    </listOfEvents>
    <comp:listOfPorts>
      <comp:port comp:idRef="A" comp:id="A_port"/>
      <comp:port comp:idRef="A_feces" comp:id="A_feces_port"/>
      <comp:port comp:metaIdRef="meta_Vfeces" comp:id="Vfeces_port"/>
      <comp:port comp:metaIdRef="meta_Vli" comp:id="Vli_port"/>
      <comp:port comp:unitRef="min" comp:id="min_port"/>
    </comp:listOfPorts>
  </model>
</sbml>
"##;

fn liver() -> CompDocument {
    CompDocument::parse(LIVER).unwrap()
}

fn request(result: sbmlsim_utils::Result<impl std::fmt::Debug>) -> String {
    match result {
        Err(Error::Request(message)) => message,
        other => panic!("expected a refused request, got {other:?}"),
    }
}

fn definition(id: &str) -> ModelId<'_> {
    ModelId::Definition(id)
}

fn vias(doc: &CompDocument, model: ModelId, target: Target) -> Vec<String> {
    doc.references(model, target)
        .unwrap()
        .into_iter()
        .map(|reference| {
            let element = reference.element;
            let name = element.id.or(element.variable).unwrap_or_default();
            format!("{} {name} {}", element.kind, reference.via)
        })
        .collect()
}

/// The errors of the validation of a document, without the checks of units.
fn errors(doc: &CompDocument) -> Vec<String> {
    validate::validate(&doc.to_xml())
        .unwrap()
        .findings
        .into_iter()
        .filter(|finding| finding.severity == "error" && !finding.message.contains("nits"))
        .map(|finding| format!("{}: {}", finding.code, finding.message))
        .collect()
}

#[test]
fn the_references_of_an_element_are_found() {
    let doc = liver();
    assert_eq!(
        vias(&doc, MAIN, Target::Id("A")),
        [
            "assignmentRule total math",
            "assignmentRule kept math",
            "reaction UPTAKE species",
            "reaction EXCRETION species",
            "reaction EXCRETION math",
            "event dose variable",
            "port A_port comp:idRef",
        ]
    );
    // the argument of the function and the local parameter of the kinetic law are no `k`
    assert_eq!(
        vias(&doc, MAIN, Target::Id("k")),
        [
            "assignmentRule kept math",
            "assignmentRule kept math",
            "event dose math"
        ]
    );
    assert_eq!(
        vias(&doc, MAIN, Target::Id("cf")),
        ["model liver conversionFactor", "species A conversionFactor"]
    );
    assert_eq!(
        vias(&doc, MAIN, Target::UnitDefinition("min")),
        [
            "model liver timeUnits",
            "functionDefinition scaled math",
            "parameter k units",
            "port min_port comp:unitRef"
        ]
    );
    assert_eq!(
        vias(&doc, MAIN, Target::MetaId("meta_Vli")),
        ["port Vli_port comp:metaIdRef"]
    );
    assert!(request(doc.references(MAIN, Target::Rule("kept"))).contains("no references"));

    assert_eq!(
        doc.formula_ids(MAIN, Target::Id("EXCRETION")).unwrap(),
        ["A", "f_ex", "v_ex"]
    );
    assert_eq!(
        doc.formula_ids(MAIN, Target::Id("UPTAKE")).unwrap(),
        ["Vli", "scaled"]
    );
    assert_eq!(
        doc.formula_ids(MAIN, Target::Id("scaled")).unwrap(),
        [] as [&str; 0]
    );
    assert_eq!(
        doc.formula_ids(MAIN, Target::Id("dose")).unwrap(),
        ["k", "kept"]
    );
    assert_eq!(
        doc.formula_ids(MAIN, Target::Rule("total")).unwrap(),
        ["A", "A_feces"]
    );

    let participants: Vec<(String, String, Option<String>)> = doc
        .participants(MAIN, "EXCRETION")
        .unwrap()
        .into_iter()
        .map(|p| (p.role, p.species, p.id))
        .collect();
    assert_eq!(
        participants,
        [
            ("reactant".to_owned(), "A".to_owned(), None),
            ("product".to_owned(), "A_feces".to_owned(), None)
        ]
    );
    assert_eq!(
        doc.participants(MAIN, "UPTAKE").unwrap()[0].id.as_deref(),
        Some("A_product")
    );
    assert!(request(doc.participants(MAIN, "A")).contains("no reaction"));
}

#[test]
fn an_id_is_renamed_with_its_references() {
    let mut doc = liver();
    doc.rename_id(MAIN, "A", "drug").unwrap();
    assert!(vias(&doc, MAIN, Target::Id("A")).is_empty());
    assert_eq!(vias(&doc, MAIN, Target::Id("drug")).len(), 7);
    let text = doc.to_xml();
    assert!(text.contains(r#"<species metaid="meta_A" id="drug" compartment="Vli""#));
    assert!(text.contains(r#"<speciesReference id="A_product" species="drug""#));
    assert!(text.contains(r#"<eventAssignment variable="drug">"#));
    assert!(text.contains(r#"<comp:port comp:idRef="drug" comp:id="A_port"/>"#));
    // the layout of the math stays
    assert!(text.contains("            <ci> drug </ci>\n            <ci> A_feces </ci>\n"));
    assert!(!text.contains("<ci> A </ci>"));
    assert!(errors(&doc).is_empty(), "{:?}", errors(&doc));

    // a parameter, but neither the argument of a function nor a local parameter of its name
    doc.rename_id(MAIN, "k", "rate").unwrap();
    let text = doc.to_xml();
    assert_eq!(text.matches("<ci> k </ci>").count(), 3);
    assert_eq!(text.matches("<ci> rate </ci>").count(), 3);
    assert!(text.contains(r#"<localParameter id="k" value="3"/>"#));

    // a conversion factor of the model and of a species
    doc.rename_id(MAIN, "cf", "factor").unwrap();
    assert_eq!(
        doc.to_xml().matches(r#"conversionFactor="factor""#).count(),
        2
    );

    // a species reference has an id of the model as well
    doc.rename_id(MAIN, "A_product", "produced").unwrap();
    assert!(doc.to_xml().contains(r#"<speciesReference id="produced""#));

    assert!(request(doc.rename_id(MAIN, "drug", "Vli")).contains("another element"));
    assert!(request(doc.rename_id(MAIN, "drug", "1x")).contains("no valid id"));
    assert!(request(doc.rename_id(MAIN, "missing", "x")).contains("'missing'"));
    // the kinetic law of UPTAKE reads `scaled` and has a local parameter `k`
    assert!(request(doc.rename_id(MAIN, "scaled", "k")).contains("local parameter"));
    // a refused renaming renames nothing
    let before = doc.to_xml();
    assert!(
        doc.rename_ids(MAIN, &[("drug", "x"), ("rate", "x")])
            .is_err()
    );
    assert_eq!(doc.to_xml(), before);

    // ids are exchanged in one step
    doc.rename_ids(MAIN, &[("drug", "A_feces"), ("A_feces", "drug")])
        .unwrap();
    let text = doc.to_xml();
    assert!(text.contains(r#"<species metaid="meta_A" id="A_feces" compartment="Vli""#));
    assert!(text.contains(r#"<species id="drug" compartment="Vfeces""#));
    assert!(text.contains("            <ci> A_feces </ci>\n            <ci> drug </ci>\n"));
    assert!(errors(&doc).is_empty(), "{:?}", errors(&doc));
}

/// A document which instantiates the liver, and an outer model in between for the nested
/// references.
fn composed() -> CompDocument {
    let mut doc = CompDocument::new(1).unwrap();
    doc.set_model_attribute(MAIN, "id", Some("body")).unwrap();
    doc.add_model_definition(&liver(), MAIN, "liver__model", Some("liver__"))
        .unwrap();
    let mut outer = CompDocument::new(1).unwrap();
    outer
        .set_model_attribute(MAIN, "id", Some("outer"))
        .unwrap();
    doc.add_model_definition(&outer, MAIN, "outer__model", None)
        .unwrap();
    let submodel = |id: &str, model_ref: &str| Submodel {
        id: id.into(),
        model_ref: model_ref.into(),
        ..Submodel::default()
    };
    doc.add_submodel(
        definition("outer__model"),
        &submodel("inner", "liver__model"),
    )
    .unwrap();
    let mut direct = submodel("L", "liver__model");
    direct.deletions = vec![
        Deletion {
            reference: SBaseRef::id("kept"),
            ..Deletion::default()
        },
        Deletion {
            reference: SBaseRef::meta_id("liver__meta_rule_kept"),
            ..Deletion::default()
        },
    ];
    doc.add_submodel(MAIN, &direct).unwrap();
    doc.add_submodel(MAIN, &submodel("O", "outer__model"))
        .unwrap();
    doc.copy_element(
        None,
        definition("liver__model"),
        Target::Id("k"),
        MAIN,
        None,
        Some("top_k"),
    )
    .unwrap();
    doc.copy_unit_definitions(None, definition("liver__model"), MAIN, None)
        .unwrap();
    for reference in [
        SBaseRef::id("k"),
        SBaseRef::id("inner").nested(SBaseRef::id("k")),
    ] {
        let submodel_ref = if reference.sbase_ref.is_some() {
            "O"
        } else {
            "L"
        };
        doc.add_replaced_element(
            MAIN,
            Target::Id("k"),
            &ReplacedElement {
                submodel_ref: submodel_ref.into(),
                reference,
                ..ReplacedElement::default()
            },
        )
        .unwrap();
    }
    doc.add_replaced_element(
        MAIN,
        Target::UnitDefinition("min"),
        &ReplacedElement {
            submodel_ref: "L".into(),
            reference: SBaseRef::unit("min"),
            ..ReplacedElement::default()
        },
    )
    .unwrap();
    assert_eq!(doc.check(), [] as [&str; 0]);
    doc
}

#[test]
fn a_renaming_follows_the_references_of_the_other_models() {
    let mut doc = composed();
    let liver = definition("liver__model");
    doc.rename_ids(liver, &[("k", "rate"), ("kept", "stays")])
        .unwrap();
    doc.rename_unit_definition(liver, "min", "minute").unwrap();
    doc.rename_meta_id(liver, "liver__meta_rule_kept", "the_rule")
        .unwrap();
    assert_eq!(doc.check(), [] as [&str; 0]);
    let replaced = doc.replaced_elements(MAIN, Target::Id("k")).unwrap();
    assert_eq!(replaced[0].reference, SBaseRef::id("rate"));
    assert_eq!(
        replaced[1].reference,
        SBaseRef::id("inner").nested(SBaseRef::id("rate"))
    );
    assert_eq!(
        doc.replaced_elements(MAIN, Target::UnitDefinition("min"))
            .unwrap()[0]
            .reference,
        SBaseRef::unit("minute")
    );
    let deletions = &doc.submodels(MAIN).unwrap()[0].deletions;
    assert_eq!(deletions[0].reference, SBaseRef::id("stays"));
    assert_eq!(deletions[1].reference, SBaseRef::meta_id("the_rule"));
    // the parameter of the top model keeps its name: it is another model
    assert!(doc.element(MAIN, Target::Id("k")).unwrap().is_some());
    doc.flatten(&HashMap::new()).unwrap();
}

#[test]
fn a_unit_definition_is_renamed_and_merged() {
    let mut doc = liver();
    doc.rename_unit_definition(MAIN, "min", "minute").unwrap();
    let text = doc.to_xml();
    assert!(text.contains(r#"<unitDefinition id="minute">"#));
    assert!(text.contains(r#"timeUnits="minute""#));
    assert!(text.contains(r#" sbml:units="minute"> 2 </cn>"#));
    assert!(text.contains(r#"<parameter id="k" value="0.1" units="minute""#));
    assert!(text.contains(r#"<comp:port comp:unitRef="minute" comp:id="min_port"/>"#));
    assert!(request(doc.rename_unit_definition(MAIN, "minute", "mmole")).contains("unit of"));
    assert!(request(doc.rename_unit_definition(MAIN, "minute", "second")).contains("unit of"));
    assert!(request(doc.rename_unit_definition(MAIN, "min", "x")).contains("'min'"));

    // a second definition of the minute, with its units in another notation
    let mut source = CompDocument::new(1).unwrap();
    source
        .add_element(MAIN, "parameter", "p", &[("constant", "true")])
        .unwrap();
    let other = LIVER
        .replace(
            r#"<unitDefinition id="min">"#,
            r#"<unitDefinition id="m2">"#,
        )
        .replace(r#"multiplier="60"/>"#, r#"multiplier="6e1"/>"#);
    let other = CompDocument::parse(&other).unwrap();
    doc.copy_element(
        Some(&other),
        MAIN,
        Target::UnitDefinition("m2"),
        MAIN,
        None,
        None,
    )
    .unwrap();
    doc.set_attribute(MAIN, Target::Id("k"), "units", Some("m2"))
        .unwrap();
    assert!(
        doc.identical_unit_definitions(MAIN, "m2", "minute")
            .unwrap()
    );
    assert!(!doc.identical_unit_definitions(MAIN, "m2", "mmole").unwrap());
    assert!(request(doc.merge_unit_definitions(MAIN, "m2", "mmole")).contains("differ"));
    doc.merge_unit_definitions(MAIN, "m2", "minute").unwrap();
    let text = doc.to_xml();
    assert!(!text.contains("m2"));
    assert!(text.contains(r#"<parameter id="k" value="0.1" units="minute""#));
    assert!(errors(&doc).is_empty(), "{:?}", errors(&doc));
}

#[test]
fn a_meta_id_is_renamed_with_its_annotation_and_ports() {
    let mut doc = liver();
    doc.set_annotation(
        MAIN,
        Some(Target::Id("Vli")),
        Some(
            r##"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:bqbiol="http://biomodels.net/biology-qualifiers/"><rdf:Description rdf:about="#meta_Vli"><bqbiol:is><rdf:Bag><rdf:li rdf:resource="https://identifiers.org/CHEBI:17234"/></rdf:Bag></bqbiol:is></rdf:Description></rdf:RDF>"##,
        ),
    )
    .unwrap();
    doc.rename_meta_id(MAIN, "meta_Vli", "meta_drug").unwrap();
    let text = doc.to_xml();
    assert!(text.contains(r#"<compartment metaid="meta_drug" id="Vli""#));
    assert!(text.contains(r##"<rdf:Description rdf:about="#meta_drug">"##));
    assert!(text.contains(r#"<comp:port comp:metaIdRef="meta_drug" comp:id="Vli_port"/>"#));
    doc.rename_meta_id(MAIN, "meta_liver", "meta_model")
        .unwrap();
    assert_eq!(
        doc.model_attribute(MAIN, "metaid").unwrap().as_deref(),
        Some("meta_model")
    );
    assert!(request(doc.rename_meta_id(MAIN, "meta_drug", "meta_A")).contains("'meta_A'"));
    assert!(request(doc.rename_meta_id(MAIN, "missing", "x")).contains("'missing'"));

    // the elements without a meta id get one
    assert_eq!(
        doc.add_meta_ids(MAIN, "meta_", &["species", "reaction"])
            .unwrap(),
        ["A_feces", "UPTAKE", "EXCRETION"]
    );
    assert_eq!(
        doc.attribute(MAIN, Target::Id("UPTAKE"), "metaid")
            .unwrap()
            .as_deref(),
        Some("meta_UPTAKE")
    );
    let all = doc.add_meta_ids(MAIN, "meta_", &[]).unwrap();
    assert_eq!(
        all,
        [
            "scaled", "k", "cf", "k_ex", "f_ex", "total", "kept", "start", "v_ex", "dose"
        ]
    );
    assert!(doc.add_meta_ids(MAIN, "meta_", &[]).unwrap().is_empty());
    assert_eq!(
        CompDocument::parse(&doc.to_xml()).unwrap().to_xml(),
        doc.to_xml()
    );
}

/// Two instances of a member whose ids the flattening prefixes, joined in one compartment.
fn flat(second: &str) -> CompDocument {
    let member = |id: &str, extra: &str| {
        let text = format!(
            r##"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="{id}">
    <listOfUnitDefinitions>
      <unitDefinition id="min">
        <listOfUnits>
          <unit kind="second" exponent="1" scale="0" multiplier="60"/>
        </listOfUnits>
      </unitDefinition>
      {extra}
    </listOfUnitDefinitions>
    <listOfCompartments>
      <compartment metaid="meta_V" id="V" size="1" units="litre" constant="true"/>
    </listOfCompartments>
    <listOfParameters>
      <parameter metaid="meta_{id}_k" id="{id}_k" value="1" units="min" constant="true">
        <annotation>
          <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:bqbiol="http://biomodels.net/biology-qualifiers/">
            <rdf:Description rdf:about="#meta_{id}_k">
              <bqbiol:is>
                <rdf:Bag>
                  <rdf:li rdf:resource="https://identifiers.org/sbo/SBO:0000009"/>
                </rdf:Bag>
              </bqbiol:is>
            </rdf:Description>
          </rdf:RDF>
        </annotation>
      </parameter>
      <parameter id="{id}_y" constant="false"/>
    </listOfParameters>
    <listOfRules>
      <assignmentRule variable="{id}_y">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <apply>
            <times/>
            <ci> {id}_k </ci>
            <ci> V </ci>
            <apply>
              <times/>
              <ci> {id}_k </ci>
              <cn xmlns:sbml="http://www.sbml.org/sbml/level3/version2/core" sbml:units="min"> 2 </cn>
            </apply>
          </apply>
        </math>
      </assignmentRule>
    </listOfRules>
  </model>
</sbml>
"##
        );
        CompDocument::parse(&text).unwrap()
    };
    let mut doc = CompDocument::new(2).unwrap();
    doc.set_model_attribute(MAIN, "id", Some("top")).unwrap();
    for (id, extra) in [("a", ""), ("b", second)] {
        let source = member(id, extra);
        let model = format!("{id}__model");
        doc.add_model_definition(&source, MAIN, &model, Some(&format!("{id}__")))
            .unwrap();
        doc.add_submodel(
            MAIN,
            &Submodel {
                id: id.into(),
                model_ref: model,
                ..Submodel::default()
            },
        )
        .unwrap();
    }
    doc.copy_element(
        None,
        definition("a__model"),
        Target::Id("V"),
        MAIN,
        None,
        Some("top_V"),
    )
    .unwrap();
    for id in ["a", "b"] {
        doc.add_replaced_element(
            MAIN,
            Target::Id("V"),
            &ReplacedElement {
                submodel_ref: id.into(),
                reference: SBaseRef::id("V"),
                ..ReplacedElement::default()
            },
        )
        .unwrap();
    }
    CompDocument::parse(&doc.flatten(&HashMap::new()).unwrap()).unwrap()
}

#[test]
fn the_prefixes_of_a_flattening_are_removed() {
    let mut doc = flat("");
    let before = doc.to_xml();
    assert!(before.contains(r#"<parameter metaid="a__a__meta_a_k" id="a__a_k""#));
    assert!(before.contains(r##"rdf:about="#a__a__meta_a_k""##));
    let removal = doc.remove_id_prefix(MAIN, &["a__", "b__"]).unwrap();
    let pairs = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(old, new)| ((*old).to_owned(), (*new).to_owned()))
            .collect()
    };
    assert_eq!(
        removal.ids,
        pairs(&[
            ("a__a_k", "a_k"),
            ("a__a_y", "a_y"),
            ("b__b_k", "b_k"),
            ("b__b_y", "b_y")
        ])
    );
    // the two minutes are one unit again
    assert_eq!(removal.unit_definitions, pairs(&[("a__min", "min")]));
    assert_eq!(removal.merged_unit_definitions, pairs(&[("b__min", "min")]));
    assert_eq!(
        removal.meta_ids,
        pairs(&[
            ("a__a__meta_a_k", "meta_a_k"),
            ("b__b__meta_b_k", "meta_b_k")
        ])
    );
    assert!(removal.kept_meta_ids.is_empty());
    let text = doc.to_xml();
    assert!(!text.contains("a__") && !text.contains("b__"));
    assert_eq!(text.matches("<unitDefinition ").count(), 1);
    assert!(text.contains(r#"<parameter metaid="meta_b_k" id="b_k" value="1" units="min""#));
    // the annotation follows its element, with the prefixes of its namespaces
    assert!(text.contains(r##"<rdf:Description rdf:about="#meta_b_k">"##));
    assert!(text.contains("<bqbiol:is>"));
    // the math is the one of the member: the nested product stays nested
    let math: String = text
        .split("<assignmentRule variable=\"b_y\">")
        .nth(1)
        .unwrap()
        .split("</assignmentRule>")
        .next()
        .unwrap()
        .split_whitespace()
        .collect();
    assert_eq!(
        math,
        r#"<mathxmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>b_k</ci><ci>V</ci><apply><times/><ci>b_k</ci><cnxmlns:sbml="http://www.sbml.org/sbml/level3/version2/core"sbml:units="min">2</cn></apply></apply></math>"#
    );
    assert!(errors(&doc).is_empty(), "{:?}", errors(&doc));
}

#[test]
fn elements_which_collide_without_their_prefix_are_refused() {
    // both instances have a compartment `V` when it is not joined
    let mut doc = flat("");
    doc.rename_id(MAIN, "a__a_k", "a__x").unwrap();
    doc.rename_id(MAIN, "b__b_k", "b__x").unwrap();
    let before = doc.to_xml();
    let message = request(doc.remove_id_prefix(MAIN, &["a__", "b__"]));
    assert!(message.contains("'a__x', 'b__x'"), "{message}");
    assert_eq!(doc.to_xml(), before);
    // an element which has the name already
    let mut doc = flat("");
    doc.rename_id(MAIN, "a__a_k", "a__V").unwrap();
    let message = request(doc.remove_id_prefix(MAIN, &["a__", "b__"]));
    assert!(message.contains("'a__V' and 'V'"), "{message}");

    // unit definitions of one name which differ
    let mut doc = flat(
        r#"<unitDefinition id="h"><listOfUnits><unit kind="second" exponent="1" scale="0" multiplier="3600"/></listOfUnits></unitDefinition>"#,
    );
    doc.rename_unit_definition(MAIN, "b__h", "b__min2").unwrap();
    doc.rename_unit_definition(MAIN, "a__min", "a__min2")
        .unwrap();
    let message = request(doc.remove_id_prefix(MAIN, &["a__", "b__"]));
    assert!(
        message.contains("'a__min2' and 'b__min2' differ but get the one id 'min2'"),
        "{message}"
    );

    // a meta id whose name is taken keeps its prefix
    let mut doc = flat("");
    doc.rename_meta_id(MAIN, "top_V", "meta_a_k").unwrap();
    let removal = doc.remove_id_prefix(MAIN, &["a__", "b__"]).unwrap();
    assert_eq!(removal.kept_meta_ids, ["a__a__meta_a_k"]);
    assert!(doc.to_xml().contains(r##"rdf:about="#a__a__meta_a_k""##));
}

#[test]
fn elements_are_removed_with_their_dependents() {
    let mut doc = liver();
    let removal = doc
        .remove_with_dependents(MAIN, &[Target::Id("Vfeces")])
        .unwrap();
    let removed: Vec<String> = removal
        .elements
        .iter()
        .map(|e| {
            let name = e.id.clone().or(e.variable.clone()).unwrap_or_default();
            format!("{} {name}", e.kind)
        })
        .collect();
    assert_eq!(
        removed,
        [
            "compartment Vfeces",
            // its species
            "species A_feces",
            // the rule which names the species, with the parameter it defines
            "parameter total",
            "assignmentRule total",
            // the reaction of the species
            "reaction EXCRETION",
            // what only the reaction used, with its initial assignment, and what only that used
            "parameter v_ex",
            "initialAssignment v_ex",
            "parameter start",
        ]
    );
    let ports: Vec<&str> = removal.ports.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ports, ["A_feces_port", "Vfeces_port"]);
    let text = doc.to_xml();
    assert!(!text.contains("feces") && !text.contains("v_ex") && !text.contains("start"));
    // a parameter a rule defines stays, read or not
    assert!(text.contains(r#"<assignmentRule variable="f_ex">"#) && text.contains("k_ex"));
    assert!(!text.contains("<listOfInitialAssignments>"));
    assert_eq!(doc.ports(MAIN).unwrap().len(), 3);
    assert_eq!(doc.check(), [] as [&str; 0]);
    assert!(errors(&doc).is_empty(), "{:?}", errors(&doc));
    assert_eq!(CompDocument::parse(&text).unwrap().to_xml(), text);

    // nothing depends on a parameter nobody names
    let mut doc = liver();
    doc.add_element(MAIN, "parameter", "alone", &[("constant", "true")])
        .unwrap();
    let removal = doc
        .remove_with_dependents(MAIN, &[Target::Id("alone")])
        .unwrap();
    assert_eq!(removal.elements.len(), 1);
    assert!(removal.ports.is_empty());
}

#[test]
fn a_removal_which_leaves_a_reference_behind_is_refused() {
    // a kinetic law which stays names the compartment
    let mut doc = liver();
    let before = doc.to_xml();
    let message = request(doc.remove_with_dependents(MAIN, &[Target::Id("Vli")]));
    assert!(message.contains("names the removed"), "{message}");
    assert_eq!(doc.to_xml(), before);

    // an event which stays reads the parameter
    let message = request(doc.remove_with_dependents(MAIN, &[Target::Id("k")]));
    assert!(
        message.contains("the event 'dose' names the removed 'kept' through math"),
        "{message}"
    );
    // a rule of a species which stays
    let mut doc = liver();
    doc.remove_element(MAIN, Target::Rule("total")).unwrap();
    doc.set_attribute(MAIN, Target::Rule("kept"), "variable", Some("A_feces"))
        .unwrap();
    let message = request(doc.remove_with_dependents(MAIN, &[Target::Id("k")]));
    assert!(
        message.contains("the assignmentRule of 'A_feces' names the removed 'k'"),
        "{message}"
    );
    // a conversion factor
    let message = request(liver().remove_with_dependents(MAIN, &[Target::Id("cf")]));
    assert!(message.contains("through conversionFactor"), "{message}");
    // a unit which is used
    let message = request(liver().remove_with_dependents(MAIN, &[Target::UnitDefinition("mmole")]));
    assert!(message.contains("the removed 'mmole'"), "{message}");
    assert!(
        request(liver().remove_with_dependents(MAIN, &[Target::Id("none")])).contains("'none'")
    );

    // another model names the element through a submodel
    let mut doc = composed();
    let before = doc.to_xml();
    let message =
        request(doc.remove_with_dependents(definition("liver__model"), &[Target::Rule("kept")]));
    assert!(
        message.contains("leaves a reference of the package"),
        "{message}"
    );
    assert_eq!(doc.to_xml(), before);
}

#[test]
fn a_document_of_version_1_is_converted_to_version_2() {
    let mut doc = liver();
    assert_eq!(doc.version(), 1);
    doc.set_version(2).unwrap();
    assert_eq!(doc.version(), 2);
    assert_eq!(
        doc.to_xml(),
        LIVER
            .replace("version1/core", "version2/core")
            .replace(r#"version="1" comp"#, r#"version="2" comp"#)
            .replace(r#" fast="false""#, "")
    );
    assert!(errors(&doc).is_empty(), "{:?}", errors(&doc));
    doc.set_version(2).unwrap();
    assert!(
        errors(&doc).iter().all(|e| !e.contains("namespace")),
        "{:?}",
        errors(&doc)
    );
    // what is added is of the new version
    doc.add_element(MAIN, "parameter", "p", &[("constant", "true")])
        .unwrap();
    assert_eq!(
        CompDocument::parse(&doc.to_xml()).unwrap().to_xml(),
        doc.to_xml()
    );
    assert!(matches!(doc.set_version(1), Err(Error::Unsupported(_))));
    // a fast reaction has no place in Version 2
    let mut fast =
        CompDocument::parse(&LIVER.replacen(r#"fast="false""#, r#"fast="true""#, 1)).unwrap();
    assert!(
        matches!(fast.set_version(2), Err(Error::Unsupported(message)) if message.contains("UPTAKE"))
    );
    assert_eq!(fast.version(), 1);
    assert!(matches!(doc.set_version(3), Err(Error::Unsupported(_))));
}

#[test]
fn notes_annotation_history_and_math_are_read_and_written() {
    let mut doc = CompDocument::new(2).unwrap();
    doc.set_model_attribute(MAIN, "id", Some("body")).unwrap();
    doc.set_model_attribute(MAIN, "metaid", Some("meta_body"))
        .unwrap();
    doc.add_element(
        MAIN,
        "parameter",
        "k",
        &[("constant", "true"), ("metaid", "meta_k")],
    )
    .unwrap();

    // notes: plain text, XHTML content, or the element
    assert_eq!(doc.notes(MAIN, None).unwrap(), None);
    doc.set_notes(MAIN, None, Some("A body & its <liver>."))
        .unwrap();
    assert_eq!(
        doc.notes(MAIN, None).unwrap().as_deref(),
        Some(
            r#"<notes xmlns="http://www.sbml.org/sbml/level3/version2/core"><p xmlns="http://www.w3.org/1999/xhtml">A body &amp; its &lt;liver&gt;.</p></notes>"#
        )
    );
    let body = r#"<body xmlns="http://www.w3.org/1999/xhtml"><h1>Body</h1><p>Text</p></body>"#;
    doc.set_notes(MAIN, None, Some(body)).unwrap();
    doc.set_notes(
        MAIN,
        Some(Target::Id("k")),
        Some(&format!("<notes>{body}</notes>")),
    )
    .unwrap();
    assert!(
        doc.notes(MAIN, Some(Target::Id("k")))
            .unwrap()
            .unwrap()
            .contains(body)
    );
    assert!(request(doc.set_notes(MAIN, None, Some("<p>no namespace</p>"))).contains("XHTML"));
    assert!(request(doc.set_notes(MAIN, None, Some("<p>open"))).contains("no XML"));

    // the history of the model, next to the terms of its annotation
    doc.set_annotation(
        MAIN,
        None,
        Some(
            r##"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:bqmodel="http://biomodels.net/model-qualifiers/"><rdf:Description rdf:about="#meta_body"><bqmodel:is><rdf:Bag><rdf:li rdf:resource="https://identifiers.org/taxonomy/9606"/></rdf:Bag></bqmodel:is></rdf:Description></rdf:RDF>"##,
        ),
    )
    .unwrap();
    assert_eq!(
        doc.history(MAIN, None).unwrap().map(|h| h.creators.len()),
        None
    );
    let history = || History {
        creators: vec![Creator {
            family_name: "König".into(),
            given_name: "Matthias".into(),
            email: "koenig@example.org".into(),
            organization: "A & B".into(),
        }],
        created: Some("2026-01-02T03:04:05Z".into()),
        modified: vec!["2026-02-03T04:05:06Z".into()],
    };
    doc.set_history(MAIN, None, Some(history())).unwrap();
    let read = doc.history(MAIN, None).unwrap().unwrap();
    assert_eq!(read.creators[0].family_name, "König");
    assert_eq!(read.creators[0].organization, "A & B");
    assert_eq!(read.created.as_deref(), Some("2026-01-02T03:04:05Z"));
    assert_eq!(read.modified, ["2026-02-03T04:05:06Z"]);
    let data = doc.annotation_data(MAIN, None).unwrap().unwrap();
    assert_eq!(data.cv_terms.len(), 1);
    let annotation = doc.annotation(MAIN, None).unwrap().unwrap();
    assert!(annotation.contains(r##"rdf:about="#meta_body""##));
    assert!(annotation.contains("<rdf:RDF ") && annotation.contains("dcterms:created"));
    // the order of the parts: notes, annotation, lists
    let text = doc.to_xml();
    let position = |part: &str| text.find(part).unwrap();
    assert!(position("<notes>") < position("<annotation>"));
    assert!(position("<annotation>") < position("<listOfParameters>"));
    doc.set_history(MAIN, None, None).unwrap();
    assert!(doc.history(MAIN, None).unwrap().is_none());
    assert_eq!(
        doc.annotation_data(MAIN, None)
            .unwrap()
            .unwrap()
            .cv_terms
            .len(),
        1
    );
    // an element without a meta id is described by none
    doc.add_element(MAIN, "parameter", "bare", &[("constant", "true")])
        .unwrap();
    assert!(
        request(doc.set_history(MAIN, Some(Target::Id("bare")), Some(history())))
            .contains("needs a metaid")
    );
    doc.set_annotation(MAIN, None, None).unwrap();
    doc.set_notes(MAIN, None, None).unwrap();
    assert!(!doc.to_xml().contains("<annotation>"));
    assert_eq!(doc.to_xml().matches("<notes>").count(), 1);

    // math: a function definition, a rule and the kinetic law of a reaction
    let math =
        |body: &str| format!(r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{body}</math>"#);
    doc.add_element(MAIN, "functionDefinition", "twice", &[])
        .unwrap();
    assert_eq!(doc.math(MAIN, Target::Id("twice")).unwrap(), None);
    let lambda =
        math("<lambda><bvar><ci>x</ci></bvar><apply><times/><cn>2</cn><ci>x</ci></apply></lambda>");
    doc.set_math(MAIN, Target::Id("twice"), Some(&lambda))
        .unwrap();
    let read: String = doc
        .math(MAIN, Target::Id("twice"))
        .unwrap()
        .unwrap()
        .split_whitespace()
        .collect();
    assert_eq!(read, lambda.replace(' ', ""));
    assert!(doc.to_xml().contains(
        "        <math xmlns=\"http://www.w3.org/1998/Math/MathML\">\n          <lambda>\n"
    ));
    doc.add_element(MAIN, "reaction", "R", &[("reversible", "false")])
        .unwrap();
    assert_eq!(doc.math(MAIN, Target::Id("R")).unwrap(), None);
    doc.set_math(MAIN, Target::Id("R"), Some(&math("<ci>k</ci>")))
        .unwrap();
    assert!(doc.to_xml().contains("<kineticLaw>"));
    assert_eq!(doc.formula_ids(MAIN, Target::Id("R")).unwrap(), ["k"]);
    doc.set_math(MAIN, Target::Id("R"), Some(&math("<cn>1</cn>")))
        .unwrap();
    assert!(doc.formula_ids(MAIN, Target::Id("R")).unwrap().is_empty());
    doc.set_math(MAIN, Target::Id("twice"), None).unwrap();
    assert_eq!(doc.math(MAIN, Target::Id("twice")).unwrap(), None);
    assert!(request(doc.set_math(MAIN, Target::Id("k"), Some(&lambda))).contains("no math"));
    assert!(request(doc.set_math(MAIN, Target::Id("R"), Some("<ci>k</ci>"))).contains("<math>"));
    assert!(errors(&doc).is_empty(), "{:?}", errors(&doc));
    assert_eq!(
        CompDocument::parse(&doc.to_xml()).unwrap().to_xml(),
        doc.to_xml()
    );
}

#[test]
fn an_element_of_the_package_with_a_meta_id_takes_core_attributes_and_notes() {
    let mut doc = liver();
    doc.add_port(
        MAIN,
        &Port {
            id: "k_port".into(),
            reference: SBaseRef::id("k"),
            meta_id: Some("meta_k_port".into()),
            ..Port::default()
        },
    )
    .unwrap();
    let port = Some(Target::MetaId("meta_k_port"));
    doc.set_attribute(
        MAIN,
        Target::MetaId("meta_k_port"),
        "sboTerm",
        Some("SBO:0000599"),
    )
    .unwrap();
    doc.set_notes(MAIN, port, Some("The port of k.")).unwrap();
    let text = doc.to_xml();
    assert!(text.contains(r#"metaid="meta_k_port""#) && text.contains(r#"sboTerm="SBO:0000599""#));
    assert!(
        doc.notes(MAIN, port)
            .unwrap()
            .unwrap()
            .contains("The port of k.")
    );
    assert_eq!(doc.ports(MAIN).unwrap().last().unwrap().id, "k_port");
    assert!(errors(&doc).is_empty(), "{:?}", errors(&doc));
}

#[test]
fn a_replacement_of_another_class_is_refused_and_reported() {
    let mut doc = composed();
    doc.add_element(MAIN, "compartment", "V", &[("constant", "true")])
        .unwrap();
    doc.add_element(MAIN, "reaction", "R", &[("reversible", "false")])
        .unwrap();
    let replaced = |id: &str| ReplacedElement {
        submodel_ref: "L".into(),
        reference: SBaseRef::id(id),
        ..ReplacedElement::default()
    };
    // a compartment replaces a parameter, which is a value, and no species
    doc.add_replaced_element(MAIN, Target::Id("V"), &replaced("cf"))
        .unwrap();
    let message = request(doc.add_replaced_element(MAIN, Target::Id("V"), &replaced("A")));
    assert!(
        message.contains("the compartment 'V' cannot replace the species 'A'"),
        "{message}"
    );
    let message = request(doc.add_replaced_element(MAIN, Target::Id("R"), &replaced("A_port")));
    assert!(message.contains("no element with the id"), "{message}");
    let by_port = ReplacedElement {
        submodel_ref: "L".into(),
        reference: SBaseRef::port("A_port"),
        ..ReplacedElement::default()
    };
    let message = request(doc.add_replaced_element(MAIN, Target::Id("R"), &by_port));
    assert!(
        message.contains("the reaction 'R' cannot replace the species 'A'"),
        "{message}"
    );
    assert_eq!(doc.check(), [] as [&str; 0]);

    // a document which was written with such a replacement
    let text = doc
        .to_xml()
        .replace(r#"comp:idRef="cf""#, r#"comp:idRef="A""#);
    let doc = CompDocument::parse(&text).unwrap();
    let problems = doc.check();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("the compartment 'V' cannot replace the species 'A'"));
    assert!(doc.flatten(&HashMap::new()).is_err());
}
