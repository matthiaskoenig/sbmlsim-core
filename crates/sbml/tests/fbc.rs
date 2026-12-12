//! Reading of the SBML Level 3 `fbc` package.

use std::collections::HashSet;

use sbmlsim_sbml::{
    FluxBound, FluxBoundOperation, Gpr, Model, ObjectiveKind, ReadError, VariableType, read,
};

const FBC_V1: &str = "http://www.sbml.org/sbml/level3/version1/fbc/version1";
const FBC_V2: &str = "http://www.sbml.org/sbml/level3/version1/fbc/version2";
const FBC_V3: &str = "http://www.sbml.org/sbml/level3/version1/fbc/version3";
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

/// A document of `fbc` version 3 with `required="false"`.
fn fbc_v3_doc(body: &str) -> String {
    doc(FBC_V3, "false", STRICT, body)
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
    let error = read(&fbc_doc("", "<fbc:listOfGeneProducts/>")).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("strict")),
        "{error:?} does not name strict"
    );
}

#[test]
fn strict_is_false_in_version_1() {
    // fbc version 1 has no `strict` attribute
    let fbc = read(&doc(FBC_V1, "false", "", "<fbc:listOfGeneProducts/>"))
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

const TWO_OBJECTIVES: &str = r#"
  <fbc:listOfObjectives fbc:activeObjective="obj">
    <fbc:objective fbc:id="obj" fbc:type="maximize">
      <fbc:listOfFluxObjectives>
        <fbc:fluxObjective fbc:reaction="R_BIOMASS" fbc:coefficient="1"/>
      </fbc:listOfFluxObjectives>
    </fbc:objective>
    <fbc:objective fbc:id="obj_acetate" fbc:type="minimize">
      <fbc:listOfFluxObjectives>
        <fbc:fluxObjective fbc:id="fo" fbc:reaction="R_EX_ac_e" fbc:coefficient="-2.5"/>
      </fbc:listOfFluxObjectives>
    </fbc:objective>
  </fbc:listOfObjectives>"#;

#[test]
fn objectives_are_read_in_order() {
    let fbc = read(&fbc_doc(STRICT, TWO_OBJECTIVES))
        .unwrap()
        .model
        .fbc
        .unwrap();
    assert_eq!(fbc.objectives.len(), 2);
    assert_eq!(fbc.objectives[0].id, "obj");
    assert_eq!(fbc.objectives[0].kind, ObjectiveKind::Maximize);
    assert_eq!(fbc.objectives[1].id, "obj_acetate");
    assert_eq!(fbc.objectives[1].kind, ObjectiveKind::Minimize);
    assert_eq!(fbc.active_objective.as_deref(), Some("obj"));
}

#[test]
fn flux_objectives_keep_reaction_and_coefficient() {
    let fbc = read(&fbc_doc(STRICT, TWO_OBJECTIVES))
        .unwrap()
        .model
        .fbc
        .unwrap();
    let first = &fbc.objectives[0].flux_objectives;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].reaction, "R_BIOMASS");
    assert_eq!(first[0].coefficient, 1.0);
    assert_eq!(first[0].id, None);
    let second = &fbc.objectives[1].flux_objectives;
    assert_eq!(second[0].coefficient, -2.5);
    assert_eq!(second[0].id.as_deref(), Some("fo"));
}

#[test]
fn an_unknown_objective_type_is_refused() {
    let body = r#"<fbc:listOfObjectives fbc:activeObjective="obj">
      <fbc:objective fbc:id="obj" fbc:type="sideways"/></fbc:listOfObjectives>"#;
    let error = read(&fbc_doc(STRICT, body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("sideways")),
        "{error:?} does not name the type"
    );
}

#[test]
fn an_objective_without_a_type_is_refused() {
    let body = r#"<fbc:listOfObjectives fbc:activeObjective="obj">
      <fbc:objective fbc:id="obj"/></fbc:listOfObjectives>"#;
    assert!(read(&fbc_doc(STRICT, body)).is_err());
}

#[test]
fn a_dangling_active_objective_is_refused() {
    let body = r#"<fbc:listOfObjectives fbc:activeObjective="missing">
      <fbc:objective fbc:id="obj" fbc:type="maximize"/></fbc:listOfObjectives>"#;
    let error = read(&fbc_doc(STRICT, body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("activeObjective")),
        "{error:?} does not name activeObjective"
    );
}

