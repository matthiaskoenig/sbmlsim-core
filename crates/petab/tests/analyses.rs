//! The analyses of a problem at its best fit: the profile likelihood, the Fisher information,
//! the global sensitivity and the prediction, natively and ask/tell as a page runs them.
//!
//! The model is the conversion `A <-> B` of first order, whose `A(t)` from `A(0) = 1`,
//! `B(0) = 0` is `k2 / (k1 + k2) + k1 / (k1 + k2) exp(-(k1 + k2) t)`, with a parameter `k3`
//! which no reaction reads: the data determines `k1` and `k2`, and says nothing about `k3`.

use std::collections::HashMap;
use std::sync::Arc;

use sbmlsim_abi::{EngineError, SimulationResult};
use sbmlsim_fit::profiling::ScanSettings;
use sbmlsim_fit::{Settings, Simulation};
use sbmlsim_host::{LoadedModel, ModuleCache, NativeRuntime};
use sbmlsim_petab::analyses::{
    AnalysisAnswer, AnalysisAsk, AnalysisAsking, AnalysisRequest, FisherRequest, JacobianOf,
    Method, ProfileRequest, SensitivityDesign, SensitivityRequest,
};
use sbmlsim_petab::{Executor, InMemory, Options, PetabProblem, Plan};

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
      <parameter id="k3" value="1" constant="true"/>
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
observable_files: [observables.tsv]
measurement_files: [measurements.tsv]
";

const OBSERVABLES: &str = "observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution
obs_a\tA\t0.02\tnormal
obs_b\tB\t0.02\tnormal
";

const PARAMETERS: &str = "parameterId\tlowerBound\tupperBound\tnominalValue\testimate
k1\t0.01\t10\t0.8\ttrue
k2\t0.01\t10\t0.6\ttrue
k3\t0.01\t10\t1\ttrue
";

const TIMES: [f64; 8] = [0.0, 0.5, 1.0, 2.0, 3.0, 5.0, 8.0, 12.0];

/// `A(t)` of the conversion from `A(0) = 1`.
fn a_of(k1: f64, k2: f64, t: f64) -> f64 {
    k2 / (k1 + k2) + k1 / (k1 + k2) * (-(k1 + k2) * t).exp()
}

/// The measurement table of `k1 = 0.5`, `k2 = 0.3` with a noise of a fixed pattern.
fn measurements() -> String {
    let mut table = "observableId\ttime\tmeasurement\n".to_string();
    for (k, t) in TIMES.iter().enumerate() {
        let a = a_of(0.5, 0.3, *t);
        let noise = 0.01 * ((k % 3) as f64 - 1.0);
        table.push_str(&format!("obs_a\t{t}\t{}\n", a + noise));
        table.push_str(&format!("obs_b\t{t}\t{}\n", 1.0 - a - noise));
    }
    table
}

fn plan_of(files: &[(&str, String)]) -> Plan {
    let mut memory: InMemory = HashMap::new();
    for (name, text) in files {
        memory.insert((*name).to_string(), text.clone().into_bytes());
    }
    let problem = PetabProblem::read("problem.yaml", &memory).unwrap();
    Plan::new(&problem, &Options::default()).unwrap()
}

fn conversion() -> Plan {
    plan_of(&[
        ("problem.yaml", YAML.to_string()),
        ("model.xml", MODEL.to_string()),
        ("observables.tsv", OBSERVABLES.to_string()),
        ("measurements.tsv", measurements()),
        ("parameters.tsv", PARAMETERS.to_string()),
    ])
}

/// The executor of the conversion and its best fit.
fn fitted() -> (Executor, Vec<f64>) {
    let executor = Executor::new(conversion()).unwrap();
    let settings = Settings {
        max_iterations: 200,
        ..Settings::default()
    };
    let answer = executor.fit(&settings, 2).unwrap();
    (executor, answer.x)
}

