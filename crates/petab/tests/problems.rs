//! A problem of PEtab v2 in memory, evaluated against its analytic solution and fitted.
//!
//! The model is the conversion `A <-> B` of first order, whose solution from `A(0) = a`,
//! `B(0) = 0` is `A(t) = a (k2 + k1 exp(-(k1 + k2) t)) / (k1 + k2)`. The problem has two
//! experiments, one of a condition which reads a fixed parameter and one of a change after the
//! start which reads the state (`A + 1`), an observable with a placeholder whose value is an
//! estimated parameter, a log-normal noise, an estimated noise and a prior.

use std::collections::HashMap;

use sbmlsim_abi::{IntegratorSettings, Tolerance};
use sbmlsim_fit::{JacobianChoice, Scale, Settings};
use sbmlsim_petab::{Executor, InMemory, Options, PetabError, PetabProblem, Plan};

const MODEL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="conversion">
    <listOfCompartments>
      <compartment id="c" size="1" constant="true"/>
    </listOfCompartments>
    <listOfSpecies>
      <species id="A" compartment="c" initialConcentration="1" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
      <species id="B" compartment="c" initialConcentration="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
    </listOfSpecies>
    <listOfParameters>
      <parameter id="k1" value="0.8" constant="true"/>
      <parameter id="k2" value="0.6" constant="true"/>
    </listOfParameters>
    <listOfReactions>
      <reaction id="forward" reversible="false">
        <listOfReactants><speciesReference species="A" stoichiometry="1" constant="true"/></listOfReactants>
        <listOfProducts><speciesReference species="B" stoichiometry="1" constant="true"/></listOfProducts>
        <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k1</ci><ci>A</ci></apply></math></kineticLaw>
      </reaction>
      <reaction id="backward" reversible="false">
        <listOfReactants><speciesReference species="B" stoichiometry="1" constant="true"/></listOfReactants>
        <listOfProducts><speciesReference species="A" stoichiometry="1" constant="true"/></listOfProducts>
        <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k2</ci><ci>B</ci></apply></math></kineticLaw>
      </reaction>
    </listOfReactions>
  </model>
</sbml>"#;

const YAML: &str = "format_version: 2.0.0
parameter_files: [parameters.tsv]
model_files:
  conversion: {location: model.xml, language: sbml}
condition_files: [conditions.tsv]
experiment_files: [experiments.tsv]
observable_files: [observables.tsv]
measurement_files: [measurements.tsv]
";

const CONDITIONS: &str = "conditionId\ttargetId\ttargetValue
low\tA\t1
high\tA\ta_high
dose\tA\tA + 1
";

const EXPERIMENTS: &str = "experimentId\ttime\tconditionId
e1\t0\tlow
e2\t0\thigh
e2\t5\tdose
";

const OBSERVABLES: &str =
    "observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution\tobservablePlaceholders
obs_a\tA\tsigma_a\tnormal\t
obs_b\tscale * B\t0.1\tlog-normal\tscale
";

/// The measurements as `(observable, experiment, time, scale)`.
const MEASURED: [(&str, &str, f64, &str); 12] = [
    ("obs_a", "e1", 0.0, ""),
    ("obs_a", "e1", 1.0, ""),
    ("obs_a", "e1", 2.0, ""),
    ("obs_a", "e1", 10.0, ""),
    ("obs_b", "e1", 1.0, "2"),
    ("obs_b", "e1", 10.0, "2"),
    ("obs_a", "e2", 0.0, ""),
    ("obs_a", "e2", 2.0, ""),
    ("obs_a", "e2", 5.0, ""),
    ("obs_a", "e2", 7.0, ""),
    ("obs_b", "e2", 5.0, "scale_b"),
    ("obs_b", "e2", 10.0, "scale_b"),
];

fn measurements(values: &[f64]) -> String {
    let mut table =
        "observableId\texperimentId\ttime\tmeasurement\tobservableParameters\n".to_string();
    for ((observable, experiment, time, scale), value) in MEASURED.iter().zip(values) {
        table.push_str(&format!(
            "{observable}\t{experiment}\t{time}\t{value}\t{scale}\n"
        ));
    }
    table
}

fn files(parameters: &str, values: &[f64]) -> InMemory {
    let mut files: InMemory = HashMap::new();
    for (name, text) in [
        ("problem.yaml", YAML.to_string()),
        ("model.xml", MODEL.to_string()),
        ("conditions.tsv", CONDITIONS.to_string()),
        ("experiments.tsv", EXPERIMENTS.to_string()),
        ("observables.tsv", OBSERVABLES.to_string()),
        ("measurements.tsv", measurements(values)),
        ("parameters.tsv", parameters.to_string()),
    ] {
        files.insert(name.to_string(), text.into_bytes());
    }
    files
}

const PARAMETERS: &str = "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tpriorDistribution\tpriorParameters
k1\t0.001\t10\t0.8\ttrue\tnormal\t1;0.5
k2\t0.001\t10\t0.6\ttrue\t\t
sigma_a\t0.01\t1\t0.05\ttrue\t\t
scale_b\t0.1\t10\t2\ttrue\t\t
a_high\t\t\t2\tfalse\t\t
";

fn executor(parameters: &str, values: &[f64]) -> Executor {
    let problem = PetabProblem::read("problem.yaml", &files(parameters, values)).unwrap();
    let plan = Plan::new(&problem, &Options::default()).unwrap();
    Executor::new(plan).unwrap()
}

/// `A(t)` of the conversion from `A(0) = a`, `B(0) = b`.
fn analytic(a: f64, b: f64, k1: f64, k2: f64, t: f64) -> f64 {
    let total = a + b;
    let equilibrium = total * k2 / (k1 + k2);
    equilibrium + (a - equilibrium) * (-(k1 + k2) * t).exp()
}

