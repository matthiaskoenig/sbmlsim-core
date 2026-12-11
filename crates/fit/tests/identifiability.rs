//! The identifiability of the parameters of a fit: the profile of the likelihood of one of
//! them and the Fisher information of the optimum.
//!
//! The fit is the decay model `y' = -k y` of two parameters, `k` and the initial value of
//! `y`, against the data of the model at `k = 0.3` and `y = 1`.

use std::sync::{Arc, OnceLock};

use sbmlsim_abi::{HostDerive, HostDerived};
use sbmlsim_compiler::{CompileOptions, compile};
use sbmlsim_fit::{
    DEFAULT_MODEL, DELTA_95, Derive, Fisher, Problem, Profile, Scale, Settings, Stop, Walk, fisher,
    profile, profiles,
};

#[path = "support/fixture.rs"]
mod fixture;

use fixture::{K, Meeting, model, one_point, pair, runtime};

/// The problem of the fit of `k` and `y` and the optimum of that fit.
fn fitted(scale: Scale) -> (Problem, Vec<f64>) {
    let problem = Problem::new(pair(0.5, 2.0, scale), model(), 4).unwrap();
    let fit = problem.optimize(&Settings::default()).unwrap();
    assert!(fit.cost < 1e-12, "the fit of the pair ends at {}", fit.cost);
    (problem, fit.x)
}

/// A walk of at most four points on each side, of steps of an eighth of a decade.
fn walk() -> Walk {
    Walk {
        points: 4,
        step: 0.125,
        ..Walk::default()
    }
}

#[test]
fn a_problem_which_holds_a_parameter_is_the_fit_of_the_others() {
    let problem = Problem::new(pair(0.5, 2.0, Scale::Lin), model(), 4).unwrap();

    let held = problem.fixing(&[(0, 0.3)]).unwrap();

    assert_eq!(held.parameters().len(), 1);
    assert_eq!(held.parameters()[0].id, "y");
    assert_eq!(held.n_residuals(), problem.n_residuals());
    // the model sees the value the parameter is held at and the one of the search space
    assert_eq!(
        held.residuals(&[2.0]).unwrap(),
        problem.residuals(&[0.3, 2.0]).unwrap()
    );
    // and the fit of the parameter which is left finds the `y` of the data
    let fit = held.optimize_from(&Settings::default(), &[2.0]).unwrap();
    assert!(
        (fit.values[0] - 1.0).abs() < 1e-6,
        "the held fit found y = {}",
        fit.values[0]
    );
    assert_eq!(fit.values.len(), 1);
}

#[test]
fn a_fit_cannot_hold_a_parameter_it_has_not_or_every_one_of_them() {
    let problem = Problem::new(pair(0.5, 2.0, Scale::Lin), model(), 4).unwrap();

    let unknown = problem.fixing(&[(2, 0.3)]).unwrap_err().to_string();
    let every = problem
        .fixing(&[(0, 0.3), (1, 1.0)])
        .unwrap_err()
        .to_string();
    let outside = problem.fixing(&[(0, 50.0)]).unwrap_err().to_string();

    assert!(unknown.contains("none of the 2 parameters"), "{unknown}");
    assert!(every.contains("not held at a value"), "{every}");
    assert!(outside.contains("held at 50"), "{outside}");
}

#[test]
fn the_profile_of_a_parameter_rises_on_both_sides_of_the_optimum() {
    let (problem, at) = fitted(Scale::Log10);

    let profile: Profile = profile(
        &problem,
        &Settings::default(),
        &at,
        0,
        &walk(),
        &Stop::new(),
    )
    .unwrap();

    assert_eq!(profile.id, "k");
    // at most four points on each side, fewer where the profile crosses the threshold
    assert!(
        !profile.points.is_empty() && profile.points.len() <= 8,
        "the walk took {} points of the four of each side",
        profile.points.len()
    );
    for side in [-1.0_f64, 1.0] {
        assert!(
            profile
                .points
                .iter()
                .any(|point| (point.x - at[0]) * side > 0.0),
            "the walk took no point of one of the sides"
        );
    }
    assert!(
        (profile.at - K).abs() < 1e-6,
        "the optimum is {}",
        profile.at
    );
    assert!(
        profile
            .points
            .windows(2)
            .all(|pair| pair[0].value < pair[1].value),
        "the points of the profile are not in the order of their value"
    );
    for point in &profile.points {
        assert!(
            point.cost > profile.cost,
            "the point {} of the profile is below the optimum: {} <= {}",
            point.value,
            point.cost,
            profile.cost
        );
        assert_eq!(point.values.len(), 1, "the other parameter of every point");
    }
    // the cost rises away from the optimum on both sides
    let below: Vec<f64> = profile
        .points
        .iter()
        .filter(|point| point.value < profile.at)
        .map(|point| point.cost)
        .collect();
    assert!(
        below.windows(2).all(|pair| pair[0] > pair[1]),
        "the costs below the optimum do not fall towards it: {below:?}"
    );
}

