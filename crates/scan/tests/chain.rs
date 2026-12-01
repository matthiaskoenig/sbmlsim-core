//! The chain of a fold (`crate::fold`): a plan whose formulas at changes read the model is
//! simulated as segments which resume from each other up to its end, and its result is the one
//! of the fold before the chain, whose last request integrated the plan from its start again,
//! bitwise.
//!
//! The result before the chain is the one of a twin of the model which the chain does not
//! resume: the same model with the stoichiometry of a product set by an initial assignment (to
//! the number it has), whose value no change of the state sets, so its fold resumes the
//! segments but integrates the plan from its start, as every fold did before the chain. The
//! twin integrates the same equations with the same numbers, so its result is the one of the
//! model before the chain.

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

/// The twin of a model the chain does not resume, see the module.
fn twin(sbml: &str) -> String {
    let product = r#"<speciesReference species="T" stoichiometry="1" constant="true"/>"#;
    assert!(sbml.contains(product));
    sbml.replacen(
        product,
        r#"<speciesReference id="st" species="T" stoichiometry="1" constant="true"/>"#,
        1,
    )
    .replacen(
        "<listOfRules>",
        r#"<listOfInitialAssignments>
      <initialAssignment symbol="st">
        <math xmlns="http://www.w3.org/1998/Math/MathML"><cn> 1 </cn></math>
      </initialAssignment>
    </listOfInitialAssignments>
    <listOfRules>"#,
        1,
    )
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

/// The rounds a scan asked and its result.
fn run(model: &Model, simulation: &str) -> (Vec<Vec<SimulationRequest>>, ScanResult) {
    let mut scan = Scan::open(
        request("fold_nonlinear", &scan(simulation, &[]), &[]),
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
                scan.tell(answers).unwrap();
            }
            Ask::Observe(_) => panic!("no observable is asked"),
            Ask::Done => break,
        }
    }
    let result = scan.result().unwrap();
    assert!(result.errors.is_none());
    (rounds, result)
}

/// The start of the last request a scan asked, the one of its plan.
fn last_start(rounds: &[Vec<SimulationRequest>]) -> f64 {
    rounds.last().unwrap()[0].start
}

/// Two results are equal, every value by its bits (`NaN` equal to `NaN`).
fn assert_same(case: &str, a: &ScanResult, b: &ScanResult) {
    assert_eq!(a.sizes, b.sizes, "{case}: sizes");
    assert_eq!(a.variables.len(), b.variables.len(), "{case}: variables");
    for (x, y) in a.variables.iter().zip(&b.variables) {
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
    let (chained, result) = run(&compile(sbml), simulation);
    let (folded, expected) = run(&compile(&twin(sbml)), simulation);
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
    // a root between the changes, and a root at the time of the second change
    for at in [2.5, 4.0] {
        let model = compile(&piecewise(at));
        assert!(model.description.n_discontinuity_roots > 0);
        assert!(model.description.time_dependent);
        for (output, case) in [(STEPS, "steps"), (r#""times": null, "steps": 12"#, "times")] {
            let case = format!("piecewise at {at} {case}");
            chain_is_the_fold(
                &case,
                &piecewise(at),
                &simulation(6.0, output, FORMULAS, "null"),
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
