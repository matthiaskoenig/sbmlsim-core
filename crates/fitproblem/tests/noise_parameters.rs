//! The noise parameters a document estimates (`estimate: true`, sbmlsim's error models): every
//! one joins the parameter vector after the parameters of the document, once however many
//! mappings name it, with its bounds and the default scale of the settings, and its value is
//! the one of the scale of the noise of every mapping which names it. A shared `sigma_s` of a
//! log-normal noise `sqrt(sd^2 + sigma_s^2)` of three curves of synthetic data is recovered by a
//! fit, and the Fisher information, the profiles and the predictions read it as any parameter.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::analyses::{
    Analyses, AnalysisRequest, FisherOptions, ParameterSet, ProfileRequest, ProfileSettings,
    run_analyses,
};
use sbmlsim_fitproblem::native::{Engines, fit_document};
use sbmlsim_fitproblem::{
    DocumentProblem, FitOptions, FitProblem, ModelInput, Options, build, build_with,
};
use sbmlsim_scan::Ordered;
use serde_json::{Value, json};
use support::Case;
use support::engine::loaded;

/// The rate of the decay of the synthetic data.
const RATE: f64 = 0.2;
/// The noise of the logarithm of the synthetic data which no row's SD covers.
const SIGMA: f64 = 0.25;
/// The times of the measurements of every curve.
const TIMES: [f64; 10] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
/// The SD of the logarithm of the rows of the three curves: none, 0.05 and 0.1.
const SD_LOG: [f64; 3] = [0.0, 0.05, 0.1];
/// Standard normal draws (python's `random.Random(391).gauss`), ten per curve.
const Z: [f64; 30] = [
    -2.5241, 0.1139, -0.9944, -1.098, 1.3532, 1.7925, 1.1381, 0.2651, 0.8983, -1.2655, 0.076,
    1.0492, -0.5459, 0.458, 0.9026, -0.7517, -0.801, 0.5291, -1.0092, -1.0179, 0.7792, -0.8429,
    -0.2234, -0.1226, 1.6603, -1.7298, -1.7896, -0.666, -0.3742, -1.1416,
];

/// The noise of a curve: `sqrt(sd^2 + sigma_s^2)` of the log-normal kind, the SD of the
/// logarithm of every row its placeholder, and `sigma_s` an estimated noise parameter.
fn noise(sd_log: f64, lower: f64) -> Value {
    json!({
        "declared": true,
        "formula": "sqrt(sd^2 + sigma_s^2)",
        "distribution": "log-normal",
        "observable": null,
        "placeholders": ["sd"],
        "placeholder_values": TIMES.iter().map(|_| json!([sd_log])).collect::<Vec<_>>(),
        "parameters": [
            {"id": "sigma_s", "value": 1.0, "estimate": true, "lower": lower, "upper": 10.0}
        ],
        "selections": [],
    })
}

/// The document of the toy decay of the oracle fixtures with three curves of synthetic data of
/// the rate [`RATE`] and the noise [`SIGMA`] over the SD of their rows, a likelihood whose
/// three mappings share the estimated `sigma_s`; `edit` changes its JSON.
fn document_with(edit: impl FnOnce(&mut Value)) -> (FitProblem, Vec<ModelInput>) {
    let case = Case::read("toy_decay");
    let mut document = case.problem()["problem"].clone();
    document["settings"]["objective"] = json!("likelihood");
    document["settings"]["relative_tolerance"] = json!(1e-10);
    document["groups"][0]["scan"]["settings"]["relative_tolerance"] = json!(1e-10);
    document["groups"][0]["scan"]["settings"]["absolute_tolerance"] = json!({"per_state": [1e-12]});
    let template = document["mappings"][0].clone();
    let mappings: Vec<Value> = (0..3)
        .map(|c| {
            let mut mapping = template.clone();
            let key = format!("fm_decay_{c}");
            mapping["id"] = json!(format!("ToyDecay.{key}"));
            mapping["mapping"] = json!(key);
            let y: Vec<f64> = TIMES
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let sigma = (SD_LOG[c] * SD_LOG[c] + SIGMA * SIGMA).sqrt();
                    (-RATE * t).exp() * (sigma * Z[10 * c + i]).exp()
                })
                .collect();
            mapping["data"]["x"] = json!(TIMES);
            mapping["data"]["y"] = json!(y);
            mapping["weights"]["points"] = json!(vec![1.0; TIMES.len()]);
            mapping["noise"] = noise(SD_LOG[c], 1e-3);
            mapping
        })
        .collect();
    document["mappings"] = json!(mappings);
    document["groups"][0]["mappings"] = json!([0, 1, 2]);
    edit(&mut document);
    let document = FitProblem::from_json(&document.to_string()).unwrap_or_else(|err| {
        panic!("the document of the shared noise: {}", err.message);
    });
    (document, case.models())
}

