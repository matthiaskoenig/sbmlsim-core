//! Cycles use instantaneous values, separate derivative nodes and local scope.
use sbmlsim_utils::{
    build,
    validate::{MAX_FINDINGS, validate},
};
use serde_json::{Value, json};

fn codes(extra: Value) -> Vec<u32> {
    let mut definition = json!({"id":"m","time_units":"second","extent_units":"mole","parameters":[
        {"id":"x","constant":false,"units":"dimensionless","value":1},
        {"id":"y","constant":false,"units":"dimensionless","value":1}]});
    definition
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let xml = build::write(&serde_json::from_value(definition).unwrap()).unwrap();
    validate(&xml)
        .unwrap()
        .findings
        .into_iter()
        .map(|x| x.code)
        .collect()
}

#[test]
fn value_graph_and_local_shadowing() {
    assert_eq!(
        codes(json!({"assignments":[{"symbol":"x","math":"y"}],
        "rules":[{"kind":"assignment","variable":"y","math":"x"}]})),
        [20906]
    );
    assert_eq!(
        codes(json!({"reactions":[{"id":"R","math":"x"}],
        "rules":[{"kind":"assignment","variable":"x","math":"R"}]})),
        [20906]
    );
    let local = codes(
        json!({"reactions":[{"id":"R","math":"x","local_parameters":[
        {"id":"x","value":1,"units":"katal"}]}],
        "rules":[{"kind":"assignment","variable":"x","math":"R"}]}),
    );
    assert!(local.contains(&81121));
    assert!(!local.contains(&20906));
}

#[test]
fn ordinary_feedback_is_not_a_derivative_cycle() {
    let rate = |variable: &str, math: &str| json!({"kind":"rate","variable":variable,"math":math});
    let derivative = |x: &str| {
        format!(
            r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/rateOf">rateOf</csymbol><ci>{x}</ci></apply></math>"#
        )
    };
    let feedback = codes(json!({"rules":[rate("x","y"),rate("y","x")]}));
    assert!(!feedback.iter().any(|c| matches!(c, 20906 | 20912)));
    assert_eq!(
        codes(json!({"rules":[rate("x",&derivative("y")),rate("y",&derivative("x"))]})),
        [20912]
    );
    assert!(
        codes(json!({"rules":[rate("x",&derivative("y")),
        {"kind":"assignment","variable":"y","math":"x"}]}))
        .contains(&10224)
    );
}

#[test]
fn lambda_scope_recursion_and_arity() {
    let f = |id: &str, math: &str| json!({"id":id,"arguments":["a"],"math":math});
    assert_eq!(
        codes(json!({"functions":[f("f","g(a)"),f("g","f(a)")]})),
        [20303]
    );
    assert!(codes(json!({"functions":[f("f","g(a)"),f("g","a")]})).is_empty());
    assert!(codes(json!({"functions":[f("f","a+x")]})).contains(&20304));
    assert!(
        codes(json!({"functions":[f("f","a")],"rules":[
        {"kind":"assignment","variable":"x","math":"f(y,y)"}]}))
        .contains(&10219)
    );
}

#[test]
fn long_chain_uses_no_recursive_graph_walk() {
    let n = 10000;
    let parameters: Vec<_> = (0..n)
        .map(|i| json!({"id":format!("x{i}"),"units":"second","constant":false}))
        .collect();
    let rules:Vec<_>=(0..n).map(|i|json!({"kind":"assignment","variable":format!("x{i}"),"math":format!("x{}",(i+1)%n)})).collect();
    assert_eq!(
        codes(json!({"parameters":parameters,"rules":rules})),
        [20906]
    );
}

#[test]
fn late_errors_survive_a_flood_of_warnings() {
    let parameters: Vec<_> = (0..MAX_FINDINGS + 7)
        .map(|i| json!({"id":format!("x{i}"),"units":"second"}))
        .collect();
    let found = codes(
        json!({"parameters":parameters,"rules":[{"kind":"assignment","variable":"bad","math":"x0"}]}),
    );
    assert_eq!(found.len(), MAX_FINDINGS);
    assert!(found.contains(&20901));
}

#[test]
fn species_reference_ids_do_not_cause_a_shadow_warning() {
    let found = codes(json!({
        "compartments":[{"id":"cell","size":1,"units":"litre","spatial_dimensions":3}],
        "species":[{"id":"s","compartment":"cell","substance_units":"mole","initial_amount":1}],
        "reactions":[{"id":"R","math":"stoich","reactants":[{"species":"s","id":"stoich"}],
                      "local_parameters":[{"id":"stoich","units":"katal","value":2}]}]}));
    assert!(!found.contains(&81121));
}
