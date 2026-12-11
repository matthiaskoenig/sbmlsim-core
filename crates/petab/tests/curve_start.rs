//! The start of the curve of a fit mapping in the extension `sbmlsim` (`observables.<id>.start`,
//! extension 0.10.0, sbmlsim#931): with `data_at_change` `before` a measurement at a change reads
//! the state before it, except the first points of a curve, which read the state after it. A
//! curve which starts before its data, e.g. urine collected from the dose whose first row is the
//! end of the first collection at the reset of the urine, has a first point only at its start.
//!
//! The model collects the urine at the rate `k`, `U(t) = k t`, and the urine is emptied at 24.
//! Two observables of `U` share the simulation: `from_dose` starts at the dose, 0, and
//! `from_reset` at its smallest time, the reset.

use std::collections::HashMap;

use sbmlsim_petab::{Executor, InMemory, Options, PetabError, PetabProblem, Plan};

const MODEL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="urine">
    <listOfParameters>
      <parameter id="k" value="2" constant="true"/>
      <parameter id="U" value="0" constant="false"/>
    </listOfParameters>
    <listOfRules>
      <rateRule variable="U"><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>k</ci></math></rateRule>
    </listOfRules>
  </model>
</sbml>"#;

const CONDITIONS: &str = "conditionId\ttargetId\ttargetValue
reset\tU\t0
";

const EXPERIMENTS: &str = "experimentId\ttime\tconditionId
collected\t0\t
collected\t24\treset
";

const OBSERVABLES: &str = "observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution
from_dose\tU\t1\tnormal
from_reset\tU\t1\tnormal
";

/// The urine at the end of the first collection, then of the second one at 36 and 48.
const MEASUREMENTS: &str = "observableId\texperimentId\ttime\tmeasurement
from_dose\tcollected\t24\t48
from_dose\tcollected\t36\t24
from_dose\tcollected\t48\t48
from_reset\tcollected\t24\t0
from_reset\tcollected\t36\t24
from_reset\tcollected\t48\t48
";

const PARAMETERS: &str = "parameterId\tlowerBound\tupperBound\tnominalValue\testimate
k\t0.1\t10\t2\ttrue
";

/// The plan of the problem with the extension, whose observable `from_dose` has the start
/// `start`; without one the extension names no observables.
fn plan(start: Option<&str>) -> Result<Plan, PetabError> {
    let observables = match start {
        Some(start) => format!(
            "    observables:\n      from_dose: {{kind: training, start: {start}}}\n      from_reset: {{kind: training}}\n"
        ),
        None => String::new(),
    };
    let yaml = format!(
        "format_version: 2.0.0
parameter_files: [parameters.tsv]
model_files:
  urine: {{location: model.xml, language: sbml}}
condition_files: [conditions.tsv]
experiment_files: [experiments.tsv]
observable_files: [observables.tsv]
measurement_files: [measurements.tsv]
extensions:
  sbmlsim:
    version: 0.10.0
    required: false
    settings: {{data_at_change: before}}
{observables}"
    );
    let mut files: InMemory = HashMap::new();
    for (name, text) in [
        ("problem.yaml", yaml),
        ("model.xml", MODEL.to_string()),
        ("conditions.tsv", CONDITIONS.to_string()),
        ("experiments.tsv", EXPERIMENTS.to_string()),
        ("observables.tsv", OBSERVABLES.to_string()),
        ("measurements.tsv", MEASUREMENTS.to_string()),
        ("parameters.tsv", PARAMETERS.to_string()),
    ] {
        files.insert(name.to_string(), text.into_bytes());
    }
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    Plan::new(&problem, &Options::default())
}

fn executor(start: Option<&str>) -> Executor {
    Executor::new(plan(start).unwrap()).unwrap()
}

/// The simulated measurements at the nominal parameters.
fn simulated(executor: &Executor) -> Vec<f64> {
    let evaluation = executor.evaluate(&executor.plan().nominal());
    assert!(evaluation.failures.is_empty(), "{:?}", evaluation.failures);
    evaluation.simulated
}

fn assert_close(got: &[f64], want: &[f64]) {
    assert_eq!(got.len(), want.len());
    for (g, w) in got.iter().zip(want) {
        assert!(
            (g - w).abs() <= 1e-6 * w.abs().max(1.0),
            "{got:?} != {want:?}"
        );
    }
}

#[test]
fn urine_collected_from_the_dose_reads_the_amount_collected_at_the_reset() {
    let executor = executor(Some("0"));
    let after: Vec<bool> = executor
        .plan()
        .measurements
        .iter()
        .map(|m| m.after)
        .collect();
    assert_eq!(after, [false, false, false, true, false, false]);
    // the curve which starts at the dose reads the urine collected until the reset, the one
    // which starts at the reset the emptied urine, in the same simulation
    assert_close(&simulated(&executor), &[48.0, 24.0, 48.0, 0.0, 24.0, 48.0]);
}

#[test]
fn without_a_start_the_first_point_is_the_smallest_time() {
    let executor = executor(None);
    assert_close(&simulated(&executor), &[0.0, 24.0, 48.0, 0.0, 24.0, 48.0]);
}

#[test]
fn a_start_at_the_smallest_time_is_the_start_without_one() {
    let executor = executor(Some("24"));
    assert_close(&simulated(&executor), &[0.0, 24.0, 48.0, 0.0, 24.0, 48.0]);
}

#[test]
fn a_start_which_is_no_number_is_refused() {
    let Err(err) = plan(Some("zero")) else {
        panic!("a start which is no number is read");
    };
    assert!(
        err.to_string()
            .contains("gives the fit mapping 'from_dose' the start \"zero\""),
        "{err}"
    );
}
