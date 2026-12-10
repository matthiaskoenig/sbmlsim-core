//! The hierarchical fit of a problem of relative data: offsets, scaling factors and standard
//! deviations of the noise solved in closed form at every evaluation, the optimizer searching
//! the other parameters alone.
//!
//! The problem is the conversion `A <-> B` of the tests of `problems.rs` with four observables
//! of relative data over two experiments:
//!
//! - `obs_a = scale_a * A + offset_a` through its placeholders, of the noise `sigma_a`: an
//!   offset with its scaling and a sigma, all three inner parameters,
//! - `obs_b = scale_b * B` of the noise `0.05`: a scaling alone, which the extension `sbmlsim`
//!   marks,
//! - `obs_c = A + B + offset_c` of the noise `sd_c`, an estimated parameter which is no inner
//!   one: an offset of a noise which moves with the outer parameters,
//! - `obs_d = B` of the noise `sigma_d`: a sigma alone.
//!
//! Its data is the simulation at known values with a noise of fixed draws. The hierarchical
//! fit searches `k1`, `k2` and `sd_c`, the full fit those and the six inner parameters, and
//! both reach the same optimum.

use std::collections::HashMap;

use sbmlsim_abi::{EngineError, SimulationResult};
use sbmlsim_fit::{Ask, Asking, JacobianChoice, Opening, Settings, Simulation};
use sbmlsim_host::{ModuleCache, NativeCRuntime};
use sbmlsim_petab::{Executor, Hierarchical, InMemory, Options, PetabProblem, Plan};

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
extensions:
  sbmlsim:
    version: 0.1.0
    required: false
    parameters:
      scale_b: {parameter_type: scaling}
";

const CONDITIONS: &str = "conditionId\ttargetId\ttargetValue
low\tA\t1
high\tA\t2
";

const EXPERIMENTS: &str = "experimentId\ttime\tconditionId
e1\t0\tlow
e2\t0\thigh
";

const OBSERVABLES: &str = "observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution\tobservablePlaceholders\tnoisePlaceholders
obs_a\tobservableParameter1_obs_a * A + observableParameter2_obs_a\tnoiseParameter1_obs_a\tnormal\tobservableParameter1_obs_a;observableParameter2_obs_a\tnoiseParameter1_obs_a
obs_b\tscale_b * B\t0.05\tnormal\t\t
obs_c\tA + B + offset_c\tsd_c\tnormal\t\t
obs_d\tB\tsigma_d\tnormal\t\t
";

/// The parameter table: `k1`, `k2` and `sd_c` are outer parameters, the others inner ones,
/// `scale_b` by the extension.
const PARAMETERS: &str =
    "parameterId\tlowerBound\tupperBound\tnominalValue\testimate\tparameterType
k1\t0.01\t10\t0.5\ttrue\t
k2\t0.01\t10\t0.5\ttrue\t
sd_c\t0.001\t10\t0.1\ttrue\t
scale_a\t0.01\t100\t1\ttrue\tscaling
offset_a\t-10\t10\t0\ttrue\toffset
sigma_a\t0.001\t10\t0.1\ttrue\tsigma
scale_b\t0.01\t100\t1\ttrue\t
offset_c\t-10\t10\t0\ttrue\toffset
sigma_d\t0.001\t10\t0.1\ttrue\tsigma
";

const TIMES: [f64; 6] = [0.0, 0.5, 1.0, 2.0, 4.0, 8.0];

/// The measurements as `(observable, experiment, time)`, in the order of the table.
fn measured() -> Vec<(&'static str, &'static str, f64)> {
    let mut out = Vec::new();
    for experiment in ["e1", "e2"] {
        for observable in ["obs_a", "obs_b", "obs_c", "obs_d"] {
            for time in TIMES {
                out.push((observable, experiment, time));
            }
        }
    }
    out
}

fn measurements(values: &[f64]) -> String {
    let mut table =
        "observableId\texperimentId\ttime\tmeasurement\tobservableParameters\tnoiseParameters\n"
            .to_string();
    for ((observable, experiment, time), value) in measured().iter().zip(values) {
        let (parameters, noise) = match *observable {
            "obs_a" => ("scale_a;offset_a", "sigma_a"),
            _ => ("", ""),
        };
        table.push_str(&format!(
            "{observable}\t{experiment}\t{time}\t{value}\t{parameters}\t{noise}\n"
        ));
    }
    table
}

fn files(observables: &str, parameters: &str, values: &[f64]) -> InMemory {
    [
        ("problem.yaml", YAML.to_string()),
        ("model.xml", MODEL.to_string()),
        ("conditions.tsv", CONDITIONS.to_string()),
        ("experiments.tsv", EXPERIMENTS.to_string()),
        ("observables.tsv", observables.to_string()),
        ("measurements.tsv", measurements(values)),
        ("parameters.tsv", parameters.to_string()),
    ]
    .into_iter()
    .map(|(name, text)| (name.to_string(), text.into_bytes()))
    .collect()
}