/// [`document_with`] unchanged.
fn document() -> (FitProblem, Vec<ModelInput>) {
    document_with(|_| {})
}

/// The problem of a document.
fn problem_of(document: &FitProblem, models: &[ModelInput]) -> DocumentProblem {
    let built = build(document, models).unwrap_or_else(|err| panic!("{}", err.message));
    let evaluation = built.evaluation.as_ref().ok().map(loaded);
    DocumentProblem::new(
        document,
        models,
        loaded(&built.cost),
        evaluation,
        Some(2),
        None,
        None,
        None,
    )
    .unwrap_or_else(|err| panic!("{}", err.message))
}

/// The negative log-likelihood of the log-normal noise of the synthetic data at a rate and a
/// `sigma_s`, the density of the measurement itself, as PEtab writes it.
fn negative_log_likelihood(document: &FitProblem, rate: f64, sigma_s: f64) -> f64 {
    let mut nllh = 0.0;
    for (c, mapping) in document.mappings.iter().enumerate() {
        let sigma = (SD_LOG[c] * SD_LOG[c] + sigma_s * sigma_s).sqrt();
        for (t, y) in TIMES.iter().zip(&mapping.data.y) {
            let r = (y.ln() - (-rate * t)) / sigma;
            nllh += 0.5 * r * r + (std::f64::consts::TAU.sqrt() * sigma * y).ln();
        }
    }
    nllh
}

#[test]
fn a_noise_parameter_three_mappings_share_is_one_entry_of_the_parameter_vector() {
    let (document, models) = document();
    let ids: Vec<&str> = document.parameters.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["k", "sigma_s"]);
    let sigma = &document.parameters[1];
    assert!(sigma.noise);
    assert_eq!((sigma.lower, sigma.upper, sigma.start), (1e-3, 10.0, 1.0));
    // the default scale of the settings, `LOG10`
    assert_eq!(sigma.scale, sbmlsim_fit::Scale::Log10);
    assert_eq!(sigma.prior, None);
    // it sets its constant of the models of the fit in every condition, and is no target of a
    // group, which writes an entity of the model
    assert_eq!(sigma.groups, [0]);
    assert!(
        !document.groups[0]
            .targets
            .iter()
            .any(|t| t.parameter == "sigma_s")
    );
    let problem = problem_of(&document, &models);
    assert_eq!(problem.document().parameters.len(), 2);
    // the document reads back as itself: its noise parameter is not added twice
    let again = FitProblem::from_json(&serde_json::to_string(&document).unwrap()).unwrap();
    assert_eq!(again, document);
}

#[test]
fn a_noise_parameter_of_a_scale_of_its_own_is_searched_on_it() {
    let (document, _) = document_with(|document| {
        document["settings"]["parameter_scale"] = json!("LINEAR");
        for mapping in document["mappings"].as_array_mut().unwrap() {
            mapping["noise"]["parameters"][0]["scale"] = json!("log10");
        }
    });
    let sigma = &document.parameters[1];
    assert_eq!(
        (sigma.scale, sigma.own_scale),
        (sbmlsim_fit::Scale::Log10, None)
    );
    // a linear scale of its own under the linear default is drawn uniformly, as sbmlsim's
    let (document, _) = document_with(|document| {
        document["settings"]["parameter_scale"] = json!("LINEAR");
        for mapping in document["mappings"].as_array_mut().unwrap() {
            mapping["noise"]["parameters"][0]["scale"] = json!("lin");
        }
    });
    let sigma = &document.parameters[1];
    assert_eq!(
        (sigma.scale, sigma.own_scale),
        (sbmlsim_fit::Scale::Lin, Some(true))
    );
    // without one, the default of the settings
    let (document, _) = document_with(|document| {
        document["settings"]["parameter_scale"] = json!("LINEAR");
    });
    let sigma = &document.parameters[1];
    assert_eq!(
        (sigma.scale, sigma.own_scale),
        (sbmlsim_fit::Scale::Lin, None)
    );
}

