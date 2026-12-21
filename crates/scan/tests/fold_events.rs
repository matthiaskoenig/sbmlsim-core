//! The fold of formulas at changes of a model with events (#258): the value a formula sets is
//! the one of the state of the simulation before its change, the events of every earlier time
//! fired, as the engine evaluates it from its own state in one request (a form of
//! `simulation/1`), bitwise.
//!
//! A segment of the fold of a model with events or delays never resumes from the state after the
//! change before it: the triggers of the events, their pending executions, the events which fire
//! at the time of that change after it and the history of a delay are no values a change sets,
//! so a resumed segment lost them (an event at the time of the change, which executes after it,
//! did not fire in the resumed segment, whose trigger is true at its start).

mod common;

use common::{Model, compile, request, scan};
use sbmlsim_abi::{Form, SimulationRequest, SimulationResult};
use sbmlsim_scan::{Ask, PointError, Scan};

/// The model of the issue: `A -> B` at `k1 A`, `B ->` at `k2 B`, an event at `time >= tev`
/// (`trigger`, the MathML of its trigger, by default `time >= 29.9`) doubles `k1` (after the
/// delay `delay`, none without) and an event at `time >= 60` adds 1 to `B`.
fn events_toy(trigger: Option<&str>, initial_value: bool, delay: Option<f64>) -> String {
    let time = r#"<csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time"> time </csymbol>"#;
    let trigger = trigger.map_or_else(
        || format!("<apply><geq/>{time}<ci>tev</ci></apply>"),
        String::from,
    );
    let delay = delay.map_or_else(String::new, |d| {
        format!(r#"<delay><math xmlns="http://www.w3.org/1998/Math/MathML"><cn>{d:?}</cn></math></delay>"#)
    });
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="events_toy">
    <listOfCompartments>
      <compartment id="V" spatialDimensions="3" size="1" constant="true"/>
    </listOfCompartments>
    <listOfSpecies>
      <species id="A" compartment="V" initialConcentration="10" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
      <species id="B" compartment="V" initialConcentration="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
    </listOfSpecies>
    <listOfParameters>
      <parameter id="k1" value="0.1" constant="false"/>
      <parameter id="k2" value="0.05" constant="true"/>
      <parameter id="A_fresh" value="10" constant="true"/>
      <parameter id="tev" value="29.9" constant="true"/>
    </listOfParameters>
    <listOfReactions>
      <reaction id="conversion" reversible="false">
        <listOfReactants><speciesReference species="A" stoichiometry="1" constant="true"/></listOfReactants>
        <listOfProducts><speciesReference species="B" stoichiometry="1" constant="true"/></listOfProducts>
        <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k1</ci><ci>A</ci><ci>V</ci></apply></math></kineticLaw>
      </reaction>
      <reaction id="degradation" reversible="false">
        <listOfReactants><speciesReference species="B" stoichiometry="1" constant="true"/></listOfReactants>
        <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k2</ci><ci>B</ci><ci>V</ci></apply></math></kineticLaw>
      </reaction>
    </listOfReactions>
    <listOfEvents>
      <event id="faster" useValuesFromTriggerTime="true">
        <trigger initialValue="{initial_value}" persistent="true"><math xmlns="http://www.w3.org/1998/Math/MathML">{trigger}</math></trigger>
        {delay}
        <listOfEventAssignments>
          <eventAssignment variable="k1"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><cn>2</cn><ci>k1</ci></apply></math></eventAssignment>
        </listOfEventAssignments>
      </event>
      <event id="bolus" useValuesFromTriggerTime="true">
        <trigger initialValue="false" persistent="true"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><geq/>{time}<cn>60</cn></apply></math></trigger>
        <listOfEventAssignments>
          <eventAssignment variable="B"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><plus/><ci>B</ci><cn>1</cn></apply></math></eventAssignment>
        </listOfEventAssignments>
      </event>
    </listOfEvents>
  </model>
</sbml>"#
    )
}

/// A formula of a change, its target and the form of `simulation/1` the engine evaluates from
/// its own state with the same operations.
struct Formula {
    target: &'static str,
    text: &'static str,
    constant: f64,
    terms: &'static [(&'static str, f64)],
}

impl Formula {
    /// The form of the formula.
    fn form(&self) -> Form {
        Form {
            target: self.target.to_string(),
            constant: self.constant,
            terms: self
                .terms
                .iter()
                .map(|(s, f)| (s.to_string(), *f))
                .collect(),
        }
    }
}