#[test]
fn the_profile_of_a_parameter_brackets_it_at_the_threshold() {
    let (problem, at) = fitted(Scale::Log10);
    let walk = Walk {
        points: 6,
        step: 0.05,
        ..Walk::default()
    };

    let profile = profile(&problem, &Settings::default(), &at, 0, &walk, &Stop::new()).unwrap();

    assert!(profile.threshold > profile.cost);
    let (lower, upper) = (profile.lower.unwrap(), profile.upper.unwrap());
    assert!(
        lower < K && K < upper,
        "the interval [{lower}, {upper}] does not hold {K}"
    );
    assert!(profile.identifiable);
}

#[test]
fn the_interval_of_a_profile_is_the_error_of_the_fisher_information() {
    // where the cost is a parabola around the optimum, the two ways of bounding a parameter
    // are the same one: the threshold of the profile is `1.96` standard errors
    let (problem, at) = fitted(Scale::Log10);
    let walk = Walk {
        points: 6,
        step: 0.05,
        ..Walk::default()
    };

    let walked = profile(&problem, &Settings::default(), &at, 0, &walk, &Stop::new()).unwrap();
    let information = fisher(&problem, &at).unwrap();

    let error = information.errors.unwrap()[0];
    let expected = (2.0 * DELTA_95).sqrt() * error;
    let (lower, upper) = (walked.lower.unwrap(), walked.upper.unwrap());
    let (below, above) = (at[0] - lower.log10(), upper.log10() - at[0]);
    for side in [below, above] {
        assert!(
            (side / expected - 1.0).abs() < 0.1,
            "the profile bounds the parameter at {side} and the information at {expected}"
        );
    }
}

#[test]
fn the_profile_of_a_parameter_the_data_does_not_determine_is_flat() {
    // one measurement at the start of the simulation tells `y` and nothing about `k`
    let problem = Problem::new(one_point(Scale::Log10), model(), 4).unwrap();
    let at = problem.optimize(&Settings::default()).unwrap().x;

    let profile = profile(
        &problem,
        &Settings::default(),
        &at,
        0,
        &walk(),
        &Stop::new(),
    )
    .unwrap();

    assert!(
        !profile.identifiable,
        "a parameter the data says nothing about is identifiable"
    );
    assert!(profile.lower.is_none() && profile.upper.is_none());
    for point in &profile.points {
        assert!(
            point.cost < profile.threshold,
            "the profile rises at {}: {}",
            point.value,
            point.cost
        );
    }
}

#[test]
fn a_profile_which_is_stopped_ends_where_it_is() {
    let (problem, at) = fitted(Scale::Log10);
    let stop = Stop::new();
    stop.stop();

    let profile = profile(&problem, &Settings::default(), &at, 0, &walk(), &stop).unwrap();

    assert!(
        profile.points.len() < 8,
        "the stopped profile walked {} points",
        profile.points.len()
    );
}

#[test]
fn the_fisher_information_of_the_optimum_gives_the_errors_of_its_parameters() {
    let (problem, at) = fitted(Scale::Log10);

    let fisher: Fisher = fisher(&problem, &at).unwrap();

    assert_eq!(fisher.parameters, vec!["k".to_string(), "y".to_string()]);
    assert_eq!(fisher.information.len(), 4);
    assert_eq!(
        fisher.information[1], fisher.information[2],
        "the information is not symmetric"
    );
    let errors = fisher.errors.unwrap();
    assert_eq!(errors.len(), 2);
    assert!(
        errors.iter().all(|error| *error > 0.0 && error.is_finite()),
        "{errors:?}"
    );
    let correlation = fisher.correlation.unwrap();
    assert!((correlation[0] - 1.0).abs() < 1e-12);
    assert!((correlation[3] - 1.0).abs() < 1e-12);
    assert_eq!(correlation[1], correlation[2]);
    assert!(correlation[1].abs() <= 1.0 + 1e-9, "{correlation:?}");
    assert!(fisher.singular.is_none());
}