/// The values of the measurements of the analytic solution at the nominal parameters.
fn exact(k1: f64, k2: f64, scale_b: f64) -> Vec<f64> {
    MEASURED
        .iter()
        .map(|(observable, experiment, time, _)| {
            let (a, b) = match (*experiment, *time > 5.0) {
                ("e1", _) => (analytic(1.0, 0.0, k1, k2, *time), None),
                (_, false) if *time < 5.0 => (analytic(2.0, 0.0, k1, k2, *time), None),
                _ => {
                    // the dose at 5 adds 1 to A, the measurement at 5 reads the state after it
                    let a5 = analytic(2.0, 0.0, k1, k2, 5.0);
                    let b5 = 2.0 - a5;
                    let a = analytic(a5 + 1.0, b5, k1, k2, *time - 5.0);
                    (a, Some(3.0 - a))
                }
            };
            match *observable {
                "obs_a" => a,
                _ => {
                    let b = b.unwrap_or(match *experiment {
                        "e1" => 1.0 - a,
                        _ => 2.0 - a,
                    });
                    let scale = if *experiment == "e1" { 2.0 } else { scale_b };
                    scale * b
                }
            }
        })
        .collect()
}

#[test]
fn the_simulations_are_the_analytic_solution() {
    let truth = exact(0.8, 0.6, 2.0);
    let executor = executor(PARAMETERS, &truth);
    let x = executor.plan().nominal();
    let evaluation = executor.evaluate(&x);
    assert!(evaluation.failures.is_empty(), "{:?}", evaluation.failures);
    for (k, (simulated, expected)) in evaluation.simulated.iter().zip(&truth).enumerate() {
        assert!(
            (simulated - expected).abs() <= 1e-6 * expected.abs().max(1.0),
            "measurement {k}: {simulated} != {expected}"
        );
    }
    // the data is the simulation: every residual is zero, the log-likelihood is the sum of the
    // normalizations of the densities
    assert!(evaluation.chi2 < 1e-6, "{}", evaluation.chi2);
    let normalization: f64 = MEASURED
        .iter()
        .zip(&truth)
        .map(|((observable, ..), value)| match *observable {
            "obs_a" => -0.5 * (2.0 * std::f64::consts::PI * 0.05f64.powi(2)).ln(),
            _ => -0.5 * (2.0 * std::f64::consts::PI * 0.01f64 * value * value).ln(),
        })
        .sum();
    assert!(
        (evaluation.llh - normalization).abs() < 1e-3,
        "{} != {normalization}",
        evaluation.llh
    );
    // the prior of k1 and the uniform priors of PEtab of the others
    let priors: HashMap<&str, f64> = evaluation
        .log_priors
        .iter()
        .map(|(id, value)| (id.as_str(), *value))
        .collect();
    assert_eq!(priors.len(), 4);
    assert!((priors["k2"] + (10.0f64 - 0.001).ln()).abs() < 1e-15);
}

#[test]
fn repeated_and_concurrent_evaluations_reset_every_experiment() {
    let executor = executor(PARAMETERS, &exact(0.8, 0.6, 2.0));
    let nominal = executor.plan().nominal();
    let first = executor.evaluate(&nominal);
    assert!(first.failures.is_empty(), "{:?}", first.failures);
    let mut changed = nominal.clone();
    changed[0] = 1.4;
    let other = executor.evaluate(&changed);
    assert!(other.failures.is_empty(), "{:?}", other.failures);
    assert_ne!(first.simulated, other.simulated);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|k| {
                let (executor, nominal, changed) = (&executor, &nominal, &changed);
                scope.spawn(move || executor.evaluate(if k % 2 == 0 { nominal } else { changed }))
            })
            .collect();
        for (k, handle) in handles.into_iter().enumerate() {
            let evaluation = handle.join().unwrap();
            let expected = if k % 2 == 0 { &first } else { &other };
            assert!(evaluation.failures.is_empty(), "{:?}", evaluation.failures);
            assert_eq!(evaluation.simulated, expected.simulated);
            assert_eq!(evaluation.sigma, expected.sigma);
            assert_eq!(evaluation.llh, expected.llh);
        }
    });
}

#[test]
fn the_cost_of_the_fit_is_the_negative_log_posterior() {
    let mut data = exact(0.8, 0.6, 2.0);
    // data which is not the simulation, so that the residuals are not zero
    for (k, value) in data.iter_mut().enumerate() {
        *value *= 1.0 + 0.03 * ((k % 3) as f64 - 1.0);
    }
    let executor = executor(PARAMETERS, &data);
    let x = executor.plan().nominal();
    let evaluation = executor.evaluate(&x);
    let problem = executor.problem(2).unwrap();
    let start = problem.start();
    let cost = problem.cost(&start).unwrap();
    let offset = executor.cost_offset().unwrap();
    let posterior = evaluation.unnorm_log_posterior();
    assert!(
        (cost - offset + posterior).abs() < 1e-6 * posterior.abs().max(1.0),
        "cost {cost} - offset {offset} != -log posterior {}",
        -posterior
    );
}

#[test]
fn a_fit_finds_the_parameters_of_the_data() {
    // the data of k1 = 0.5, k2 = 0.3 and scale_b = 3, fitted from the nominal values without
    // a prior and with a fixed noise
    let parameters = "parameterId\tlowerBound\tupperBound\tnominalValue\testimate
k1\t0.001\t10\t0.8\ttrue
k2\t0.001\t10\t0.6\ttrue
sigma_a\t0.01\t1\t0.05\tfalse
scale_b\t0.1\t10\t2\ttrue
a_high\t\t\t2\tfalse
";
    let executor = executor(parameters, &exact(0.5, 0.3, 3.0));
    let settings = Settings {
        max_iterations: 200,
        ..Settings::default()
    };
    let answer = executor.fit(&settings, 2).unwrap();
    for (value, expected) in answer.x.iter().zip([0.5, 0.3, 3.0]) {
        assert!((value - expected).abs() < 1e-4, "{:?}", answer.x);
    }
    let evaluation = executor.evaluate(&answer.x);
    assert!(
        (answer.objective + evaluation.llh).abs() < 1e-6,
        "{} {}",
        answer.objective,
        evaluation.llh
    );
}

#[test]
fn a_problem_whose_parts_do_not_fit_is_refused() {
    let mut files = files(PARAMETERS, &exact(0.8, 0.6, 2.0));
    files.insert(
        "observables.tsv".to_string(),
        b"observableId\tobservableFormula\tnoiseFormula\nobs_a\tA + unknown\t1\nobs_b\tB\t1\n"
            .to_vec(),
    );
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    let error = Plan::new(&problem, &Options::default()).unwrap_err();
    assert!(matches!(error, PetabError::Invalid(_)), "{error}");
    assert!(error.to_string().contains("'unknown'"), "{error}");
}