/// The formula of every change of the models of `A`, `(1 - 0.5)*[A] + 0.5*A_fresh`: `0.5 * [A]`
/// is exact, so the form `5 + 0.5 * [A]` is the formula to the bit.
const FRESH: Formula = Formula {
    target: "[A]",
    text: "(1 - 0.5)*[A] + 0.5*A_fresh",
    constant: 5.0,
    terms: &[("[A]", 0.5)],
};

/// The simulation of `Simulation.to_dict()` from 0 to 100 with the pre-initialization
/// `preinit` (a JSON mapping) and the formula at every time of `at`, the output the times
/// `0, 1, ..., 100` and `extra`, or the steps of the integrator.
fn simulation(at: &[f64], times: Option<&[f64]>, preinit: &str) -> String {
    simulation_of(&FRESH, at, 100.0, times.map(|extra| (100, extra)), preinit)
}

/// The simulation of `Simulation.to_dict()` from 0 to `end` with the pre-initialization
/// `preinit` (a JSON mapping) and `formula` at every time of `at`, the output `n + 1` equal
/// times and `extra` (`times`), or the steps of the integrator.
fn simulation_of(
    formula: &Formula,
    at: &[f64],
    end: f64,
    times: Option<(u32, &[f64])>,
    preinit: &str,
) -> String {
    let changes: Vec<String> = at
        .iter()
        .map(|t| {
            format!(
                r#"{{"times": [{t:?}], "values": {{"{}": "{}"}}}}"#,
                formula.target, formula.text
            )
        })
        .collect();
    let output = match times {
        Some((n, extra)) => {
            let mut times: Vec<f64> = (0..=n)
                .map(|k| end * f64::from(k) / f64::from(n))
                .chain(extra.iter().copied())
                .collect();
            times.sort_by(f64::total_cmp);
            times.dedup();
            let times: Vec<String> = times.iter().map(|t| format!("{t:?}")).collect();
            format!(r#""times": [{}], "steps": null"#, times.join(", "))
        }
        None => r#""times": null, "steps": null"#.to_string(),
    };
    format!(
        r#"{{"type": "Simulation", "time_unit": null, "start": 0.0, "end": {end:?}, "preinit_changes": {preinit}, "changes": [{}], "presimulation": null, {output}, "time_shift": 0.0}}"#,
        changes.join(", ")
    )
}

/// The rounds of requests a scan of one point asks, each answered by the engine.
fn rounds(model: &Model, simulation: &str, maximum_num_steps: u32) -> Vec<Vec<SimulationRequest>> {
    let (rounds, outcome) = outcome(model, simulation, maximum_num_steps);
    outcome.unwrap();
    rounds
}

/// The rounds of requests a scan of one point asks and the message of its failure, if it
/// failed.
fn outcome(
    model: &Model,
    simulation: &str,
    maximum_num_steps: u32,
) -> (Vec<Vec<SimulationRequest>>, Result<(), String>) {
    let selections: Vec<&str> = std::iter::once("time")
        .chain(model.description.selections.iter().map(|s| s.id.as_str()))
        .collect();
    let options = vec![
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
    ];
    let mut scan = Scan::open(
        request("fold_nonlinear", &scan(simulation, &[]), &options),
        model.description.clone(),
    )
    .unwrap();
    let mut instance = instance(model);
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
    match scan.result() {
        Ok(result) => {
            assert!(result.errors.is_none());
            (rounds, Ok(()))
        }
        Err(err) => (rounds, Err(err.message)),
    }
}

/// An instance of the engine of a model.
fn instance(model: &Model) -> sbmlsim_host::Instance {
    // the runtime outlives the test, the instance needs it
    let runtime = Box::leak(Box::new(sbmlsim_host::Runtime::embedded().unwrap()));
    runtime
        .load(&model.wasm, &model.description)
        .unwrap()
        .instantiate()
        .unwrap()
}

/// The request of the plan, the last a scan asks, with its folded values of the target of
/// `formula` and the same request with the formula as its form, which the engine evaluates from
/// its own state.
fn folded_and_formed(
    rounds: &[Vec<SimulationRequest>],
    formula: &Formula,
) -> (SimulationRequest, SimulationRequest) {
    let folded = rounds.last().unwrap()[0].clone();
    assert_eq!(folded.start, 0.0, "the plan of a fold which is no chain");
    let mut formed = folded.clone();
    for change in &mut formed.changes {
        let n = change.values.len();
        change.values.retain(|(target, _)| target != formula.target);
        if change.values.len() < n {
            change.forms.push(formula.form());
        }
    }
    (folded, formed)
}

/// Two outputs are equal, every value by its bits.
fn assert_same(case: &str, a: &SimulationResult, b: &SimulationResult) {
    assert_eq!(a.columns, b.columns, "{case}: columns");
    assert_eq!(a.n_rows, b.n_rows, "{case}: rows");
    for (k, (u, v)) in a.values.iter().zip(&b.values).enumerate() {
        assert!(
            u.to_bits() == v.to_bits(),
            "{case}: value {k} (row {}, column {}) {u:?} != {v:?}",
            k / a.columns.len(),
            a.columns[k % a.columns.len()],
        );
    }
}

/// The fold of the formulas at `at` gives the result of the forms, bitwise, for the output of
/// times (with the time of the event) and for the steps of the integrator.
fn fold_is_the_form(case: &str, sbml: &str, at: &[f64]) {
    fold_of_model_is_the_form(case, &compile(sbml), at, "{}");
}

/// [`fold_is_the_form`] of a compiled model and a pre-initialization.
fn fold_of_model_is_the_form(case: &str, model: &Model, at: &[f64], preinit: &str) {
    assert!(!model.description.selections.is_empty());
    let mut instance = instance(model);
    for times in [Some(&[29.9][..]), None] {
        let case = format!(
            "{case}, {}",
            if times.is_some() { "times" } else { "steps" }
        );
        let sim = simulation(at, times, preinit);
        let direct = rounds(model, &sim, 20000);
        assert_eq!(direct.len(), 1);
        let actual = instance.simulate(&direct[0][0]).unwrap();
        // Keep the segment-by-segment fold as the independent reference.
        let forced = sim.replace(FRESH.text, &format!("({}) / 1", FRESH.text));
        let rounds = rounds(model, &forced, 20000);
        assert_eq!(rounds.len(), at.len() + 1);
        let (folded, formed) = folded_and_formed(&rounds, &FRESH);
        let expected = instance.simulate(&formed).unwrap();
        let result = instance.simulate(&folded).unwrap();
        assert_same(&case, &result, &expected);
        assert_same(&case, &actual, &expected);
        // no segment of a model which does not resume exactly resumes from the state after a
        // change
        for round in &rounds[..rounds.len() - 1] {
            assert_eq!(round[0].start, 0.0, "{case}: a segment resumed");
        }
    }
}

#[test]
fn a_formula_after_a_formula_at_the_time_of_an_event() {
    // the issue: the change at 29.9 is applied before the event of that time fires, the
    // formula at 60 reads the state with `k1` doubled
    fold_is_the_form("29.9 and 60", &events_toy(None, false, None), &[29.9, 60.0]);
}

#[test]
fn formulas_at_and_around_the_times_of_events() {
    let sbml = events_toy(None, false, None);
    for at in [
        &[30.0][..],
        &[29.9],
        &[60.0],
        &[30.0, 60.0],
        &[20.0, 29.9, 45.0, 60.0, 80.0],
    ] {
        fold_is_the_form(&format!("{at:?}"), &sbml, at);
    }
}

#[test]
fn a_formula_after_a_formula_at_the_time_of_an_event_of_a_trigger_true_at_the_start() {
    // a trigger whose initial value is true does not fire at the start of a segment
    fold_is_the_form(
        "initial value true",
        &events_toy(None, true, None),
        &[29.9, 60.0],
    );
}

#[test]
fn a_formula_after_a_formula_while_an_execution_is_pending() {
    // the event triggered at 20 executes at 35: a segment which resumed at 25 lost it
    let time = r#"<csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time"> time </csymbol>"#;
    let trigger = format!("<apply><geq/>{time}<cn>20</cn></apply>");
    fold_is_the_form(
        "pending",
        &events_toy(Some(&trigger), false, Some(15.0)),
        &[25.0, 60.0],
    );
}

#[test]
fn a_formula_after_a_formula_after_an_event_of_a_state() {
    // the event of a state, `[A] < 4`, fired before the change at 20
    let trigger = "<apply><lt/><ci>A</ci><cn>4</cn></apply>";
    fold_is_the_form(
        "state trigger",
        &events_toy(Some(trigger), false, None),
        &[20.0, 60.0],
    );
}

#[test]
fn a_formula_after_a_formula_of_a_model_with_a_delay() {
    // `A -> B` at `k1 delay(A, 5)`, no events: the history of the delay is no value a change
    // sets either, so a segment which resumed at 25 lost it
    let sbml = events_toy(None, false, None);
    let start = sbml.find("<listOfEvents>").unwrap();
    let end = sbml.find("</listOfEvents>").unwrap() + "</listOfEvents>".len();
    let law = "<apply><times/><ci>k1</ci><ci>A</ci><ci>V</ci></apply>";
    let delayed = r#"<apply><times/><ci>k1</ci><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/delay"> delay </csymbol><ci>A</ci><cn>5</cn></apply><ci>V</ci></apply>"#;
    let sbml = format!("{}{}", &sbml[..start], &sbml[end..]).replacen(law, delayed, 1);
    assert!(sbml.contains("delay") && !sbml.contains("<event "));
    fold_is_the_form("delay", &sbml, &[25.0, 60.0]);
}

/// A model of `A -> B` at `k1 A C / 10` and `B ->` at `k2 B`, `C` the unknown of the algebraic
/// rule `0 = A + B + C - 20` (integrated with IDA), with the parameter `A_fresh` of the formula,
/// and the species of `extra` (SBML elements of species).
fn without_events(law: &str, rules: &str, extra: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="fold_toy">
    <listOfCompartments>
      <compartment id="V" spatialDimensions="3" size="1" constant="true"/>
    </listOfCompartments>
    <listOfSpecies>
      <species id="A" compartment="V" initialConcentration="10" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
      <species id="B" compartment="V" initialConcentration="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
      {extra}
    </listOfSpecies>
    <listOfParameters>
      <parameter id="k1" value="0.1" constant="true"/>
      <parameter id="k2" value="0.05" constant="true"/>
      <parameter id="A_fresh" value="10" constant="true"/>
      <parameter id="C" value="10" constant="false"/>
    </listOfParameters>
    {rules}
    <listOfReactions>
      <reaction id="conversion" reversible="false">
        <listOfReactants><speciesReference species="A" stoichiometry="1" constant="true"/></listOfReactants>
        <listOfProducts><speciesReference species="B" stoichiometry="1" constant="true"/></listOfProducts>
        <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML">{law}</math></kineticLaw>
      </reaction>
      <reaction id="degradation" reversible="false">
        <listOfReactants><speciesReference species="B" stoichiometry="1" constant="true"/></listOfReactants>
        <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k2</ci><ci>B</ci><ci>V</ci></apply></math></kineticLaw>
      </reaction>
    </listOfReactions>
  </model>
</sbml>"#
    )
}