#[test]
fn the_likelihood_reads_the_value_of_the_estimated_noise_parameter() {
    let (document, models) = document();
    let problem = problem_of(&document, &models);
    for (rate, sigma_s) in [(0.2_f64, 0.25_f64), (0.3, 0.1), (0.15, 0.6)] {
        let x = vec![rate.log10(), sigma_s.log10()];
        let cost = problem.cost(&[x]).unwrap()[0];
        let want = negative_log_likelihood(&document, rate, sigma_s);
        assert!(
            (cost - want).abs() <= 1e-7 * want.abs().max(1.0),
            "rate {rate}, sigma_s {sigma_s}: the cost {cost} and the negative log-likelihood {want}"
        );
    }
}

#[test]
fn noise_probes_share_the_solve_but_preserve_every_likelihood_row() {
    use sbmlsim_fitproblem::analyses::{Of, Source};
    let (document, models) = document();
    let built = build(&document, &models).unwrap();
    let analyses = Analyses::new(&document, &built).unwrap();
    let mut engines = Engines::new(&analyses, loaded(&built.cost), None, Some(2), None);
    let points: Vec<_> = [
        (0.23_f64, 0.1_f64),
        (0.25, 0.4),
        (0.23, 0.2),
        (0.23, 0.100001),
    ]
    .iter()
    .map(|(rate, sigma)| analyses.engine_point(&[rate.log10(), sigma.log10()]))
    .collect();
    let individual = points
        .iter()
        .map(|point| {
            engines
                .residuals(Of::Cost, std::slice::from_ref(point))
                .unwrap()
                .remove(0)
        })
        .collect::<Vec<_>>();
    let before = engines.parallel_cost().unwrap().simulations();
    let together = engines.residuals(Of::Cost, &points).unwrap();
    let count = engines.parallel_cost().unwrap().simulations() - before;
    assert_eq!(count, 2 * built.cost.request.conditions.len() as u64);
    for (a, b) in together.iter().zip(&individual) {
        assert_eq!(a.failed, b.failed);
        assert_eq!(a.values, b.values);
    }
}

#[test]
fn an_unrecognized_scale_keeps_independent_integrations() {
    use sbmlsim_fitproblem::analyses::{Of, Source};
    let (document, models) = document_with(|doc| {
        doc["mappings"][0]["noise"]["formula"] = json!("sqrt(sd^2 + exp(sigma_s)^2)");
    });
    let built = build(&document, &models).unwrap();
    let analyses = Analyses::new(&document, &built).unwrap();
    let mut engines = Engines::new(&analyses, loaded(&built.cost), None, Some(2), None);
    let points = [0.1_f64, 0.2].map(|s| analyses.engine_point(&[RATE.log10(), s.log10()]));
    let evaluated = engines.residuals(Of::Cost, &points).unwrap();
    assert_ne!(evaluated[0].values, evaluated[1].values);
    assert_eq!(
        engines.parallel_cost().unwrap().simulations(),
        2 * built.cost.request.conditions.len() as u64
    );
}

/// Compare with the raw fit request, whose solver has no proof that an
/// estimated scale is independent. Include a rejected step and several
/// starts so neither failed trials nor data from another run can leak.
fn compare_trial_solves(document: FitProblem, models: Vec<ModelInput>, reuse: bool) {
    let fit: FitOptions = serde_json::from_value(json!({"seed": 7, "size": 3})).unwrap();
    let built = build_with(
        &document,
        &models,
        &Options {
            fit: Some(fit),
            ..Options::default()
        },
    )
    .unwrap();
    let analyses = Analyses::new(&document, &built).unwrap();
    let models = loaded(&built.cost);
    let mut engines = Engines::new(&analyses, models.clone(), None, Some(2), None);
    let stop = sbmlsim_fit::Stop::new();
    let reference = sbmlsim_fit::fit_reporting_models_hosted(
        &built.cost.request,
        models.clone(),
        Some(2),
        &stop,
        None,
        None,
        None,
    )
    .unwrap();
    let fit = fit_document(
        &analyses,
        &mut engines,
        models,
        Some(2),
        &stop,
        None,
        None,
        None,
    )
    .unwrap()
    .fit;
    assert_eq!(fit.residuals, reference.residuals);
    assert_eq!(fit.runs.len(), 3);
    for (run, original) in fit.runs.iter().zip(&reference.runs) {
        assert_eq!(run.values, original.values);
        assert_eq!(run.cost.to_bits(), original.cost.to_bits());
        assert_eq!(run.jacobians, original.jacobians);
        assert_eq!(run.evaluations, original.evaluations);
        assert_eq!(run.status, original.status);
    }
    let jacobians = fit.runs.iter().map(|run| run.jacobians).sum::<u64>();
    assert!(jacobians > 3);
    if reuse {
        assert!(fit.runs.iter().any(|run| run.evaluations > run.jacobians));
        // Exactly one solve saved on every Jacobian, including the first
        // combined batch and every subsequent accepted trial.
        assert_eq!(
            fit.simulations + jacobians * built.cost.request.conditions.len() as u64,
            reference.simulations
        );
    } else {
        assert_eq!(fit.simulations, reference.simulations);
    }
}