#[test]
fn two_objectives_with_one_id_are_refused() {
    let body = r#"<fbc:listOfObjectives fbc:activeObjective="obj">
      <fbc:objective fbc:id="obj" fbc:type="maximize"/>
      <fbc:objective fbc:id="obj" fbc:type="minimize"/></fbc:listOfObjectives>"#;
    let error = read(&fbc_doc(STRICT, body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("obj")),
        "{error:?} does not name the id"
    );
}

#[test]
fn an_objective_without_flux_objectives_is_read_as_empty() {
    // an objective which optimises nothing is legal; what it means is the decision of
    // whoever solves the model
    let body = r#"<fbc:listOfObjectives fbc:activeObjective="obj">
      <fbc:objective fbc:id="obj" fbc:type="maximize"/></fbc:listOfObjectives>"#;
    let fbc = read(&fbc_doc(STRICT, body)).unwrap().model.fbc.unwrap();
    assert!(fbc.objectives[0].flux_objectives.is_empty());
}

#[test]
fn a_model_without_objectives_has_none() {
    let fbc = read(&fbc_doc(STRICT, "")).unwrap().model.fbc.unwrap();
    assert!(fbc.objectives.is_empty());
    assert_eq!(fbc.active_objective, None);
}

const GENE_PRODUCTS: &str = r#"
  <fbc:listOfGeneProducts>
    <fbc:geneProduct fbc:id="G_b0008" fbc:label="b0008" fbc:name="talB"/>
    <fbc:geneProduct fbc:id="G_b2276" fbc:label="b2276"/>
  </fbc:listOfGeneProducts>"#;

#[test]
fn gene_products_keep_id_label_and_name() {
    let fbc = read(&fbc_doc(STRICT, GENE_PRODUCTS))
        .unwrap()
        .model
        .fbc
        .unwrap();
    assert_eq!(fbc.gene_products.len(), 2);
    let g = &fbc.gene_products[0];
    assert_eq!((g.id.as_str(), g.label.as_str()), ("G_b0008", "b0008"));
    assert_eq!(g.name.as_deref(), Some("talB"));
    assert_eq!(fbc.gene_products[1].name, None);
}

#[test]
fn a_gene_product_without_a_label_is_refused() {
    let body = r#"<fbc:listOfGeneProducts>
      <fbc:geneProduct fbc:id="G_b0008"/></fbc:listOfGeneProducts>"#;
    let error = read(&fbc_doc(STRICT, body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("label")),
        "{error:?} does not name label"
    );
}

#[test]
fn two_gene_products_with_one_id_are_refused() {
    let body = r#"<fbc:listOfGeneProducts>
      <fbc:geneProduct fbc:id="G_b0008" fbc:label="b0008"/>
      <fbc:geneProduct fbc:id="G_b0008" fbc:label="b0009"/></fbc:listOfGeneProducts>"#;
    let error = read(&fbc_doc(STRICT, body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("G_b0008")),
        "{error:?} does not name the id"
    );
}

#[test]
fn a_model_without_gene_products_has_an_empty_list() {
    // e_coli_core_no_genes is this case, and the FROG gene deletion table of it is empty
    assert!(
        read(&fbc_doc(STRICT, ""))
            .unwrap()
            .model
            .fbc
            .unwrap()
            .gene_products
            .is_empty()
    );
}

const REACTION_WITH_BOUNDS: &str = r#"
  <listOfParameters>
    <parameter id="cobra_0_bound" value="0" constant="true"/>
    <parameter id="cobra_default_ub" value="1000" constant="true"/>
  </listOfParameters>
  <listOfReactions>
    <reaction id="R_PFK" reversible="false"
              fbc:lowerFluxBound="cobra_0_bound" fbc:upperFluxBound="cobra_default_ub"/>
    <reaction id="R_NOBOUNDS" reversible="false"/>
  </listOfReactions>"#;