#[test]
fn a_formula_after_a_formula_of_a_model_with_an_algebraic_rule() {
    // `C` follows `0 = A + B + C - 20` and drives the conversion
    let rules = r#"<listOfRules><algebraicRule><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><minus/><apply><plus/><ci>A</ci><ci>B</ci><ci>C</ci></apply><cn>20</cn></apply></math></algebraicRule></listOfRules>"#;
    let law = "<apply><divide/><apply><times/><ci>k1</ci><ci>A</ci><ci>C</ci><ci>V</ci></apply><cn>10</cn></apply>";
    let model = compile(&without_events(law, rules, ""));
    assert!(model.description.n_algebraic > 0);
    fold_of_model_is_the_form("algebraic", &model, &[25.0, 60.0], "{}");
}

#[test]
fn a_formula_after_a_formula_of_a_model_with_a_driven_species() {
    // `X` is driven along the path `X__value + X__slope * (time - driven__t_ref)`, rising from
    // 2 at 0.05 per unit of time, and drives the conversion
    let law = "<apply><times/><ci>k1</ci><ci>A</ci><ci>X</ci><ci>V</ci></apply>";
    let x = r#"<species id="X" compartment="V" initialConcentration="2" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>"#;
    let compiled = sbmlsim_compiler::compile(
        &without_events(law, "", x),
        &sbmlsim_compiler::CompileOptions {
            driven: vec!["X".to_string()],
            ..Default::default()
        },
    )
    .unwrap();
    let model = Model {
        wasm: compiled.wasm,
        description: compiled.description,
    };
    assert_eq!(model.description.driven.len(), 1);
    fold_of_model_is_the_form("driven", &model, &[25.0, 60.0], r#"{"X__slope": 0.05}"#);
}

/// A sliding mode, `x' = k * piecewise(-1, x > 0, 1)` from `x = 0.5`, whose roots chatter from
/// `t = 0.5 / k` on.
const SLIDING: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="sliding">
    <listOfParameters>
      <parameter id="x" value="0.5" constant="false"/>
      <parameter id="k" value="1" constant="false"/>
    </listOfParameters>
    <listOfRules>
      <rateRule variable="x"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci> k </ci><piecewise><piece><cn> -1 </cn><apply><gt/><ci> x </ci><cn> 0 </cn></apply></piece><otherwise><cn> 1 </cn></otherwise></piecewise></apply></math></rateRule>
    </listOfRules>
  </model>
</sbml>"#;

/// The formula of the sliding mode, `k * 1.5 + 0 * x`: `1.5 * k` is exact and so is the form
/// `0 + 1.5 * k + 0 * x`.
const FASTER: Formula = Formula {
    target: "k",
    text: "(k * 1.5 + 0 * x) / 1",
    constant: 0.0,
    terms: &[("k", 1.5), ("x", 0.0)],
};

/// The time an integration failed at, of the message of a failed point or of the engine.
fn failed_at(message: &str) -> f64 {
    message
        .split("failed at t = ")
        .nth(1)
        .and_then(|rest| rest.split([' ', ')', ':']).next())
        .and_then(|t| t.parse().ok())
        .unwrap_or_else(|| panic!("the time of the failure: {message}"))
}

#[test]
fn roots_which_chatter_before_a_formula_of_a_fold_which_is_no_chain() {
    // every segment of a fold which is no chain (here: an output time within the resolution
    // before the first formula) carries the guard of the roots of the request of the plan at
    // its start, so its roots which chatter are guarded with the resolution of the whole
    // simulation, as the engine's own request of the plan does. The sliding mode chatters until
    // the bound of the steps ends the integration, in a segment or in the plan, so every run
    // fails, at the time the request of the plan with the formulas as forms fails (measured:
    // also before the guard, a segment without one, at the same time in all 24 runs)
    let model = compile(SLIDING);
    assert!(model.description.n_discontinuity_roots > 0);
    let mut instance = instance(&model);
    let (mut compared, mut failed) = (0, 0);
    for at in [
        &[0.4][..],
        &[0.5000000001],
        &[0.50000000025],
        &[0.4, 1.0],
        &[0.5000000001, 1.0],
        &[0.50000000025, 1.5],
    ] {
        for maximum_num_steps in [100, 500, 1000, 20000] {
            let case = format!("at {at:?}, {maximum_num_steps} steps");
            let extra = [at[0] - 1e-12];
            let simulation = simulation_of(&FASTER, at, 2.0, Some((10, &extra)), "{}");
            let (rounds, outcome) = outcome(&model, &simulation, maximum_num_steps);
            for round in &rounds {
                assert_eq!(round[0].start, 0.0, "{case}: a segment resumed");
            }
            // the engine's own request of the plan: the first segment to the end, with the
            // output of the plan and the formulas as forms
            let mut formed = rounds[0][0].clone();
            assert!(formed.root_guard.is_some(), "{case}: no guard");
            let mut times: Vec<f64> = (0..=10).map(|k| 2.0 * f64::from(k) / 10.0).collect();
            times.extend(extra);
            times.sort_by(f64::total_cmp);
            formed.end = 2.0;
            formed.output = sbmlsim_abi::Output::Times(times);
            formed.before_events = false;
            formed.root_guard = None;
            formed.selections = vec!["time".into(), "x".into(), "k".into()];
            formed.changes = at
                .iter()
                .map(|&time| sbmlsim_abi::Change {
                    time,
                    forms: vec![FASTER.form()],
                    ..Default::default()
                })
                .collect();
            let expected = instance.simulate(&formed);
            match (outcome, expected) {
                (Ok(()), Ok(expected)) => {
                    let folded = rounds.last().unwrap()[0].clone();
                    assert_eq!(folded.changes.len(), at.len(), "{case}");
                    let result = instance.simulate(&folded).unwrap();
                    assert_same(&case, &result, &expected);
                    compared += 1;
                }
                // the bound of the steps ends the integration in the chatter, a segment or the
                // plan, at the time the request of the plan ends
                (Err(message), Err(error)) => {
                    let error = error.to_string();
                    assert_eq!(failed_at(&message), failed_at(&error), "{case}: {message}");
                    failed += 1;
                }
                (outcome, expected) => {
                    panic!(
                        "{case}: the fold {outcome:?}, the forms {:?}",
                        expected.err()
                    )
                }
            }
        }
    }
    // the sliding mode chatters until the bound of the steps ends it: every run ends there
    println!("{compared} runs compared, {failed} end in the bound alike");
    assert_eq!(compared + failed, 24);
}

#[test]
fn relative_doses_need_one_request_even_with_events() {
    let model = compile(&events_toy(None, false, None));
    let at = (1..=100).map(f64::from).collect::<Vec<_>>();
    let simulation = simulation(&at, Some(&[]), "{}");
    let requests = rounds(&model, &simulation, 20000);
    assert_eq!(requests.len(), 1);
    let request = &requests[0][0];
    assert_eq!(request.changes.len(), 100);
    for change in &request.changes {
        assert_eq!(
            change.forms[0].terms,
            [("[A]".to_string(), 0.5), ("A_fresh".to_string(), 0.5)]
        );
    }
}