#[test]
fn trf_reuses_only_an_accepted_trials_observations() {
    let (problem, models) = document();
    compare_trial_solves(problem, models, true);
}

#[test]
fn trf_falls_back_when_the_scale_cannot_be_proven_static() {
    let (problem, models) = document_with(|doc| {
        doc["mappings"][0]["noise"]["formula"] = json!("sqrt(sd^2 + exp(sigma_s)^2)");
    });
    compare_trial_solves(problem, models, false);
}

#[test]
fn failed_noise_trials_propagate_the_flag_and_expire_after_one_batch() {
    use sbmlsim_fit::profiling::NoiseTrial;
    use sbmlsim_fitproblem::analyses::{Of, Source};
    let (mut document, models) = document();
    // Leave the nominal rate simulatable when preparing the problem. A
    // much faster decay exhausts the step budget before the first sample.
    document.groups[0].scan.settings.maximum_num_steps = 200;
    let built = build(&document, &models).unwrap();
    let analyses = Analyses::new(&document, &built).unwrap();
    let mut engines = Engines::new(&analyses, loaded(&built.cost), None, Some(1), None);
    let points = [0.1_f64, 0.2].map(|s| analyses.engine_point(&[1e6_f64.log10(), s.log10()]));
    let expected = engines.residuals(Of::Cost, &points).unwrap();
    assert!(expected.iter().all(|row| row.failed));
    let problem = engines.profile_cost().unwrap();
    let mut trial = NoiseTrial::new(problem).unwrap();
    assert_eq!(
        trial.trial(&points[0]).unwrap(),
        (expected[0].values.clone(), true)
    );
    let before = problem.simulations();
    let probes = trial.probes(&points[1..]).unwrap();
    assert_eq!(probes, [(expected[1].values.clone(), true)]);
    assert_eq!(problem.simulations(), before);
    assert_eq!(trial.probes(&points[1..]).unwrap(), probes);
    assert!(problem.simulations() > before);
}

/// A host without a native cost problem recomputes every difference batch.
/// Compare against that path, including the case where the noise itself is held.
#[test]
fn profile_walks_reuse_accepted_noise_trials_only_with_free_noise() {
    use sbmlsim_fitproblem::analyses::{Miss, Of, Rows, Source, profile_likelihood};

    struct Host<'a>(&'a mut Engines);
    impl Source for Host<'_> {
        fn residuals(&mut self, of: Of, points: &[Vec<f64>]) -> Result<Vec<Rows>, Miss> {
            self.0.residuals(of, points)
        }

        fn sensitivities(&mut self, point: &[f64]) -> Result<Vec<f64>, Miss> {
            self.0.sensitivities(point)
        }
    }

    let (document, models) = document();
    let built = build(&document, &models).unwrap();
    let analyses = Analyses::new(&document, &built).unwrap();
    let models = loaded(&built.cost);
    let set = ParameterSet {
        sid: "fit".to_string(),
        values: Ordered(vec![
            ("k".to_string(), RATE),
            ("sigma_s".to_string(), SIGMA),
        ]),
    };
    let settings = ProfileSettings {
        max_points: 5,
        ..ProfileSettings::default()
    };
    for pid in ["k", "sigma_s"] {
        let pids = [pid.to_string()];
        let run = |source: &mut dyn Source| {
            profile_likelihood(&analyses, source, &set, &settings, &pids).unwrap()
        };
        let engines = |n| Engines::new(&analyses, models.clone(), None, Some(n), None);
        let mut host = engines(1);
        let baseline = run(&mut Host(&mut host));
        let reference = host.profile_cost().unwrap().simulations();
        for workers in [1, 2] {
            let mut native = engines(workers);
            assert_eq!(run(&mut native), baseline);
            let count = native.profile_cost().unwrap().simulations();
            if pid == "k" {
                assert!(
                    count < reference,
                    "{count} integrations, expected fewer than {reference}"
                );
            } else {
                assert_eq!(count, reference);
            }
        }
    }
}

