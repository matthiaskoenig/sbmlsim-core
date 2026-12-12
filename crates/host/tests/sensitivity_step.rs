//! The step of the differences along a forward sensitivity: relative to the value of its
//! target, also for a target far below 1, and the value or 1, whichever is larger, for a target
//! which varies on its linear scale (`linear_sensitivities`) or whose value is below the
//! rounding of 1.
//!
//! `y' = -k n y` with `y(0) = 1`, `k = 1e-9` and `n = 1e9` is `y = exp(-t)`, so
//! `dy/dk = -n t exp(-t)`. The assignment rule `z = y^2` has `dz/dk = -2 n t exp(-2 t)`, and
//! the event at `t = 1` which assigns `w = y^2` has `dw/dk = -2 n exp(-2)` after it. Both are
//! differences of the math along the sensitivity: the state moved by the step times `dy/dk`.
//! With a step of `1.5e-8` absolute, 15 times `k` itself, that moved `y` by 15 times itself
//! per unit of time, and the derivatives were off by many times their own size (the secant of
//! `y^2` over that span); with a step relative to `k` they are right to the tolerances.
//!
//! The assignment rule `u = y + o` has `du/do = 1` for an offset `o` at 0 or close to it: a
//! step relative to an offset of `1e-12` would be `1.5e-20`, which `y + o` rounds away.

use sbmlsim_abi::{IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest};
use sbmlsim_compiler::{CompileOptions, compile};
use sbmlsim_host::{NativeInstance, Runtime};

const MATH: &str = r#"xmlns="http://www.w3.org/1998/Math/MathML""#;

/// The parameter of the sensitivity and the number it multiplies.
const K: f64 = 1e-9;
const N: f64 = 1e9;

fn sbml() -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="small">
<listOfParameters>
  <parameter id="y" value="1" constant="false"/>
  <parameter id="z" value="1" constant="false"/>
  <parameter id="w" value="0" constant="false"/>
  <parameter id="u" value="1" constant="false"/>
  <parameter id="k" value="{K}" constant="true"/>
  <parameter id="n" value="{N}" constant="true"/>
  <parameter id="o" value="0" constant="true"/>
</listOfParameters>
<listOfRules>
  <rateRule variable="y"><math {MATH}><apply><times/>
    <apply><minus/><ci>k</ci></apply><ci>n</ci><ci>y</ci>
  </apply></math></rateRule>
  <assignmentRule variable="z"><math {MATH}><apply><times/><ci>y</ci><ci>y</ci></apply></math></assignmentRule>
  <assignmentRule variable="u"><math {MATH}><apply><plus/><ci>y</ci><ci>o</ci></apply></math></assignmentRule>
</listOfRules>
<listOfEvents>
  <event id="square" useValuesFromTriggerTime="true">
    <trigger initialValue="false" persistent="true"><math {MATH}><apply><geq/>
      <csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">time</csymbol>
      <cn>1</cn>
    </apply></math></trigger>
    <listOfEventAssignments>
      <eventAssignment variable="w"><math {MATH}><apply><times/><ci>y</ci><ci>y</ci></apply></math></eventAssignment>
    </listOfEventAssignments>
  </event>
</listOfEvents>
</model></sbml>"#
    )
}

fn instance() -> NativeInstance {
    let compiled = compile(&sbml(), &CompileOptions::default()).unwrap();
    Runtime::embedded()
        .unwrap()
        .load(&compiled.wasm, &compiled.description)
        .unwrap()
        .instantiate_native()
        .unwrap()
}

fn request(selections: &[&str], sensitivities: &[&str], linear: &[&str]) -> SimulationRequest {
    let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect();
    SimulationRequest {
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 4.0,
        output: Output::Uniform { steps: 8 },
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: ids(selections),
        settings: IntegratorSettings {
            relative_tolerance: 1e-10,
            ..IntegratorSettings::default()
        },
        seed: Some(0),
        sensitivities: ids(sensitivities),
        linear_sensitivities: ids(linear),
        local_errors: false,
        root_guard: None,
    }
}

/// The time and the sensitivity of the first column after the time in the first target, of
/// every row.
fn derivatives(instance: &mut NativeInstance, request: &SimulationRequest) -> Vec<(f64, f64)> {
    let result = instance.simulate(request).unwrap();
    let sensitivities = result.sensitivities.as_ref().expect("the sensitivities");
    let (width, k) = (result.columns.len(), sensitivities.parameters.len());
    (0..result.n_rows)
        .map(|row| {
            (
                result.values[row * width],
                sensitivities.values[(row * width + 1) * k],
            )
        })
        .collect()
}

#[test]
fn the_sensitivities_of_a_small_parameter_are_the_derivatives_of_math_not_linear() {
    let mut instance = instance();
    let result = instance
        .simulate(&request(&["time", "y", "z", "w"], &["k"], &[]))
        .unwrap();
    let sensitivities = result.sensitivities.as_ref().expect("the sensitivities");
    let width = result.columns.len();
    for row in 0..result.n_rows {
        let t = result.values[row * width];
        let expected = [
            -N * t * (-t).exp(),
            -2.0 * N * t * (-2.0 * t).exp(),
            if t >= 1.0 {
                -2.0 * N * (-2.0f64).exp()
            } else {
                0.0
            },
        ];
        for (column, expected) in (1..width).zip(expected) {
            let value = sensitivities.values[row * width + column];
            // the derivatives are of the size of `n`
            assert!(
                (value - expected).abs() < 1e-6 * N,
                "t = {t}: the derivative of {} in k is {value} and not {expected}",
                result.columns[column]
            );
        }
    }
}

#[test]
fn the_sensitivity_of_an_offset_at_zero_is_its_derivative() {
    let mut instance = instance();
    // an offset on its linear scale close to 0, and one whose value is below the rounding of
    // 1 (a nominal value a fit left at `-1.06e-22`), which take the step of a value of 1
    for (offset, linear) in [(1e-12, &["o"][..]), (-1.06e-22, &[][..]), (0.0, &[][..])] {
        let mut request = request(&["time", "u"], &["o"], linear);
        request.preinit = vec![("o".to_string(), offset)];
        for (t, value) in derivatives(&mut instance, &request) {
            assert!(
                (value - 1.0).abs() < 1e-6,
                "o = {offset}, t = {t}: du/do is {value} and not 1"
            );
        }
    }
}

#[test]
fn a_linear_sensitivity_is_one_of_the_sensitivities() {
    let error = instance()
        .simulate(&request(&["time", "u"], &["k"], &["o"]))
        .unwrap_err();
    assert!(
        error.to_string().contains("no sensitivity of the request"),
        "{error}"
    );
}
