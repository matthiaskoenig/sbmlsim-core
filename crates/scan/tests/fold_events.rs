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

/// The formula of every change, `(1 - 0.5)*[A] + 0.5*A_fresh`, as the form the engine
/// evaluates from its own state with the same operations: `0.5 * [A]` is exact, so
/// `5 + 0.5 * [A]` is the formula to the bit.
const FORMULA: &str = "(1 - 0.5)*[A] + 0.5*A_fresh";

/// The simulation of `Simulation.to_dict()` from 0 to 100 with the formula at every time of
/// `at`, the output the times `0, 1, ..., 100` and `extra`, or the steps of the integrator.
fn simulation(at: &[f64], times: Option<&[f64]>) -> String {
    let changes: Vec<String> = at
        .iter()
        .map(|t| format!(r#"{{"times": [{t:?}], "values": {{"[A]": "{FORMULA}"}}}}"#))
        .collect();
    let output = match times {
        Some(extra) => {
            let mut times: Vec<f64> = (0..=100)
                .map(f64::from)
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
        r#"{{"type": "Simulation", "time_unit": null, "start": 0.0, "end": 100.0, "preinit_changes": {{}}, "changes": [{}], "presimulation": null, {output}, "time_shift": 0.0}}"#,
        changes.join(", ")
    )
}

/// The rounds of requests a scan of one point asks, each answered by the engine.
fn rounds(model: &Model, simulation: &str) -> Vec<Vec<SimulationRequest>> {
    let selections: Vec<&str> = std::iter::once("time")
        .chain(model.description.selections.iter().map(|s| s.id.as_str()))
        .collect();
    let options = vec![
        ("selections", serde_json::json!(selections)),
        (
            "settings",
            serde_json::json!({
                "relative_tolerance": 1e-6,
                "maximum_num_steps": 20000,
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
                scan.tell(answers).unwrap();
            }
            Ask::Observe(_) => panic!("no observable is asked"),
            Ask::Done => break,
        }
    }
    let result = scan.result().unwrap();
    assert!(result.errors.is_none());
    rounds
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

/// The request of the plan, the last a scan asks, with its folded values of `[A]` and the same
/// request with the formulas as forms, which the engine evaluates from its own state.
fn folded_and_formed(rounds: &[Vec<SimulationRequest>]) -> (SimulationRequest, SimulationRequest) {
    let folded = rounds.last().unwrap()[0].clone();
    assert_eq!(
        folded.start, 0.0,
        "the plan of a model with events from its start"
    );
    let mut formed = folded.clone();
    for change in &mut formed.changes {
        change.values.retain(|(target, _)| target != "[A]");
        change.forms.push(Form {
            target: "[A]".to_string(),
            constant: 5.0,
            terms: vec![("[A]".to_string(), 0.5)],
        });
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
    let model = compile(sbml);
    let mut instance = instance(&model);
    for times in [Some(&[29.9][..]), None] {
        let case = format!(
            "{case}, {}",
            if times.is_some() { "times" } else { "steps" }
        );
        let rounds = rounds(&model, &simulation(at, times));
        let (folded, formed) = folded_and_formed(&rounds);
        let expected = instance.simulate(&formed).unwrap();
        let result = instance.simulate(&folded).unwrap();
        assert_same(&case, &result, &expected);
        // no segment of a model with events resumes from the state after a change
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