#[test]
fn the_fisher_information_of_a_parameter_the_data_does_not_determine_is_singular() {
    let problem = Problem::new(one_point(Scale::Log10), model(), 4).unwrap();
    let at = problem.optimize(&Settings::default()).unwrap().x;

    let fisher = fisher(&problem, &at).unwrap();

    assert!(fisher.covariance.is_none());
    assert!(fisher.errors.is_none());
    assert!(fisher.correlation.is_none());
    let singular = fisher.singular.unwrap();
    assert!(singular.contains("k"), "{singular}");
}

/// The decay model of the fit of a pair whose rate is `h k y`, with a parameter `h` which no
/// parameter of the fit sets: its condition leaves it to the host to derive, which is where a
/// [`Meeting`] of the walk of a profile takes place.
const HOOKED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="decay">
    <listOfParameters>
      <parameter id="y" value="1" constant="false"/>
      <parameter id="k" value="0.5" constant="true"/>
      <parameter id="h" value="1" constant="true"/>
    </listOfParameters>
    <listOfRules>
      <rateRule variable="y">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <apply><minus/>
            <apply><times/><ci>h</ci><ci>k</ci><ci>y</ci></apply>
          </apply>
        </math>
      </rateRule>
    </listOfRules>
  </model>
</sbml>
"#;

#[test]
fn the_profiles_of_the_parameters_of_a_fit_run_on_the_threads_of_its_batch() {
    // the profiles of both parameters of the fit, every point of them a fit of the other one:
    // the chains of the walk are the two sides of each of the two profiles, four of them, and
    // they meet at the first evaluation of their first point, where the host derives `h` (the
    // 1 of the model, so the fit is the one of the pair). That evaluation holds one parameter
    // a step away from the optimum and starts the other one at it, which names the chain; the
    // cost at the optimum each profile starts from, before its sides, is no chain
    let compiled = compile(HOOKED, &CompileOptions::default()).unwrap();
    let hooked = Arc::new(
        runtime()
            .load(&compiled.wasm, &compiled.description)
            .unwrap(),
    );
    let mut definition = pair(0.5, 2.0, Scale::Log10);
    definition.conditions[0].host = vec!["h".to_string()];
    let meeting = Arc::new(Meeting::new(4));
    // the optimum of `k` and `y`, once the fit found it: the evaluations of the fit itself
    // arrive nowhere
    let optimum: Arc<OnceLock<[f64; 2]>> = Arc::default();
    let (arriving, at_optimum) = (Arc::clone(&meeting), Arc::clone(&optimum));
    let derive: Arc<Derive> = Arc::new(move |question: &HostDerive| {
        if let (Some(optimum), Some(point)) = (at_optimum.get(), question.points.first()) {
            let moved: Vec<String> = ["k", "y"]
                .iter()
                .zip(optimum)
                .filter_map(|(id, at)| {
                    let value = point.values[*id];
                    ((value - at).abs() > 1e-3 * at.abs()).then(|| {
                        let side = if value < *at { "below" } else { "above" };
                        format!("{id} {side}")
                    })
                })
                .collect();
            if !moved.is_empty() {
                arriving.arrive(moved.join(", "));
            }
        }
        Ok(HostDerived {
            values: vec![vec![1.0]; question.points.len()],
            errors: Vec::new(),
        })
    });
    let problem = Problem::of_models_derived(
        definition,
        vec![(DEFAULT_MODEL.to_string(), hooked)],
        4,
        Some(derive),
    )
    .unwrap();
    let fit = problem.optimize(&Settings::default()).unwrap();
    assert!(fit.cost < 1e-9, "the fit of the pair ends at {}", fit.cost);
    optimum.set([fit.values[0], fit.values[1]]).unwrap();
    meeting.open();

    let walked = profiles(
        &problem,
        &Settings::default(),
        &fit.x,
        &[],
        &walk(),
        &[],
        &Stop::new(),
    )
    .unwrap();

    assert_eq!(walked.len(), 2);
    // the two sides of one profile run next to each other as well as the profiles do
    assert_eq!(
        meeting.met("the sides of the two profiles"),
        ["k above", "k below", "y above", "y below"]
    );
}

