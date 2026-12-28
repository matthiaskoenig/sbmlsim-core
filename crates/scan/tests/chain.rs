//! The chain of a fold (`crate::fold`): a plan whose formulas at changes read the model is
//! simulated as segments which resume from each other up to its end, and its result is the one
//! of the fold before the chain, whose last request integrated the plan from its start again,
//! bitwise.
//!
//! The result before the chain is the one of a twin of the model which the chain does not
//! resume: the same model with the stoichiometry of a product set by an initial assignment (to
//! the number it has), whose value no change of the state sets, so its fold integrates every
//! segment and the plan from its start (#258). The twin integrates the same equations with the
//! same numbers, so its result is the one of the plan's own simulation.

mod common;

use common::{Model, compile, request, sbml, scan};
use sbmlsim_abi::SimulationRequest;
use sbmlsim_scan::{Ask, PointError, Scan, ScanResult};

/// The model of the fold fixtures, `C -> T` at the rate `k C c`, `B' = kb B^2`.
fn fold() -> String {
    sbml("scan_fold.xml")
}

/// The kinetic law of the fold model.
const LAW: &str = "<apply>
              <times/>
              <ci> k </ci>
              <ci> C </ci>
              <ci> c </ci>
            </apply>";

/// The fold model whose rate doubles at `time >= at`, a discontinuity of the math (a root of a
/// `piecewise`) at which the integration starts again.
fn piecewise(at: f64) -> String {
    let law = format!(
        "<piecewise>
            <piece>{LAW}<apply><lt/><csymbol encoding=\"text\" \
         definitionURL=\"http://www.sbml.org/sbml/symbols/time\"> time </csymbol>\
         <cn> {at:?} </cn></apply></piece>
            <otherwise><apply><times/><cn> 2 </cn>{LAW}</apply></otherwise>
          </piecewise>"
    );
    let sbml = fold().replacen(LAW, &law, 1);
    assert_ne!(sbml, fold(), "the kinetic law is replaced");
    sbml
}

