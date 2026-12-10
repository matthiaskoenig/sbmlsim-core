//! The draws of distrib in initial assignments: their hidden parameters, their order and the
//! values of their inverse distribution functions.

use sbmlsim_ir::eval::eval;
use sbmlsim_ir::{CompileError, Expr, Model, Symbol, build};

const MATH: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;

/// A document of SBML Level 3 Version 2 around the content of a model; `$` in `body` is the
/// MathML namespace declaration.
fn doc(body: &str) -> sbmlsim_sbml::Document {
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">{}</model></sbml>"#,
        body.replace('$', MATH)
    );
    sbmlsim_sbml::read(&xml).unwrap()
}

fn model(body: &str) -> Model {
    build(&doc(body)).unwrap()
}

fn error(body: &str) -> CompileError {
    build(&doc(body)).unwrap_err()
}

/// The csymbol of the distribution `name` of distrib applied to the MathML `args`.
fn draw(name: &str, args: &[&str]) -> String {
    let args: String = args.iter().map(|a| arg(a)).collect();
    format!(
        r#"<apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/distrib/{name}">{name}</csymbol>{args}</apply>"#
    )
}

/// A number as `<cn>`, an id as `<ci>`, infinity as `<infinity/>` and minus infinity.
fn arg(a: &str) -> String {
    match a {
        "inf" => "<infinity/>".to_string(),
        "-inf" => "<apply><minus/><infinity/></apply>".to_string(),
        _ if a.parse::<f64>().is_ok() => format!("<cn>{a}</cn>"),
        _ => format!("<ci>{a}</ci>"),
    }
}