#[test]
fn a_fit_recovers_the_shared_noise_of_synthetic_data() {
    let (document, models) = document();
    let options: FitOptions = serde_json::from_value(json!({"seed": 7, "size": 3})).unwrap();
    let built = build_with(
        &document,
        &models,
        &Options {
            fit: Some(options),
            ..Options::default()
        },
    )
    .unwrap();
    let analyses = Analyses::new(&document, &built).unwrap();
    let evaluation = built.evaluation.as_ref().ok().map(loaded);
    let mut engines = Engines::new(&analyses, loaded(&built.cost), evaluation, Some(2), None);
    let request = AnalysisRequest {
        fisher: Some(FisherOptions::default()),
        profile: Some(ProfileRequest {
            settings: ProfileSettings::default(),
            pids: vec!["sigma_s".to_string()],
        }),
        ..AnalysisRequest::default()
    };
    let fitted = fit_document(
        &analyses,
        &mut engines,
        loaded(&built.cost),
        Some(2),
        &sbmlsim_fit::Stop::new(),
        None,
        None,
        Some(&request),
    )
    .unwrap();
    let values: Vec<f64> = fitted.fit.parameters.iter().map(|p| p.value).collect();
    let (rate, sigma_s) = (values[0], values[1]);
    assert!((rate - RATE).abs() < 0.02, "the rate {rate}");
    assert!(
        (sigma_s - SIGMA).abs() < 0.25 * SIGMA,
        "the estimated noise {sigma_s} of the noise {SIGMA}"
    );
    // the estimate is the optimum of the likelihood of the data at the fitted rate: a Newton
    // step of the negative log-likelihood in sigma_s from it is within the tolerance of the fit
    let step = 1e-4 * sigma_s;
    let at = |s: f64| negative_log_likelihood(&document, rate, s);
    let slope = (at(sigma_s + step) - at(sigma_s - step)) / (2.0 * step);
    let curvature = (at(sigma_s + step) - 2.0 * at(sigma_s) + at(sigma_s - step)) / (step * step);
    assert!(curvature > 0.0);
    let newton = slope / curvature;
    assert!(
        newton.abs() < 1e-3 * sigma_s,
        "the Newton step {newton} from the estimate {sigma_s}"
    );
    let identifiability = fitted.identifiability.unwrap();
    let fisher = identifiability.fisher.unwrap();
    assert_eq!(fisher.pids, ["k", "sigma_s"]);
    assert!(fisher.matrix[1][1].is_finite() && fisher.matrix[1][1] > 0.0);
    let profile = identifiability.profile.unwrap();
    let sigma_profile = &profile.profiles.0[0].1;
    assert_eq!(sigma_profile.pid, "sigma_s");
    let (lower, upper) = (
        sigma_profile.ci_lower.unwrap(),
        sigma_profile.ci_upper.unwrap(),
    );
    assert!(
        lower < SIGMA && SIGMA < upper,
        "the noise {SIGMA} within the profile CI [{lower}, {upper}]"
    );
}

#[test]
fn the_sensitivities_and_the_predictions_read_the_noise_parameter() {
    let (document, models) = document();
    let problem = problem_of(&document, &models);
    let x = vec![RATE.log10(), SIGMA.log10()];
    let (residuals, _, _, failed) = problem.data_residuals(&x).unwrap();
    assert!(!failed);
    let jacobian = problem
        .jacobian(
            &x,
            None,
            sbmlsim_fitproblem::analyses::JacobianOf::Sensitivities,
        )
        .unwrap();
    // the rows of the scales of the noise follow sigma_s: its column is not zero
    let n = residuals.len();
    assert_eq!((jacobian.rows, jacobian.values.len()), (n, 2 * n));
    assert!((0..n).any(|i| jacobian.values[2 * i + 1] != 0.0));
    let (predictions, failed) = problem.predictions(&x, &[0, 1, 2]).unwrap();
    assert!(!failed);
    assert_eq!(predictions.len(), 3);
}