#[test]
fn flux_bounds_are_the_parameter_ids() {
    let model = read(&fbc_doc(STRICT, REACTION_WITH_BOUNDS)).unwrap().model;
    let r = &model.reactions[0];
    assert_eq!(r.lower_flux_bound.as_deref(), Some("cobra_0_bound"));
    assert_eq!(r.upper_flux_bound.as_deref(), Some("cobra_default_ub"));
}

#[test]
fn a_reaction_without_flux_bounds_has_none() {
    // the reader does not invent a default; a missing bound under strict is the error of
    // whoever solves the flux balance problem, which alone knows what a bound must be
    let model = read(&fbc_doc(STRICT, REACTION_WITH_BOUNDS)).unwrap().model;
    let r = &model.reactions[1];
    assert_eq!(r.lower_flux_bound, None);
    assert_eq!(r.upper_flux_bound, None);
}

#[test]
fn a_core_reaction_has_no_flux_bounds() {
    let core = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" level="3" version="1">
  <model id="m"><listOfReactions>
    <reaction id="R1" reversible="false"/>
  </listOfReactions></model>
</sbml>"#;
    let r = &read(core).unwrap().model.reactions[0];
    assert_eq!((&r.lower_flux_bound, &r.upper_flux_bound), (&None, &None));
}

/// The flux bounds of version 1: a pair keeps `R_PFK` between 0 and infinity, one fixes `EX_glc`.
const V1_FLUX_BOUNDS: &str = r#"<fbc:listOfFluxBounds>
      <fbc:fluxBound fbc:id="R_PFK_lb" fbc:reaction="R_PFK" fbc:operation="greaterEqual" fbc:value="0"/>
      <fbc:fluxBound fbc:reaction="R_PFK" fbc:operation="lessEqual" fbc:value="INF"/>
      <fbc:fluxBound fbc:reaction="EX_glc" fbc:operation="equal" fbc:value="-10"/>
    </fbc:listOfFluxBounds>"#;

#[test]
fn the_flux_bounds_of_version_1_are_read_into_the_model() {
    // a model of version 1 simulates as it did before the package was read; its bounds are
    // elements of the model, so they land in `Fbc::flux_bounds` and not on the reactions
    let model = read(&doc(FBC_V1, "false", "", V1_FLUX_BOUNDS))
        .unwrap()
        .model;
    let bounds = model.fbc.unwrap().flux_bounds;
    assert_eq!(
        bounds,
        [
            FluxBound {
                id: Some("R_PFK_lb".into()),
                reaction: "R_PFK".into(),
                operation: FluxBoundOperation::GreaterEqual,
                value: 0.0,
            },
            FluxBound {
                id: None,
                reaction: "R_PFK".into(),
                operation: FluxBoundOperation::LessEqual,
                value: f64::INFINITY,
            },
            FluxBound {
                id: None,
                reaction: "EX_glc".into(),
                operation: FluxBoundOperation::Equal,
                value: -10.0,
            },
        ]
    );
}

#[test]
fn every_operation_of_a_version_1_flux_bound_is_read() {
    for (text, operation) in [
        ("lessEqual", FluxBoundOperation::LessEqual),
        ("greaterEqual", FluxBoundOperation::GreaterEqual),
        ("less", FluxBoundOperation::Less),
        ("greater", FluxBoundOperation::Greater),
        ("equal", FluxBoundOperation::Equal),
    ] {
        let body = format!(
            r#"<fbc:listOfFluxBounds><fbc:fluxBound fbc:reaction="R" fbc:operation="{text}" fbc:value="-INF"/></fbc:listOfFluxBounds>"#
        );
        let bound = &read(&doc(FBC_V1, "false", "", &body))
            .unwrap()
            .model
            .fbc
            .unwrap()
            .flux_bounds[0];
        assert_eq!(
            (bound.operation, bound.value),
            (operation, f64::NEG_INFINITY)
        );
    }
}

#[test]
fn a_version_1_flux_bound_of_an_unknown_operation_is_refused() {
    let body = r#"<fbc:listOfFluxBounds><fbc:fluxBound fbc:reaction="R" fbc:operation="atMost" fbc:value="1"/></fbc:listOfFluxBounds>"#;
    let error = read(&doc(FBC_V1, "false", "", body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("atMost")),
        "{error:?} does not name the operation"
    );
}