#[test]
fn the_profile_of_an_identifiable_parameter_is_the_parabola_of_its_error() {
    let (executor, x) = fitted();
    let fisher = executor
        .fisher_information(&x, &FisherRequest::default(), 2)
        .unwrap();
    assert_eq!(fisher.jacobian, "sensitivities");
    let request = ProfileRequest {
        parameters: vec!["k1".into(), "k3".into()],
        ..ProfileRequest::default()
    };
    let profiles = executor.profile_likelihood(&x, &request, 2).unwrap();
    assert_eq!(profiles.profiles.len(), 2);
    assert!((profiles.level - 0.95).abs() < 1e-15);
    let delta = ScanSettings::default().delta() / 2.0;
    assert!((profiles.threshold - profiles.minimum - delta).abs() < 1e-12);

    let k1 = &profiles.profiles[0];
    assert_eq!(k1.parameter, "k1");
    assert_eq!(k1.identifiability.as_deref(), Some("identifiable"));
    assert_eq!(k1.scale, "log10");
    let (lower, upper) = (k1.interval[0].unwrap(), k1.interval[1].unwrap());
    assert!(lower < x[0] && x[0] < upper, "{lower} {} {upper}", x[0]);
    // near the optimum the profile is the parabola of the standard error of the Fisher
    // information (in log10), which the fit of the other parameters makes the marginal one
    let se = fisher.standard_errors[0];
    let mut near = 0;
    for (value, objective) in k1.values.iter().zip(&k1.objectives) {
        let rise = objective - k1.objective;
        if rise > 0.05 && rise < 1.0 {
            let d = (value.log10() - x[0].log10()) / se;
            let parabola = 0.5 * d * d;
            assert!(
                (rise - parabola).abs() < 0.1 * parabola,
                "rise {rise} against the parabola {parabola} at {value}"
            );
            near += 1;
        }
    }
    assert!(
        near >= 2,
        "{near} points near the optimum: {:?}",
        k1.objectives
    );
    // the interval of the profile is the one of the Fisher information to first order
    let (fisher_lower, fisher_upper) = (fisher.intervals[0][0], fisher.intervals[0][1]);
    assert!((lower.log10() - fisher_lower.log10()).abs() < 0.1 * se * 2.0);
    assert!((upper.log10() - fisher_upper.log10()).abs() < 0.1 * se * 2.0);

    let k3 = &profiles.profiles[1];
    assert_eq!(k3.identifiability.as_deref(), Some("structural"));
    assert_eq!(k3.interval, [None, None]);
    let spread = k3
        .objectives
        .iter()
        .map(|o| (o - k3.objective).abs())
        .fold(0.0, f64::max);
    assert!(
        spread < 1e-6,
        "the profile of k3 is not flat: {:?}",
        k3.objectives
    );
    // it walks to both bounds
    assert!((k3.values[0] - 0.01).abs() < 1e-9 && (k3.values.last().unwrap() - 10.0).abs() < 1e-6);
    assert_eq!(k3.paths.len(), k3.values.len());
    assert_eq!(k3.paths[0].len(), 3);
}

