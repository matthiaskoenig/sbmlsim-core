//! `exp`, `log` and `pow` of mathlib as C (`sbmlsim_mathlib::arm::c_source`, which the C target
//! calls) give the bits of mathlib in Rust, the bits of `mathlib.wasm`, compiled with the flags
//! of the C target (`-march=native`, so with fused multiply adds available on a processor which
//! has them, and `-ffp-contract=off`).

use sbmlsim_c::Library;
use sbmlsim_mathlib::f;

/// A deterministic generator of 64-bit values (splitmix64).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// A uniform value in `[a, b)`.
    fn uniform(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }
}

type Unary = unsafe extern "C" fn(f64) -> f64;
type Binary = unsafe extern "C" fn(f64, f64) -> f64;

/// The same bits, or both NaN.
fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

#[test]
fn exp_log_and_pow_of_c_give_the_bits_of_mathlib() {
    let source = format!(
        "#include <math.h>\n{}\n\
         double t_exp_of(double x) {{ return t_exp(x); }}\n\
         double t_log_of(double x) {{ return t_log(x); }}\n\
         double t_pow_of(double x, double y) {{ return t_pow(x, y); }}\n",
        sbmlsim_mathlib::arm::c_source("t_")
    );
    let library = Library::build(&source).unwrap();
    // SAFETY: the functions of the source above, of these signatures
    let (exp, log, pow) = unsafe {
        (
            library.symbol::<Unary>("t_exp_of").unwrap(),
            library.symbol::<Unary>("t_log_of").unwrap(),
            library.symbol::<Binary>("t_pow_of").unwrap(),
        )
    };
    let specials = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.5,
        2.0,
        -2.0,
        3.0,
        -3.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        f64::MIN_POSITIVE,
        f64::MIN_POSITIVE / 7.0,
        f64::MAX,
        -f64::MAX,
        f64::EPSILON,
        709.782712893384,
        -745.1332191019411,
        -708.3964185322641,
        1e-300,
        1e300,
        0.9999999999999999,
        1.0000000000000002,
    ];
    let mut random = Random(0x5eed);
    let mut xs: Vec<f64> = specials.to_vec();
    for _ in 0..200_000 {
        xs.push(f64::from_bits(random.next()));
        xs.push(random.uniform(-760.0, 760.0));
        xs.push(random.uniform(0.9, 1.1));
        xs.push(random.uniform(0.0, 1e4));
        xs.push(random.uniform(0.0, 1.0) * f64::MIN_POSITIVE);
    }
    for &x in &xs {
        // SAFETY: a pure function of doubles
        let (e, l) = unsafe { (exp(x), log(x)) };
        assert!(same(e, f::math_exp(x)), "exp({x:e}) = {e:e}");
        assert!(same(l, f::math_log(x)), "log({x:e}) = {l:e}");
    }
    let mut pairs: Vec<(f64, f64)> = Vec::new();
    for &x in &specials {
        for &y in &specials {
            pairs.push((x, y));
        }
    }
    for _ in 0..200_000 {
        pairs.push((f64::from_bits(random.next()), f64::from_bits(random.next())));
        pairs.push((random.uniform(0.0, 1e3), random.uniform(-10.0, 10.0)));
        pairs.push((
            random.uniform(-1e3, 0.0),
            (random.next() % 41) as f64 - 20.0,
        ));
        pairs.push((random.uniform(0.0, 4.0), random.uniform(-400.0, 400.0)));
        pairs.push((random.uniform(0.0, 1e-300), random.uniform(-2.0, 2.0)));
        pairs.push((random.uniform(0.0, 1e3), 0.5));
    }
    for &(x, y) in &pairs {
        // SAFETY: a pure function of doubles
        let p = unsafe { pow(x, y) };
        assert!(same(p, f::math_pow(x, y)), "pow({x:e}, {y:e}) = {p:e}");
    }
}