#[test]
fn a_flux_balance_solver_refuses_the_flux_bounds_of_version_1() {
    // the reactions of a model of version 1 carry no bound: a solver which takes the bounds
    // from them would solve the problem with every reaction unbounded
    let model = read(&doc(FBC_V1, "false", "", V1_FLUX_BOUNDS))
        .unwrap()
        .model;
    assert!(
        model
            .reactions
            .iter()
            .all(|r| r.lower_flux_bound.is_none() && r.upper_flux_bound.is_none())
    );
    let message = model.fbc.unwrap().check_for_solver().unwrap_err();
    assert!(
        message.contains("listOfFluxBounds") && message.contains("version 1"),
        "{message} does not name the bounds of version 1"
    );
}

#[test]
fn a_flux_balance_solver_refuses_user_defined_constraints() {
    let fbc = read(&fbc_v3_doc(WITH_USER_CONSTRAINT))
        .unwrap()
        .model
        .fbc
        .unwrap();
    let message = fbc.check_for_solver().unwrap_err();
    assert!(
        message.contains("listOfUserDefinedConstraints"),
        "{message}"
    );
}

#[test]
fn a_flux_balance_solver_takes_a_model_of_version_2() {
    let fbc = read(&fbc_doc(STRICT, "")).unwrap().model.fbc.unwrap();
    assert!(fbc.flux_bounds.is_empty());
    assert_eq!(fbc.check_for_solver(), Ok(()));
}

#[test]
fn a_list_of_flux_bounds_of_version_2_is_refused() {
    // only version 1 has the element; in a later version it is one the reader does not know
    let body = r#"<fbc:listOfFluxBounds>
      <fbc:fluxBound fbc:reaction="R_PFK" fbc:operation="greaterEqual" fbc:value="0"/>
    </fbc:listOfFluxBounds>"#;
    let error = read(&fbc_doc(STRICT, body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("listOfFluxBounds") && m.contains(FBC_V2)),
        "{error:?} does not name the element"
    );
}

#[test]
fn the_refusal_of_an_fbc_element_does_not_talk_about_uncertainties() {
    // the message of `check_read_package_elements` was written for `distrib` alone
    let error = read(&fbc_doc(STRICT, "<fbc:listOfSomethingNew/>")).unwrap_err();
    let ReadError::Xml(message) = &error else {
        panic!("{error:?} is no ReadError::Xml")
    };
    assert!(
        !message.contains("uncertaint"),
        "the refusal of an fbc element talks about uncertainties: {message}"
    );
}

/// The text of an `fbc` document whose one reaction carries `body` as its gene product
/// association; an empty `body` gives an empty association.
fn with_gpr(body: &str) -> String {
    // every gene the bodies of these tests name is declared, so that a test of the shape of an
    // association is not refused for naming an undeclared gene product
    fbc_doc(
        STRICT,
        &format!(
            r#"<listOfReactions><reaction id="R_TALA" reversible="false">
                 <fbc:geneProductAssociation>{body}</fbc:geneProductAssociation>
               </reaction></listOfReactions>
               <fbc:listOfGeneProducts>
                 <fbc:geneProduct fbc:id="G_a" fbc:label="a"/>
                 <fbc:geneProduct fbc:id="G_b" fbc:label="b"/>
                 <fbc:geneProduct fbc:id="G_c" fbc:label="c"/>
                 <fbc:geneProduct fbc:id="G_b0001" fbc:label="b0001"/>
                 <fbc:geneProduct fbc:id="G_b1723" fbc:label="b1723"/>
                 <fbc:geneProduct fbc:id="G_b3916" fbc:label="b3916"/>
               </fbc:listOfGeneProducts>"#
        ),
    )
}

/// The association of the one reaction of [`with_gpr`].
fn gpr_of(body: &str) -> Gpr {
    read(&with_gpr(body))
        .unwrap()
        .model
        .reactions
        .remove(0)
        .gene_product_association
        .unwrap()
}

/// A leaf of the id `id`.
fn gene(id: &str) -> Gpr {
    Gpr::Ref(id.to_string())
}