#[test]
fn the_fisher_information_of_the_sensitivities_is_the_one_of_the_differences() {
    let (executor, x) = fitted();
    let exact = executor
        .fisher_information(&x, &FisherRequest::default(), 2)
        .unwrap();
    let differences = executor
        .fisher_information(
            &x,
            &FisherRequest {
                jacobian: JacobianOf::CentralDifferences,
                ..FisherRequest::default()
            },
            2,
        )
        .unwrap();
    assert_eq!(differences.jacobian, "central_differences");
    assert!(differences.step > 0.0);
    // the central differences of the residuals of the problem, computed here
    let problem = executor.problem(2).unwrap();
    let theta: Vec<f64> = x.iter().map(|v| v.log10()).collect();
    let h = 1e-5;
    let n = 2 * TIMES.len();
    let mut columns = Vec::new();
    for c in 0..3 {
        let mut plus = theta.clone();
        let mut minus = theta.clone();
        plus[c] += h;
        minus[c] -= h;
        let (p, m) = (
            problem.residuals(&plus).unwrap(),
            problem.residuals(&minus).unwrap(),
        );
        // the rows of the residuals of the data, two per measurement of a likelihood
        columns.push(
            (0..2 * n)
                .map(|r| (p[r] - m[r]) / (2.0 * h))
                .collect::<Vec<f64>>(),
        );
    }
    for i in 0..3 {
        for j in 0..3 {
            let mine: f64 = columns[i].iter().zip(&columns[j]).map(|(a, b)| a * b).sum();
            let scale = exact.information[i][i]
                .max(exact.information[j][j])
                .max(1.0);
            assert!(
                (exact.information[i][j] - mine).abs() < 1e-4 * scale,
                "({i}, {j}): {} against {mine}",
                exact.information[i][j]
            );
            assert!(
                (differences.information[i][j] - mine).abs() < 1e-4 * scale,
                "({i}, {j}): {} against {mine}",
                differences.information[i][j]
            );
        }
    }
    // k3 is a direction the data does not constrain
    assert_eq!(exact.rank, 2);
    assert!(exact.standard_errors[2].is_nan());
    assert!(exact.intervals[2][0].is_nan());
    assert!(exact.standard_errors[0] > 0.0 && exact.standard_errors[1] > 0.0);
    let r = exact.correlation[0][1];
    assert!(r.abs() <= 1.0 && (r - exact.correlation[1][0]).abs() < 1e-12);
    assert!((exact.correlation[0][0] - 1.0).abs() < 1e-12);
}

/// The Ishigami function of the parameters `a`, `b` and `c` as an observable of a model of
/// nothing, measured once.
fn ishigami() -> Plan {
    let model = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="ishigami">
    <listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
    <listOfParameters>
      <parameter id="a" value="0" constant="true"/>
      <parameter id="b" value="0" constant="true"/>
      <parameter id="c3" value="0" constant="true"/>
    </listOfParameters>
  </model>
</sbml>"#;
    let yaml = YAML.replace("conversion:", "ishigami:");
    let pi = std::f64::consts::PI;
    plan_of(&[
        ("problem.yaml", yaml),
        ("model.xml", model.to_string()),
        (
            "observables.tsv",
            "observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution
y\tsin(a) + 7 * sin(b)^2 + 0.1 * c3^4 * sin(a)\t1\tnormal
"
            .to_string(),
        ),
        (
            "measurements.tsv",
            "observableId\ttime\tmeasurement\ny\t0\t3.5\n".to_string(),
        ),
        (
            "parameters.tsv",
            format!(
                "parameterId\tlowerBound\tupperBound\tnominalValue\testimate
a\t{}\t{pi}\t0\ttrue
b\t{}\t{pi}\t0\ttrue
c3\t{}\t{pi}\t0\ttrue
",
                -pi, -pi, -pi
            ),
        ),
    ])
}

#[test]
fn the_sobol_indices_of_the_ishigami_function_are_its_known_ones() {
    let executor = Executor::new(ishigami()).unwrap();
    let request = SensitivityRequest {
        samples: Some(4096),
        observables: vec!["y".into()],
        seed: 7,
        ..SensitivityRequest::default()
    };
    let answer = executor.global_sensitivity(&request).unwrap();
    assert_eq!(answer.method, "sobol");
    assert_eq!(answer.evaluations, 4096 * 5);
    assert_eq!(answer.failed, 0);
    assert_eq!(answer.scales, ["lin", "lin", "lin"]);
    assert_eq!(answer.outputs[0].name, "objective");
    let y = &answer.outputs[1];
    assert_eq!(y.name, "y");
    // Ishigami and Homma 1990 with a = 7, b = 0.1
    let s1 = [0.3139, 0.4424, 0.0];
    let st = [0.5576, 0.4424, 0.2437];
    for k in 0..3 {
        let (first, total) = (y.s1.as_ref().unwrap()[k], y.st.as_ref().unwrap()[k]);
        assert!((first - s1[k]).abs() < 0.03, "S1 {k}: {first}");
        assert!((total - st[k]).abs() < 0.03, "ST {k}: {total}");
    }
    // one measurement: the aggregate is the index of the measurement
    let element = &answer.observables[0];
    assert_eq!(element.measurements, [0]);
    assert_eq!(
        element.s1.as_ref().unwrap()[0][0],
        y.s1.as_ref().unwrap()[0]
    );
    let sd = y.s1_sd.as_ref().unwrap()[0];
    assert!(sd > 0.0);
    assert_eq!(element.s1_sd.as_ref().unwrap()[0][0], sd);
    assert_eq!(
        element.st_sd.as_ref().unwrap()[0][0],
        y.st_sd.as_ref().unwrap()[0]
    );
    // the indices of a design of the same seed are the same
    let again = executor.global_sensitivity(&request).unwrap();
    assert_eq!(again, answer);
}