fn plan_of(observables: &str, parameters: &str, values: &[f64]) -> Plan {
    let problem =
        PetabProblem::read("problem.yaml", &files(observables, parameters, values)).unwrap();
    Plan::new(&problem, &Options::default()).unwrap()
}

/// The values the data is simulated at, in the order of the estimated parameters.
const TRUTH: [f64; 9] = [0.8, 0.3, 0.05, 2.5, 0.4, 0.05, 3.0, 1.2, 0.05];

/// Draws of a standard normal, the same in every run.
fn draws(n: usize) -> Vec<f64> {
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let mut uniform = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    (0..n)
        .map(|_| {
            let (u, v) = (uniform().max(1e-12), uniform());
            (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
        })
        .collect()
}

/// The problem with its data: the simulation at [`TRUTH`] with a noise of the standard
/// deviation of every observable.
fn executor() -> Executor {
    let n = measured().len();
    let placeholder = plan_of(OBSERVABLES, PARAMETERS, &vec![0.0; n]);
    let simulated = Executor::new(placeholder)
        .unwrap()
        .evaluate(&TRUTH)
        .simulated;
    let noise = draws(n);
    let values: Vec<f64> = simulated
        .iter()
        .zip(&noise)
        .map(|(value, draw)| value + 0.05 * draw)
        .collect();
    Executor::new(plan_of(OBSERVABLES, PARAMETERS, &values)).unwrap()
}

fn settings() -> Settings {
    Settings {
        max_iterations: 500,
        gradient_tolerance: Some(1e-10),
        step_tolerance: Some(1e-10),
        cost_tolerance: Some(1e-12),
        ..Settings::default()
    }
}

#[test]
fn the_plan_reads_the_inner_parameters_of_the_column_and_the_extension() {
    let executor = executor();
    let plan = executor.plan();
    let Hierarchical::Ready(inner) = &plan.hierarchical else {
        panic!("{:?}", plan.hierarchical)
    };
    let ids: Vec<&str> = inner
        .parameters
        .iter()
        .map(|(k, _)| plan.parameters[*k].id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "scale_a", "offset_a", "sigma_a", "scale_b", "offset_c", "sigma_d"
        ]
    );
    let (definition, problem) = plan.hierarchical_definition(&plan.nominal()).unwrap();
    let outer: Vec<&str> = definition
        .parameters
        .iter()
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(outer, ["k1", "k2", "sd_c"]);
    assert_eq!(problem.measurements.len(), measured().len());
}

#[test]
fn the_hierarchical_fit_reaches_the_optimum_of_the_full_fit() {
    let executor = executor();
    let plan = executor.plan();
    let full = executor.fit(&settings(), 2).unwrap();
    let hierarchical = executor.fit_hierarchical(&settings(), 2).unwrap();
    assert_eq!(full.fit.values.len(), 9);
    assert_eq!(hierarchical.fit.values.len(), 3);
    assert_eq!(
        hierarchical.inner,
        [
            "scale_a", "offset_a", "sigma_a", "scale_b", "offset_c", "sigma_d"
        ]
    );
    eprintln!(
        "full: {} in {} iterations, hierarchical: {} in {} iterations",
        full.objective, full.fit.iterations, hierarchical.objective, hierarchical.fit.iterations
    );
    assert!(
        (full.objective - hierarchical.objective).abs() < 1e-6 * full.objective.abs().max(1.0),
        "{} != {}",
        full.objective,
        hierarchical.objective
    );
    for ((id, a), b) in plan
        .estimated()
        .iter()
        .map(|k| &plan.parameters[*k].id)
        .zip(&full.x)
        .zip(&hierarchical.x)
    {
        assert!((a - b).abs() < 1e-4 * a.abs().max(1.0), "{id}: {a} != {b}");
    }
    // the objective is PEtab's at the full vector, the inner parameters at their optimum: the
    // negative log-likelihood of a problem without priors
    let evaluation = executor.evaluate(&hierarchical.x);
    assert!(
        (hierarchical.objective + evaluation.llh).abs()
            < 1e-9 * hierarchical.objective.abs().max(1.0),
        "{} != {}",
        hierarchical.objective,
        -evaluation.llh
    );
    // the data is the simulation at the truth with a noise of 0.05
    for (k, (fitted, truth)) in hierarchical.x.iter().zip(TRUTH).enumerate() {
        assert!(
            (fitted - truth).abs() < 0.3 * truth.abs().max(0.2),
            "{k}: {fitted} != {truth}"
        );
    }
}

