use sbmlsim_utils::augment::{Augmentation, augment, strip_distrib};

const EMPTY: &str = r#"<s:sbml xmlns:s="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><s:model/></s:sbml>"#;
const MATH: &str = r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><cn>2</cn></math>"#;

#[test]
fn expand_prefixed_model_and_replace_existing_assignment() {
    let source = augment(
        EMPTY,
        &Augmentation {
            parameters: vec![("p".into(), None)],
            assignments: vec![("p".into(), MATH.into())],
            ..Default::default()
        },
    )
    .unwrap();
    assert!(source.starts_with(r#"<?xml version="1.0" encoding="UTF-8"?>"#));
    assert!(source.contains(r#"<s:parameter id="p" units="dimensionless" constant="true"/>"#));
    assert!(source.contains("</s:listOfParameters><s:listOfInitialAssignments>"));
    let edited = augment(
        &source,
        &Augmentation {
            assignments: vec![("p".into(), MATH.replace(">2<", ">3<"))],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(edited, source.replace(">2<", ">3<"));
}

#[test]
fn refuse_invalid_or_ambiguous_edits() {
    for edit in [
        Augmentation {
            parameters: vec![(r#"x" bad="yes"#.into(), Some(1.0))],
            ..Default::default()
        },
        Augmentation {
            assignments: vec![("x".into(), "<other/>".into())],
            ..Default::default()
        },
        Augmentation {
            assignments: vec![("x".into(), MATH.into()); 2],
            ..Default::default()
        },
    ] {
        assert!(augment(EMPTY, &edit).is_err());
    }
}

#[test]
fn strip_only_package_nodes_and_name_unsupported_draws() {
    let draw = r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><apply><csymbol definitionURL="http://www.sbml.org/sbml/symbols/distrib/normal">normal</csymbol><cn>1</cn><cn>2</cn></apply></math>"#;
    let metadata = format!(
        r#"<d:uncertainty xmlns:d="http://www.sbml.org/sbml/level3/version1/distrib/version1">{draw}</d:uncertainty>"#
    );
    let source = EMPTY.replace("<s:model/>", &format!("<s:model>{metadata}</s:model>"));
    assert_eq!(
        strip_distrib(&source).unwrap(),
        EMPTY.replace("<s:model/>", "<s:model></s:model>")
    );
    let reaction =
        format!(r#"<s:reaction id="r"><s:kineticLaw>{draw}</s:kineticLaw></s:reaction>"#);
    let err = strip_distrib(&source.replace(&metadata, &reaction)).unwrap_err();
    assert!(
        err.to_string()
            .contains("kineticLaw of reaction 'r' (normal)")
    );
}