#[test]
fn the_elementary_effects_of_a_linear_observable_are_its_slopes() {
    let model = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="linear">
    <listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
    <listOfParameters>
      <parameter id="p" value="0" constant="true"/>
      <parameter id="q" value="0" constant="true"/>
    </listOfParameters>
  </model>
</sbml>"#;
    let plan = plan_of(&[
        ("problem.yaml", YAML.replace("conversion:", "linear:")),
        ("model.xml", model.to_string()),
        (
            "observables.tsv",
            "observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution
y\tp + 2 * q\t1\tnormal
"
            .to_string(),
        ),
        (
            "measurements.tsv",
            "observableId\ttime\tmeasurement\ny\t0\t0\ny\t1\t0\n".to_string(),
        ),
        (
            "parameters.tsv",
            "parameterId\tlowerBound\tupperBound\tnominalValue\testimate
p\t-1\t1\t0\ttrue
q\t-1\t1\t0\ttrue
"
            .to_string(),
        ),
    ]);
    let executor = Executor::new(plan).unwrap();
    let answer = executor
        .global_sensitivity(&SensitivityRequest {
            method: Method::Morris,
            samples: Some(10),
            objective: false,
            observables: vec!["y".into()],
            ..SensitivityRequest::default()
        })
        .unwrap();
    assert_eq!(answer.method, "morris");
    assert_eq!(answer.evaluations, 10 * 3);
    let y = &answer.outputs[0];
    let mu_star = y.mu_star.as_ref().unwrap();
    // the effect of a step of the unit cube: the slope times the width of the box
    assert!((mu_star[0] - 2.0).abs() < 1e-9, "{mu_star:?}");
    assert!((mu_star[1] - 4.0).abs() < 1e-9, "{mu_star:?}");
    assert!(y.s1.is_none());
    assert_eq!(answer.observables[0].times, [0.0, 1.0]);
}

#[test]
fn a_prediction_is_every_observable_on_a_grid_of_times() {
    let executor = Executor::new(conversion()).unwrap();
    let x = [0.5, 0.3, 1.0];
    let curves = executor.predict(&x, 50).unwrap();
    assert_eq!(curves.len(), 2);
    let a = &curves[0];
    assert_eq!(a.observable, "obs_a");
    assert_eq!(a.distribution.as_deref(), Some("normal"));
    assert_eq!(a.sigma.as_ref().unwrap(), &vec![0.02; a.time.len()]);
    assert_eq!(a.experiment, None);
    // 50 times from 0 to 12, the measured times among them
    assert!(a.time.len() >= 50 && a.time.len() <= 50 + TIMES.len());
    assert_eq!(a.time[0], 0.0);
    assert_eq!(*a.time.last().unwrap(), 12.0);
    for t in TIMES {
        assert!(a.time.contains(&t));
    }
    for (t, value) in a.time.iter().zip(&a.values) {
        assert!((value - a_of(0.5, 0.3, *t)).abs() < 1e-5, "{t}: {value}");
    }
    let b = &curves[1];
    for (t, value) in b.time.iter().zip(&b.values) {
        assert!((value - (1.0 - a_of(0.5, 0.3, *t))).abs() < 1e-5);
    }
}

