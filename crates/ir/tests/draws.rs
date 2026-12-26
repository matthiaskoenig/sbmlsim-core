//! The draws of distrib in initial assignments and event assignments: their hidden parameters,
//! their order and the values of their inverse distribution functions.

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
            "trigger of E",
            event(
                &format!("<apply><gt/>{uniform}<cn>0.5</cn></apply>"),
                "",
                "<cn>1</cn>",
            ),
        ),
        (
            "delay of E",
            event(
                "<true/>",
                &format!("<delay><math $>{uniform}</math></delay>"),
                "<cn>1</cn>",
            ),
        ),
        (
            "priority of E",
            event(
                "<true/>",
                &format!("<priority><math $>{uniform}</math></priority>"),
                "<cn>1</cn>",
            ),
        ),
    ];
    for (element, body) in cases {
        let message = error(&body).to_string();
        assert!(message.contains(element), "{element}: {message}");
        assert!(
            message.contains("only in an initial assignment, which draws it once, and in an event")
                && message.contains("the times of its evaluation are not defined"),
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

/// The event `E` of the parameter `x` with the trigger `trigger`, the elements `more` (a delay
/// or a priority) and the assignment of `value` to `x`.
fn event(trigger: &str, more: &str, value: &str) -> String {
    format!(
        r#"{}<listOfEvents><event id="E" useValuesFromTriggerTime="true"><trigger initialValue="false" persistent="true"><math $>{trigger}</math></trigger>{more}<listOfEventAssignments><eventAssignment variable="x"><math $>{value}</math></eventAssignment></listOfEventAssignments></event></listOfEvents>"#,
        parameters(&["x", "s"])
    )
}

#[test]
fn a_draw_of_an_event_assignment_is_one_hidden_parameter_read_where_it_is_drawn() {
    // two draws of one assignment, the second through a function definition
    let function = format!(
        r#"<listOfFunctionDefinitions><functionDefinition id="noise"><math $><lambda><bvar><ci>w</ci></bvar>{}</lambda></math></functionDefinition></listOfFunctionDefinitions>"#,
        draw("normal", &["0", "w"])
    );
    let value = format!(
        "<apply><plus/>{}<apply><ci>noise</ci><ci>s</ci></apply></apply>",
        draw("uniform", &["0", "1"])
    );
    let m = model(&format!("{function}{}", event("<true/>", "", &value)));
    assert_eq!(m.events[0].draws, ["E__x__0", "E__x__1"]);
    assert!(m.draws.is_empty(), "no draw of an initial assignment");
    assert_eq!(
        ids(&m),
        ["x", "s", "distrib__u__E__x__0", "distrib__u__E__x__1"]
    );
    assert_eq!(m.event_draw_parameters(), [2, 3]);
    for hidden in &m.parameters[2..] {
        assert!(hidden.default.is_nan() && !hidden.settable, "{hidden:?}");
    }
    // the value of the assignment is the inverse distribution functions of the two numbers
    let (u0, u1, s) = (
        m.symbol("distrib__u__E__x__0").unwrap(),
        m.symbol("distrib__u__E__x__1").unwrap(),
        m.symbol("s").unwrap(),
    );
    let x = eval(&m.events[0].assignments[0].value, &|symbol| {
        if symbol == u0 {
            0.25
        } else if symbol == u1 {
            0.5
        } else {
            assert_eq!(symbol, s);
            3.0
        }
    });
    assert_eq!(x, 0.25);
    // an event without an id is named by its place in the document
    let unnamed = event("<true/>", "", &draw("uniform", &["0", "1"])).replace(r#" id="E""#, "");
    assert_eq!(model(&unnamed).events[0].draws, ["event0__x__0"]);
    // the draws of the initial assignments keep their parameters before the ones of the events
    let both = model(&format!(
        "{}{}",
        initials(&[initial("s", &draw("uniform", &["0", "1"]))]),
        event("<true/>", "", &draw("uniform", &["0", "1"]))
    ));
    assert_eq!(
        ids(&both),
        [
            "x",
            "s",
            "distrib__u__s__0",
            "distrib__x__s__0",
            "distrib__u__E__x__0"
        ]
    );
    assert_eq!(both.event_draw_parameters(), [4]);
}

#[test]
fn an_id_of_the_model_which_is_the_hidden_parameter_of_a_draw_of_an_event_is_refused() {
    let body = event("<true/>", "", &draw("uniform", &["0", "1"])).replace(
        r#"<parameter id="s" "#,
        r#"<parameter id="distrib__u__E__x__0" "#,
    );
    let message = error(&body).to_string();
    assert!(
        message.contains("distrib__u__E__x__0") && message.contains("event assignment"),
        "{message}"
    );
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

/// The quantiles of scipy at [`US`] of the distributions which the first version did not draw
/// from; a truncated one is the quantile of `F(lower) + u (F(upper) - F(lower))`, of counts
/// with both bounds within.
const US: [f64; 5] = [0.01, 0.3, 0.5, 0.9, 0.999];

#[test]
fn the_quantiles_of_the_other_distributions_are_the_ones_of_scipy() {
    let cases: [(&str, &[&str], [f64; 5]); 21] = [
        (
            "gamma",
            &["2.5", "3"][..],
            [
                0.8314471150924159,
                4.49986219913986,
                6.52719028664329,
                13.854535349671686,
                30.772508478649307,
            ],
        ),
        (
            "gamma",
            &["0.5", "2"][..],
            [
                0.00015708785790970184,
                0.14847186183254538,
                0.454936423119572,
                2.705543454095404,
                10.827566170662733,
            ],
        ),
        (
            "gamma",
            &["1", "2", "3", "6"][..],
            [
                3.0155980638789393,
                3.5306958975438807,
                3.983467805154386,
                5.402505386811313,
                5.993048715954314,
            ],
        ),
        (
            "chisquare",
            &["3.2"][..],
            [
                0.14456762146271263,
                1.5742168371501193,
                2.563592274781625,
                6.564366578976024,
                16.722031973592802,
            ],
        ),
        (
            "chisquare",
            &["2", "2", "8"][..],
            [
                2.0190951251693647,
                2.6711241644458243,
                3.2891196579724062,
                5.8646881106347,
                7.962188614515256,
            ],
        ),
        (
            "cauchy",
            &["2"][..],
            [
                -63.64103190754791,
                -1.453085056010722,
                0.0,
                6.155367074350509,
                636.6176779711003,
            ],
        ),
        (
            "cauchy",
            &["1", "2"][..],
            [
                -62.64103190754791,
                -0.453085056010722,
                1.0,
                7.155367074350509,
                637.6176779711003,
            ],
        ),
        (
            "cauchy",
            &["1", "2", "1.1", "10"][..],
            [
                1.1261269757737467,
                1.9430496552019623,
                2.6881454272713885,
                6.498033972016879,
                9.944980189937109,
            ],
        ),
        (
            "laplace",
            &["2"][..],
            [
                -7.824046010856292,
                -1.0216512475319814,
                0.0,
                3.218875824868201,
                12.429216196844381,
            ],
        ),
        (
            "laplace",
            &["1", "2"][..],
            [
                -6.824046010856292,
                -0.021651247531981443,
                1.0,
                4.218875824868201,
                13.429216196844381,
            ],
        ),
        // an interval above the median, one below it and one around it
        (
            "laplace",
            &["1", "2", "2", "10"][..],
            [
                2.0197306930233268,
                2.6977120638642926,
                3.349994505284272,
                6.300001421200397,
                9.895577768815498,
            ],
        ),
        (
            "laplace",
            &["1", "2", "-3", "0.5"][..],
            [
                -2.9070993770468436,
                -1.2271984688837012,
                -0.5658460602437161,
                0.3275273237512891,
                0.4983468648611562,
            ],
        ),
        (
            "laplace",
            &["1", "2", "-1", "4"][..],
            [
                -0.9248298437449527,
                0.5300144481070077,
                1.1502546703109413,
                3.0210423894748852,
                3.987410394078271,
            ],
        ),
        (
            "rayleigh",
            &["2"][..],
            [
                0.2835536753914707,
                1.6892008618011831,
                2.3548200450309493,
                4.291932052578694,
                7.4338443776996765,
            ],
        ),
        (
            "rayleigh",
            &["2", "3", "5"][..],
            [
                3.01155673539897,
                3.3767366739407265,
                3.6782813046497385,
                4.587784905119961,
                4.994902415383587,
            ],
        ),
        ("bernoulli", &["0.23"][..], [0.0, 0.0, 0.0, 1.0, 1.0]),
        (
            "binomial",
            &["100", "0.2"][..],
            [11.0, 18.0, 20.0, 25.0, 33.0],
        ),
        (
            "binomial",
            &["100", "0.2", "15", "32"][..],
            [15.0, 18.0, 20.0, 25.0, 32.0],
        ),
        ("poisson", &["1.5"][..], [0.0, 1.0, 1.0, 3.0, 6.0]),
        (
            "poisson",
            &["1.5", "2", "18"][..],
            [2.0, 2.0, 2.0, 4.0, 7.0],
        ),
        ("poisson", &["250"][..], [214.0, 242.0, 250.0, 270.0, 300.0]),
    ];
    for (name, args, expected) in cases {
        let math = draw(name, args);
        for (u, want) in US.into_iter().zip(expected) {
            let x = value(&math, u);
            // the median of a symmetric distribution at its location is exact up to the
            // rounding of the location
            let tolerance = 1e-12 * want.abs().max(1.0);
            assert!(
                (x - want).abs() <= tolerance,
                "{name}{args:?} at {u}: {x}, not {want}"
            );
        }
    }
}

#[test]
fn the_other_truncated_draws_stay_within_their_bounds() {
    for u in [2f64.powi(-53), 0.5, 1.0 - 2f64.powi(-53)] {
        for (math, lower, upper) in [
            (draw("gamma", &["2", "3", "1", "4"]), 1.0, 4.0),
            (draw("gamma", &["2", "3", "-1", "inf"]), 0.0, f64::INFINITY),
            // far in the upper tail, where the mass of the lower one cancels
            (draw("gamma", &["2", "1", "60", "61"]), 60.0, 61.0),
            (draw("chisquare", &["3", "0.5", "2"]), 0.5, 2.0),
            (draw("cauchy", &["0", "1", "-2", "3"]), -2.0, 3.0),
            (
                draw("cauchy", &["0", "1", "-inf", "0"]),
                f64::NEG_INFINITY,
                0.0,
            ),
            (draw("laplace", &["0", "1", "40", "41"]), 40.0, 41.0),
            (draw("laplace", &["0", "1", "-41", "-40"]), -41.0, -40.0),
            (
                draw("laplace", &["0", "1", "-inf", "inf"]),
                f64::NEG_INFINITY,
                f64::INFINITY,
            ),
            (draw("rayleigh", &["1", "9", "10"]), 9.0, 10.0),
            (draw("rayleigh", &["1", "-1", "inf"]), 0.0, f64::INFINITY),
            (draw("binomial", &["10", "0.5", "2.5", "7.5"]), 3.0, 7.0),
            (draw("binomial", &["10", "0.5", "-inf", "inf"]), 0.0, 10.0),
            (draw("poisson", &["3", "1", "4"]), 1.0, 4.0),
            (draw("poisson", &["3", "-inf", "inf"]), 0.0, f64::INFINITY),
        ] {
            let x = value(&math, u);
            assert!(x >= lower && x <= upper, "{math} at {u}: {x}");
        }
    }
    // a narrow interval far in a tail keeps its precision: the median of it is inside
    let far = value(&draw("gamma", &["2", "1", "60", "61"]), 0.5);
    assert!(far > 60.3 && far < 60.45, "{far}");
    let far = value(&draw("laplace", &["0", "1", "40", "41"]), 0.5);
    assert!(
        (far - (40.0 - (0.5 * (1.0 + (-1f64).exp())).ln())).abs() < 1e-12,
        "{far}"
    );
    // an interval without mass, bounds in the wrong order, no count between the bounds, a
    // scale which is not positive and a probability which is none give no number
    for math in [
        draw("gamma", &["2", "3", "4", "1"]),
        draw("gamma", &["2", "-3"]),
        draw("gamma", &["-2", "3"]),
        draw("chisquare", &["-1"]),
        draw("cauchy", &["0", "-1"]),
        draw("cauchy", &["0", "1", "3", "2"]),
        draw("laplace", &["0", "0"]),
        draw("laplace", &["0", "1", "3", "2"]),
        draw("rayleigh", &["-1"]),
        draw("rayleigh", &["1", "3", "2"]),
        draw("rayleigh", &["1", "-3", "-2"]),
        draw("bernoulli", &["1.5"]),
        draw("binomial", &["10.5", "0.5"]),
        draw("binomial", &["10", "1.5"]),
        draw("binomial", &["10", "0.5", "2.2", "2.8"]),
        draw("binomial", &["10", "0.5", "11", "12"]),
        draw("poisson", &["-1"]),
        draw("poisson", &["3", "4", "2"]),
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