/// The arguments of a unary function: the specials, random bit patterns, and uniform values
/// in each of `ranges`.
fn arguments(random: &mut Random, ranges: &[(f64, f64)], n: usize) -> Vec<f64> {
    let mut xs = vec![
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.5,
        -0.5,
        2.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        f64::MIN_POSITIVE,
        f64::MIN_POSITIVE / 7.0,
        -f64::MIN_POSITIVE / 3.0,
        f64::MAX,
        -f64::MAX,
        f64::EPSILON,
        1e-300,
        1e300,
        0.9999999999999999,
        1.0000000000000002,
        709.782712893384,
        -745.1332191019411,
        -708.3964185322641,
        22.0,
        28.0,
        6.0,
    ];
    for _ in 0..n {
        xs.push(f64::from_bits(random.next()));
        for &(a, b) in ranges {
            xs.push(random.uniform(a, b));
        }
    }
    xs
}

/// The functions of libm as C (`sbmlsim_mathlib::libm_c::c_source`, which the C target calls)
/// give the bits of mathlib in Rust, the bits of `mathlib.wasm`: the trigonometric functions
/// on the paths of their argument reduction (near multiples of pi/2, the medium and the large
/// arguments), the hyperbolic ones, `log1p`, `expm1`, `erf`, `erfc` and the `exp` and `log` of
/// libm.
#[test]
fn the_functions_of_libm_in_c_give_the_bits_of_mathlib() {
    let names = [
        "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "log1p", "expm1",
        "erf", "erfc", "libm_exp", "libm_log",
    ];
    let mut source = format!(
        "#include <math.h>\n{}\n",
        sbmlsim_mathlib::libm_c::c_source("t_")
    );
    for name in names {
        source.push_str(&format!(
            "double t_{name}_of(double x) {{ return t_{name}(x); }}\n"
        ));
    }
    let library = Library::build(&source).unwrap();
    let rust: [fn(f64) -> f64; 15] = [
        f::math_sin,
        f::math_cos,
        f::math_tan,
        f::math_asin,
        f::math_acos,
        f::math_atan,
        f::math_sinh,
        f::math_cosh,
        f::math_tanh,
        f::math_log1p,
        f::math_expm1,
        libm::erf,
        libm::erfc,
        libm::exp,
        libm::log,
    ];
    let mut random = Random(0x11b3);
    // near multiples of pi/2, where the reduction cancels, and the medium and large arguments
    let mut trig = arguments(
        &mut random,
        &[
            (-4.0, 4.0),
            (-40.0, 40.0),
            (-1e6, 1e6),
            (-1e9, 1e9),
            (1e9, 1e22),
            (1e22, 1e308),
        ],
        40_000,
    );
    let half_pi = std::f64::consts::FRAC_PI_2;
    for k in -4000i32..=4000 {
        let x = f64::from(k) * half_pi;
        let mut bits = x.to_bits();
        for _ in 0..8 {
            trig.push(f64::from_bits(bits));
            bits = bits.wrapping_add(1);
        }
        trig.push(x - 1e-12);
    }
    for e in 20..1024 {
        let x = 2f64.powi(e);
        trig.push(x * 1.000_000_1);
        trig.push(-x * std::f64::consts::PI);
    }
    let unit = arguments(
        &mut random,
        &[(-1.0, 1.0), (-1e-8, 1e-8), (0.97, 1.0)],
        100_000,
    );
    let wide = arguments(
        &mut random,
        &[(-2.0, 2.0), (-30.0, 30.0), (-720.0, 720.0), (-1e-9, 1e-9)],
        100_000,
    );
    let positive = arguments(
        &mut random,
        &[(-1.0, 1.0), (0.0, 10.0), (0.0, 1e6), (0.0, 1e-300)],
        100_000,
    );
    let normal = arguments(
        &mut random,
        &[(-1.0, 1.0), (-7.0, 7.0), (-30.0, 30.0)],
        100_000,
    );
    for (k, name) in names.iter().enumerate() {
        // SAFETY: the function of the source above, of this signature
        let c = unsafe { library.symbol::<Unary>(&format!("t_{name}_of")).unwrap() };
        let xs = match *name {
            "sin" | "cos" | "tan" => &trig,
            "asin" | "acos" | "atan" => &unit,
            "log1p" | "libm_log" => &positive,
            "erf" | "erfc" => &normal,
            _ => &wide,
        };
        let mut checked = 0;
        for &x in xs.iter().chain(&wide) {
            // SAFETY: a pure function of doubles
            let got = unsafe { c(x) };
            let want = rust[k](x);
            assert!(
                same(got, want),
                "{name}({x:e} = {:#018x}) = {got:e}, mathlib {want:e}",
                x.to_bits()
            );
            checked += 1;
        }
        assert!(checked > 400_000, "{name}: {checked}");
    }
}

