//! What the analyses of a page cost in arithmetic: the profile of every parameter of the HCTZ
//! documents ask/tell, on the native engine as the host, against the same analyses on the
//! batch. Run with `cargo test --release -p sbmlsim-fitproblem --test page_replay -- --ignored
//! --nocapture`; it prints the asks, the time of the asks of the analyses (the arithmetic a
//! page runs, which simulates nothing) and the time of the analyses on the batch.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::time::{Duration, Instant};

use sbmlsim_fitproblem::analyses::{
    Analyses, AnalysisAsk, AnalysisAsking, AnalysisRequest, Of, ParameterSet, ProfileRequest,
    ProfileSettings, run_analyses,
};
use sbmlsim_fitproblem::native::{Engines, fit_document};
use sbmlsim_fitproblem::{FitOptions, Options, build_with};
use sbmlsim_scan::Ordered;
use support::Case;
use support::engine::loaded;

/// The asks, the time of the asks and the time of the simulations of the host.
fn asked(
    mut asking: AnalysisAsking,
    cost: &[(String, std::sync::Arc<sbmlsim_host::LoadedModel>)],
    evaluation: &[(String, std::sync::Arc<sbmlsim_host::LoadedModel>)],
) -> (usize, Duration, Duration) {
    let (mut asks, mut arithmetic, mut simulations) = (0, Duration::ZERO, Duration::ZERO);
    loop {
        let began = Instant::now();
        let ask = asking.ask().unwrap();
        arithmetic += began.elapsed();
        match ask {
            AnalysisAsk::Simulate(of, requested) => {
                asks += 1;
                let models = if of == Of::Cost { cost } else { evaluation };
                let began = Instant::now();
                let results = requested
                    .iter()
                    .map(|simulation| {
                        models[simulation.model]
                            .1
                            .instantiate_native()
                            .unwrap()
                            .simulate(&simulation.request)
                    })
                    .collect();
                simulations += began.elapsed();
                let began = Instant::now();
                asking.tell(results).unwrap();
                arithmetic += began.elapsed();
            }
            AnalysisAsk::Observe(..) => panic!("no observable of the host"),
            AnalysisAsk::Done(_) => return (asks, arithmetic, simulations),
        }
    }
}

#[test]
#[ignore = "a measurement, see the module"]
fn the_replay_of_the_profiles_of_a_page() {
    for name in ["hctz_pk", "hctz_iv"] {
        let case = Case::read(name);
        let document = case.document();
        let models = case.models();
        let options: FitOptions =
            serde_json::from_value(serde_json::json!({"seed": 1, "size": 1})).unwrap();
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
        let cost = loaded(&built.cost);
        let evaluation = built.evaluation.as_ref().ok().map(loaded);
        // the recorded parameter set of a case which has one, else the optimum of a fit
        let recorded = &case.record["analyses"]["parameter_set"];
        let values: Vec<(String, f64)> = if recorded.is_object() {
            document
                .parameters
                .iter()
                .map(|p| (p.id.clone(), recorded[&p.id].as_f64().unwrap()))
                .collect()
        } else {
            let mut engines =
                Engines::new(&analyses, cost.clone(), evaluation.clone(), Some(1), None);
            let fitted = fit_document(
                &analyses,
                &mut engines,
                cost.clone(),
                Some(1),
                &sbmlsim_fit::Stop::new(),
                None,
                None,
                None,
            )
            .unwrap();
            document
                .parameters
                .iter()
                .zip(&fitted.fit.parameters)
                .map(|(p, fitted)| (p.id.clone(), fitted.value))
                .collect()
        };
        eprintln!("{name}: the parameter set {values:?}");
        let set = ParameterSet {
            sid: "fit".to_string(),
            values: Ordered(values),
        };
        let request = AnalysisRequest {
            parameter_set: Some(set),
            profile: Some(ProfileRequest {
                settings: ProfileSettings::default(),
                pids: Vec::new(),
            }),
            ..AnalysisRequest::default()
        };
        let mut native = Engines::new(&analyses, cost.clone(), evaluation.clone(), Some(1), None)
            .without_sensitivities();
        let began = Instant::now();
        let answer = run_analyses(&analyses, &mut native, &request, None).unwrap();
        let batch = began.elapsed();
        let points: usize = answer
            .profile
            .as_ref()
            .unwrap()
            .profiles
            .0
            .iter()
            .map(|(_, profile)| profile.costs.len())
            .sum();
        let evaluation = evaluation.unwrap_or_else(|| cost.clone());
        let (asks, arithmetic, simulations) = asked(
            AnalysisAsking::new(analyses.clone(), request, None).unwrap(),
            &cost,
            &evaluation,
        );
        eprintln!(
            "{name}: {} parameters, {points} points of the profiles, {asks} asks; the analyses \
             on the batch {:.2} s, the asks of the page {:.2} s of arithmetic and {:.2} s of \
             simulations",
            document.parameters.len(),
            batch.as_secs_f64(),
            arithmetic.as_secs_f64(),
            simulations.as_secs_f64()
        );
    }
}
