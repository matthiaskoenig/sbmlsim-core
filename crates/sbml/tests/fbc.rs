//! Reading of the SBML Level 3 `fbc` package.

use sbmlsim_sbml::{ReadError, read};

const FBC_V1: &str = "http://www.sbml.org/sbml/level3/version1/fbc/version1";
const FBC_V2: &str = "http://www.sbml.org/sbml/level3/version1/fbc/version2";
const STRICT: &str = r#"fbc:strict="true""#;

/// A document which declares `fbc` of `ns` with `required`, `model_attrs` on `<model>` and
/// `body` in it.
fn doc(ns: &str, required: &str, model_attrs: &str, body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:fbc="{ns}"
      level="3" version="1" fbc:required="{required}">
  <model id="m" {model_attrs}>{body}</model>
</sbml>"#
    )
}

/// A document of `fbc` version 2 with `required="false"`.
fn fbc_doc(model_attrs: &str, body: &str) -> String {
    doc(FBC_V2, "false", model_attrs, body)
}

/// A document of `fbc` version 2 with `required="true"`.
fn fbc_doc_required(model_attrs: &str, body: &str) -> String {
    doc(FBC_V2, "true", model_attrs, body)
}

/// A document of SBML core alone.
const CORE_ONLY: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" level="3" version="1">
  <model id="m"/>
</sbml>"#;

#[test]
fn a_required_fbc_document_is_read() {
    // fbc:required="true" was refused with ReadError::Package before
    let model = read(&fbc_doc_required(STRICT, "")).unwrap().model;
    assert!(model.fbc.is_some());
}

#[test]
fn a_document_without_fbc_has_no_fbc() {
    let model = read(CORE_ONLY).unwrap().model;
    assert!(model.fbc.is_none());
}

#[test]
fn strict_is_read() {
    assert!(
        read(&fbc_doc(STRICT, ""))
            .unwrap()
            .model
            .fbc
            .unwrap()
            .strict
    );
    assert!(
        !read(&fbc_doc(r#"fbc:strict="false""#, ""))
            .unwrap()
            .model
            .fbc
            .unwrap()
            .strict
    );
}

#[test]
fn strict_is_required_in_version_2() {
    let error = read(&fbc_doc("", "")).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("strict")),
        "{error:?} does not name strict"
    );
}

#[test]
fn strict_is_false_in_version_1() {
    // fbc version 1 has no `strict` attribute
    let fbc = read(&doc(FBC_V1, "false", "", ""))
        .unwrap()
        .model
        .fbc
        .unwrap();
    assert!(!fbc.strict);
}

#[test]
fn an_unknown_fbc_element_is_refused() {
    assert!(read(&fbc_doc(STRICT, "<fbc:listOfSomethingNew/>")).is_err());
}