/// A chain of `n` species of Hill kinetics (`pow`), an inhibition by the next species (`exp`)
/// and an uptake of the logarithm of the first species (`log`): a large model whose every rate
/// calls the three functions, integrated with the sparse solver.
fn hill_chain(n: usize) -> String {
    const M: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;
    let mut species = String::new();
    let mut parameters = String::from(
        r#"<parameter id="h" value="2.3" constant="true"/><parameter id="Km" value="0.7" constant="true"/><parameter id="ki" value="0.4" constant="true"/>"#,
    );
    let mut reactions = String::new();
    for i in 0..n {
        let value = 1.0 + (i % 7) as f64 * 0.3;
        species.push_str(&format!(
            r#"<species id="S{i}" compartment="c" initialConcentration="{value}" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>"#
        ));
        parameters.push_str(&format!(
            r#"<parameter id="V{i}" value="{}" constant="true"/>"#,
            0.5 + (i % 5) as f64 * 0.25
        ));
    }
    let ci = |id: &str| format!("<ci>{id}</ci>");
    for i in 0..n {
        let next = (i + 1) % n;
        // V * S^h / (Km^h + S^h) * exp(-ki * S_next)
        let hill = format!(
            "<apply><times/>{v}<apply><divide/><apply><power/>{s}{h}</apply><apply><plus/><apply><power/>{km}{h}</apply><apply><power/>{s}{h}</apply></apply></apply><apply><exp/><apply><times/><apply><minus/>{ki}</apply>{sn}</apply></apply></apply>",
            v = ci(&format!("V{i}")),
            s = ci(&format!("S{i}")),
            sn = ci(&format!("S{next}")),
            h = ci("h"),
            km = ci("Km"),
            ki = ci("ki"),
        );
        reactions.push_str(&format!(
            r#"<reaction id="R{i}" reversible="false"><listOfReactants><speciesReference species="S{i}" stoichiometry="1" constant="true"/></listOfReactants><listOfProducts><speciesReference species="S{next}" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math {M}>{hill}</math></kineticLaw></reaction>"#
        ));
    }
    // an uptake of 0.1 * ln(1 + S0) into the chain and a degradation of every species
    reactions.push_str(&format!(
        r#"<reaction id="uptake" reversible="false"><listOfProducts><speciesReference species="S0" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math {M}><apply><times/><cn>0.1</cn><apply><ln/><apply><plus/><cn>1</cn>{s0}</apply></apply></apply></math></kineticLaw></reaction>"#,
        s0 = ci("S0")
    ));
    for i in (0..n).step_by(3) {
        reactions.push_str(&format!(
            r#"<reaction id="D{i}" reversible="false"><listOfReactants><speciesReference species="S{i}" stoichiometry="1" constant="true"/></listOfReactants><kineticLaw><math {M}><apply><times/><cn>0.01</cn>{s}</apply></math></kineticLaw></reaction>"#,
            s = ci(&format!("S{i}"))
        ));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="hill_chain"><listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments><listOfSpecies>{species}</listOfSpecies><listOfParameters>{parameters}</listOfParameters><listOfReactions>{reactions}</listOfReactions></model></sbml>"#
    )
}

