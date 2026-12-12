//! The forward sensitivities take part in the error test of a step: a sensitivity which moves
//! where its state does not is integrated to the tolerance all the same.
//!
//! `y' = -k (y - a)` with `y(0) = 1 = a` holds `y` at `1` for the whole run, so the error
//! test of the state alone lets the steps grow without a bound. The sensitivity of `y` in `a`
//! starts at 0 (the initial value of `y` is a number, not `a`) and relaxes to 1,
//! `dy/da = 1 - exp(-k t)`: in the steps of the state alone it was 36 % off at the relative
//! tolerance `1e-8` (four steps over the run), in its own steps it is right to `2e-8`.

use sbmlsim_abi::{
    IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest, SimulationResult,
};
use sbmlsim_compiler::{CompileOptions, compile};
use sbmlsim_host::Runtime;

const MATH: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;

/// The rate of the relaxation.
const K: f64 = 2.0;

fn sbml() -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="relaxation">
<listOfParameters>
  <parameter id="y" value="1" constant="false"/>
  <parameter id="k" value="{K}" constant="true"/>
  <parameter id="a" value="1" constant="true"/>
</listOfParameters>
<listOfRules>
  <rateRule variable="y"><math {MATH}><apply><times/>
    <apply><minus/><ci>k</ci></apply>
    <apply><minus/><ci>y</ci><ci>a</ci></apply>
  </apply></math></rateRule>
</listOfRules>
</model></sbml>"#
    )
}

fn request() -> SimulationRequest {
    SimulationRequest {
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 10.0,
        output: Output::Uniform { steps: 10 },
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: vec!["time".to_string(), "y".to_string()],
        settings: IntegratorSettings {
            relative_tolerance: 1e-8,
            ..IntegratorSettings::default()
        },
        seed: Some(0),
        sensitivities: vec!["a".to_string()],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
    }
}

/// The sensitivity of `y` in `a` of every row, with the time of the row.
fn sensitivities(result: &SimulationResult) -> Vec<(f64, f64)> {
    let sensitivities = result.sensitivities.as_ref().expect("the sensitivities");
    let width = result.columns.len();
    (0..result.n_rows)
        .map(|row| {
            (
                result.values[row * width],
                sensitivities.values[row * width + 1],
            )
        })
        .collect()
}

#[test]
fn a_sensitivity_which_moves_where_its_state_does_not_is_integrated_to_the_tolerance() {
    let compiled = compile(&sbml(), &CompileOptions::default()).unwrap();
    assert!(compiled.description.jacobian_p.is_some());
    let runtime = Runtime::embedded().unwrap();
    let mut instance = runtime
        .load(&compiled.wasm, &compiled.description)
        .unwrap()
        .instantiate_native()
        .unwrap();
    let result = instance.simulate(&request()).unwrap();
    for (t, value) in sensitivities(&result) {
        let expected = 1.0 - (-K * t).exp();
        assert!(
            (value - expected).abs() < 1e-6,
            "t = {t}: dy/da is {value} and not {expected}"
        );
    }
    // the state itself is the same in every step, the sensitivity takes the steps
    let width = result.columns.len();
    for row in 0..result.n_rows {
        assert_eq!(result.values[row * width + 1], 1.0);
    }
    assert!(instance.stats().steps > 20, "{:?}", instance.stats());
}