#[test]
fn every_measurement_is_simulated_with_its_model() {
    // two builds of the model, the second of a faster forward reaction, one experiment each
    let mut files = files(PARAMETERS, &exact(0.8, 0.6, 2.0));
    files.insert(
        "problem.yaml".to_string(),
        YAML.replace(
            "  conversion: {location: model.xml, language: sbml}",
            "  slow: {location: model.xml, language: sbml}\n  fast: {location: fast.xml, language: sbml}",
        )
        .into_bytes(),
    );
    files.insert(
        "fast.xml".to_string(),
        MODEL
            .replace(r#"<parameter id="k2" value="0.6" constant="true"/>"#, r#"<parameter id="k2" value="0.6" constant="true"/><parameter id="boost" value="3" constant="true"/>"#)
            .replace("<ci>k1</ci><ci>A</ci>", "<ci>boost</ci><ci>k1</ci><ci>A</ci>")
            .into_bytes(),
    );
    let mut table = String::from("modelId\tobservableId\texperimentId\ttime\tmeasurement\n");
    for (model, time) in [("slow", 1.0), ("slow", 2.0), ("fast", 1.0), ("fast", 2.0)] {
        table.push_str(&format!("{model}\tobs_a\te1\t{time}\t0.5\n"));
    }
    files.insert("measurements.tsv".to_string(), table.into_bytes());
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    let plan = Plan::new(&problem, &Options::default()).unwrap();
    assert_eq!(plan.simulations.len(), 2);
    let executor = Executor::new(plan).unwrap();
    let evaluation = executor.evaluate(&executor.plan().nominal());
    for (k, (model, time)) in [(0.8, 1.0), (0.8, 2.0), (2.4, 1.0), (2.4, 2.0)]
        .iter()
        .enumerate()
    {
        let expected = analytic(1.0, 0.0, *model, 0.6, *time);
        assert!(
            (evaluation.simulated[k] - expected).abs() < 1e-6,
            "{k}: {}",
            evaluation.simulated[k]
        );
    }
    assert!(
        executor
            .plan()
            .simulation_table(&evaluation)
            .starts_with("modelId\t")
    );
    // the fit reads both models
    let problem = executor.problem(2).unwrap();
    let cost = problem.cost(&problem.start()).unwrap();
    let posterior = evaluation.unnorm_log_posterior();
    assert!((cost - executor.cost_offset().unwrap() + posterior).abs() < 1e-6);
}

/// The log-likelihood of the problem with the extension `sbmlsim` of a role, in which `obs_b`
/// is validation data.
fn llh_of_role(role: Option<&str>) -> f64 {
    // data off the solution, so every measurement has a residual of its own
    let values: Vec<f64> = exact(0.8, 0.6, 2.0).iter().map(|v| 1.1 * v).collect();
    let mut files = files(PARAMETERS, &values);
    if let Some(role) = role {
        let extension = format!(
            "extensions:\n  sbmlsim:\n    version: 0.5.0\n    required: false\n    role: {role}\n    observables:\n      obs_a: {{kind: training}}\n      obs_b: {{kind: validation}}\n"
        );
        files.insert(
            "problem.yaml".to_string(),
            format!("{YAML}{extension}").into_bytes(),
        );
    }
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    let executor = Executor::new(Plan::new(&problem, &Options::default()).unwrap()).unwrap();
    let evaluation = executor.evaluate(&executor.plan().nominal());
    assert!(evaluation.failures.is_empty(), "{:?}", evaluation.failures);
    evaluation.llh
}

#[test]
fn the_validation_data_of_a_validation_problem_is_its_data() {
    // a fit (and its training problem) leaves its validation data out of the likelihood, the
    // validation problem of the fit has it as its data, as sbmlsim reads the roles
    let all = llh_of_role(None);
    let fit = llh_of_role(Some("fit"));
    assert!((fit - all).abs() > 1e-3, "{fit} == {all}");
    assert_eq!(llh_of_role(Some("training")), fit);
    assert_eq!(llh_of_role(Some("validation")), all);
}

/// The executor of the problem whose condition `high` sets `A` to a formula of the parameters
/// and whose YAML file ends with `extension`.
fn executor_of(condition: &str, parameters: &str, values: &[f64], extension: &str) -> Executor {
    let mut files = files(parameters, values);
    files.insert(
        "conditions.tsv".to_string(),
        CONDITIONS
            .replace("high\tA\ta_high", &format!("high\tA\t{condition}"))
            .into_bytes(),
    );
    files.insert(
        "problem.yaml".to_string(),
        format!("{YAML}{extension}").into_bytes(),
    );
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    // tolerances of the integrator far below the steps of the central differences the
    // gradients are held to
    let options = Options {
        integrator: Some(IntegratorSettings {
            relative_tolerance: 1e-12,
            absolute_tolerance: Tolerance::Scalar(1e-12),
            ..IntegratorSettings::default()
        }),
        ..Options::default()
    };
    Executor::new(Plan::new(&problem, &options).unwrap()).unwrap()
}

/// The gradient of the cost of a problem, `J' r`, and its central difference.
fn gradients(problem: &sbmlsim_fit::Problem, x: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let k = x.len();
    let residuals = problem.residuals(x).unwrap();
    let jacobian = problem.jacobian(x).unwrap();
    let gradient = (0..k)
        .map(|column| {
            residuals
                .iter()
                .enumerate()
                .map(|(row, r)| r * jacobian[row * k + column])
                .sum()
        })
        .collect();
    let central = (0..k)
        .map(|column| {
            let step = 1e-6 * x[column].abs().max(1.0);
            let (mut below, mut above) = (x.to_vec(), x.to_vec());
            below[column] -= step;
            above[column] += step;
            (problem.cost(&above).unwrap() - problem.cost(&below).unwrap()) / (2.0 * step)
        })
        .collect();
    (gradient, central)
}

/// Holds the cost of the fit of a problem to the negative log posterior of its evaluation,
/// and the gradient of the jacobian of the sensitivities to its central difference, at the
/// start of the fit and at points around it.
fn assert_the_cost_is_the_posterior(executor: &Executor) {
    let plan = executor.plan();
    let mut definition = executor.definition(&plan.nominal()).unwrap();
    definition.jacobian = JacobianChoice::Sensitivities;
    let problem = executor.problem_of(definition, 2).unwrap();
    let offset = executor.cost_offset().unwrap();
    let start = problem.start();
    for shift in [0.0, -0.1, 0.05, 0.2] {
        let x: Vec<f64> = start.iter().map(|x| x + shift * x.abs().max(0.5)).collect();
        let evaluation = executor.evaluate(&problem.values(&x));
        let posterior = if plan.has_priors() {
            evaluation.unnorm_log_posterior()
        } else {
            evaluation.llh
        };
        let cost = problem.cost(&x).unwrap() - offset;
        assert!(
            (cost + posterior).abs() < 1e-8 * posterior.abs().max(1.0),
            "at {x:?}: the cost {cost} is not the negative log posterior {}",
            -posterior
        );
        let (gradient, central) = gradients(&problem, &x);
        for (k, (g, c)) in gradient.iter().zip(&central).enumerate() {
            assert!(
                (g - c).abs() <= 1e-4 * c.abs().max(1.0),
                "at {x:?}: the gradient of the parameter {k} is {g} and its central difference \
                 {c}"
            );
        }
    }
}

/// A parameter a fit searches on its linear scale is a linear sensitivity of the requests of
/// the sensitivities, whose step is not relative to its value: an offset of an observable at
/// `1e-12` (bounds which include 0) has the derivative of the offset, which a step of
/// `1.5e-20` relative to it would round away, and the rate constants beside it the steps
/// relative to their values.
#[test]
fn the_sensitivity_of_an_offset_close_to_zero_is_its_derivative() {
    let parameters = format!("{PARAMETERS}offset\t-1\t1\t1e-12\ttrue\t\t\n");
    let mut files = files(&parameters, &[1.0; 12]);
    files.insert(
        "observables.tsv".to_string(),
        OBSERVABLES
            .replace("obs_a\tA\t", "obs_a\tA + offset\t")
            .into_bytes(),
    );
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    let options = Options {
        integrator: Some(IntegratorSettings {
            relative_tolerance: 1e-12,
            absolute_tolerance: Tolerance::Scalar(1e-12),
            ..IntegratorSettings::default()
        }),
        ..Options::default()
    };
    let executor = Executor::new(Plan::new(&problem, &options).unwrap()).unwrap();
    let plan = executor.plan();
    let (request, _) = plan.sensitivity_request(0, &plan.nominal()).unwrap();
    assert!(request.sensitivities.contains(&"offset".to_string()));
    assert_eq!(request.linear_sensitivities, ["offset"]);
    assert_the_cost_is_the_posterior(&executor);
}

const FITTED: &str = "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tpriorDistribution\tpriorParameters
k1\t0.001\t10\t0.8\ttrue\tnormal\t1;0.5
k2\t0.001\t10\t0.6\ttrue\t\t
sigma_a\t0.01\t1\t0.05\tfalse\t\t
scale_b\t0.1\t10\t2\ttrue\t\t
a_high\t0.1\t10\t1.2\ttrue\t\t
a_shift\t-1\t1\t0.0\ttrue\tcauchy\t0;0.5
";

#[test]
fn a_value_of_a_first_period_which_is_no_linear_form_follows_its_parameters() {
    // `A(0) = a_high^2 + exp(a_shift) - 1` of the experiment `e2`, which is 2 at
    // `a_high = sqrt(2)` and `a_shift = 0`: a derived value whose form is its formula
    let condition = "a_high^2 + exp(a_shift) - 1";
    let mut data = exact(0.8, 0.6, 2.0);
    for (k, value) in data.iter_mut().enumerate() {
        *value *= 1.0 + 0.03 * ((k % 3) as f64 - 1.0);
    }
    let executor = executor_of(condition, FITTED, &data, "");
    let definition = executor.definition(&executor.plan().nominal()).unwrap();
    let derived = &definition.conditions[1].derived;
    assert_eq!(derived.len(), 1, "{derived:?}");
    assert!(derived[0].form.is_some() && derived[0].terms.is_empty());

    assert_the_cost_is_the_posterior(&executor);

    // a fit of the data of `A(0) = 2` without the priors finds `a_high = sqrt(2)`, with
    // `a_shift` held at 0
    let parameters = FITTED.replace("\tnormal\t1;0.5", "\t\t").replace(
        "a_shift\t-1\t1\t0.0\ttrue\tcauchy\t0;0.5",
        "a_shift\t-1\t1\t0.0\tfalse\t\t",
    );
    let executor = executor_of(condition, &parameters, &exact(0.5, 0.3, 3.0), "");
    let answer = executor
        .fit(
            &Settings {
                max_iterations: 200,
                ..Settings::default()
            },
            2,
        )
        .unwrap();
    for (value, expected) in answer.x.iter().zip([0.5, 0.3, 3.0, 2f64.sqrt()]) {
        assert!((value - expected).abs() < 1e-4, "{:?}", answer.x);
    }
    let llh = executor.evaluate(&answer.x).llh;
    assert!(
        (answer.objective + llh).abs() < 1e-6,
        "{} {llh}",
        answer.objective
    );
}

#[test]
fn parameters_without_bounds_are_fitted() {
    // `k1` is bounded below by zero alone, `k2` not at all (empty cells) and `scale_b` by
    // the infinities of PEtab; the extension of the second problem searches `k1` on `log10`,
    // whose space is the real line, and `scale_b` on `log`
    let parameters = "parameterId\tlowerBound\tupperBound\tnominalValue\testimate
k1\t0\tinf\t0.8\ttrue
k2\t\t\t0.6\ttrue
sigma_a\t0.01\t1\t0.05\tfalse
scale_b\t-inf\tinf\t2\ttrue
a_high\t\t\t2\tfalse
";
    let scales = "extensions:\n  sbmlsim:\n    version: 0.5.0\n    required: false\n    settings: {parameter_scale: LOG10}\n    parameters:\n      k2: {scale: LINEAR}\n";
    for (extension, expected) in [
        ("", [Scale::Lin, Scale::Lin, Scale::Lin]),
        (scales, [Scale::Log10, Scale::Lin, Scale::Log10]),
    ] {
        let parameters = if extension.is_empty() {
            parameters.to_string()
        } else {
            // a logarithmic scale needs a lower bound which is not negative
            parameters.replace("scale_b\t-inf\tinf", "scale_b\t0\tinf")
        };
        let executor = executor_of("a_high", &parameters, &exact(0.5, 0.3, 3.0), extension);
        let problem = executor.problem(2).unwrap();
        let found: Vec<Scale> = problem.parameters().iter().map(|p| p.scale).collect();
        assert_eq!(found, expected);
        assert_the_cost_is_the_posterior(&executor);

        let answer = executor
            .fit(
                &Settings {
                    max_iterations: 200,
                    ..Settings::default()
                },
                2,
            )
            .unwrap();

        for (value, expected) in answer.x.iter().zip([0.5, 0.3, 3.0]) {
            assert!(
                (value - expected).abs() < 1e-4,
                "{extension}: {:?}",
                answer.x
            );
        }
        let llh = executor.evaluate(&answer.x).llh;
        assert!(
            (answer.objective + llh).abs() < 1e-6,
            "{} {llh}",
            answer.objective
        );
    }
}

#[test]
fn a_prior_without_bounds_and_a_prior_narrower_than_its_bounds_are_its_rows() {
    // a normal prior of `k1` over the real line, a uniform prior of `k2` narrower than its
    // bounds, whose fit is searched between the bounds of the prior, and the improper uniform
    // prior of `scale_b`, a constant the objective leaves out
    let parameters = "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tpriorDistribution\tpriorParameters
k1\t-inf\tinf\t0.8\ttrue\tnormal\t1;0.5
k2\t0.001\t10\t0.6\ttrue\tuniform\t0.2;2
sigma_a\t0.01\t1\t0.05\tfalse\t\t
scale_b\t0\tinf\t2\ttrue\t\t
a_high\t\t\t2\tfalse\t\t
";
    let executor = executor_of("a_high", parameters, &exact(0.5, 0.3, 3.0), "");
    let problem = executor.problem(2).unwrap();
    let bounds: Vec<(f64, f64)> = problem
        .parameters()
        .iter()
        .map(|p| (p.lower, p.upper))
        .collect();
    assert_eq!(
        bounds,
        [
            (f64::NEG_INFINITY, f64::INFINITY),
            (0.2, 2.0),
            (0.0, f64::INFINITY)
        ]
    );
    // PEtab's log prior of `scale_b` is `-inf`, the objective of the fit the one of the others
    let x = executor.plan().nominal();
    let evaluation = executor.evaluate(&x);
    assert_eq!(evaluation.log_prior, f64::NEG_INFINITY);
    let cost = problem.cost(&problem.start()).unwrap() - executor.cost_offset().unwrap();
    let posterior = evaluation.llh
        + evaluation
            .log_priors
            .iter()
            .filter(|(id, _)| id != "scale_b")
            .map(|(_, value)| value)
            .sum::<f64>();
    assert!(
        (cost + posterior).abs() < 1e-8 * posterior.abs(),
        "{cost} {posterior}"
    );

    let answer = executor
        .fit(
            &Settings {
                max_iterations: 200,
                ..Settings::default()
            },
            2,
        )
        .unwrap();
    assert!(answer.objective.is_finite(), "{answer:?}");
    assert!((0.2..=2.0).contains(&answer.x[1]), "{:?}", answer.x);
}

#[test]
fn a_prior_whose_density_is_not_bounded_is_refused_in_a_fit() {
    // `log-laplace(0, 2)` grows as `x^(-1/2)` at the lower bound 0, so the posterior has no
    // largest value; its evaluation runs
    let parameters = PARAMETERS.replace(
        "k2\t0.001\t10\t0.6\ttrue\t\t",
        "k2\t0\t10\t0.6\ttrue\tlog-laplace\t0;2",
    );
    let executor = executor(&parameters, &exact(0.8, 0.6, 2.0));
    assert!(
        executor
            .evaluate(&executor.plan().nominal())
            .log_prior
            .is_finite()
    );

    let refusal = executor.problem(2).unwrap_err();

    assert!(matches!(refusal, PetabError::Unsupported(_)), "{refusal}");
    assert!(
        refusal.to_string().contains(
            "the log-laplace prior of 'k2' has a density which is not bounded between 0 and 10"
        ),
        "{refusal}"
    );
}

#[test]
fn a_scale_of_the_extension_which_is_none_is_refused() {
    let extension = "extensions:\n  sbmlsim:\n    version: 0.5.0\n    required: false\n    parameters:\n      k1: {scale: LOG2}\n";
    let mut files = files(PARAMETERS, &exact(0.8, 0.6, 2.0));
    files.insert(
        "problem.yaml".to_string(),
        format!("{YAML}{extension}").into_bytes(),
    );
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();

    let refusal = Plan::new(&problem, &Options::default()).unwrap_err();

    assert!(
        refusal
            .to_string()
            .contains("gives 'k1' the scale \"LOG2\""),
        "{refusal}"
    );
}

#[test]
fn a_measurement_at_inf_without_an_experiment_is_the_steady_state_of_the_model() {
    // the steady state of the conversion from `A(0) = 1`, `B(0) = 0` is `A = k2 / (k1 + k2)`;
    // without an experiment the model is simulated as it is, from the time 0, and a
    // measurement at `inf` reads the steady state it reaches (`Blasi_CellSystems2016`)
    let mut files = files(PARAMETERS, &exact(0.8, 0.6, 2.0));
    files.insert(
        "measurements.tsv".to_string(),
        b"observableId\ttime\tmeasurement\nobs_a\tinf\t0.4\nobs_a\t0\t1\n".to_vec(),
    );
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    let plan = Plan::new(&problem, &Options::default()).unwrap();
    let executor = Executor::new(plan).unwrap();
    let evaluation = executor.evaluate(&executor.plan().nominal());
    assert!(evaluation.failures.is_empty(), "{:?}", evaluation.failures);
    assert!(
        (evaluation.simulated[0] - 0.6 / 1.4).abs() < 1e-6,
        "{:?}",
        evaluation.simulated
    );
    assert_eq!(evaluation.simulated[1], 1.0);
    // and alone, a request of the single time 0 and the steady state after it
    files.insert(
        "measurements.tsv".to_string(),
        b"observableId\ttime\tmeasurement\nobs_a\tinf\t0.4\n".to_vec(),
    );
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    let executor = Executor::new(Plan::new(&problem, &Options::default()).unwrap()).unwrap();
    let evaluation = executor.evaluate(&executor.plan().nominal());
    assert!(
        (evaluation.simulated[0] - 0.6 / 1.4).abs() < 1e-6,
        "{:?}",
        evaluation.simulated
    );
}

#[test]
fn a_composed_model_is_read_with_its_external_documents() {
    // the model of the problem instantiates the model of a document beside it, named relative
    // to the model, which is read through the files of the problem
    let mut files = files(PARAMETERS, &exact(0.8, 0.6, 2.0));
    files.insert(
        "problem.yaml".to_string(),
        YAML.replace("location: model.xml", "location: models/composed.xml")
            .into_bytes(),
    );
    files.insert(
        "models/composed.xml".to_string(),
        br#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" xmlns:comp="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="2" comp:required="true">
  <model id="composed">
    <listOfParameters><parameter id="extra" value="1" constant="true"/></listOfParameters>
    <comp:listOfSubmodels><comp:submodel comp:id="sub" comp:modelRef="conversion"/></comp:listOfSubmodels>
  </model>
  <comp:listOfExternalModelDefinitions>
    <comp:externalModelDefinition comp:id="conversion" comp:source="conversion.xml"/>
  </comp:listOfExternalModelDefinitions>
</sbml>"#
            .to_vec(),
    );
    files.insert(
        "models/conversion.xml".to_string(),
        MODEL.as_bytes().to_vec(),
    );
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    let document = sbmlsim_sbml::read(&problem.models[0].sbml).unwrap();
    let ids: Vec<&str> = document
        .model
        .species
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(ids, ["sub__A", "sub__B"]);
    // a missing document is an error of the model
    files.remove("models/conversion.xml");
    let error = PetabProblem::read("problem.yaml", &files).unwrap_err();
    assert!(error.to_string().contains("conversion.xml"), "{error}");
}

#[test]
fn the_conditions_of_a_petab_plan_draw_their_own() {
    // the simulation i of a plan draws from the child seed i of the seed of its options, the
    // simulation 0 from the seed itself, and every evaluation of a simulation from the same
    use sbmlsim_abi::draws::child_seed;
    let problem = PetabProblem::read("problem.yaml", &files(PARAMETERS, &[1.0; 12])).unwrap();
    let options = Options {
        seed: Some(7),
        ..Options::default()
    };
    let plan = Plan::new(&problem, &options).unwrap();
    let nominal = plan.nominal();
    let other: Vec<f64> = nominal.iter().map(|x| x * 1.5).collect();
    assert_eq!(plan.simulations.len(), 2);
    for simulation in 0..2 {
        let seed = Some(child_seed(7, simulation as u64));
        assert_eq!(plan.request(simulation, &nominal).seed, seed);
        assert_eq!(plan.request(simulation, &other).seed, seed);
    }
    assert_eq!(plan.request(0, &nominal).seed, Some(7));
    // without a seed none
    let plan = Plan::new(&problem, &Options::default()).unwrap();
    assert_eq!(plan.request(1, &nominal).seed, None);
}

/// The files of the problem whose `k1` is `k1_mean` times `d`, a draw of `uniform(0.5, 1.5)`.
fn drawing_files(parameters: &str, values: &[f64]) -> InMemory {
    let mut files = files(parameters, values);
    let model = MODEL
        .replace(
            r#"<parameter id="k1" value="0.8" constant="true"/>"#,
            r#"<parameter id="k1_mean" value="0.8" constant="true"/><parameter id="d" value="1" constant="true"/><parameter id="k1" value="0.8" constant="true"/>"#,
        )
        .replace(
            "<listOfReactions>",
            r#"<listOfInitialAssignments>
      <initialAssignment symbol="d"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/distrib/uniform">uniform</csymbol><cn>0.5</cn><cn>1.5</cn></apply></math></initialAssignment>
    </listOfInitialAssignments>
    <listOfReactions>"#,
        )
        .replace(
            "<apply><times/><ci>k1</ci><ci>A</ci></apply>",
            "<apply><times/><ci>k1</ci><ci>d</ci><ci>A</ci></apply>",
        );
    files.insert("model.xml".to_string(), model.into_bytes());
    files
}

#[test]
fn the_sensitivities_and_the_starts_of_a_plan_draw_from_its_seeds() {
    // the requests of the forward sensitivities draw from the child seeds of the plan, as its
    // other requests, and the starts of a fit of the problem from those of its conditions
    use sbmlsim_abi::draws::child_seed;
    let problem =
        PetabProblem::read("problem.yaml", &drawing_files(PARAMETERS, &[1.0; 12])).unwrap();
    let seeded = Options {
        seed: Some(7),
        ..Options::default()
    };
    let executor = Executor::new(Plan::new(&problem, &seeded).unwrap()).unwrap();
    let x = [0.8, 0.6, 0.05, 2.0];
    for simulation in 0..2 {
        let (request, _) = executor.plan().sensitivity_request(simulation, &x).unwrap();
        assert_eq!(request.seed, Some(child_seed(7, simulation as u64)));
        assert!(!request.sensitivities.is_empty());
    }
    let sbmlsim_petab::SensitivityEvaluation {
        evaluation,
        derivatives,
        fallbacks,
    } = executor.evaluate_sensitivities(&x).unwrap();
    assert!(fallbacks.is_empty());
    assert!(evaluation.failures.is_empty(), "{:?}", evaluation.failures);
    assert!(derivatives.iter().all(|d| d.is_finite()));
    assert_eq!(evaluation.simulated, executor.evaluate(&x).simulated);
    assert_eq!(
        executor.evaluate_sensitivities(&x).unwrap().derivatives,
        derivatives
    );
    // another seed, other draws
    let other = Options {
        seed: Some(8),
        ..Options::default()
    };
    let moved = Executor::new(Plan::new(&problem, &other).unwrap()).unwrap();
    assert_ne!(
        moved.evaluate_sensitivities(&x).unwrap().derivatives,
        derivatives
    );

    let fit = executor.problem(2).unwrap();
    let starts = vec![fit.start().to_vec(); 2];
    let runs = fit.optimize_starts(&Settings::default(), &starts);
    let (first, second) = (runs[0].as_ref().unwrap(), runs[1].as_ref().unwrap());
    assert_eq!(first.0, fit.cost(&starts[0]).unwrap());
    assert_eq!(first.0, second.0);
    assert_eq!(first.1.x, second.1.x);
}

#[test]
fn the_sensitivities_of_a_plan_without_a_seed_refuse_its_draws() {
    // without a seed every simulation of a model with draws is refused, with its sensitivities
    // as without, and a parameter of a draw is no parameter of the problem
    let problem =
        PetabProblem::read("problem.yaml", &drawing_files(PARAMETERS, &[1.0; 12])).unwrap();
    let executor = Executor::new(Plan::new(&problem, &Options::default()).unwrap()).unwrap();
    let x = [0.8, 0.6, 0.05, 2.0];
    let sbmlsim_petab::SensitivityEvaluation {
        evaluation,
        derivatives,
        fallbacks,
    } = executor.evaluate_sensitivities(&x).unwrap();
    assert!(fallbacks.is_empty());
    assert_eq!(evaluation.failures.len(), 2, "{:?}", evaluation.failures);
    assert!(
        evaluation
            .failures
            .iter()
            .all(|f| format!("{f:?}").contains("d__0")),
        "{:?}",
        evaluation.failures
    );
    assert!(derivatives.iter().all(|d| d.is_nan()));

    let parameters = format!("{PARAMETERS}distrib__u__d__0\t0.01\t0.99\t0.5\ttrue\t\t\n");
    let problem =
        PetabProblem::read("problem.yaml", &drawing_files(&parameters, &[1.0; 12])).unwrap();
    let seeded = Options {
        seed: Some(7),
        ..Options::default()
    };
    // a parameter of the problem which is not one of a model is added to it, which the
    // compiler refuses for a hidden parameter of a draw
    let Err(error) = Executor::new(Plan::new(&problem, &seeded).unwrap()) else {
        panic!("a hidden parameter of a draw is estimated");
    };
    assert!(error.to_string().contains("'distrib__u__d__0'"), "{error}");
}

#[test]
fn the_sensitivities_of_the_simulated_values_are_their_derivatives() {
    // the estimated parameters are rates, a noise, a placeholder of an observable and a value
    // of a first period (`A = a_high`): the derivatives of the simulated values in all of them
    // out of one run of the forward sensitivities per experiment agree with the central
    // differences of the simulated values
    let parameters = PARAMETERS.replace("a_high\t\t\t2\tfalse", "a_high\t0.1\t10\t2\ttrue");
    let values = [1.0; 12];
    let problem = PetabProblem::read("problem.yaml", &files(&parameters, &values)).unwrap();
    let options = Options {
        integrator: Some(IntegratorSettings {
            relative_tolerance: 1e-12,
            absolute_tolerance: Tolerance::Scalar(1e-14),
            ..IntegratorSettings::default()
        }),
        ..Options::default()
    };
    let executor = Executor::new(Plan::new(&problem, &options).unwrap()).unwrap();
    let x = [0.8, 0.6, 0.05, 2.0, 2.0];
    assert_eq!(executor.plan().estimated().len(), x.len());
    let sbmlsim_petab::SensitivityEvaluation {
        evaluation,
        derivatives,
        fallbacks,
    } = executor.evaluate_sensitivities(&x).unwrap();
    assert!(fallbacks.is_empty());
    assert!(evaluation.failures.is_empty(), "{:?}", evaluation.failures);
    let plain = executor.evaluate(&x);
    for (a, b) in evaluation.simulated.iter().zip(&plain.simulated) {
        assert!((a - b).abs() <= 1e-10 * b.abs().max(1.0), "{a} {b}");
    }
    let n = x.len();
    for parameter in 0..n {
        let step = 1e-5 * x[parameter];
        let moved = |sign: f64| {
            let mut point = x;
            point[parameter] += sign * step;
            executor.evaluate(&point).simulated
        };
        let (up, down) = (moved(1.0), moved(-1.0));
        for k in 0..MEASURED.len() {
            let expected = (up[k] - down[k]) / (2.0 * step);
            let derivative = derivatives[k * n + parameter];
            assert!(
                (derivative - expected).abs() <= 1e-6 * expected.abs().max(1e-3),
                "measurement {k}, parameter {parameter}: {derivative} != {expected}"
            );
        }
    }
    // the noise is no part of a simulated value, the value of the first period of the second
    // experiment none of the first
    for k in 0..MEASURED.len() {
        assert_eq!(derivatives[k * n + 2], 0.0, "measurement {k}");
        if MEASURED[k].1 == "e1" {
            assert_eq!(derivatives[k * n + 4], 0.0, "measurement {k}");
        }
    }
}

#[test]
fn the_tables_of_a_problem_are_kept_as_its_files_give_them() {
    let problem =
        PetabProblem::read("problem.yaml", &files(PARAMETERS, &exact(0.8, 0.6, 2.0))).unwrap();
    let tables = &problem.tables;
    assert_eq!(tables.yaml["format_version"], "2.0.0");
    assert_eq!(
        tables.yaml["model_files"]["conversion"]["location"],
        "model.xml"
    );
    assert_eq!(
        tables.conditions.header,
        ["conditionId", "targetId", "targetValue"]
    );
    assert_eq!(tables.conditions.rows[2], ["dose", "A", "A + 1"]);
    assert_eq!(tables.parameters.rows.len(), 5);
    // an empty cell is kept, a column of the file stays where the file has it
    assert_eq!(tables.parameters.rows[1][5], "");
    assert_eq!(tables.measurements.rows.len(), problem.measurements.len());
    assert_eq!(tables.observables.header[0], "observableId");
    assert_eq!(tables.experiments.header[0], "experimentId");
    // a problem without mappings has an empty table of them
    assert!(tables.mappings.header.is_empty() && tables.mappings.rows.is_empty());
}

#[test]
fn a_missing_file_is_named() {
    let mut files = files(PARAMETERS, &exact(0.8, 0.6, 2.0));
    files.remove("measurements.tsv");
    let error = PetabProblem::read("problem.yaml", &files).unwrap_err();
    assert!(error.to_string().contains("'measurements.tsv'"), "{error}");
}

#[test]
fn a_problem_of_petab_1_is_refused_by_its_version() {
    let mut files = files(PARAMETERS, &exact(0.8, 0.6, 2.0));
    files.insert(
        "problem.yaml".to_string(),
        b"format_version: 1\nparameter_file: parameters.tsv\nproblems:\n  - condition_files: [conditions.tsv]\n    measurement_files: [measurements.tsv]\n    observable_files: [observables.tsv]\n    sbml_files: [model.xml]\n"
            .to_vec(),
    );
    let error = PetabProblem::read("problem.yaml", &files).unwrap_err();
    assert!(matches!(error, PetabError::Unsupported(_)), "{error}");
    let message = error.to_string();
    assert!(message.contains("format version 1"), "{message}");
    assert!(message.contains("petab1to2"), "{message}");
}

#[test]
fn a_slow_steady_state_is_reached_to_the_accuracy_of_the_integration() {
    // the conversion with `k1 = k2 = 4e-4` approaches its steady state `A = 1/2` with the
    // time constant 1250: the criterion of the engine alone, a rate of `1e-8 + 1e-6 |A|`,
    // stops it at the end of the horizon 1e4, `1.7e-4` away; the relative tolerance of the
    // integrator of the problem (`1e-8`) integrates on to the steady state, without and with
    // the sensitivities
    let mut files = files(PARAMETERS, &[1.0; 12]);
    for (name, text) in [
        (
            "conditions.tsv",
            "conditionId\ttargetId\ttargetValue\nfull\tA\t1\n",
        ),
        (
            "experiments.tsv",
            "experimentId\ttime\tconditionId\ne\t-inf\tfull\ne\t0\t\n",
        ),
        (
            "measurements.tsv",
            "observableId\texperimentId\ttime\tmeasurement\nobs_a\te\t0\t0.5\n",
        ),
        (
            "parameters.tsv",
            "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\n\
             k1\t1e-5\t1\t4e-4\ttrue\nk2\t1e-5\t1\t4e-4\ttrue\nsigma_a\t0.01\t1\t0.1\tfalse\n\
             scale_b\t0.1\t10\t1\tfalse\n",
        ),
    ] {
        files.insert(name.to_string(), text.as_bytes().to_vec());
    }
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    let executor = Executor::new(Plan::new(&problem, &Options::default()).unwrap()).unwrap();
    let x = executor.plan().nominal();
    let plain = executor.evaluate(&x);
    assert!(plain.failures.is_empty(), "{:?}", plain.failures);
    assert!(
        (plain.simulated[0] - 0.5).abs() < 1e-8,
        "{:?}",
        plain.simulated
    );
    let sensitivities = executor.evaluate_sensitivities(&x).unwrap();
    assert!(sensitivities.fallbacks.is_empty());
    assert!(
        (sensitivities.evaluation.simulated[0] - plain.simulated[0]).abs() < 1e-9,
        "{:?} {:?}",
        sensitivities.evaluation.simulated,
        plain.simulated
    );
    // `dA/dk1 = -k2 / (k1 + k2)^2` and `dA/dk2 = k1 / (k1 + k2)^2`
    for (derivative, expected) in sensitivities.derivatives.iter().zip([-625.0, 625.0]) {
        assert!(
            (derivative - expected).abs() < 1e-5 * 625.0,
            "{:?}",
            sensitivities.derivatives
        );
    }
}

/// Compare the executor with fresh named requests. Include a later change,
/// both species quantities and a nonlinear first-period formula.
#[test]
fn repeated_likelihood_matches_named_requests() {
    let mut files = files(PARAMETERS, &exact(0.8, 0.6, 2.0));
    files.insert(
        "model.xml".into(),
        MODEL.replace("size=\"1\"", "size=\"3\"").into_bytes(),
    );
    files.insert(
        "conditions.tsv".into(),
        CONDITIONS
            .replace("high\tA\ta_high", "high\tA\ta_high + exp(k1) - k2")
            .into_bytes(),
    );
    let problem = PetabProblem::read("problem.yaml", &files).unwrap();
    let mut plan = Plan::new(&problem, &Options::default()).unwrap();
    plan.simulations[0].initial[0].target = "A".into();
    plan.simulations[1].initial[0].target = "[A]".into();
    let executor = Executor::new(plan).unwrap();
    let mut native = executor
        .loaded_models()
        .next()
        .unwrap()
        .instantiate_native()
        .unwrap();
    let x = executor.plan().nominal();
    let mut y = x.clone();
    y[0] = 1.25;
    y[1] = 0.5;
    let points = [x.clone(), y, x.clone()];
    let batch = executor.evaluate_many(&points);
    assert_eq!(batch.len(), points.len());
    for (point, evaluation) in points.iter().zip(batch) {
        let expected = executor
            .plan()
            .requests(point)
            .iter()
            .map(|r| Ok(native.simulate(r).unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(executor.simulate(point), expected);
        let reference = executor.plan().evaluate(point, &expected);
        assert!(reference.llh.is_finite());
        assert_eq!(evaluation.llh, reference.llh);
        assert_eq!(evaluation.simulated, reference.simulated);
    }
    for invalid in [f64::NAN, 1000.] {
        let mut bad = x.clone();
        bad[0] = invalid;
        let request = executor.plan().request(1, &bad);
        let expected = native.simulate(&request).unwrap_err();
        let failures = executor.simulate(&bad);
        assert_eq!(failures[1].as_ref().unwrap_err(), &expected.to_string());
    }
    assert!(executor.evaluate(&x).failures.is_empty());
}

#[test]
fn repeated_likelihood_rejects_duplicate_species_quantities() {
    let problem =
        PetabProblem::read("problem.yaml", &files(PARAMETERS, &exact(0.8, 0.6, 2.0))).unwrap();
    let mut plan = Plan::new(&problem, &Options::default()).unwrap();
    let first = &mut plan.simulations[0].initial;
    first[0].target = "A".into();
    let mut duplicate = first[0].clone();
    duplicate.target = "[A]".into();
    first.push(duplicate);
    let executor = Executor::new(plan).unwrap();
    for _ in 0..2 {
        let results = executor.simulate(&executor.plan().nominal());
        assert!(
            results[0]
                .as_ref()
                .unwrap_err()
                .contains("A is set more than once")
        );
        assert!(results[1].is_ok());
    }
}