/// A chain of `n` species whose rates call the trigonometric and hyperbolic functions (`sin`
/// of the time, `cos`, `tan`, `asin`, `acos`, `atan`, `sinh`, `cosh`, `tanh`), next to `ln` and
/// `exp`: the functions of libm, where `<math.h>` (glibc) rounds differently.
fn trig_chain(n: usize) -> String {
    const M: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;
    const TIME: &str = r#"<csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol>"#;
    let ci = |id: &str| format!("<ci>{id}</ci>");
    let cn = |x: f64| format!("<cn>{x}</cn>");
    let apply = |op: &str, args: &[String]| format!("<apply><{op}/>{}</apply>", args.concat());
    let mut species = String::new();
    let mut parameters = String::new();
    let mut reactions = String::new();
    for i in 0..n {
        let value = 0.5 + (i % 7) as f64 * 0.25;
        species.push_str(&format!(
            r#"<species id="S{i}" compartment="c" initialConcentration="{value}" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>"#
        ));
        parameters.push_str(&format!(
            r#"<parameter id="V{i}" value="{}" constant="true"/><parameter id="w{i}" value="{}" constant="true"/>"#,
            0.4 + (i % 5) as f64 * 0.2,
            0.05 + (i % 3) as f64 * 0.07
        ));
    }
    for i in 0..n {
        let s = ci(&format!("S{i}"));
        let sn = ci(&format!("S{}", (i + 1) % n));
        // S / (1 + S), in [0, 1)
        let frac = apply("divide", &[s.clone(), apply("plus", &[cn(1.0), s.clone()])]);
        // V * tanh(S) * (1.5 + sin(w t + S)) * (1.2 + cos(S_next)) * cosh(0.1 S)
        //   / (1 + atan(S_next)) * (1 + 0.1 tan(0.5 frac))
        let transfer = apply(
            "times",
            &[
                ci(&format!("V{i}")),
                apply("tanh", std::slice::from_ref(&s)),
                apply(
                    "plus",
                    &[
                        cn(1.5),
                        apply(
                            "sin",
                            &[apply(
                                "plus",
                                &[
                                    apply("times", &[ci(&format!("w{i}")), TIME.to_string()]),
                                    s.clone(),
                                ],
                            )],
                        ),
                    ],
                ),
                apply("plus", &[cn(1.2), apply("cos", std::slice::from_ref(&sn))]),
                apply("cosh", &[apply("times", &[cn(0.1), s.clone()])]),
                apply(
                    "divide",
                    &[
                        apply(
                            "plus",
                            &[
                                cn(1.0),
                                apply("tan", &[apply("times", &[cn(0.5), frac.clone()])]),
                            ],
                        ),
                        apply(
                            "plus",
                            &[cn(1.0), apply("arctan", std::slice::from_ref(&sn))],
                        ),
                    ],
                ),
            ],
        );
        // 0.05 * S * (1 + asin(frac) - 0.2 acos(frac) + 0.1 sinh(0.1 S)) * (2 + exp(-0.1 S) - ln(1 + S) / 4)
        let loss = apply(
            "times",
            &[
                cn(0.05),
                s.clone(),
                apply(
                    "plus",
                    &[
                        cn(1.0),
                        apply("arcsin", std::slice::from_ref(&frac)),
                        apply(
                            "times",
                            &[cn(-0.2), apply("arccos", std::slice::from_ref(&frac))],
                        ),
                        apply(
                            "times",
                            &[
                                cn(0.1),
                                apply("sinh", &[apply("times", &[cn(0.1), s.clone()])]),
                            ],
                        ),
                    ],
                ),
                apply(
                    "plus",
                    &[
                        cn(2.0),
                        apply("exp", &[apply("times", &[cn(-0.1), s.clone()])]),
                        apply(
                            "divide",
                            &[
                                apply("ln", &[apply("plus", &[cn(1.0), s.clone()])]),
                                cn(-4.0),
                            ],
                        ),
                    ],
                ),
            ],
        );
        reactions.push_str(&format!(
            r#"<reaction id="T{i}" reversible="false"><listOfReactants><speciesReference species="S{i}" stoichiometry="1" constant="true"/></listOfReactants><listOfProducts><speciesReference species="S{next}" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math {M}>{transfer}</math></kineticLaw></reaction><reaction id="L{i}" reversible="false"><listOfReactants><speciesReference species="S{i}" stoichiometry="1" constant="true"/></listOfReactants><kineticLaw><math {M}>{loss}</math></kineticLaw></reaction><reaction id="P{i}" reversible="false"><listOfProducts><speciesReference species="S{i}" stoichiometry="1" constant="true"/></listOfProducts><kineticLaw><math {M}><cn>0.04</cn></math></kineticLaw></reaction>"#,
            next = (i + 1) % n
        ));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="trig_chain"><listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments><listOfSpecies>{species}</listOfSpecies><listOfParameters>{parameters}</listOfParameters><listOfReactions>{reactions}</listOfReactions></model></sbml>"#
    )
}

