//! Regression cases from default libSBML 5.22 Level 3 infix parsing.
use sbmlsim_utils::{
    Error, build,
    formula::{Scope, mathml},
};
use serde_json::json;

fn body(text: &str) -> String {
    let xml = mathml(text, &[]).unwrap();
    roxmltree::Document::parse(&xml).unwrap();
    xml.split_once('>')
        .unwrap()
        .1
        .strip_suffix("</math>")
        .unwrap()
        .to_string()
}

#[test]
fn precedence_and_associativity() {
    assert_eq!(
        body("-a^b^c"),
        "<apply><minus/><apply><power/><ci> a </ci><apply><power/><ci> b </ci><ci> c </ci></apply></apply></apply>"
    );
    assert_eq!(
        body("a || b && c"),
        "<apply><and/><apply><or/><ci> a </ci><ci> b </ci></apply><ci> c </ci></apply>"
    );
    assert_eq!(
        body("a < b <= c"),
        "<apply><and/><apply><lt/><ci> a </ci><ci> b </ci></apply><apply><leq/><ci> b </ci><ci> c </ci></apply></apply>"
    );
    assert_eq!(body("a < b < c"), body("lt(a,b,c)"));
    assert_eq!(body("a != b <> c"), body("and(neq(a,b),neq(b,c))"));
    assert_eq!(body("a && and()"), body("and(a,and())"));
    assert_eq!(
        body("x % y"),
        body("piecewise(x - y * ceil(x/y), xor(x < 0, y < 0), x - y * floor(x/y))")
    );
}

#[test]
fn literal_types_and_units() {
    assert_eq!(body("(1/2)"), "<cn type=\"rational\"> 1 <sep/> 2 </cn>");
    assert_eq!(body("(1 / 2)"), body("divide(1,2)"));
    assert_eq!(body("(-3/0)"), body("-INF"));
    assert_eq!(body("(0/0)"), body("NaN"));
    for version in [1, 2] {
        let xml = Scope::default()
            .mathml("1e-2mole + (1/3) second", &[], None, version)
            .unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let ns = format!("http://www.sbml.org/sbml/level3/version{version}/core");
        let numbers = doc
            .descendants()
            .filter(|n| n.has_tag_name("cn"))
            .map(|n| (n.attribute("type"), n.attribute((ns.as_str(), "units"))))
            .collect::<Vec<_>>();
        assert_eq!(
            numbers,
            vec![
                (Some("e-notation"), Some("mole")),
                (Some("rational"), Some("second"))
            ]
        );
    }
}

#[test]
fn special_symbols_and_aliases() {
    assert_eq!(body("LOG(x)"), body("log(10,x)"));
    assert_eq!(body("sqrt(x)"), body("root(2,x)"));
    assert_eq!(body("asinh(x) + sqr(y)"), body("arcsinh(x) + pow(y,2)"));
    let xml = body("piecewise(delay(x,2),time>2,rateOf(y)*avogadro)");
    for symbol in ["delay", "time", "rateOf", "avogadro"] {
        assert!(xml.contains(&format!("symbols/{symbol}\"")));
    }
    assert!(body("normal(1,2)").contains("symbols/distrib/normal"));
    assert!(body("custom(x)").contains("<apply><ci> custom </ci>"));
    assert!(
        body("lambda(pi,pi*2)").contains("<bvar><ci> pi </ci></bvar><apply><times/><ci> pi </ci>")
    );
}

#[test]
fn build_resolves_variables_calls_arguments_and_local_scope() {
    let model: build::Model = serde_json::from_value(json!({
        "id":"m","level3_formulas":true,
        "parameters":[{"id":"pi","value":2},{"id":"out","constant":false}],
        "functions":[{"id":"cos","arguments":["avogadro"],"math":"avogadro+1"}],
        "rules":[{"kind":"assignment","variable":"out","math":"cos(pi)+COS(PI)+time"}],
        "reactions":[{"id":"r","math":"time+pi","local_parameters":[{"id":"time","value":3}]}]
    }))
    .unwrap();
    let xml = build::write(&model).unwrap();
    assert!(xml.contains("<bvar><ci> avogadro </ci></bvar><apply><plus/><ci> avogadro </ci>"));
    assert!(xml.contains("<apply><ci> cos </ci><ci> pi </ci></apply><apply><cos/><pi/></apply>"));
    assert!(xml.contains("<plus/><ci> time </ci><ci> pi </ci>"));
    assert_eq!(xml.matches("symbols/time").count(), 1);
}

#[test]
fn malformed_and_excessive_inputs_return_errors() {
    for text in [
        "",
        "x +",
        "a <",
        "a=1",
        "f(,)",
        "x ** y",
        "(a+b",
        "sin()",
        "log(1,2,3)",
        "rateOf(time)",
        "rateOf(x+1)",
        "<ci/>",
        "x & y",
        "1a 2",
        "x)",
        "λ",
    ] {
        assert!(mathml(text, &[]).is_err(), "{text}");
    }
    for text in [
        "x".repeat(65537),
        format!("{}x", "!".repeat(2000)),
        format!("{}x", "x-".repeat(5000)),
        format!("{}x", "x%".repeat(12)),
    ] {
        assert!(matches!(mathml(&text, &[]), Err(Error::Limit(_))));
    }
    let xml = mathml(&format!("{}x", "x+".repeat(5000)), &[]).unwrap();
    assert_eq!(xml.matches("<plus/>").count(), 1);
}

#[test]
fn explicit_function_lambda_is_wrapped_only_once() {
    let write = |arguments: Vec<&str>| {
        let model: build::Model = serde_json::from_value(json!({
            "id":"m","level3_formulas":true,
            "functions":[{"id":"f","arguments":arguments,"math":"lambda(x,y,x+y)"}]
        }))
        .unwrap();
        build::write(&model)
    };
    let xml = write(vec![]).unwrap();
    assert_eq!(xml.matches("<lambda>").count(), 1);
    assert_eq!(xml.matches("<bvar>").count(), 2);
    assert!(write(vec!["z"]).is_err());
}
