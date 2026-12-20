use sbmlsim_utils::{
    build::{Model, write},
    decode::decode,
};
use serde_json::json;

const CORE: &str = "http://www.sbml.org/sbml/level3/version2/core";
const MATH: &str = "http://www.w3.org/1998/Math/MathML";

fn xml(body: &str) -> String {
    format!("<sbml xmlns='{CORE}' level='3' version='2'><model id='m'>{body}</model></sbml>")
}

#[test]
fn roundtrips_builder_output_for_both_versions() {
    for version in [1, 2] {
        let model: Model = serde_json::from_value(json!({
            "version": version, "id":"network", "meta_id":"meta", "sbo_term":42, "name":"A & B",
            "time_units":"second", "volume_units":"litre", "substance_units":"mole",
            "units":[{"id":"per_second","factors":[{"kind":"second","exponent":-1,"scale":-3}]}],
            "functions":[{"id":"square","arguments":["x"],"math":"x*x"}],
            "compartments":[{"id":"c","spatial_dimensions":2.7,"size":1.0}],
            "species":[{"id":"s","compartment":"c","initial_concentration":1,"substance_units":"mole"},
                       {"id":"p","compartment":"c","initial_amount":0}],
            "parameters":[{"id":"k","value":2,"units":"per_second"},{"id":"a","constant":false},{"id":"b","constant":false}],
            "reactions":[{"id":"r","compartment":"c","reactants":[{"species":"s","id":"sr","stoichiometry":2}],
                          "products":[{"species":"p"}],"modifiers":[{"species":"s"}],
                          "math":"k*s","local_parameters":[{"id":"k","value":3}]}],
            "assignments":[{"symbol":"a","math":"k"}],
            "rules":[{"kind":"assignment","variable":"b","math":"square(a)"},{"kind":"rate","variable":"a","math":"k"},{"kind":"algebraic","math":"p-s"}],
            "events":[{"id":"stop","trigger":"gt(p,s)","initial_value":false,"persistent":false,"use_values_from_trigger_time":false,
                        "delay":"k","priority":"k","assignments":[{"variable":"a","math":"k"}]}],
            "constraints":[{"math":"gt(k,p)"}]
        })).unwrap();
        let source = write(&model).unwrap();
        let value = decode(&source).unwrap();
        assert_eq!(value["version"], version);
        assert!(
            value["functions"][0]["math"]
                .as_str()
                .unwrap()
                .contains("<lambda>")
        );
        assert_eq!(
            write(&serde_json::from_value(value).unwrap()).unwrap(),
            source
        );
    }
}

#[test]
fn keeps_raw_math_and_missing_optional_attributes() {
    let math = format!("<m:math xmlns:m='{MATH}'><m:cn type='integer'> 12 </m:cn></m:math>");
    let source = xml(&format!(
        "<listOfParameters><parameter id='a' constant='0'/></listOfParameters><listOfRules><rateRule variable='a'>{math}</rateRule></listOfRules>"
    ));
    let value = decode(&source).unwrap();
    assert_eq!(value["rules"][0]["math"], math);
    assert_eq!(value["parameters"][0]["constant"], false);
    assert!(value["parameters"][0].get("value").is_none());
    assert_eq!(value["events"], json!([]));
}