#[test]
fn a_single_gene_product_ref_is_a_leaf() {
    assert_eq!(
        gpr_of(r#"<fbc:geneProductRef fbc:geneProduct="G_b0001"/>"#),
        gene("G_b0001")
    );
}

#[test]
fn an_or_of_two_refs_is_read() {
    // the shape of R_TALA in e_coli_core: talB or talA
    assert_eq!(
        gpr_of(
            r#"<fbc:or><fbc:geneProductRef fbc:geneProduct="G_b3916"/>
               <fbc:geneProductRef fbc:geneProduct="G_b1723"/></fbc:or>"#
        ),
        Gpr::Or(vec![gene("G_b3916"), gene("G_b1723")])
    );
}

#[test]
fn an_and_nested_in_an_or_is_read() {
    // the order of the children is the order of the document
    assert_eq!(
        gpr_of(
            r#"<fbc:or>
                 <fbc:and><fbc:geneProductRef fbc:geneProduct="G_a"/>
                          <fbc:geneProductRef fbc:geneProduct="G_b"/></fbc:and>
                 <fbc:geneProductRef fbc:geneProduct="G_c"/>
               </fbc:or>"#
        ),
        Gpr::Or(vec![Gpr::And(vec![gene("G_a"), gene("G_b")]), gene("G_c")])
    );
}

#[test]
fn a_reaction_without_an_association_has_none() {
    let model = read(&fbc_doc(STRICT, REACTION_WITH_BOUNDS)).unwrap().model;
    assert_eq!(model.reactions[0].gene_product_association, None);
}

#[test]
fn an_empty_association_is_refused() {
    // fbc_curation #108: an empty association evaluated to true, so no reaction was ever
    // knocked out and every gene deletion returned the wild type value
    let error = read(&with_gpr("")).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("geneProductAssociation")),
        "{error:?} does not name the association"
    );
}

#[test]
fn an_empty_and_is_refused() {
    // an empty `and` would be vacuously true, which silently makes a gene non-essential
    let error = read(&with_gpr("<fbc:and/>")).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("<and>")),
        "{error:?} does not name the element"
    );
}

#[test]
fn an_empty_or_is_refused() {
    // an empty `or` would be vacuously false, which silently kills a reaction
    let error = read(&with_gpr("<fbc:or/>")).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("<or>")),
        "{error:?} does not name the element"
    );
}

#[test]
fn a_refusal_is_one_line_of_prose() {
    // a refusal is the whole product of a refusal, and a hand wrapped literal left runs of
    // spaces in the middle of two of them
    for body in ["<fbc:and/>", "<fbc:listOfObjectives/>"] {
        let ReadError::Xml(message) = read(&with_gpr(body)).unwrap_err() else {
            panic!("{body} is not refused with ReadError::Xml")
        };
        assert!(
            !message.contains("  ") && !message.contains('\n'),
            "the refusal of {body} is not one line of prose: {message:?}"
        );
    }
}

#[test]
fn an_association_with_two_children_is_refused() {
    // the element holds exactly one of and, or, geneProductRef
    let error = read(&with_gpr(
        r#"<fbc:geneProductRef fbc:geneProduct="G_a"/>
           <fbc:geneProductRef fbc:geneProduct="G_b"/>"#,
    ))
    .unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("geneProductAssociation")),
        "{error:?} does not name the association"
    );
}

#[test]
fn a_gene_product_ref_without_a_gene_product_is_refused() {
    let error = read(&with_gpr("<fbc:geneProductRef/>")).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("geneProduct")),
        "{error:?} does not name the attribute"
    );
}

const WITH_USER_CONSTRAINT: &str = r#"
  <fbc:listOfUserDefinedConstraints>
    <fbc:userDefinedConstraint fbc:id="uc" fbc:lowerBound="lb" fbc:upperBound="ub">
      <fbc:listOfUserDefinedConstraintComponents>
        <fbc:userDefinedConstraintComponent fbc:variable="R_PFK"
                                            fbc:coefficient="c" fbc:variableType="linear"/>
      </fbc:listOfUserDefinedConstraintComponents>
    </fbc:userDefinedConstraint>
  </fbc:listOfUserDefinedConstraints>"#;

#[test]
fn user_defined_constraints_are_declared() {
    let fbc = read(&fbc_v3_doc(WITH_USER_CONSTRAINT))
        .unwrap()
        .model
        .fbc
        .unwrap();
    assert!(fbc.has_user_defined_constraints);
}