#[test]
fn prediction_reads_grid_noise_and_refuses_to_guess_between_overrides() {
    let observables = String::from(
        "observableId\tobservableFormula\tnoiseFormula\tnoiseDistribution\tnoisePlaceholders\nobs_a\tA\t0.01 + 0.1 * A\tnormal\t\nobs_b\tB\tnoiseParameter1_obs_b\tnormal\tnoiseParameter1_obs_b\n",
    );
    let mut measurements = String::from("observableId\ttime\tmeasurement\tnoiseParameters\n");
    measurements.push_str("obs_a\t0\t1\t\nobs_a\t2\t0.5\t\nobs_b\t0\t0\t0.2\nobs_b\t2\t0.5\t0.3\n");
    let plan = plan_of(&[
        ("problem.yaml", YAML.to_string()),
        ("model.xml", MODEL.to_string()),
        ("observables.tsv", observables),
        ("measurements.tsv", measurements),
        ("parameters.tsv", PARAMETERS.to_string()),
    ]);
    let curves = Executor::new(plan)
        .unwrap()
        .predict(&[0.5, 0.3, 1.0], 50)
        .unwrap();
    let a = &curves[0];
    assert_eq!(a.time.len(), 50);
    for (&f, &sigma) in a.values.iter().zip(a.sigma.as_ref().unwrap()) {
        assert!((sigma - (0.01 + 0.1 * f)).abs() < 1e-12);
    }
    assert!(curves[1].sigma.is_none());
    assert!(curves[1].distribution.is_none());
}

#[test]
fn a_point_outside_of_the_bounds_and_an_unknown_parameter_are_refused() {
    let (executor, x) = fitted();
    let mut outside = x.clone();
    outside[0] = 100.0;
    let refused = executor
        .fisher_information(&outside, &FisherRequest::default(), 1)
        .unwrap_err();
    assert!(refused.to_string().contains("k1"), "{refused}");
    let request = ProfileRequest {
        parameters: vec!["k9".into()],
        ..ProfileRequest::default()
    };
    let refused = executor.profile_likelihood(&x, &request, 1).unwrap_err();
    assert!(refused.to_string().contains("'k9'"), "{refused}");
    let request = SensitivityRequest {
        observables: vec!["obs_c".into()],
        ..SensitivityRequest::default()
    };
    let refused = executor.global_sensitivity(&request).unwrap_err();
    assert!(refused.to_string().contains("obs_c"), "{refused}");
}

/// The models of a plan loaded as the executor loads them.
fn models(plan: &Plan) -> Vec<Arc<LoadedModel>> {
    let runtime = NativeRuntime::new(None, ModuleCache::Default).unwrap();
    (0..plan.models.len())
        .map(|k| {
            Arc::new(
                runtime
                    .load_document(&plan.models[k].document, &[])
                    .unwrap(),
            )
        })
        .collect()
}

/// An analysis driven ask/tell, its simulations run on the native engine, as a page drives
/// it, with the points of the profiles it reported.
fn asked(plan: &Plan, x: &[f64], request: AnalysisRequest) -> (AnalysisAnswer, usize, usize) {
    let models = models(plan);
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
    let mut asking = AnalysisAsking::new(plan, x, &request).unwrap();
    let mut points = 0;
    let mut asks = 0;
    loop {
        asks += 1;
        match asking.ask().unwrap() {
            AnalysisAsk::Simulate(simulations, walked) => {
                points += walked.len();
                asking.tell(simulate(&simulations)).unwrap();
            }
            AnalysisAsk::Done(answer, walked) => return (*answer, points + walked.len(), asks),
        }
    }
}