#[test]
fn the_analyses_of_a_parameter_set_need_the_value_of_the_noise_parameter() {
    let (document, models) = document();
    let built = build(&document, &models).unwrap();
    let analyses = Analyses::new(&document, &built).unwrap();
    let mut engines = Engines::new(&analyses, loaded(&built.cost), None, Some(1), None);
    let set = ParameterSet {
        sid: "fit".to_string(),
        values: Ordered(vec![("k".to_string(), RATE)]),
    };
    let request = AnalysisRequest {
        fisher: Some(FisherOptions::default()),
        ..AnalysisRequest::default()
    };
    let Err(sbmlsim_fitproblem::analyses::Miss::Failed(err)) =
        run_analyses(&analyses, &mut engines, &request, Some(&set))
    else {
        panic!("a parameter set without the noise parameter is refused");
    };
    assert!(err.message.contains("'sigma_s'"), "{}", err.message);
}

#[test]
fn two_mappings_which_disagree_on_a_noise_parameter_are_refused() {
    let text = {
        let case = Case::read("toy_decay");
        let mut document = case.problem()["problem"].clone();
        document["settings"]["objective"] = json!("likelihood");
        let mut second = document["mappings"][0].clone();
        second["id"] = json!("ToyDecay.second");
        second["mapping"] = json!("second");
        let mut first = document["mappings"][0].clone();
        let rows = first["data"]["y"].as_array().unwrap().len();
        for (mapping, lower) in [(&mut first, 1e-3), (&mut second, 1e-2)] {
            let mut noise = noise(0.0, lower);
            noise["placeholder_values"] = json!(vec![json!([0.0]); rows]);
            mapping["noise"] = noise;
        }
        document["mappings"] = json!([first, second]);
        document["groups"][0]["mappings"] = json!([0, 1]);
        document.to_string()
    };
    let err = FitProblem::from_json(&text).unwrap_err();
    assert!(
        err.message.contains("'sigma_s'")
            && err.message.contains("ToyDecay.fm_decay_A")
            && err.message.contains("ToyDecay.second"),
        "{}",
        err.message
    );
}

#[test]
fn an_estimated_noise_parameter_which_is_an_entity_of_the_model_is_a_gap() {
    let (document, models) = document_with(|document| {
        for mapping in document["mappings"].as_array_mut().unwrap() {
            mapping["noise"]["formula"] = json!("sqrt(sd^2 + Vc^2)");
            mapping["noise"]["parameters"][0]["id"] = json!("Vc");
        }
    });
    let err = build(&document, &models).unwrap_err();
    assert!(
        err.gaps
            .iter()
            .any(|gap| gap.code == "parameter" && gap.message.contains("'Vc'")),
        "{:?}",
        err.gaps
    );
}

#[test]
fn a_document_of_the_contract_before_the_estimated_noise_is_read() {
    let (document, _) = document();
    for contract in ["fitproblem/1", "fitproblem/1.1", "fitproblem/1.2"] {
        let mut value = serde_json::to_value(&document).unwrap();
        value["contract"] = json!(contract);
        FitProblem::from_json(&value.to_string()).unwrap();
    }
    for contract in ["fitproblem/1.3", "fitproblem/2", "fitproblem/1.x"] {
        let mut value = serde_json::to_value(&document).unwrap();
        value["contract"] = json!(contract);
        assert!(
            FitProblem::from_json(&value.to_string()).is_err(),
            "{contract}"
        );
    }
    assert_eq!(sbmlsim_fitproblem::FITPROBLEM_CONTRACT, "fitproblem/1.2");
}

/// The message of the refusal of a document edited by `edit`.
fn refusal(edit: impl FnOnce(&mut Value)) -> String {
    let case = Case::read("toy_decay");
    let mut document = case.problem()["problem"].clone();
    document["settings"]["objective"] = json!("likelihood");
    let rows = document["mappings"][0]["data"]["y"]
        .as_array()
        .unwrap()
        .len();
    let mut noise = noise(0.0, 1e-3);
    noise["placeholder_values"] = json!(vec![json!([0.0]); rows]);
    document["mappings"][0]["noise"] = noise;
    edit(&mut document);
    FitProblem::from_json(&document.to_string())
        .map(|_| String::new())
        .unwrap_or_else(|err| err.message)
}