fn parameters(ids: &[&str]) -> String {
    let list: String = ids
        .iter()
        .map(|id| format!(r#"<parameter id="{id}" value="1" constant="false"/>"#))
        .collect();
    format!("<listOfParameters>{list}</listOfParameters>")
}

fn initial(symbol: &str, math: &str) -> String {
    format!(r#"<initialAssignment symbol="{symbol}"><math $>{math}</math></initialAssignment>"#)
}

fn initials(assignments: &[String]) -> String {
    format!(
        "<listOfInitialAssignments>{}</listOfInitialAssignments>",
        assignments.concat()
    )
}

fn ids(m: &Model) -> Vec<&str> {
    m.parameters.iter().map(|p| p.id.as_str()).collect()
}

/// The position in the initial evaluations of the assignment of `id`.
fn position(m: &Model, id: &str) -> usize {
    let symbol = m.symbol(id).unwrap();
    m.initial.iter().position(|a| a.target == symbol).unwrap()
}

/// The expression of the initial evaluation of `id`.
fn assignment<'m>(m: &'m Model, id: &str) -> &'m Expr {
    &m.initial[position(m, id)].expr
}

#[test]
fn a_draw_becomes_two_hidden_parameters() {
    let m = model(&format!(
        "{}{}",
        parameters(&["p"]),
        initials(&[initial("p", &draw("uniform", &["0", "1"]))])
    ));
    assert_eq!(ids(&m), ["p", "distrib__u__p__0", "distrib__x__p__0"]);
    assert_eq!(m.draws, ["p__0"]);
    let x = m.symbol("distrib__x__p__0").unwrap();
    assert_eq!(assignment(&m, "p"), &Expr::Symbol(x));
    assert!(position(&m, "distrib__x__p__0") < position(&m, "p"));
    for id in ["distrib__u__p__0", "distrib__x__p__0"] {
        let p = &m.parameters[ids(&m).iter().position(|p| *p == id).unwrap()];
        assert!(p.settable, "{id}");
    }
    // they are no selection of the model: a host does not offer them by default
    assert!(m.selections.iter().all(|s| !s.id.starts_with("distrib__")));
}

#[test]
fn the_draws_of_an_assignment_count_in_pre_order() {
    let m = model(&format!(
        "{}{}",
        parameters(&["p"]),
        initials(&[initial(
            "p",
            &format!(
                "<apply><plus/>{}{}</apply>",
                draw("normal", &["0", "1"]),
                draw("uniform", &["0", "1"])
            )
        )])
    ));
    assert_eq!(m.draws, ["p__0", "p__1"]);
    // the first is the normal one: its value at u = 0.5 is its mean 0, the uniform one's 0.5
    let read = |u: f64| {
        move |s: Symbol| {
            if s == Symbol::Param(1) || s == Symbol::Param(3) {
                u
            } else {
                1.0
            }
        }
    };
    assert_eq!(ids(&m)[1], "distrib__u__p__0");
    assert_eq!(eval(assignment(&m, "distrib__x__p__0"), &read(0.5)), 0.0);
    assert_eq!(eval(assignment(&m, "distrib__x__p__1"), &read(0.5)), 0.5);
    // a draw in the arguments of a draw comes after it
    let m = model(&format!(
        "{}{}",
        parameters(&["q"]),
        initials(&[initial(
            "q",
            &format!(
                r#"<apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/distrib/uniform">uniform</csymbol><cn>0</cn>{}</apply>"#,
                draw("exponential", &["1"])
            )
        )])
    ));
    assert_eq!(m.draws, ["q__0", "q__1"]);
    let outer = assignment(&m, "distrib__x__q__0");
    let inner = m.symbol("distrib__x__q__1").unwrap();
    assert!(outer.symbols().contains(&inner), "{outer:?}");
}

#[test]
fn a_drawing_function_called_twice_draws_twice() {
    let function = format!(
        r#"<listOfFunctionDefinitions><functionDefinition id="noise"><math $><lambda><bvar><ci>s</ci></bvar>{}</lambda></math></functionDefinition></listOfFunctionDefinitions>"#,
        draw("normal", &["0", "s"])
    );
    let m = model(&format!(
        "{function}{}{}",
        parameters(&["p"]),
        initials(&[initial(
            "p",
            "<apply><plus/><apply><ci>noise</ci><cn>1</cn></apply><apply><ci>noise</ci><cn>2</cn></apply></apply>"
        )])
    ));
    assert_eq!(m.draws, ["p__0", "p__1"]);
    let x = |id: &str| Expr::Symbol(m.symbol(id).unwrap());
    assert_eq!(
        assignment(&m, "p"),
        &Expr::apply(
            sbmlsim_ir::Op::Plus,
            vec![x("distrib__x__p__0"), x("distrib__x__p__1")]
        )
    );
}

#[test]
fn a_draw_reads_a_symbol_of_another_initial_assignment() {
    // `k` is written after `p`, and is set first all the same
    let m = model(&format!(
        "{}{}",
        parameters(&["p", "k"]),
        initials(&[
            initial("p", &draw("uniform", &["0", "k"])),
            initial("k", "<cn>2</cn>"),
        ])
    ));
    assert!(position(&m, "k") < position(&m, "distrib__x__p__0"));
    assert!(position(&m, "distrib__x__p__0") < position(&m, "p"));
}

#[test]
fn a_draw_outside_an_initial_assignment_is_refused() {
    let uniform = draw("uniform", &["0", "1"]);
    let compartment = r#"<listOfCompartments><compartment id="C" size="1" constant="true"/></listOfCompartments>"#;
    let cases = [
        (
            "rateRule #0 (x)",
            format!(
                r#"{}<listOfRules><rateRule variable="x"><math $>{uniform}</math></rateRule></listOfRules>"#,
                parameters(&["x"])
            ),
        ),
        (
            "assignmentRule #0 (x)",
            format!(
                r#"{}<listOfRules><assignmentRule variable="x"><math $>{uniform}</math></assignmentRule></listOfRules>"#,
                parameters(&["x"])
            ),
        ),
        (
            "R",
            format!(
                r#"{compartment}<listOfSpecies><species id="S" compartment="C" initialAmount="1" hasOnlySubstanceUnits="true" boundaryCondition="false" constant="false"/></listOfSpecies>
<listOfReactions><reaction id="R" reversible="false"><listOfReactants><speciesReference species="S" stoichiometry="1" constant="true"/></listOfReactants><kineticLaw><math $>{uniform}</math></kineticLaw></reaction></listOfReactions>"#
            ),
        ),
        (
            "eventAssignment #0 (x) of E",
            format!(
                r#"{}<listOfEvents><event id="E" useValuesFromTriggerTime="true"><trigger initialValue="false" persistent="true"><math $><true/></math></trigger><listOfEventAssignments><eventAssignment variable="x"><math $>{uniform}</math></eventAssignment></listOfEventAssignments></event></listOfEvents>"#,
                parameters(&["x"])
            ),
        ),
    ];
    for (element, body) in cases {
        let message = error(&body).to_string();
        assert!(message.contains(element), "{element}: {message}");
        assert!(
            message.contains("only in an initial assignment"),
            "{element}: {message}"
        );
        assert!(message.contains("uniform"), "{element}: {message}");
    }
    // a function which draws, called from an initial assignment and from a rate rule: the rule
    let function = format!(
        r#"<listOfFunctionDefinitions><functionDefinition id="noise"><math $><lambda><bvar><ci>s</ci></bvar>{}</lambda></math></functionDefinition></listOfFunctionDefinitions>"#,
        draw("normal", &["0", "s"])
    );
    let call = "<apply><ci>noise</ci><cn>1</cn></apply>";
    let message = error(&format!(
        r#"{function}{}{}<listOfRules><rateRule variable="x"><math $>{call}</math></rateRule></listOfRules>"#,
        parameters(&["p", "x"]),
        initials(&[initial("p", call)])
    ))
    .to_string();
    assert!(message.contains("rateRule #0 (x)"), "{message}");
}

/// The value of the draw of `math` of an initial assignment at the uniform number `u`.
fn value(math: &str, u: f64) -> f64 {
    let m = model(&format!(
        "{}{}",
        parameters(&["p"]),
        initials(&[initial("p", math)])
    ));
    let at = m.symbol("distrib__u__p__0").unwrap();
    eval(assignment(&m, "distrib__x__p__0"), &|s| {
        assert_eq!(s, at, "the draw reads only its number");
        u
    })
}

#[test]
fn the_inverse_cdfs_evaluate_to_their_values() {
    assert_eq!(value(&draw("uniform", &["2", "4"]), 0.25), 2.5);
    assert_eq!(value(&draw("normal", &["1", "2"]), 0.5), 1.0);
    assert_eq!(value(&draw("lognormal", &["0", "1"]), 0.5), 1.0);
    let u = 1.0 - (-1f64).exp();
    assert!((value(&draw("exponential", &["2"]), u) - 0.5).abs() < 1e-15);
    // a narrow interval far in the upper tail keeps its precision
    let far = value(&draw("normal", &["0", "1", "5", "inf"]), 0.5);
    assert!(far.is_finite() && far > 5.0 && far < 5.3, "{far}");
    let far = value(&draw("normal", &["0", "1", "30", "30.1"]), 0.5);
    assert!(far > 30.0 && far < 30.1, "{far}");
    // and one in the lower tail
    let low = value(&draw("normal", &["0", "1", "-30.1", "-30"]), 0.5);
    assert!(low > -30.1 && low < -30.0, "{low}");
    // infinite bounds are no bounds
    assert_eq!(value(&draw("normal", &["1", "2", "-inf", "inf"]), 0.5), 1.0);
    // the truncated forms stay within their bounds at the extremes of u
    for u in [2f64.powi(-53), 0.5, 1.0 - 2f64.powi(-53)] {
        for (math, lower, upper) in [
            (draw("normal", &["0", "1", "-1", "1"]), -1.0, 1.0),
            (draw("lognormal", &["0", "1", "0.5", "2"]), 0.5, 2.0),
            (draw("exponential", &["2", "1", "3"]), 1.0, 3.0),
            (draw("exponential", &["2", "-1", "inf"]), 0.0, f64::INFINITY),
        ] {
            let x = value(&math, u);
            assert!(x >= lower && x <= upper, "{math} at {u}: {x}");
        }
    }
    // the truncated exponential is memoryless: exponential(r, a, inf) is a + exponential(r)
    let shifted = value(&draw("exponential", &["2", "1", "inf"]), u);
    assert!((shifted - 1.5).abs() < 1e-15, "{shifted}");
    // a truncated lognormal on its whole support is the lognormal
    let whole = value(&draw("lognormal", &["0", "1", "0", "inf"]), 0.5);
    assert!((whole - 1.0).abs() < 1e-15, "{whole}");
    // an interval without mass, or bounds in the wrong order, give no number
    for math in [
        draw("normal", &["0", "1", "2", "1"]),
        draw("normal", &["0", "1", "1", "1"]),
        draw("normal", &["0", "1", "40", "41"]),
        draw("lognormal", &["0", "1", "3", "2"]),
        draw("exponential", &["1", "3", "2"]),
    ] {
        assert!(value(&math, 0.5).is_nan(), "{math}");
    }
}

#[test]
fn an_id_of_the_model_which_is_a_hidden_parameter_of_a_draw_is_refused() {
    // the model's own `distrib__u__p__0` would take the value of the request, the hidden one
    // of the draw stay NaN
    for id in ["distrib__u__p__0", "distrib__x__p__0"] {
        let message = error(&format!(
            "{}{}",
            parameters(&["p", id]),
            initials(&[initial("p", &draw("uniform", &["0", "1"]))])
        ))
        .to_string();
        assert!(
            message.contains(id) && message.contains("p__0"),
            "{message}"
        );
    }
    // an id of the prefix of no draw of the model is an id as any
    let m = model(&format!(
        "{}{}",
        parameters(&["p", "distrib__u__q__0"]),
        initials(&[initial("p", &draw("uniform", &["0", "1"]))])
    ));
    assert_eq!(
        ids(&m),
        [
            "p",
            "distrib__u__q__0",
            "distrib__u__p__0",
            "distrib__x__p__0"
        ]
    );
}