#[test]
fn a_walk_stops_where_the_cost_crosses_the_threshold() {
    // the walk of the default settings reaches the threshold of `k` in a few steps of a
    // tenth of a decade and stops there, instead of walking its fifty points to the bound
    let (problem, at) = fitted(Scale::Log10);

    let profile = profile(
        &problem,
        &Settings::default(),
        &at,
        0,
        &Walk::default(),
        &Stop::new(),
    )
    .unwrap();

    assert!(profile.identifiable);
    assert!(
        profile.points.len() < 2 * Walk::default().points,
        "the walk did not stop at the threshold: {} points",
        profile.points.len()
    );
    for side in [-1.0_f64, 1.0] {
        let mut costs: Vec<f64> = profile
            .points
            .iter()
            .filter(|point| (point.x - at[0]) * side > 0.0)
            .map(|point| point.cost)
            .collect();
        if side < 0.0 {
            costs.reverse();
        }
        let (last, before) = costs.split_last().unwrap();
        assert!(
            *last >= profile.threshold,
            "the side of the walk stopped at {last} below the threshold {}",
            profile.threshold
        );
        assert!(
            before.iter().all(|cost| *cost < profile.threshold),
            "the side of the walk went past the threshold: {costs:?}"
        );
    }
}

#[test]
fn a_walk_reduces_a_step_which_raises_the_cost_too_fast() {
    // a first step of a whole decade raises the cost of `k` far past the threshold, so the
    // walk halves it until the rise of the first point is the fraction of `delta` it allows
    let (problem, at) = fitted(Scale::Log10);
    let walk = Walk {
        points: 3,
        step: 1.0,
        min_step: 1e-3,
        rise: 0.2,
        ..Walk::default()
    };

    let profile = profile(&problem, &Settings::default(), &at, 0, &walk, &Stop::new()).unwrap();

    let first = profile
        .points
        .iter()
        .find(|point| point.x > at[0])
        .expect("a point above the optimum");
    assert!(
        first.x - at[0] < walk.step,
        "the walk kept its step of {} and landed at {}",
        walk.step,
        first.x - at[0]
    );
    assert!(
        first.cost - profile.cost <= walk.rise * walk.delta,
        "the first point rose by {} of the {} it allows",
        first.cost - profile.cost,
        walk.rise * walk.delta
    );
}

#[test]
fn a_walk_enlarges_the_steps_of_a_profile_which_rises_slowly() {
    // a first step of a thousandth of a decade raises the cost of `k` by almost nothing, so
    // the walk doubles it from point to point until it reaches the threshold or `max_step`
    let (problem, at) = fitted(Scale::Log10);
    let walk = Walk {
        points: 20,
        step: 1e-3,
        min_step: 1e-4,
        max_step: 0.1,
        ..Walk::default()
    };

    let profile = profile(&problem, &Settings::default(), &at, 0, &walk, &Stop::new()).unwrap();

    let above: Vec<f64> = profile
        .points
        .iter()
        .filter(|point| point.x > at[0])
        .map(|point| point.x)
        .collect();
    let steps: Vec<f64> = std::iter::once(at[0])
        .chain(above.iter().copied())
        .collect::<Vec<f64>>()
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .collect();
    assert!(steps.len() > 3, "the walk of a slow profile took {steps:?}");
    let largest = steps.iter().copied().fold(0.0_f64, f64::max);
    assert!(
        largest >= 2.0 * walk.step,
        "the steps of a slow profile did not grow: {steps:?}"
    );
    assert!(
        steps.iter().all(|step| *step <= walk.max_step + 1e-12),
        "a step grew past the largest one: {steps:?}"
    );
}

#[test]
fn a_walk_of_steps_which_are_no_steps_is_no_profile() {
    let (problem, at) = fitted(Scale::Log10);

    for walk in [
        Walk {
            points: 0,
            ..Walk::default()
        },
        Walk {
            step: 0.0,
            ..Walk::default()
        },
        Walk {
            min_step: 0.5,
            step: 0.1,
            ..Walk::default()
        },
        Walk {
            max_step: 0.05,
            step: 0.1,
            ..Walk::default()
        },
        Walk {
            factor: 1.0,
            ..Walk::default()
        },
        Walk {
            rise: 0.0,
            ..Walk::default()
        },
        Walk {
            delta: f64::NAN,
            ..Walk::default()
        },
    ] {
        let refused = profile(&problem, &Settings::default(), &at, 0, &walk, &Stop::new());
        assert!(
            refused.is_err(),
            "the walk {walk:?} is no profile and was walked"
        );
    }
}