#[test]
fn a_model_without_user_defined_constraints_declares_none() {
    assert!(
        !read(&fbc_doc(STRICT, ""))
            .unwrap()
            .model
            .fbc
            .unwrap()
            .has_user_defined_constraints
    );
}

#[test]
fn an_empty_list_of_user_defined_constraints_declares_none() {
    // nothing is dropped by reading an empty list as no constraint
    let fbc = read(&fbc_v3_doc("<fbc:listOfUserDefinedConstraints/>"))
        .unwrap()
        .model
        .fbc
        .unwrap();
    assert!(!fbc.has_user_defined_constraints);
}

/// The text of the fixture `name` of `tests/data`.
fn data(name: &str) -> String {
    let path = format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("the fixture '{path}' of the test is not read: {error}"))
}

/// The gene product association of the reaction `reaction` of `model`.
fn gpr<'a>(model: &'a Model, reaction: &str) -> &'a Gpr {
    model
        .reactions
        .iter()
        .find(|r| r.id == reaction)
        .unwrap_or_else(|| panic!("the model has no reaction {reaction}"))
        .gene_product_association
        .as_ref()
        .unwrap_or_else(|| panic!("the reaction {reaction} has no gene product association"))
}

/// Every gene product the associations of `model` name, flattened.
fn refs_of(model: &Model) -> Vec<&str> {
    fn walk<'a>(gpr: &'a Gpr, out: &mut Vec<&'a str>) {
        match gpr {
            Gpr::Ref(id) => out.push(id),
            Gpr::And(children) | Gpr::Or(children) => children.iter().for_each(|c| walk(c, out)),
        }
    }
    let mut out = Vec::new();
    for reaction in &model.reactions {
        if let Some(gpr) = &reaction.gene_product_association {
            walk(gpr, &mut out);
        }
    }
    out
}

#[test]
fn the_e_coli_core_fixture_reads_completely() {
    let model = read(&data("e_coli_core_fbc.xml")).unwrap().model;
    let fbc = model.fbc.as_ref().expect("the fixture declares fbc");
    assert!(fbc.strict);
    assert_eq!(fbc.active_objective.as_deref(), Some("obj"));
    assert_eq!(
        fbc.objectives[0].flux_objectives[0].reaction,
        "R_BIOMASS_Ecoli_core_w_GAM"
    );
    // every reaction of a strict model carries both bounds
    assert!(
        model
            .reactions
            .iter()
            .all(|r| r.lower_flux_bound.is_some() && r.upper_flux_bound.is_some())
    );
    // R_NADH16 is an `and` of subunits, R_TALA an `or` of isozymes
    assert!(matches!(gpr(&model, "R_NADH16"), Gpr::And(_)));
    assert!(matches!(gpr(&model, "R_TALA"), Gpr::Or(_)));
    // every gene named by an association is declared
    let declared: HashSet<&str> = fbc.gene_products.iter().map(|g| g.id.as_str()).collect();
    let undeclared: Vec<&str> = refs_of(&model)
        .into_iter()
        .filter(|r| !declared.contains(r))
        .collect();
    assert!(
        undeclared.is_empty(),
        "undeclared gene products: {undeclared:?}"
    );
}

// --- the findings of the review of the branch ---

#[test]
fn a_quadratic_flux_objective_keeps_its_evidence() {
    // version 3 of the package has `fbc:variableType` and `fbc:reaction2` on a flux objective:
    // a quadratic objective read as a linear one gives an optimum of the wrong problem which
    // looks like an answer, and refusing it is the job of whoever solves the problem, so the
    // reader has to carry what that refusal needs
    let body = r#"<fbc:listOfObjectives fbc:activeObjective="obj">
      <fbc:objective fbc:id="obj" fbc:type="maximize"><fbc:listOfFluxObjectives>
        <fbc:fluxObjective fbc:reaction="R1" fbc:coefficient="1"
                           fbc:variableType="quadratic" fbc:reaction2="R2"/>
      </fbc:listOfFluxObjectives></fbc:objective></fbc:listOfObjectives>"#;
    let fbc = read(&fbc_v3_doc(body)).unwrap().model.fbc.unwrap();
    let fo = &fbc.objectives[0].flux_objectives[0];
    assert_eq!(fo.variable_type, VariableType::Quadratic);
    assert_eq!(fo.reaction2.as_deref(), Some("R2"));
}

