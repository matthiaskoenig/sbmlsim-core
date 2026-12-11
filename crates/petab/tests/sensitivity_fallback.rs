//! An experiment whose forward sensitivities are not finite where its simulation is: the
//! evaluation with sensitivities takes the central differences of its simulated values for
//! its derivatives, as the jacobian of a fit does, instead of `NaN`.
//!
//! The model is `y' = -k y sqrt(1 - q w)`, whose rate has no derivative in `q` at `q w = 1`:
//! the simulation there holds `y` at its start, but the sensitivity of `q` is not finite. The
//! second experiment sets `w` to `0.5`, where its sensitivities are finite. An experiment
//! whose sensitivities stop at the maximum number of steps falls back the same way, which
//! `tests/sensitivities.rs` checks on a problem of the PEtab benchmark collection.

use std::collections::HashMap;

use sbmlsim_petab::{Executor, InMemory, Options, PetabProblem, Plan, SensitivityEvaluation};

const MODEL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="pole">
    <listOfParameters>
      <parameter id="y" value="1" constant="false"/>
      <parameter id="k" value="0.3" constant="true"/>
      <parameter id="q" value="0.5" constant="true"/>
      <parameter id="w" value="1" constant="true"/>
    </listOfParameters>
    <listOfRules>
      <rateRule variable="y">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <apply><times/>
            <apply><minus/><ci>k</ci></apply>
            <ci>y</ci>
            <apply><root/><apply><minus/><cn>1</cn><apply><times/><ci>q</ci><ci>w</ci></apply></apply></apply>
          </apply>
        </math>
      </rateRule>
    </listOfRules>
  </model>
</sbml>
"#;

const YAML: &str = "format_version: 2.0.0
parameter_files: [parameters.tsv]
model_files:
  pole: {location: model.xml, language: sbml}
condition_files: [conditions.tsv]
experiment_files: [experiments.tsv]
observable_files: [observables.tsv]
measurement_files: [measurements.tsv]
";

const CONDITIONS: &str = "conditionId\ttargetId\ttargetValue
start\ty\t1
half\tw\t0.5
";

const EXPERIMENTS: &str = "experimentId\ttime\tconditionId
free\t0\tstart
held\t0\thalf
";

const OBSERVABLES: &str = "observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution
obs_y\ty\t0.05\tnormal
";

/// `k` on `log10` (positive finite bounds), `q` on the linear scale up to its pole.
const PARAMETERS: &str = "parameterId\tlowerBound\tupperBound\tnominalValue\testimate
k\t0.01\t10\t0.3\ttrue
q\t0\t1\t1\ttrue
";

const TIMES: [f64; 5] = [1.0, 2.0, 3.0, 4.0, 5.0];

fn executor() -> Executor {
    let mut measurements = "observableId\texperimentId\ttime\tmeasurement\n".to_string();
    for experiment in ["free", "held"] {
        for t in TIMES {
            let value = (-0.2 * t).exp();
            measurements.push_str(&format!("obs_y\t{experiment}\t{t}\t{value}\n"));
        }
    }
    let mut files: InMemory = HashMap::new();
    for (name, text) in [
        ("problem.yaml", YAML.to_string()),
        ("model.xml", MODEL.to_string()),
        ("conditions.tsv", CONDITIONS.to_string()),
        ("experiments.tsv", EXPERIMENTS.to_string()),
        ("observables.tsv", OBSERVABLES.to_string()),
        ("measurements.tsv", measurements),
        ("parameters.tsv", PARAMETERS.to_string()),
    ] {
        files.insert(name.to_string(), text.into_bytes());
    }
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    Executor::new(Plan::new(&problem, &Options::default()).unwrap()).unwrap()
}

#[test]
fn an_experiment_whose_sensitivities_are_not_finite_takes_the_central_differences() {
    let executor = executor();
    let x = [0.3, 1.0];
    let SensitivityEvaluation {
        evaluation,
        derivatives,
        fallbacks,
    } = executor.evaluate_sensitivities(&x).unwrap();
    assert!(evaluation.failures.is_empty(), "{:?}", evaluation.failures);
    assert_eq!(fallbacks.len(), 1, "{fallbacks:?}");
    let free = &executor.plan().simulations[fallbacks[0]].measurements;
    assert_eq!(free, &[0, 1, 2, 3, 4]);
    assert!(derivatives.iter().all(|d| d.is_finite()), "{derivatives:?}");
    // the evaluation of the experiment which fell back is the one of its simulation
    let plain = executor.evaluate(&x);
    assert_eq!(evaluation.simulated, plain.simulated);
    assert_eq!(evaluation.llh, plain.llh);

    // `q = 1` is its upper bound: the one-sided difference of the fit below it, over a step of
    // 1e-3 of the linear scale, out of the plain evaluations of its points
    let h = -1e-3;
    let at = |q: f64| executor.evaluate(&[0.3, q]).simulated;
    let (above, twice) = (at(1.0 + h), at(1.0 + 2.0 * h));
    for &m in free {
        // `y` stays at 1 for every `k` at the pole
        assert_eq!(derivatives[m * 2], 0.0);
        let expected = (-3.0 * plain.simulated[m] + 4.0 * above[m] - twice[m]) / (2.0 * h);
        assert_eq!(derivatives[m * 2 + 1], expected, "measurement {m}");
        assert!(expected > 0.0);
    }
    // the other experiment keeps its sensitivities: `y = exp(-k t s)` with `s = sqrt(1 - q / 2)`
    let s = 0.5f64.sqrt();
    for (m, t) in (5..10).zip(TIMES) {
        let y = (-0.3 * t * s).exp();
        for (column, expected) in [-t * s * y, 0.3 * t * y * 0.25 / s].into_iter().enumerate() {
            let derivative = derivatives[m * 2 + column];
            assert!(
                (derivative - expected).abs() <= 1e-5 * expected.abs(),
                "measurement {m}, column {column}: {derivative} != {expected}"
            );
        }
    }

    // away from the pole every experiment integrates its sensitivities
    let away = executor.evaluate_sensitivities(&[0.3, 0.9]).unwrap();
    assert!(away.fallbacks.is_empty());
    assert!(away.evaluation.failures.is_empty());
    assert!(away.derivatives.iter().all(|d| d.is_finite()));
}
