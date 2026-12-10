//! The seeds of the draws of distrib of the conditions of a fit: every condition is a
//! simulation of its own and draws from the child seed of the index of its point among the
//! points of every group, the same in the request of the cost and of the evaluation, and every
//! evaluation of a condition at other values of the parameters keeps its seed.
//!
//! The cases are read from the file system, which a test in wasm32-wasip1 has not.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::collections::BTreeMap;

use sbmlsim_abi::draws::child_seed;
use sbmlsim_fitproblem::{Options, build_with};
use support::{Case, cases};

/// The seed of every condition of a request by its id.
fn seeds(request: &sbmlsim_fit::FitRequest) -> BTreeMap<String, Option<u64>> {
    request
        .conditions
        .iter()
        .map(|c| (c.id.clone(), c.request.seed))
        .collect()
}

#[test]
fn the_conditions_of_a_fit_draw_their_own() {
    let seeded = Options {
        seed: Some(7),
        ..Options::default()
    };
    let mut checked = 0;
    let mut several = 0;
    for name in cases() {
        let case = Case::read(&name);
        let (document, models) = (case.document(), case.models());
        let Ok(built) = build_with(&document, &models, &seeded) else {
            continue;
        };
        checked += 1;
        let cost = seeds(&built.cost.request);
        let mut distinct: Vec<u64> = cost.values().map(|s| s.expect("a seed")).collect();
        let n = distinct.len();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(distinct.len(), n, "{name}: {cost:?}");
        // the seeds are child seeds of the seed of the options
        let children: Vec<u64> = (0..1000).map(|i| child_seed(7, i)).collect();
        assert!(distinct.iter().all(|s| children.contains(s)), "{name}");
        if n > 1 {
            several += 1;
        }
        // a condition of the cost has the seed of the same condition of the evaluation
        if let Ok(evaluation) = &built.evaluation {
            for (id, seed) in seeds(&evaluation.request) {
                if let Some(own) = cost.get(&id) {
                    assert_eq!(*own, seed, "{name}: {id}");
                }
            }
        }
        // without a seed none
        let unseeded = build_with(&document, &models, &Options::default()).unwrap();
        assert!(
            seeds(&unseeded.cost.request).values().all(Option::is_none),
            "{name}"
        );
    }
    assert!(
        checked > 10 && several > 0,
        "{checked} cases, {several} of several conditions"
    );
}

#[test]
fn the_iterations_of_a_fit_keep_their_draws() {
    // an evaluation of a condition at other values of the parameters is the same simulation
    // again: it keeps the seed of the condition
    let case = Case::read(&cases()[0]);
    let seeded = Options {
        seed: Some(7),
        ..Options::default()
    };
    let built = build_with(&case.document(), &case.models(), &seeded).unwrap();
    let condition = &built.cost.request.conditions[0].request;
    let targets: Vec<String> = built
        .cost
        .request
        .parameters
        .iter()
        .map(|p| p.id.clone())
        .collect();
    let a = sbmlsim_fit::with_values(condition, &targets, &vec![1.0; targets.len()]);
    let b = sbmlsim_fit::with_values(condition, &targets, &vec![2.0; targets.len()]);
    assert_eq!(a.seed, Some(7));
    assert_eq!(b.seed, Some(7));
}

#[test]
fn a_draw_is_no_fitted_parameter() {
    // a parameter of the document which writes a parameter of a draw is a gap of the problem
    let case = Case::read(&cases()[0]);
    let mut document = case.document();
    document.parameters[0].target = "distrib__u__k__0".to_string();
    let error = sbmlsim_fitproblem::build(&document, &case.models()).unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("distrib__u__k__0") && message.contains("draw"),
        "{message}"
    );
}