/// A model of a compartment `c` and the species `X -> T` at the rate `kx X c` (whose product
/// the twin of the model sets by an initial assignment, see [`twin`]), with the compartments,
/// species, parameters, initial assignments and rules of `body` (SBML elements by list, the
/// MathML of a rule written with [`mathml`]).
fn model(id: &str, size: &str, body: &[(&str, &str)]) -> String {
    let list = |name: &str| -> String {
        body.iter()
            .filter(|(n, _)| *n == name)
            .map(|(_, x)| *x)
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="{id}">
    <listOfCompartments>
      <compartment id="c" spatialDimensions="3" size="{size}" constant="{constant}"/>
      {compartments}
    </listOfCompartments>
    <listOfSpecies>
      <species id="X" compartment="c" initialConcentration="1" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
      <species id="T" compartment="c" initialConcentration="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
      {species}
    </listOfSpecies>
    <listOfParameters>
      <parameter id="kx" value="0.3" constant="false"/>
      {parameters}
    </listOfParameters>
    {initial}
    <listOfRules>
      {rules}
    </listOfRules>
    <listOfReactions>
      <reaction id="J" reversible="false">
        <listOfReactants>
          <speciesReference species="X" stoichiometry="1" constant="true"/>
        </listOfReactants>
        <listOfProducts>
          <speciesReference species="T" stoichiometry="1" constant="true"/>
        </listOfProducts>
        <kineticLaw>
          <math xmlns="http://www.w3.org/1998/Math/MathML">
            <apply><times/><ci> kx </ci><ci> X </ci><ci> c </ci></apply>
          </math>
        </kineticLaw>
      </reaction>
    </listOfReactions>
  </model>
</sbml>"#,
        constant = !body
            .iter()
            .any(|(n, x)| *n == "rules" && x.contains(r#"variable="c""#)),
        compartments = list("compartments"),
        species = list("species"),
        parameters = list("parameters"),
        initial = match list("initial") {
            i if i.is_empty() => String::new(),
            i => format!("<listOfInitialAssignments>{i}</listOfInitialAssignments>"),
        },
        rules = list("rules"),
    )
}

/// A rate rule `variable' = -k variable` or an assignment of its MathML.
fn decay(element: &str, variable: &str, k: &str) -> String {
    format!(
        r#"<{element} variable="{variable}"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><apply><minus/><ci> {k} </ci></apply><ci> {variable} </ci></apply></math></{element}>"#
    )
}

/// The twin of a model the chain does not resume, see the module.
fn twin(sbml: &str) -> String {
    let product = r#"<speciesReference species="T" stoichiometry="1" constant="true"/>"#;
    assert!(sbml.contains(product));
    let assignment = r#"<initialAssignment symbol="st">
        <math xmlns="http://www.w3.org/1998/Math/MathML"><cn> 1 </cn></math>
      </initialAssignment>"#;
    let sbml = sbml.replacen(
        product,
        r#"<speciesReference id="st" species="T" stoichiometry="1" constant="true"/>"#,
        1,
    );
    if sbml.contains("<listOfInitialAssignments>") {
        sbml.replacen(
            "<listOfInitialAssignments>",
            &format!("<listOfInitialAssignments>{assignment}"),
            1,
        )
    } else {
        sbml.replacen(
            "<listOfRules>",
            &format!(
                "<listOfInitialAssignments>{assignment}</listOfInitialAssignments><listOfRules>"
            ),
            1,
        )
    }
}

/// A simulation of `Simulation.to_dict()` from 0 to `end` with the output `output` (the
/// fields `times` and `steps`), the changes and the presimulation as JSON texts.
fn simulation(end: f64, output: &str, changes: &str, presimulation: &str) -> String {
    format!(
        r#"{{"type": "Simulation", "time_unit": null, "start": 0.0, "end": {end:?}, "preinit_changes": {{}}, "changes": {changes}, "presimulation": {presimulation}, {output}, "time_shift": 0.0}}"#
    )
}

/// The steps of the integrator.
const STEPS: &str = r#""times": null, "steps": null"#;

/// The formulas of the fold fixture `fold_nonlinear`, at 2 and at 4.
const FORMULAS: &str = r#"[{"times": [2], "values": {"C": "[C] * [C] / 4"}}, {"times": [4], "values": {"T": "T * [C]"}}]"#;

/// The rounds a scan asked and its result: the fold model with the options of the fixture
/// `fold_nonlinear`, every other model with its selections and one absolute tolerance.
fn run(model: &Model, simulation: &str) -> (Vec<Vec<SimulationRequest>>, ScanResult) {
    let (rounds, result) = outcome(model, simulation, 20000);
    (rounds, result.unwrap())
}

/// The rounds a scan asked and its result or the message of its failed point, with the
/// `maximum_num_steps` of the integrator, see [`run`].
fn outcome(
    model: &Model,
    simulation: &str,
    maximum_num_steps: u32,
) -> (Vec<Vec<SimulationRequest>>, Result<ScanResult, String>) {
    let options = if model.description.id == "scan_fold" {
        Vec::new()
    } else {
        let selections: Vec<&str> = std::iter::once("time")
            .chain(model.description.selections.iter().map(|s| s.id.as_str()))
            .collect();
        vec![
            ("selections", serde_json::json!(selections)),
            (
                "settings",
                serde_json::json!({
                    "relative_tolerance": 1e-6,
                    "maximum_num_steps": maximum_num_steps,
                    "maximum_time_step": 0.0,
                    "initial_time_step": 0.0,
                    "stiff": true,
                    "linear_solver": "auto",
                    "jacobian": "auto",
                    "absolute_tolerance": {"scalar": 1e-12}
                }),
            ),
        ]
    };
    let mut scan = Scan::open(
        request("fold_nonlinear", &scan(simulation, &[]), &options),
        model.description.clone(),
    )
    .unwrap();
    let runtime = sbmlsim_host::Runtime::embedded().unwrap();
    let mut instance = runtime
        .load(&model.wasm, &model.description)
        .unwrap()
        .instantiate()
        .unwrap();
    let mut rounds = Vec::new();
    loop {
        match scan.ask() {
            Ask::Simulate { requests, .. } => {
                let answers = requests
                    .iter()
                    .map(|r| instance.simulate(r).map_err(PointError::from))
                    .collect();
                rounds.push(requests);
                if let Err(err) = scan.tell(answers) {
                    return (rounds, Err(err.message));
                }
            }
            Ask::Observe(_) => panic!("no observable is asked"),
            Ask::Done => break,
        }
    }
    let result = scan.result().map_err(|err| err.message);
    if let Ok(result) = &result {
        assert!(result.errors.is_none());
    }
    (rounds, result)
}

/// The start of the last request a scan asked, the one of its plan.
fn last_start(rounds: &[Vec<SimulationRequest>]) -> f64 {
    rounds.last().unwrap()[0].start
}

/// Two results are equal, every value by its bits (`NaN` equal to `NaN`).
fn assert_same(case: &str, a: &ScanResult, b: &ScanResult) {
    assert_eq!(a.sizes, b.sizes, "{case}: sizes");
    // the twin selects its species reference as well, which the model has not
    let b: Vec<_> = b.variables.iter().filter(|v| v.name != "st").collect();
    assert_eq!(a.variables.len(), b.len(), "{case}: variables");
    for (x, y) in a.variables.iter().zip(b) {
        assert_eq!(x.name, y.name, "{case}");
        assert_eq!(x.values.len(), y.values.len(), "{case}: {}", x.name);
        for (k, (u, v)) in x.values.iter().zip(&y.values).enumerate() {
            assert!(
                u.to_bits() == v.to_bits() || (u.is_nan() && v.is_nan()),
                "{case}: {}[{k}] {u:?} != {v:?}",
                x.name
            );
        }
    }
}

/// The result of a chain is the one of the twin which does not chain, bitwise; the last
/// request of the chain starts at `start` and the one of the twin at the start of the plan.
fn chain_is_the_fold(case: &str, sbml: &str, simulation: &str, start: f64) {
    let model = compile(sbml);
    let (direct, actual) = run(&model, simulation);
    // Division by one preserves every bit but cannot be represented by a form.
    // Keep exercising both the chain and the fold as independent references.
    let mut forced: serde_json::Value = serde_json::from_str(simulation).unwrap();
    for change in forced["changes"].as_array_mut().unwrap() {
        for value in change["values"].as_object_mut().unwrap().values_mut() {
            if let Some(text) = value.as_str() {
                *value = format!("({text}) / 1").into();
            }
        }
    }
    let forced = forced.to_string();
    let (chained, result) = run(&model, &forced);
    let (folded, expected) = run(&compile(&twin(sbml)), &forced);
    assert_same(case, &actual, &expected);
    if direct.len() == 1 {
        assert!(
            direct[0][0]
                .changes
                .iter()
                .any(|change| !change.forms.is_empty())
        );
    }
    assert_eq!(last_start(&chained), start, "{case}: the end of the chain");
    assert_eq!(
        last_start(&folded),
        0.0,
        "{case}: the twin integrates from the start"
    );
    assert_eq!(chained.len(), folded.len(), "{case}: rounds");
    assert_same(case, &result, &expected);
}

#[test]
fn a_chain_of_the_steps_of_the_integrator() {
    chain_is_the_fold(
        "steps",
        &fold(),
        &simulation(6.0, STEPS, FORMULAS, "null"),
        4.0,
    );
}

#[test]
fn report_window_keeps_the_preceding_sample_across_changes() {
    let model = compile(&fold());
    let sim = simulation(6.0, STEPS, FORMULAS, "null")
        .replace(r#""time_shift": 0.0"#, r#""time_shift": -4.0"#);
    let open = || {
        Scan::open(
            request("fold_nonlinear", &scan(&sim, &[]), &[]),
            model.description.clone(),
        )
        .unwrap()
    };
    let mut engine = common::Engine::of(&model);
    let full = engine.result(open()).unwrap();
    let time = common::variable(&full, "time");
    // A window inside a segment, at a change, just after the change or past the end.
    for from in [-1.0, 0.0, 1e-10, 3.0] {
        let mut scan = open();
        scan.retain_from(from, "second").unwrap();
        let kept = engine.result(scan).unwrap();
        let first = time.partition_point(|&t| t < from).saturating_sub(1);
        for var in &full.variables {
            assert_eq!(
                common::variable(&kept, &var.name),
                &var.values[first..],
                "{} from {from}",
                var.name
            );
        }
    }
}

#[test]
fn a_chain_of_output_times_at_the_changes() {
    let output = r#""times": null, "steps": 6"#;
    chain_is_the_fold(
        "times",
        &fold(),
        &simulation(6.0, output, FORMULAS, "null"),
        4.0,
    );
}

#[test]
fn a_chain_of_output_times_between_the_changes() {
    // the output times 0, 1.5, 3, 4.5, 6: no row at a change
    let output = r#""times": null, "steps": 4"#;
    chain_is_the_fold(
        "between",
        &fold(),
        &simulation(6.0, output, FORMULAS, "null"),
        4.0,
    );
}

#[test]
fn a_chain_of_a_formula_at_the_start_and_numbers_between_and_after() {
    let changes = r#"[{"times": [0], "values": {"C": "2 * [C]"}}, {"times": [1, 5], "values": {"k": 0.4}}, {"times": [3], "values": {"T": "T + [C]"}}]"#;
    for (output, case) in [
        (STEPS, "start steps"),
        (r#""times": null, "steps": 12"#, "start times"),
    ] {
        chain_is_the_fold(
            case,
            &fold(),
            &simulation(6.0, output, changes, "null"),
            3.0,
        );
    }
}

#[test]
fn a_chain_after_a_presimulation() {
    let presimulation = r#"{"preinit_changes": {"k": 0.1}, "absolute_tolerance": 1e-08, "relative_tolerance": 1e-06, "max_time": 100000000.0}"#;
    chain_is_the_fold(
        "presimulation",
        &fold(),
        &simulation(6.0, r#""times": null, "steps": 6"#, FORMULAS, presimulation),
        4.0,
    );
}

#[test]
fn a_chain_with_a_steady_state_after_the_end() {
    let output = r#""times": [0, 2, 3, 4, 6, "inf"], "steps": null"#;
    chain_is_the_fold(
        "steady after",
        &fold(),
        &simulation(6.0, output, FORMULAS, "null"),
        4.0,
    );
}

#[test]
fn a_chain_across_discontinuities_of_the_math() {
    // a root between the changes and a root at the time of the second change: every request of
    // the chain carries the guard of the engine against roots which chatter
    for at in [2.5, 4.0] {
        let model = compile(&piecewise(at));
        assert!(model.description.n_discontinuity_roots > 0);
        for (output, case) in [(STEPS, "steps"), (r#""times": null, "steps": 12"#, "times")] {
            let simulation = simulation(6.0, output, FORMULAS, "null");
            let (rounds, _) = run(&model, &simulation);
            for round in &rounds {
                assert!(round[0].root_guard.is_some(), "piecewise at {at} {case}");
            }
            chain_is_the_fold(
                &format!("piecewise at {at} {case}"),
                &piecewise(at),
                &simulation,
                4.0,
            );
        }
    }
}

/// A sliding mode, `x' = k * piecewise(-1, x > 0, 1)` from `x = 0.5`: from `x = 0` at
/// `t = 0.5 / k` the roots of the discontinuity chatter, each stop close to the one before it.
fn sliding() -> String {
    let rule = r#"<rateRule variable="x"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci> k </ci><piecewise><piece><cn> -1 </cn><apply><gt/><ci> x </ci><cn> 0 </cn></apply></piece><otherwise><cn> 1 </cn></otherwise></piecewise></apply></math></rateRule>"#;
    model(
        "sliding",
        "1",
        &[
            (
                "parameters",
                r#"<parameter id="x" value="0.5" constant="false"/>"#,
            ),
            (
                "parameters",
                r#"<parameter id="k" value="1" constant="false"/>"#,
            ),
            ("rules", rule),
        ],
    )
}

#[test]
fn roots_which_chatter_across_a_change_are_guarded_as_from_the_start() {
    // the change reads `x` while its roots chatter: the guard counts the roots close to the last
    // applied one (an output of times) and the stops close to each other (the steps of the
    // integrator, whose bound of `maximum_num_steps` ends the run) across the change as the
    // request from the start does. The request from the start is the plan with the value of the
    // formula as a number, `k * 1.5 + 0 * x` being 1.5 exactly: one request, no fold, so also a
    // run which ends in the bound before the change (where the fold before the chain ended in
    // its first segment, of a resolution of its own) is compared with it
    let model = compile(&sliding());
    assert!(model.description.n_discontinuity_roots > 0);
    // the roots chatter from 0.4999999999 on, the 100th, 1000th and 20000th close stop of the
    // steps of the integrator at about 0.50000000002, 0.0000000002 and 0.0000000033 after 0.5:
    // a change at 0.5000000001 or 0.5000000005 falls into the chatter, whose count the bound of
    // 1000 or 20000 stops reaches after the change; the output of times is every 0.2, so no
    // output time is within the resolution before a change, which would be no chain
    let mut failed = 0;
    let mut across = 0;
    let mut compared = 0;
    for at in [
        "0.4",
        "0.5000000001",
        "0.50000000025",
        "0.5000000005",
        "1.0",
    ] {
        let changes =
            format!(r#"[{{"times": [{at}], "values": {{"k": "(k * 1.5 + 0 * x) / 1"}}}}]"#);
        let numbers = format!(r#"[{{"times": [{at}], "values": {{"k": 1.5}}}}]"#);
        for output in [STEPS, r#""times": null, "steps": 10"#] {
            for maximum_num_steps in [5, 20, 100, 500, 20000] {
                let simulation = simulation(2.0, output, &changes, "null");
                let case = format!("at {at}, {output}, {maximum_num_steps} steps");
                let (rounds, chained) = outcome(&model, &simulation, maximum_num_steps);
                let (start, expected) = outcome(
                    &model,
                    &self::simulation(2.0, output, &numbers, "null"),
                    maximum_num_steps,
                );
                assert_eq!(start.len(), 1, "{case}: the request from the start is one");
                match (&chained, &expected) {
                    (Ok(a), Ok(b)) => {
                        assert_eq!(last_start(&rounds), at.parse::<f64>().unwrap(), "{case}");
                        assert_same(&case, a, b);
                    }
                    (Err(a), Err(b)) => {
                        failed += 1;
                        assert_eq!(a, b, "{case}");
                        let time: f64 = a
                            .split("failed at t = ")
                            .nth(1)
                            .and_then(|rest| rest.split(' ').next())
                            .and_then(|t| t.parse().ok())
                            .expect("the time of the failure");
                        if time > at.parse::<f64>().unwrap() {
                            // the failure is the one of the request which resumes at the change
                            assert_eq!(last_start(&rounds), at.parse::<f64>().unwrap(), "{case}");
                            across += 1;
                        }
                    }
                    _ => panic!("{case}: {chained:?} against {expected:?}"),
                }
                compared += 1;
            }
        }
    }
    println!(
        "{failed} of {compared} runs end in the bound of the guard alike, {across} of them after \
         the change in the request which resumes there"
    );
    assert!(
        across > 0,
        "a run ends in the bound of the guard after the change"
    );
}

/// The species `S` of a concentration with a rate rule in the compartment of the size `size`
/// (a species which stores its concentration, which a resume hands over as `[S]`), and `k`.
fn concentration_rate_rule(size: &str, second: bool) -> String {
    let rules = decay("rateRule", "S", "k");
    let rules2 = decay("rateRule", "S2", "k");
    let mut body = vec![
        (
            "species",
            r#"<species id="S" compartment="c" initialConcentration="0.7" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>"#,
        ),
        (
            "parameters",
            r#"<parameter id="k" value="0.37" constant="false"/>"#,
        ),
        ("rules", rules.as_str()),
    ];
    if second {
        body.push(("species", r#"<species id="S2" compartment="c" initialConcentration="1.3" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>"#));
        body.push(("rules", rules2.as_str()));
    }
    model("concentration_rate_rule", size, &body)
}

#[test]
fn a_species_which_stores_its_concentration_resumes_by_its_concentration() {
    // the counterexample of the review: `[S] * 3 / 3` is not `[S]`, so a resume through the
    // amount moved the state by a unit in the last place (in sbmlsim at 2 of 21 change times,
    // here at the relative tolerance 1e-6 first at 1.1)
    let compiled = compile(&concentration_rate_rule("3", false));
    let stores = compiled.description.states.iter().any(|e| {
        e.id == "S"
            && matches!(
                e.kind,
                sbmlsim_abi::EntityKind::Species {
                    stores_concentration: true,
                    ..
                }
            )
    });
    assert!(stores, "S stores its concentration");
    for k in 1..=101 {
        let at = f64::from(k + 9) / 20.0;
        let changes = format!(r#"[{{"times": [{at:?}], "values": {{"k": "k * 1.3"}}}}]"#);
        chain_is_the_fold(
            &format!("c = 3 at {at}"),
            &concentration_rate_rule("3", false),
            &simulation(6.0, r#""times": null, "steps": 12"#, &changes, "null"),
            at,
        );
    }
    // two species and the steps of the integrator, where the review saw the steps move
    let changes = r#"[{"times": [1.5], "values": {"k": "k * 1.3"}}, {"times": [3.7], "values": {"S2": "S2 + [S]"}}]"#;
    chain_is_the_fold(
        "two species, steps",
        &concentration_rate_rule("3", true),
        &simulation(6.0, STEPS, changes, "null"),
        3.7,
    );
}

/// The changes of the cases of the kinds of state: a formula of every kind at 2 and at 4.
const KINDS: &str = r#"[{"times": [2], "values": {"kx": "kx * 1.5 + [X]"}}, {"times": [4], "values": {"T": "T + 0.5 * X"}}]"#;

#[test]
fn every_kind_of_state_resumes_exactly() {
    let p_rule = decay("rateRule", "p", "kx");
    let c_rule = r#"<rateRule variable="c"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><cn> 0.01 </cn><ci> c </ci></apply></math></rateRule>"#;
    let s_rule = decay("rateRule", "S", "kx");
    let cases: Vec<(&str, String)> = vec![
        // a rate rule of a parameter
        (
            "rate rule of a parameter",
            model(
                "parameter_rate_rule",
                "3",
                &[
                    (
                        "parameters",
                        r#"<parameter id="p" value="0.9" constant="false"/>"#,
                    ),
                    ("rules", p_rule.as_str()),
                ],
            ),
        ),
        // a rate rule of a compartment, its species of amounts then of concentrations in a
        // compartment of a variable size
        (
            "rate rule of a compartment",
            model("compartment_rate_rule", "3", &[("rules", c_rule)]),
        ),
        // a species which stores its concentration in a compartment of a variable size
        (
            "concentration rate rule in a variable compartment",
            model(
                "variable_concentration",
                "3",
                &[
                    ("rules", c_rule),
                    (
                        "species",
                        r#"<species id="S" compartment="c" initialConcentration="0.7" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>"#,
                    ),
                    ("rules", s_rule.as_str()),
                ],
            ),
        ),
        // an initial assignment of a target: the initialization of the resumed request
        // computes it again, the change of the state sets it
        (
            "initial assignment of a target",
            model(
                "initial_assignment",
                "3",
                &[
                    ("parameters", r#"<parameter id="q" constant="false"/>"#),
                    (
                        "initial",
                        r#"<initialAssignment symbol="q"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><cn> 3 </cn><ci> kx </ci></apply></math></initialAssignment>"#,
                    ),
                    (
                        "rules",
                        r#"<rateRule variable="q"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><cn> -0.1 </cn><ci> q </ci></apply></math></rateRule>"#,
                    ),
                ],
            ),
        ),
    ];
    for (case, sbml) in &cases {
        for (output, kind) in [(STEPS, "steps"), (r#""times": null, "steps": 12"#, "times")] {
            chain_is_the_fold(
                &format!("{case}, {kind}"),
                sbml,
                &simulation(6.0, output, KINDS, "null"),
                4.0,
            );
        }
    }
}

#[test]
fn an_output_the_request_from_the_start_ends_before_is_no_chain() {
    // a formula after the last output time, where the request from the start ends, and an
    // output time within the resolution before a formula, which a segment leaves out
    for (output, case) in [
        (
            r#""times": [0, 1, 2, 3], "steps": null"#,
            "after the output",
        ),
        (
            r#""times": [0, 1.9999999999999, 3, 6], "steps": null"#,
            "within the resolution",
        ),
    ] {
        let (rounds, result) = run(
            &compile(&fold()),
            &simulation(6.0, output, FORMULAS, "null"),
        );
        let (_, expected) = run(
            &compile(&twin(&fold())),
            &simulation(6.0, output, FORMULAS, "null"),
        );
        assert_eq!(last_start(&rounds), 0.0, "{case}");
        // a fold which is no chain resumes no segment either: one which resumed across the
        // output time within the resolution before the change at 2 ended in another state in
        // the last bits than the request from the start, which stops at that time
        for round in &rounds {
            assert_eq!(round[0].start, 0.0, "{case}: a segment resumed");
        }
        assert_same(case, &result, &expected);
    }
}

#[test]
fn a_model_with_events_is_no_chain() {
    let sbml = sbml("scan_events.xml");
    let model = compile(&sbml);
    assert!(!model.description.events.is_empty());
    let species = &model.description.states[0].id;
    let changes = format!(r#"[{{"times": [2], "values": {{"{species}": "2 * {species}"}}}}]"#);
    let mut scan = Scan::open(
        request(
            "events_steps",
            &scan(&simulation(6.0, STEPS, &changes, "null"), &[]),
            &[],
        ),
        model.description.clone(),
    )
    .unwrap();
    let mut engine = common::Engine::of(&model);
    let mut last = None;
    loop {
        match scan.ask() {
            Ask::Simulate {
                model: key,
                requests,
            } => {
                last = Some(requests[0].clone());
                let answers = engine.answers(&key, &requests);
                scan.tell(answers).unwrap();
            }
            Ask::Observe(_) => panic!("no observable is asked"),
            Ask::Done => break,
        }
    }
    let last = last.unwrap();
    assert_eq!(
        last.start, 0.0,
        "the plan of a model with events integrates from its start"
    );
    assert_eq!(last.changes.len(), 1);
}

#[test]
fn a_host_which_drops_the_guard_ends_the_chain() {
    // a host which does not tell the planner the state of the guard (an engine before
    // sbmlsim-core 0.53.0 refuses the field instead): the fold is no chain, its plan from the
    // start, and the result is the one from the start
    let sbml = piecewise(4.0);
    let model = compile(&sbml);
    let simulation = simulation(6.0, r#""times": null, "steps": 12"#, FORMULAS, "null");
    let mut scan = Scan::open(
        request("fold_nonlinear", &scan(&simulation, &[]), &[]),
        model.description.clone(),
    )
    .unwrap();
    let runtime = sbmlsim_host::Runtime::embedded().unwrap();
    let mut instance = runtime
        .load(&model.wasm, &model.description)
        .unwrap()
        .instantiate()
        .unwrap();
    let mut rounds = Vec::new();
    loop {
        match scan.ask() {
            Ask::Simulate { requests, .. } => {
                let answers = requests
                    .iter()
                    .map(|r| {
                        let mut output = instance.simulate(r).map_err(PointError::from)?;
                        output.root_guard = None;
                        Ok(output)
                    })
                    .collect();
                rounds.push(requests);
                scan.tell(answers).unwrap();
            }
            Ask::Observe(_) => panic!("no observable is asked"),
            Ask::Done => break,
        }
    }
    let result = scan.result().unwrap();
    assert!(
        rounds[0][0].root_guard.is_some(),
        "the chain starts with the guard"
    );
    assert_eq!(last_start(&rounds), 0.0, "the plan from the start");
    let (_, expected) = run(&compile(&twin(&sbml)), &simulation);
    assert_same("a host which drops the guard", &result, &expected);
}