#[test]
fn declines_lossy_or_ambiguous_documents() {
    for body in [
        "<notes/>",
        "<annotation/>",
        "<listOfParameters/>",
        "unexpected",
        "<listOfParameters><parameter id='k'/></listOfParameters>",
        "<listOfParameters><parameter id='k' constant='false'/><parameter id='k' constant='true'/></listOfParameters>",
        "<listOfParameters metaid='x'><parameter id='k' constant='false'/></listOfParameters>",
        "<listOfParameters><parameter id='k' constant='false' value='NaN'/></listOfParameters>",
        "<listOfParameters><parameter id='k' constant='false' value='3' extra='0'/></listOfParameters>",
        "<listOfParameters><parameter id='k' constant='false'><annotation/></parameter></listOfParameters>",
        "<listOfRules><rateRule variable='s'/></listOfRules>",
        "<listOfReactions><reaction id='r' reversible='true'><kineticLaw metaid='x'/></reaction></listOfReactions>",
        "<listOfReactions><reaction id='r' reversible='true' fast='true'/></listOfReactions>",
        "<listOfEvents><event id='e' useValuesFromTriggerTime='true'/></listOfEvents>",
        "<listOfSpecies><species id='s' compartment='c' constant='false' boundaryCondition='true' hasOnlySubstanceUnits='true' initialAmount='1' initialConcentration='1'/></listOfSpecies>",
    ] {
        assert!(decode(&xml(body)).is_err(), "{body}");
    }
    let base = xml("");
    for source in [
        base.replace("level='3'", "level='2'"),
        base.replace("<model", "<notes/><model"),
        base.replace("<model", "<model xmlns:f='urn:package'"),
        base.replace("<model", "<model xmlns:f='urn:package' f:id='x'"),
        base.replace("<model", "<model id='x'><model"),
        base.replace("id='m'", "id='bad id'"),
        base.replace("id='m'", "id='m' sboTerm='42'"),
        base.replace("id='m'", "id='m' extra='x'"),
        base.replace("</model>", "</model><model id='n'/>"),
        base.replace("id='m'", "id='m' xmlns='urn:other'"),
    ] {
        assert!(decode(&source).is_err(), "{source}");
    }
}

#[test]
fn requires_standalone_math() {
    for expr in [
        "<m:math><m:ci>p</m:ci></m:math>",
        "<math><ci>p</ci></math>",
        "<math xmlns='http://www.w3.org/1998/Math/MathML'><ci>p</ci><ci>q</ci></math>",
        "<math xmlns='http://www.w3.org/1998/Math/MathML'><cn s:units='second'>1</cn></math>",
    ] {
        let source = xml(&format!(
            "<listOfRules xmlns:m='{MATH}' xmlns:s='{CORE}'><algebraicRule>{expr}</algebraicRule></listOfRules>"
        ));
        assert!(decode(&source).is_err(), "{expr}");
    }
}

#[test]
fn rejects_metadata_or_package_extensions_in_math_and_duplicate_targets() {
    for inner in [
        "<apply/>",
        "<cn/>",
        "<ci extra='metadata'>x</ci>",
        "<unknown/>",
        "<csymbol definitionURL='http://www.sbml.org/sbml/symbols/distrib/normal'>normal</csymbol>",
    ] {
        let input = xml(&format!(
            "<listOfRules><algebraicRule><math xmlns='{MATH}'>{inner}</math></algebraicRule></listOfRules>"
        ));
        assert!(decode(&input).is_err(), "{inner}");
    }
    let assignment = format!(
        "<initialAssignment symbol='x'><math xmlns='{MATH}'><ci>p</ci></math></initialAssignment>"
    );
    assert!(
        decode(&xml(&format!(
            "<listOfInitialAssignments>{assignment}{assignment}</listOfInitialAssignments>"
        )))
        .is_err()
    );
}

#[test]
fn roundtrips_nested_metadata_and_anonymous_events() {
    for version in [1, 2] {
        let model: Model = serde_json::from_value(json!({
            "version": version, "id":"network",
            "parameters":[{"id":"a","constant":false},{"id":"b","constant":false}],
            "reactions":[{"id":"r","name":"Rate","meta_id":"reaction","math":"a",
                "kinetic_law_metadata":{"meta_id":"kinetic-law.1","sbo_term":42}}],
            "assignments":[{"symbol":"a","math":"1","meta_id":"initial"}],
            "rules":[{"kind":"assignment","variable":"b","math":"a","meta_id":"rule","sbo_term":1}],
            "events":[{"meta_id":"anonymous","trigger":"gt(a,b)","trigger_metadata":{"meta_id":"trigger"},
                        "delay":"b","delay_metadata":{"meta_id":"delay"},"priority":"a","priority_metadata":{"meta_id":"priority"},
                        "assignments":[{"variable":"a","math":"b","meta_id":"ea","sbo_term":3}]}],
            "constraints":[{"math":"gt(a,b)","meta_id":"constraint"}]
        })).unwrap();
        let source = write(&model).unwrap();
        let value = decode(&source).unwrap();
        assert_eq!(value["reactions"][0]["meta_id"], "reaction");
        assert_eq!(
            value["reactions"][0]["kinetic_law_metadata"]["meta_id"],
            "kinetic-law.1"
        );
        assert!(value["events"][0].get("id").is_none());
        assert_eq!(value["events"][0]["meta_id"], "anonymous");
        assert_eq!(
            value["events"][0]["priority_metadata"]["meta_id"],
            "priority"
        );
        assert_eq!(
            write(&serde_json::from_value(value).unwrap()).unwrap(),
            source
        );
    }
}