#[test]
fn the_jacobian_of_the_sensitivities_is_the_one_of_the_differences() {
    let executor = executor();
    let plan = executor.plan();
    let start = plan.nominal();
    let sensitive = executor
        .hierarchical_problem(&start, JacobianChoice::Sensitivities, 2)
        .unwrap();
    let central = executor
        .hierarchical_problem(&start, JacobianChoice::CentralDifferences, 2)
        .unwrap();
    assert_eq!(sensitive.jacobian_of(), JacobianChoice::Sensitivities);
    let x = sensitive.start();
    let exact = sensitive.jacobian(&x).unwrap();
    let differences = central.jacobian(&x).unwrap();
    let largest = differences.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    for (row, (a, b)) in exact.iter().zip(&differences).enumerate() {
        assert!(
            (a - b).abs() <= 1e-4 * largest,
            "row {}: {a} != {b}",
            row / x.len()
        );
    }
    // the fit of the sensitivities reaches the optimum of the differences
    let fit = sensitive.optimize(&plan.fit_settings(&settings())).unwrap();
    let reference = executor.fit_hierarchical(&settings(), 2).unwrap();
    let offset = plan.cost_offset().unwrap();
    assert!(
        (fit.cost - offset - reference.objective).abs() < 1e-6 * reference.objective.abs(),
        "{} != {}",
        fit.cost - offset,
        reference.objective
    );
    let inner = sensitive.inner_at(&fit.x).unwrap();
    let point = plan.hierarchical_point(&fit.values, &inner).unwrap();
    for (a, b) in point.iter().zip(&reference.x) {
        assert!(
            (a - b).abs() < 1e-4 * a.abs().max(1.0),
            "{point:?} != {:?}",
            reference.x
        );
    }
}

/// The hierarchical fit driven ask/tell, as a page drives it: its simulations run by a host
/// (here the native engine) and the inner parameters of its optimum out of one more
/// evaluation of it, is the fit of the batch to the bit.
#[test]
fn the_hierarchical_fit_asked_for_its_simulations_is_the_one_of_the_batch() {
    let executor = executor();
    let plan = executor.plan();
    let runtime = NativeCRuntime::new(None, ModuleCache::Default).unwrap();
    let batch = Executor::with_native_c_runtime(plan.clone(), &runtime)
        .unwrap()
        .fit_hierarchical(&Settings::default(), 2)
        .unwrap();
    let models: Vec<_> = plan
        .models
        .iter()
        .map(|model| runtime.load_document(&model.document, &[]).unwrap())
        .collect();
    let mut instances: Vec<_> = models
        .iter()
        .map(|model| model.instantiate_native().unwrap())
        .collect();
    let mut simulate = |simulations: &[Simulation]| -> Vec<Result<SimulationResult, EngineError>> {
        simulations
            .iter()
            .map(|simulation| instances[simulation.model].simulate(&simulation.request))
            .collect()
    };
    let (definition, inner) = plan.hierarchical_definition(&plan.nominal()).unwrap();
    let ids: Vec<String> = plan.models.iter().map(|model| model.id.clone()).collect();
    let opening = Opening::new(definition, &ids)
        .unwrap()
        .with_inner(inner)
        .unwrap();
    let mut asking = Asking::open(opening, plan.fit_settings(&Settings::default()), Vec::new());
    let fit = loop {
        match asking.ask().unwrap() {
            Ask::Simulate(simulations) => asking.tell(simulate(&simulations)).unwrap(),
            Ask::Done(fit) => break fit,
            _ => unreachable!("the fit has no observable of the host"),
        }
    };
    assert_eq!(fit.x, batch.fit.x);
    assert_eq!(fit.cost.to_bits(), batch.fit.cost.to_bits());
    assert_eq!(fit.iterations, batch.fit.iterations);
    assert_eq!(fit.evaluations, batch.fit.evaluations);
    let problem = asking.problem().unwrap();
    let values = problem.values(&fit.x);
    let simulations: Vec<Simulation> = (0..problem.n_conditions())
        .map(|condition| problem.simulation(condition, &values))
        .collect();
    let tables: Vec<Option<SimulationResult>> =
        simulate(&simulations).into_iter().map(Result::ok).collect();
    let inner = problem.inner_values(&values, &tables).unwrap();
    let x = plan.hierarchical_point(&fit.values, &inner).unwrap();
    let bits = |x: &[f64]| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&x), bits(&batch.x));
}