#[test]
fn a_noise_parameter_of_least_squares_is_no_parameter_of_the_fit() {
    // least squares reads no noise, so an estimated noise parameter would be a flat direction
    let (document, _) = document_with(|document| {
        document["settings"]["objective"] = json!("least_squares");
    });
    let ids: Vec<&str> = document.parameters.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["k"]);
}

#[test]
fn a_noise_parameter_of_evaluated_mappings_alone_is_no_parameter_of_the_fit() {
    let (document, _) = document_with(|document| {
        document["mappings"][2]["kind"] = json!("validation");
        for (k, id) in [(0, "sigma_t"), (1, "sigma_t"), (2, "sigma_v")] {
            let noise = &mut document["mappings"][k]["noise"];
            noise["formula"] = json!(format!("sqrt(sd^2 + {id}^2)"));
            noise["parameters"][0]["id"] = json!(id);
        }
    });
    let ids: Vec<&str> = document.parameters.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["k", "sigma_t"]);
}

#[test]
fn a_document_of_the_minor_version_0_is_read_with_its_noise_parameters_joined() {
    // a document of `fitproblem/1`, which the reader writes as one of its own contract with
    // the noise parameters joined
    let (document, _) = document_with(|document| {
        document["contract"] = json!("fitproblem/1");
    });
    assert_eq!(document.contract, "fitproblem/1.2");
    assert!(document.parameters.iter().any(|p| p.noise));
}

#[test]
fn a_noise_parameter_estimated_in_one_mapping_and_fixed_in_another_is_refused() {
    let message = refusal(|document| {
        let mut second = document["mappings"][0].clone();
        second["id"] = json!("ToyDecay.second");
        second["mapping"] = json!("second");
        second["noise"]["parameters"][0]["estimate"] = json!(false);
        document["mappings"] = json!([document["mappings"][0].clone(), second]);
        document["groups"][0]["mappings"] = json!([0, 1]);
    });
    assert!(
        message.contains("'sigma_s'") && message.contains("ToyDecay.second"),
        "{message}"
    );
}

#[test]
fn a_parameter_of_the_document_of_the_id_of_a_noise_parameter_is_refused_unless_it_is_it() {
    let base = |document: &Value| -> Value {
        json!({
            "id": "sigma_s", "target": "sigma_s", "external": false, "versioned": false,
            "unit": null, "resolved_unit": null, "lower": 1e-3, "upper": 10.0, "start": 1.0,
            "start_value": 1.0, "scale": "log10", "prior": null,
            "groups": (0..document["groups"].as_array().unwrap().len()).collect::<Vec<_>>(),
            "noise": true
        })
    };
    // the one the reader joins, read back
    assert_eq!(
        refusal(|document| {
            let parameter = base(document);
            document["parameters"]
                .as_array_mut()
                .unwrap()
                .push(parameter);
        }),
        ""
    );
    // other bounds, a parameter which is no noise parameter, and one which no mapping names
    for edit in [
        (|p: &mut Value| p["lower"] = json!(5.0)) as fn(&mut Value),
        |p: &mut Value| p["noise"] = json!(false),
        |p: &mut Value| p["id"] = json!("orphan"),
    ] {
        let message = refusal(|document| {
            let mut parameter = base(document);
            edit(&mut parameter);
            document["parameters"]
                .as_array_mut()
                .unwrap()
                .push(parameter);
        });
        assert!(
            message.contains("'sigma_s'") || message.contains("'orphan'"),
            "{message}"
        );
    }
}

#[test]
fn a_noise_parameter_whose_bounds_do_not_fit_its_scale_or_value_is_refused() {
    for (lower, upper, value) in [(0.0, 10.0, 1.0), (2.0, 1.0, 1.5), (1e-3, 10.0, 20.0)] {
        let message = refusal(|document| {
            let parameter = &mut document["mappings"][0]["noise"]["parameters"][0];
            parameter["lower"] = json!(lower);
            parameter["upper"] = json!(upper);
            parameter["value"] = json!(value);
        });
        assert!(
            message.contains("'sigma_s'") && message.contains("ToyDecay.fm_decay_A"),
            "{lower} {upper} {value}: {message}"
        );
    }
}
