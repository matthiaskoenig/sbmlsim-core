use super::*;
use crate::{ModuleCache, NativeRuntime};
use sbmlsim_abi::{Change, IntegratorSettings, SIMULATION_CONTRACT, Tolerance};

fn instance() -> NativeInstance {
    let source = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
    <model id="response" timeUnits="second">
      <listOfParameters>
        <parameter id="u" value="1" constant="false"/>
        <parameter id="y" value="0" constant="false"/>
        <parameter id="gain" value="1" constant="true"/>
        <parameter id="total" constant="false"/>
      </listOfParameters>
      <listOfRules>
        <rateRule variable="u"><math xmlns="http://www.w3.org/1998/Math/MathML"><cn>0</cn></math></rateRule>
        <rateRule variable="y"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>gain</ci><ci>u</ci></apply></math></rateRule>
        <assignmentRule variable="total"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><plus/><ci>y</ci><ci>gain</ci></apply></math></assignmentRule>
      </listOfRules>
    </model></sbml>"#;
    NativeRuntime::new(None, ModuleCache::Disabled)
        .unwrap()
        .load_sbml(source, &[])
        .unwrap()
        .instantiate_native()
        .unwrap()
}

fn request(gain: f64) -> SimulationRequest {
    SimulationRequest {
        contract: SIMULATION_CONTRACT.into(),
        start: 0.,
        end: 2.,
        output: Output::IntegratorSteps,
        preinit: vec![("gain".into(), gain)],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections: ["time", "u", "y", "total"].map(str::to_owned).to_vec(),
        settings: IntegratorSettings {
            replay_rate_rules: true,
            relative_tolerance: 1e-8,
            absolute_tolerance: Tolerance::Scalar(1e-8),
            ..Default::default()
        },
        seed: None,
        sensitivities: vec![],
        linear_sensitivities: vec![],
        local_errors: false,
        root_guard: None,
    }
}

#[test]
fn columns_and_remainder_lanes_follow_their_own_gain() {
    let mut engine = instance();
    let requests = [1., 0.5, 2., 4., 0.].map(request);
    let tables = engine.rate_rule_batch(&requests).unwrap();
    assert_eq!(tables.len(), requests.len());
    for (r, t) in requests.iter().zip(tables) {
        let gain = r.preinit[0].1;
        assert_eq!(t.columns, r.selections);
        let (rows, remainder) = t.values.as_chunks::<4>();
        assert!(remainder.is_empty());
        for row in rows {
            assert_eq!(row[1], 1.);
            assert!((row[2] - gain * row[0]).abs() < 1e-9);
            assert!((row[3] - gain * (1. + row[0])).abs() < 1e-9);
        }
    }
}

#[test]
fn one_condition_keeps_only_its_fixed_driver() {
    let mut engine = instance();
    let mut r = request(1.);
    r.output = Output::Times(vec![0., 0.5, 1.5, 2.]);
    let plan = engine.prepare(&r, &["gain".into()]).unwrap();
    for gain in [1., 2., 0., 0.25] {
        let out = engine.simulate_prepared(&plan, &[gain]).unwrap();
        assert!(plan.inner.replay.get().unwrap().is_some());
        assert_eq!(out.n_rows, 4);
        assert!((out.values[14] - 2. * gain).abs() < 1e-9);
    }
    assert!(engine.simulate_prepared(&plan, &[f64::NAN]).is_err());
    assert!(engine.simulate_prepared(&plan, &[]).is_err());
}

#[test]
fn incompatible_batches_keep_the_coupled_solver() {
    let mut engine = instance();
    let a = request(1.);
    let mut b = request(2.);
    b.end = 3.;
    assert!(engine.rate_rule_batch(&[a.clone(), b]).is_none());
    for mode in 0..4 {
        let mut batch = [a.clone(), request(2.)];
        for r in &mut batch {
            match mode {
                0 => r.settings.replay_rate_rules = false,
                1 => r.local_errors = true,
                2 => r.changes.push(Change {
                    time: 1.,
                    values: vec![("y".into(), 0.)],
                    increments: vec![],
                    forms: vec![],
                }),
                _ => r.sensitivities.push("gain".to_string()),
            }
        }
        assert!(engine.rate_rule_batch(&batch).is_none());
    }
}