#[test]
fn the_analyses_of_a_page_are_the_ones_of_the_batch() {
    let (executor, x) = fitted();
    let plan = executor.plan().clone();
    // the Fisher information of the central differences, which a page takes
    let request = FisherRequest {
        jacobian: JacobianOf::CentralDifferences,
        ..FisherRequest::default()
    };
    let native = executor.fisher_information(&x, &request, 2).unwrap();
    let (answer, _, _) = asked(&plan, &x, AnalysisRequest::Fisher(request));
    let AnalysisAnswer::Fisher(page) = answer else {
        panic!("a Fisher information")
    };
    assert_eq!(page.jacobian, "central_differences");
    for (a, b) in page
        .information
        .iter()
        .flatten()
        .zip(native.information.iter().flatten())
    {
        assert!((a - b).abs() <= 1e-9 * a.abs().max(1.0), "{a} {b}");
    }
    // the profiles: a page starts its scans at the errors of the central differences, so the
    // points differ from the ones of the sensitivities by the step, and the intervals agree
    let request = ProfileRequest {
        parameters: vec!["k1".into(), "k2".into()],
        ..ProfileRequest::default()
    };
    let native = executor.profile_likelihood(&x, &request, 2).unwrap();
    let (answer, points, asks) = asked(&plan, &x, AnalysisRequest::Profile(Box::new(request)));
    let AnalysisAnswer::Profile(page) = answer else {
        panic!("profiles")
    };
    let walked: usize = page.profiles.iter().map(|p| p.values.len() - 1).sum();
    assert_eq!(points, walked, "every point is reported once");
    assert!(asks > walked);
    for (a, b) in page.profiles.iter().zip(&native.profiles) {
        assert_eq!(a.identifiability, b.identifiability);
        for (u, v) in a.interval.iter().zip(&b.interval) {
            let (u, v) = (u.unwrap(), v.unwrap());
            assert!((u - v).abs() < 1e-3 * v, "{} {u} {v}", a.parameter);
        }
    }
    assert!((page.minimum - native.minimum).abs() < 1e-9);
}

/// The Boehm problem of the PEtab benchmark collection (`testdata/petab`): 9 parameters, one
/// experiment of 48 measurements of 3 observables.
fn boehm() -> Executor {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/petab/Boehm_JProteomeRes2014/problem.yaml");
    let problem = PetabProblem::from_path(path).unwrap();
    Executor::new(Plan::new(&problem, &Options::default()).unwrap()).unwrap()
}

#[test]
fn the_analyses_of_boehm_at_its_best_fit() {
    let executor = boehm();
    let began = std::time::Instant::now();
    let fit = executor.fit(&Settings::default(), 4).unwrap();
    let fitted = began.elapsed().as_secs_f64();
    let x = fit.x;

    let began = std::time::Instant::now();
    let fisher = executor
        .fisher_information(&x, &FisherRequest::default(), 4)
        .unwrap();
    let fisher_seconds = began.elapsed().as_secs_f64();
    assert_eq!(fisher.jacobian, "sensitivities");
    assert_eq!(fisher.parameters.len(), 9);

    let began = std::time::Instant::now();
    let profiles = executor
        .profile_likelihood(&x, &ProfileRequest::default(), 4)
        .unwrap();
    let profile_seconds = began.elapsed().as_secs_f64();
    assert_eq!(profiles.profiles.len(), 9);
    assert!((profiles.minimum - fit.objective).abs() < 1e-3 * fit.objective.abs());
    let identifiable = profiles
        .profiles
        .iter()
        .filter(|p| p.identifiability.as_deref() == Some("identifiable"))
        .count();

    let began = std::time::Instant::now();
    let sobol = executor
        .global_sensitivity(&SensitivityRequest {
            samples: Some(256),
            observables: vec!["pSTAT5A_rel".into()],
            ..SensitivityRequest::default()
        })
        .unwrap();
    let sobol_seconds = began.elapsed().as_secs_f64();
    assert_eq!(sobol.evaluations, 256 * 11);

    let began = std::time::Instant::now();
    let curves = executor.predict(&x, 200).unwrap();
    let predict_seconds = began.elapsed().as_secs_f64();
    assert_eq!(curves.len(), 3);
    eprintln!(
        "boehm: fit {fitted:.2} s (objective {}), fisher {fisher_seconds:.3} s, profiles of 9 \
         parameters {profile_seconds:.2} s ({identifiable} identifiable, points {:?}), sobol of \
         {} evaluations {sobol_seconds:.2} s ({} failed), prediction {predict_seconds:.3} s",
        fit.objective,
        profiles
            .profiles
            .iter()
            .map(|p| p.values.len())
            .collect::<Vec<_>>(),
        sobol.evaluations,
        sobol.failed
    );
}