/// The bits of a trajectory, FNV-1a over the bits of its values.
fn fingerprint(values: &[f64]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in values {
        for b in v.to_bits().to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// The native engine with the C of a model gives the bits and the counters of `engine.wasm`
/// with `model.wasm` of it: the C calls the functions of mathlib, which `model.wasm` imports,
/// so a processor with fused multiply adds (where `<math.h>` takes other variants of `exp`,
/// `log` and `pow`) steps the same, and so does a model of the trigonometric and hyperbolic
/// functions (where glibc rounds differently from libm).
#[test]
fn a_model_of_every_function_gives_the_bits_of_wasm() {
    use sbmlsim_abi::{
        IntegratorSettings, LinearSolver, Output, SIMULATION_CONTRACT, SimulationRequest, Tolerance,
    };
    use sbmlsim_c::{CModel, generate};
    use sbmlsim_compiler::{CompileOptions, compile};
    use sbmlsim_engine::Engine;
    use sbmlsim_host::Runtime;

    let liver = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/model_units/liver_glucose.xml"
    ))
    .unwrap();
    let runtime = Runtime::embedded().unwrap();
    for (name, sbml, end, solver) in [
        ("hill_chain", hill_chain(400), 200.0, LinearSolver::Sparse),
        ("liver_glucose", liver, 600.0, LinearSolver::Dense),
        ("trig_chain", trig_chain(300), 200.0, LinearSolver::Sparse),
        (
            "trig_chain_dense",
            trig_chain(12),
            200.0,
            LinearSolver::Dense,
        ),
    ] {
        let source = generate(&sbml).unwrap();
        let native =
            CModel::new(Library::build(&source.code).unwrap(), &source.description).unwrap();
        let compiled = compile(
            &sbml,
            &CompileOptions {
                parameter_jacobian: false,
                ..CompileOptions::default()
            },
        )
        .unwrap();
        assert_eq!(source.description, compiled.description, "{name}");
        let selections: Vec<String> = std::iter::once("time".to_string())
            .chain(source.description.states.iter().map(|s| s.id.clone()))
            .collect();
        let request = SimulationRequest {
            sensitivities: vec![],
            linear_sensitivities: Vec::new(),
            local_errors: false,
            root_guard: None,
            contract: SIMULATION_CONTRACT.to_string(),
            start: 0.0,
            end,
            output: Output::Uniform { steps: 100 },
            preinit: vec![],
            changes: vec![],
            steady_state: None,
            steady_state_after: None,
            before_events: false,
            selections,
            settings: IntegratorSettings {
                relative_tolerance: 1e-6,
                absolute_tolerance: Tolerance::Scalar(1e-12),
                linear_solver: solver,
                ..IntegratorSettings::default()
            },
            seed: Some(1),
        };
        let mut engine = Engine::new(Box::new(native), source.description.clone()).unwrap();
        let c = engine.simulate(&request).unwrap();
        let c_stats = engine.stats();
        let mut instance = runtime
            .instantiate(&compiled.wasm, &compiled.description)
            .unwrap();
        let w = instance.simulate(&request).unwrap();
        let w_stats = instance.stats().unwrap();
        assert!(c_stats.steps > 100, "{name}: {c_stats:?}");
        assert_eq!(c_stats, w_stats, "{name}: the counters");
        assert_eq!(c.columns, w.columns, "{name}");
        assert_eq!(
            fingerprint(&c.values),
            fingerprint(&w.values),
            "{name}: the bits of the trajectory"
        );
    }
}