#[test]
fn a_flux_objective_is_linear_without_a_variable_type() {
    let fbc = read(&fbc_doc(STRICT, TWO_OBJECTIVES))
        .unwrap()
        .model
        .fbc
        .unwrap();
    let fo = &fbc.objectives[0].flux_objectives[0];
    assert_eq!(fo.variable_type, VariableType::Linear);
    assert_eq!(fo.reaction2, None);
}

#[test]
fn an_unknown_variable_type_is_refused() {
    let body = r#"<fbc:listOfObjectives fbc:activeObjective="obj">
      <fbc:objective fbc:id="obj" fbc:type="maximize"><fbc:listOfFluxObjectives>
        <fbc:fluxObjective fbc:reaction="R1" fbc:coefficient="1" fbc:variableType="cubic"/>
      </fbc:listOfFluxObjectives></fbc:objective></fbc:listOfObjectives>"#;
    let error = read(&fbc_v3_doc(body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("cubic")),
        "{error:?} does not name the type"
    );
}

#[test]
fn a_dangling_gene_product_ref_is_refused() {
    // one typo in a real model: a deletion loop over the declared gene products knocks out
    // every gene it knows, never the one the association names, so the reaction keeps carrying
    // flux and the gene deletion table reports the wild type value - fbc_curation #108 arriving
    // from the document instead of from the code
    let body = format!(
        r#"{GENE_PRODUCTS}<listOfReactions><reaction id="R_TALA" reversible="false">
             <fbc:geneProductAssociation><fbc:or>
               <fbc:geneProductRef fbc:geneProduct="G_typo"/>
               <fbc:geneProductRef fbc:geneProduct="G_b0008"/>
             </fbc:or></fbc:geneProductAssociation>
           </reaction></listOfReactions>"#
    );
    let error = read(&fbc_doc(STRICT, &body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("G_typo")),
        "{error:?} does not name the gene product"
    );
}

#[test]
fn an_association_of_a_model_without_gene_products_is_refused() {
    let body = r#"<listOfReactions><reaction id="R_TALA" reversible="false">
         <fbc:geneProductAssociation>
           <fbc:geneProductRef fbc:geneProduct="G_b0008"/>
         </fbc:geneProductAssociation></reaction></listOfReactions>"#;
    let error = read(&fbc_doc(STRICT, body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("G_b0008")),
        "{error:?} does not name the gene product"
    );
}

#[test]
fn a_list_of_objectives_without_an_active_objective_is_refused() {
    // the model holds objectives and does not say which one it is optimised for; taking the
    // first is wrong as often as it is right, and silently
    let body = r#"<fbc:listOfObjectives>
      <fbc:objective fbc:id="obj" fbc:type="maximize"/>
      <fbc:objective fbc:id="obj_acetate" fbc:type="minimize"/></fbc:listOfObjectives>"#;
    let error = read(&fbc_doc(STRICT, body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("activeObjective")),
        "{error:?} does not name activeObjective"
    );
}

#[test]
fn two_used_fbc_namespaces_are_refused() {
    // which one wins would otherwise be the order of the declarations
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:fbc="{FBC_V2}"
      xmlns:f1="{FBC_V1}" level="3" version="1" fbc:required="false">
  <model id="m" fbc:strict="true">
    <f1:listOfObjectives f1:activeObjective="obj">
      <f1:objective f1:id="obj" f1:type="maximize"/>
    </f1:listOfObjectives>
  </model>
</sbml>"#
    );
    let error = read(&xml).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains(FBC_V1) && m.contains(FBC_V2)),
        "{error:?} does not name both namespaces"
    );
}