/// The SVG of a plot of `sbmlsim-fitplots` of an input.
fn rendered(plot: &str, input: &serde_json::Value) -> String {
    let text = sbmlsim_fitplots::build(plot, &input.to_string())
        .unwrap_or_else(|error| panic!("{plot}: {error}"));
    let figure = sbmlsim_plot::parse(&text).unwrap_or_else(|error| panic!("{plot}: {error}"));
    let svg = sbmlsim_plot::render_svg(&figure);
    assert!(svg.starts_with("<svg") && !svg.contains("NaN"), "{plot}");
    svg
}

#[test]
fn the_analyses_are_the_inputs_of_the_plots_of_a_fit() {
    let (executor, x) = fitted();
    let profiles = executor
        .profile_likelihood(&x, &ProfileRequest::default(), 2)
        .unwrap();
    let svg = rendered("profiles", &serde_json::to_value(&profiles).unwrap());
    assert!(svg.contains("k1") && svg.contains("k3"));
    let fisher = executor
        .fisher_information(&x, &FisherRequest::default(), 2)
        .unwrap();
    rendered("correlation", &serde_json::to_value(&fisher).unwrap());
    let sensitivity = executor
        .global_sensitivity(&SensitivityRequest {
            samples: Some(64),
            observables: vec!["obs_a".into(), "obs_b".into()],
            ..SensitivityRequest::default()
        })
        .unwrap();
    let svg = rendered("sensitivity", &serde_json::to_value(&sensitivity).unwrap());
    assert!(svg.contains("obs_b"));
    let curves = executor.predict(&x, 100).unwrap();
    let evaluation = executor.evaluate(&x);
    let measurements: Vec<serde_json::Value> = executor
        .plan()
        .measurements
        .iter()
        .map(|m| {
            serde_json::json!({
                "observableId": m.observable, "time": m.time, "measurement": m.value
            })
        })
        .collect();
    rendered(
        "observables",
        &serde_json::json!({
            "measurements": measurements,
            "simulated": evaluation.simulated,
            "sigma": evaluation.sigma,
            "curves": curves,
        }),
    );
}

#[test]
fn the_design_of_a_global_sensitivity_keeps_to_the_bounds_of_a_log_scale() {
    // bounds whose logarithms do not round trip: 10^log10(30) is 29.999999999999996
    let plan = plan_of(&[
        ("problem.yaml", YAML.to_string()),
        ("model.xml", MODEL.to_string()),
        ("observables.tsv", OBSERVABLES.to_string()),
        ("measurements.tsv", measurements()),
        (
            "parameters.tsv",
            "parameterId\tlowerBound\tupperBound\tnominalValue\testimate
k1\t0.2\t5\t0.8\ttrue
k2\t30\t100\t50\ttrue
k3\t0.01\t10\t1\ttrue
"
            .to_string(),
        ),
    ]);
    let executor = Executor::new(plan).unwrap();
    let request = SensitivityRequest {
        method: Method::Morris,
        samples: Some(20),
        ..SensitivityRequest::default()
    };
    let design = SensitivityDesign::new(
        executor.plan(),
        &executor
            .plan()
            .definition(&executor.plan().nominal())
            .unwrap(),
        &request,
    )
    .unwrap();
    for point in &design.points {
        assert!((0.2..=5.0).contains(&point[0]), "{point:?}");
        assert!((30.0..=100.0).contains(&point[1]), "{point:?}");
    }
    let answer = executor.global_sensitivity(&request).unwrap();
    assert_eq!(answer.failed, 0);
    let mu_star = answer.outputs[0].mu_star.as_ref().unwrap();
    assert!(mu_star.iter().all(|v| v.is_finite()), "{mu_star:?}");
}