#[test]
fn gates_sbase_ids_and_names_by_version() {
    let source = xml(&format!(
        "<listOfRules><assignmentRule id='rule' name='Rule' metaid='x' variable='p'><math xmlns='{MATH}'><ci>a</ci></math></assignmentRule></listOfRules>"
    ));
    let value = decode(&source).unwrap();
    assert_eq!(value["rules"][0]["id"], "rule");
    assert_eq!(value["rules"][0]["name"], "Rule");
    assert_eq!(value["rules"][0]["meta_id"], "x");
    let v1 = source
        .replace("version2/core", "version1/core")
        .replace("version='2'", "version='1'");
    assert!(decode(&v1).is_err());
    assert!(decode(&v1.replace("id='rule' ", "")).is_err());
    assert!(decode(&source.replace("<model ", "<model metaid='x' ")).is_err());
    assert!(decode(&source.replace("id='rule'", "id='m'")).is_err());
}

#[test]
fn factory_math_preserves_inherited_bindings_and_renders_infix() {
    use sbmlsim_utils::decode::{document, factory_document};
    for expression in [
        "<math><cn s:units='second'>1</cn></math>".to_owned(),
        format!("<m:math xmlns:m = '{MATH}'><m:cn s:units='second'>1</m:cn></m:math>"),
        "<m:math><m:cn s:units='second'>1</m:cn></m:math>".to_owned(),
    ] {
        let source = format!(
            r#"<s:sbml xmlns="{MATH}" xmlns:s="{CORE}" xmlns:m="{MATH}" level="3" version="2">
          <s:model id="m"><s:listOfRules><s:algebraicRule>{expression}</s:algebraicRule></s:listOfRules></s:model></s:sbml>"#
        );
        assert!(decode(&source).is_err());
        let decoded = document(&source).unwrap();
        let fragment = decoded["rules"][0]["math"].as_str().unwrap();
        let parsed = roxmltree::Document::parse(fragment).unwrap();
        let token = parsed.root_element().first_element_child().unwrap();
        assert_eq!(token.tag_name().namespace(), Some(MATH));
        assert_eq!(token.attribute((CORE, "units")), Some("second"));
        let factory = factory_document(&source).unwrap();
        let rendered = &factory["rules"][0]["math"];
        assert_eq!(rendered["mathml"], fragment);
        assert_eq!(
            rendered["formula"],
            sbmlsim_utils::formula::infix(fragment).unwrap()
        );
    }
}

#[test]
fn scoped_prefix_redeclarations_remain_verbatim() {
    let math =
        format!("<math xmlns='{MATH}'><cn xmlns:s = '{CORE}' s:units='second'>1</cn></math>");
    let source = xml(&format!(
        "<listOfRules xmlns:s='{CORE}'><algebraicRule>{math}</algebraicRule></listOfRules>"
    ));
    assert_eq!(decode(&source).unwrap()["rules"][0]["math"], math);
    assert_eq!(
        sbmlsim_utils::decode::document(&source).unwrap()["rules"][0]["math"],
        math
    );
}

#[test]
fn irrelevant_default_namespace_does_not_change_prefixed_math() {
    let math = format!("<m:math xmlns:m='{MATH}'><m:cn>1</m:cn></m:math>");
    let source = format!(
        r#"<s:sbml xmlns="{MATH}" xmlns:s="{CORE}" level="3" version="2">
          <s:model id="m"><s:listOfRules><s:algebraicRule>{math}</s:algebraicRule></s:listOfRules></s:model></s:sbml>"#
    );
    assert_eq!(decode(&source).unwrap()["rules"][0]["math"], math);
    assert_eq!(
        sbmlsim_utils::decode::document(&source).unwrap()["rules"][0]["math"],
        math
    );
}