/// A problem whose marks do not fit the closed forms is planned and fitted as it is, and its
/// hierarchical fit is refused, naming the parameter and the rule.
#[test]
fn a_hierarchical_fit_is_refused_by_name() {
    let n = measured().len();
    let refusal = |observables: &str, parameters: &str| -> String {
        let plan = plan_of(observables, parameters, &vec![1.0; n]);
        assert!(plan.definition(&plan.nominal()).is_ok());
        match &plan.hierarchical {
            Hierarchical::Refused(message) => message.clone(),
            other => panic!("not refused: {other:?}"),
        }
    };
    let laplace = OBSERVABLES.replace("obs_d\tB\tsigma_d\tnormal", "obs_d\tB\tsigma_d\tlaplace");
    let message = refusal(&laplace, PARAMETERS);
    assert!(
        message.contains("'obs_d'") && message.contains("laplace"),
        "{message}"
    );
    let nonlinear = OBSERVABLES.replace("scale_b * B", "B ^ scale_b");
    let message = refusal(&nonlinear, PARAMETERS);
    assert!(
        message.contains("'scale_b'") && message.contains("linearly"),
        "{message}"
    );
    let unscaled = OBSERVABLES.replace("scale_b * B", "scale_b * B + A");
    let message = refusal(&unscaled, PARAMETERS);
    assert!(
        message.contains("'scale_b'") && message.contains("not constant"),
        "{message}"
    );
    let sigma = OBSERVABLES.replace("obs_d\tB\tsigma_d", "obs_d\tB\t2 * sigma_d");
    let message = refusal(&sigma, PARAMETERS);
    assert!(
        message.contains("'sigma_d'") && message.contains("sigma alone"),
        "{message}"
    );
    let relative = OBSERVABLES.replace(
        "obs_c\tA + B + offset_c\tsd_c",
        "obs_c\tA + B + offset_c\tsd_c * obs_c",
    );
    let message = refusal(&relative, PARAMETERS);
    assert!(
        message.contains("'obs_c'") && message.contains("reads the observable"),
        "{message}"
    );
    let unknown = PARAMETERS.replace(
        "sigma_d\t0.001\t10\t0.1\ttrue\tsigma",
        "sigma_d\t0.001\t10\t0.1\ttrue\tordinal",
    );
    let message = refusal(OBSERVABLES, &unknown);
    assert!(
        message.contains("'sigma_d'") && message.contains("'ordinal'"),
        "{message}"
    );
    let entity = PARAMETERS.replace(
        "k1\t0.01\t10\t0.5\ttrue\t",
        "k1\t0.01\t10\t0.5\ttrue\tscaling",
    );
    let message = refusal(OBSERVABLES, &entity);
    assert!(
        message.contains("'k1'") && message.contains("entity of the model"),
        "{message}"
    );
    // a fixed parameter of a type is a parameter as any other
    let fixed = PARAMETERS.replace(
        "sigma_d\t0.001\t10\t0.1\ttrue\tsigma",
        "sigma_d\t0.001\t10\t0.1\tfalse\tsigma",
    );
    let plan = plan_of(OBSERVABLES, &fixed, &vec![1.0; n]);
    let Hierarchical::Ready(inner) = &plan.hierarchical else {
        panic!("{:?}", plan.hierarchical)
    };
    assert_eq!(inner.parameters.len(), 5);
    // a problem which marks nothing has no hierarchical fit
    let none = PARAMETERS
        .replace("scaling", "")
        .replace("offset\n", "\n")
        .replace("sigma\n", "\n");
    let unmarked = YAML.replace(
        "      scale_b: {parameter_type: scaling}\n",
        "      scale_b: {scale: lin}\n",
    );
    let mut files = files(OBSERVABLES, &none, &vec![1.0; n]);
    files.insert("problem.yaml".to_string(), unmarked.into_bytes());
    let plan = Plan::new(
        &PetabProblem::read("problem.yaml", &files).unwrap(),
        &Options::default(),
    )
    .unwrap();
    assert!(
        matches!(plan.hierarchical, Hierarchical::None),
        "{:?}",
        plan.hierarchical
    );
    let message = Executor::new(plan)
        .unwrap()
        .fit_hierarchical(&Settings::default(), 1)
        .unwrap_err()
        .to_string();
    assert!(
        message.contains("marks no estimated parameter"),
        "{message}"
    );
}

/// The inner parameters solve the full likelihood: at the outer optimum, a change of any of
/// them makes the objective worse.
#[test]
fn the_inner_parameters_are_the_optimum_of_the_likelihood() {
    let executor = executor();
    let plan = executor.plan();
    let fit = executor.fit_hierarchical(&settings(), 2).unwrap();
    let at = executor.evaluate(&fit.x).unnorm_log_posterior();
    let positions: HashMap<&str, usize> = plan
        .estimated()
        .iter()
        .enumerate()
        .map(|(position, k)| (plan.parameters[*k].id.as_str(), position))
        .collect();
    for id in &fit.inner {
        for step in [-1e-4, 1e-4] {
            let mut moved = fit.x.clone();
            let position = positions[id.as_str()];
            moved[position] += step * moved[position].abs().max(1.0);
            let there = executor.evaluate(&moved).unnorm_log_posterior();
            assert!(there <= at, "{id}: {there} > {at}");
        }
    }
}