#[test]
fn a_profile_refuses_an_optimizer_which_cannot_fit_its_points() {
    let (executor, x) = fitted();
    for optimizer in [
        Settings {
            algorithm: sbmlsim_fit::Algorithm::LevenbergMarquardt(Default::default()),
            ..Settings::default()
        },
        Settings {
            loss: sbmlsim_fit::Loss::SoftL1,
            ..Settings::default()
        },
    ] {
        let request = ProfileRequest {
            parameters: vec!["k1".into()],
            optimizer: optimizer.clone(),
            ..ProfileRequest::default()
        };
        assert!(
            executor.profile_likelihood(&x, &request, 2).is_err(),
            "{optimizer:?}"
        );
        assert!(
            AnalysisAsking::new(
                executor.plan(),
                &x,
                &AnalysisRequest::Profile(Box::new(request))
            )
            .is_err()
        );
    }
}

#[test]
fn an_observable_of_a_failed_point_has_no_aggregated_sobol_index() {
    let plan = conversion();
    let definition = plan.definition(&plan.nominal()).unwrap();
    let request = SensitivityRequest {
        samples: Some(16),
        observables: vec!["obs_a".into()],
        ..SensitivityRequest::default()
    };
    let design = SensitivityDesign::new(&plan, &definition, &request).unwrap();
    let objectives: Vec<f64> = design.points.iter().map(|p| p[0] + p[1]).collect();
    let mut simulated: Vec<Vec<f64>> = design
        .points
        .iter()
        .map(|p| {
            design
                .measurements
                .iter()
                .map(|&m| p[0] * (m + 1) as f64)
                .collect()
        })
        .collect();
    for row in &mut simulated {
        row[0] = 3.0;
    }
    let valid = design.indices(&objectives, &simulated).unwrap();
    let sd = valid.observables[0].s1_sd.as_ref().unwrap();
    assert_eq!(sd[0][0], 0.0);
    assert!(valid.outputs[1].s1_sd.as_ref().unwrap()[0] > 0.0);
    simulated[3][2] = f64::NAN;
    let answer = design.indices(&objectives, &simulated).unwrap();
    let obs_a = &answer.outputs[1];
    assert!(
        obs_a.s1.as_ref().unwrap().iter().all(|v| v.is_nan()),
        "{:?}",
        obs_a.s1
    );
    assert!(obs_a.st.as_ref().unwrap().iter().all(|v| v.is_nan()));
    assert!(obs_a.s1_sd.as_ref().unwrap().iter().all(|v| v.is_nan()));
    assert!(obs_a.st_sd.as_ref().unwrap().iter().all(|v| v.is_nan()));
    let sd = answer.observables[0].s1_sd.as_ref().unwrap();
    assert_eq!(sd[0][0], 0.0);
    assert!(sd[0][1].is_finite());
    assert!(sd[0][2].is_nan());
}

#[test]
fn a_prediction_of_a_steady_state_measurement_has_finite_times() {
    let plan = plan_of(&[
        ("problem.yaml", YAML.to_string()),
        ("model.xml", MODEL.to_string()),
        ("observables.tsv", OBSERVABLES.to_string()),
        ("measurements.tsv", measurements() + "obs_a\tinf\t0.375\n"),
        ("parameters.tsv", PARAMETERS.to_string()),
    ]);
    let executor = Executor::new(plan).unwrap();
    let curves = executor.predict(&[0.5, 0.3, 1.0], 50).unwrap();
    for curve in &curves {
        assert!(curve.time.iter().all(|t| t.is_finite()), "{:?}", curve.time);
        assert_eq!(curve.time.len(), curve.values.len());
    }
}

#[test]
fn a_step_which_is_not_positive_and_a_repeated_observable_are_refused() {
    let (executor, x) = fitted();
    for step in [0.0, -1e-3, f64::NAN, f64::INFINITY] {
        let request = FisherRequest {
            jacobian: JacobianOf::CentralDifferences,
            step: Some(step),
            ..FisherRequest::default()
        };
        assert!(
            executor.fisher_information(&x, &request, 2).is_err(),
            "{step}"
        );
    }
    let request = SensitivityRequest {
        samples: Some(16),
        observables: vec!["obs_a".into(), "obs_a".into()],
        ..SensitivityRequest::default()
    };
    assert!(executor.global_sensitivity(&request).is_err());
}