#[test]
fn an_unused_fbc_namespace_declaration_is_ignored() {
    // the package a document uses is the one its elements and attributes are in, never the
    // first one somebody declared
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:unused="{FBC_V1}"
      xmlns:fbc="{FBC_V2}" level="3" version="1" fbc:required="false">
  <model id="m" fbc:strict="true">
    <fbc:listOfObjectives fbc:activeObjective="obj">
      <fbc:objective fbc:id="obj" fbc:type="maximize"/>
    </fbc:listOfObjectives>
  </model>
</sbml>"#
    );
    let fbc = read(&xml).unwrap().model.fbc.unwrap();
    assert!(fbc.strict);
    assert_eq!(fbc.objectives.len(), 1);
}

#[test]
fn a_stale_fbc_namespace_leaves_a_core_model_readable() {
    // a declaration nothing uses is not a flux balance model, and a document which read and
    // simulated before must not stop reading
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:fbc="{FBC_V2}"
      level="3" version="1">
  <model id="m"><listOfParameters><parameter id="k" value="1" constant="true"/>
  </listOfParameters></model>
</sbml>"#
    );
    let model = read(&xml).unwrap().model;
    assert!(model.fbc.is_none());
    assert_eq!(model.parameters.len(), 1);
}

#[test]
fn an_fbc_namespace_declared_below_the_model_is_read() {
    // legal XML declares a namespace on the element which uses it
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" level="3" version="1">
  <model id="m">
    <fbc:listOfObjectives xmlns:fbc="{FBC_V1}" fbc:activeObjective="obj">
      <fbc:objective fbc:id="obj" fbc:type="maximize"/>
    </fbc:listOfObjectives>
  </model>
</sbml>"#
    );
    let fbc = read(&xml)
        .unwrap()
        .model
        .fbc
        .expect("the document uses fbc");
    assert_eq!(fbc.objectives.len(), 1);
}

#[test]
fn an_unknown_fbc_version_which_is_required_is_refused() {
    // a URI the reader does not know must not be read as version 1 with `strict` false
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core"
      xmlns:fbc="http://www.sbml.org/sbml/level3/version1/fbc/version9"
      level="3" version="1" fbc:required="true">
  <model id="m"><fbc:listOfObjectives fbc:activeObjective="obj">
    <fbc:objective fbc:id="obj" fbc:type="maximize"/></fbc:listOfObjectives></model>
</sbml>"#;
    assert!(matches!(read(xml), Err(ReadError::Package(_))));
}

#[test]
fn two_gene_product_associations_on_one_reaction_are_refused() {
    // the second one vanished, so the essentiality of a gene was computed from an association
    // the document did not mean
    let body = r#"<listOfReactions><reaction id="R_TALA" reversible="false">
         <fbc:geneProductAssociation>
           <fbc:geneProductRef fbc:geneProduct="G_b0008"/></fbc:geneProductAssociation>
         <fbc:geneProductAssociation>
           <fbc:geneProductRef fbc:geneProduct="G_b2276"/></fbc:geneProductAssociation>
       </reaction></listOfReactions>"#;
    let error = read(&fbc_doc(STRICT, &format!("{GENE_PRODUCTS}{body}"))).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("geneProductAssociation")),
        "{error:?} does not name the element"
    );
}

#[test]
fn two_lists_of_gene_products_are_refused() {
    // a gene product which is not in the list is never knocked out
    let body = r#"<fbc:listOfGeneProducts>
        <fbc:geneProduct fbc:id="G1" fbc:label="g1"/></fbc:listOfGeneProducts>
      <fbc:listOfGeneProducts>
        <fbc:geneProduct fbc:id="G2" fbc:label="g2"/></fbc:listOfGeneProducts>"#;
    let error = read(&fbc_doc(STRICT, body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("listOfGeneProducts")),
        "{error:?} does not name the element"
    );
}

#[test]
fn two_lists_of_objectives_are_refused() {
    let body = r#"<fbc:listOfObjectives fbc:activeObjective="a">
        <fbc:objective fbc:id="a" fbc:type="maximize"/></fbc:listOfObjectives>
      <fbc:listOfObjectives fbc:activeObjective="b">
        <fbc:objective fbc:id="b" fbc:type="minimize"/></fbc:listOfObjectives>"#;
    let error = read(&fbc_doc(STRICT, body)).unwrap_err();
    assert!(
        matches!(&error, ReadError::Xml(m) if m.contains("listOfObjectives")),
        "{error:?} does not name the element"
    );
}