#[test]
fn a_walk_which_reaches_a_bound_holds_the_parameter_at_that_bound() {
    // the lower bound of `k` is a value which its way into the search space and back misses:
    // a step onto the bound is the bound in that space, and `10^log10(0.0024)` is the number
    // below it, which a problem refuses as a value outside the bounds of its parameter
    const LOWER: f64 = 0.0024;
    assert!(
        10_f64.powf(LOWER.log10()) < LOWER,
        "the bound returns from the search space as the number it went in as"
    );
    let mut definition = pair(0.5, 2.0, Scale::Log10);
    definition.parameters[0].lower = LOWER;
    let problem = Problem::new(definition, model(), 4).unwrap();
    let at = problem.optimize(&Settings::default()).unwrap().x;

    // a walk whose threshold no point crosses runs into the bounds of the parameter
    let walk = Walk {
        points: 40,
        step: 0.25,
        delta: 1e9,
        ..Walk::default()
    };
    let profile: Profile =
        profile(&problem, &Settings::default(), &at, 0, &walk, &Stop::new()).unwrap();

    let lowest = profile.points.first().expect("the walk took no point");
    assert_eq!(
        lowest.value, LOWER,
        "the lowest point of the profile is not the bound of the parameter"
    );
    assert!(
        profile.points.iter().all(|point| point.value >= LOWER),
        "a point of the profile holds the parameter below its bound"
    );
}

#[test]
fn the_first_step_of_every_profile_may_be_its_own() {
    // a caller which knows the scale of a parameter, e.g. from the standard error of the
    // Fisher information, starts its walk there instead of at one step for every parameter
    let (problem, at) = fitted(Scale::Log10);
    let walk = Walk {
        points: 1,
        min_step: 1e-6,
        rise: 1.0,
        ..walk()
    };
    let steps = [0.002, 0.005];

    let walked = profiles(
        &problem,
        &Settings::default(),
        &at,
        &[0, 1],
        &walk,
        &steps,
        &Stop::new(),
    )
    .unwrap();

    assert_eq!(walked.len(), 2);
    for (profile, step) in walked.iter().zip(steps.iter()) {
        // one point on each side, at the first step of that parameter: the steps are small
        // enough that none of them rises faster than the walk allows and is walked again
        let from = profile.at.log10();
        let mut distances: Vec<f64> = profile.points.iter().map(|point| point.x - from).collect();
        distances.sort_by(f64::total_cmp);
        assert_eq!(distances.len(), 2, "{}", profile.id);
        for (distance, expected) in distances.iter().zip([-*step, *step]) {
            assert!(
                (distance - expected).abs() < 1e-9,
                "the profile of {} walked {} where its first step is {}",
                profile.id,
                distance,
                expected
            );
        }
    }
}

#[test]
fn a_walk_takes_one_first_step_per_parameter_or_none() {
    let (problem, at) = fitted(Scale::Log10);

    let message = profiles(
        &problem,
        &Settings::default(),
        &at,
        &[0, 1],
        &walk(),
        &[0.02],
        &Stop::new(),
    )
    .unwrap_err()
    .to_string();

    assert!(
        message.contains("2 parameters with 1 first steps"),
        "{message}"
    );
}

#[test]
fn a_step_which_rises_too_fast_is_corrected_by_the_curvature() {
    // the rise of a step which is walked again is the curvature of the profile there, so the
    // step whose rise is half of what the walk allows is known from it: a walk which starts
    // a whole decade out reaches the scale of the profile in one correction, where a fixed
    // factor pays a fit of the other parameters for every factor of two it comes down
    let (problem, at) = fitted(Scale::Log10);
    let one = |step: f64| Walk {
        points: 1,
        step,
        min_step: 1e-3,
        ..Walk::default()
    };

    let began = problem.simulations();
    let scaled = profile(
        &problem,
        &Settings::default(),
        &at,
        0,
        &one(0.02),
        &Stop::new(),
    )
    .unwrap();
    let of_the_scale = problem.simulations() - began;
    let began = problem.simulations();
    let far = profile(
        &problem,
        &Settings::default(),
        &at,
        0,
        &one(1.0),
        &Stop::new(),
    )
    .unwrap();
    let of_the_decade = problem.simulations() - began;

    // both walks land where the profile allows, the far one after its corrections
    for walked in [&scaled, &far] {
        for point in &walked.points {
            assert!(
                point.cost - walked.cost <= 0.2 * DELTA_95,
                "a point rose by {} of the {} the walk allows",
                point.cost - walked.cost,
                0.2 * DELTA_95
            );
        }
    }
    // the corrections of the two sides are what the far walk pays on top of the scaled one:
    // 183 simulations against the 95 of the scaled walk, where halving the step from a
    // decade to the scale of this profile pays 399 against 98
    assert!(
        2 * of_the_decade < 5 * of_the_scale,
        "the walk of a decade cost {of_the_decade} simulations and the scaled one \
         {of_the_scale}"
    );
}
