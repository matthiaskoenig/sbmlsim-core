//! The gaps of sbmlsim 0.57: every case of the record which sbmlsim fitted in python is closed
//! (the planner builds its request, whose residuals are python's, `residuals.rs`, and whose
//! jacobian agrees with the central differences python recorded within their error), refused
//! with an error which names the feature (a problem whose residuals in sbmlsim are degenerate
//! or an error). The loss function and a bound which is not finite are closed as well: the
//! request carries them and the fit of the engine applies the loss to the residuals of its
//! curves and searches the bound.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::{ErrorKind, build, loss};
use support::{Case, Fate, cases, fate};

fn check(name: &str) -> Result<(), String> {
    let case = Case::read(name);
    let document = case.document();
    let built = build(&document, &case.models());
    let codes: Vec<String> = match fate(name) {
        Fate::Engine => return Ok(()),
        Fate::Closed => {
            return built
                .map(|_| ())
                .map_err(|e| format!("refused: {}", e.message));
        }
        Fate::Refused(codes) => codes,
    };
    let err = built.err().ok_or("a refused case is built")?;
    if err.kind != ErrorKind::Gap {
        return Err(format!("refused as {:?}: {}", err.kind, err.message));
    }
    let recorded = case.gaps();
    for gap in &err.gaps {
        if !codes.contains(&gap.code) {
            return Err(format!("refused by {}: {}", gap.code, gap.message));
        }
        // a gap of sbmlsim which stays a refusal keeps the words of sbmlsim
        if !recorded
            .iter()
            .any(|(c, m)| *c == gap.code && *m == gap.message)
        {
            return Err(format!("the refusal '{}' is none of sbmlsim", gap.message));
        }
    }
    Ok(())
}

#[test]
fn every_gap_of_sbmlsim_is_closed_or_refused() {
    let mut failed = Vec::new();
    for name in cases() {
        if let Err(err) = check(&name) {
            failed.push(format!("{name}: {err}"));
        }
    }
    assert!(
        failed.is_empty(),
        "{} cases differ:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

/// The jacobian of the engine of a closed case at both points against the central differences
/// python recorded, within the error of those differences; `Err` names every element beyond
/// it.
///
/// The record is a central difference of the step `d = h max(|x|, 1)` of the relative step `h`
/// of the record (the cube root of the relative tolerance of the integrator), which is off the
/// derivative by its truncation, of the order `d^2`, and by the error of the integration over
/// the step. The engine reproduces the difference itself: its residuals at `x +- d` are the
/// ones of python within the rule of the residuals, so its difference `D(d)` is the recorded
/// one within that rule over the step. The truncation of `D(d)` is estimated by Richardson's
/// rule from `D(d / 2)`, `4/3 |D(d) - D(d/2)|`, and the jacobian of the engine (its forward
/// sensitivities, or its differences where it has none) agrees with the record within twice
/// that estimate and the integration error `10 rtol / h` times the largest magnitude of the
/// whole recorded jacobian (every row and column, one scale for the case).
///
/// A request whose conditions output the steps of the integrator has curves which read those
/// steps (an interpolation, the largest value of a column), whose rows move with the
/// parameters: the residual is the interpolation of the steps, whose error jumps where the
/// integrator takes another step, and the recorded central difference is a secant over such
/// jumps, which the difference of half the step does not see (`gap_observable_x`, the second
/// measurement: the central differences of the engine are `-1.807` at the step of the record
/// and its half, `-1.70` below `1e-4`, where no step moves, and the derivative of the solution
/// `-1.800`; the `cmax` of `gap_observable_fitted_dose` of a dose of 11 is `0.066777` in the
/// record and `0.066874` in the solution, which is linear in the dose). Such a jacobian is
/// compared on a uniform grid of [`DENSE`] rows of the same conditions, where the rows are the
/// solution within the tolerances and the sensitivities are its derivative, and the error of
/// the record has the noise of the steps besides: the bias `b` of the residuals on the steps
/// against the ones on the grid, which the central difference carries as
/// `|b(x + d) - b(x - d)| / 2d`.
///
/// The jacobian the fit computes on the steps is held to the record as well: the one of the
/// engine (the derivative of the reduction with its rows held) within that error and `1e-3` of
/// the scale. A problem of an interpolation over another column on the steps has no jacobian of
/// the engine (`-1.740` of the sensitivities, `-1.857` of the differences of the engine): its
/// refusal is asserted, and the jacobian its optimizer computes, the forward difference of the
/// residuals at its own step, is held to the record within the error of the record and its own,
/// the noise of the steps over its step, its truncation (its difference on the grid against the
/// jacobian there) and the integration over its step.
fn jacobian_of(name: &str) -> Result<String, String> {
    use sbmlsim_fit::JacobianChoice;
    use support::engine::{Rounding, column_factors, point_of, problem, residuals};
    let case = Case::read(name);
    let document = case.document();
    let built = build(&document, &case.models()).map_err(|e| e.message)?;
    let columns = column_factors(&document);
    let k = document.parameters.len();
    let rtol = document.settings.relative_tolerance;
    // the rule of the residuals (`Case::rule`): of the record's bits or of another C library,
    // and of the error of the integration, measured against tighter tolerances at every point
    let case_rule = case.rule();
    let converged_document = case.converged_document();
    let converged = build(&converged_document, &case.models()).map_err(|e| e.message)?;
    let mut found = Vec::new();
    let mut of = "sensitivities";
    for (p, point) in case.problem()["points"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        if point["failed"].as_bool().unwrap() {
            continue;
        }
        let x: Vec<f64> = serde_json::from_value(point["x"].clone()).unwrap();
        let want: Vec<Vec<f64>> = serde_json::from_value(point["jacobian"].clone()).unwrap();
        let h = point["step"].as_f64().unwrap();
        let at = point_of(&document, &x);
        let point_rule = case_rule.with_error(
            &residuals(&built.cost, &at)?,
            &residuals(&converged.cost, &point_of(&converged_document, &x))?,
        );
        let dense = dense(&built.cost);
        if dense.is_some() {
            of = "sensitivities on a uniform grid";
        }
        let planned = dense.as_ref().unwrap_or(&built.cost);
        // the jacobian the fit computes on the steps of the integrator: the one of the engine,
        // or, for a problem which has none (an interpolation over another column), the
        // difference quotients of its optimizer, which the refusal of the others leaves
        let on_the_steps = match &dense {
            None => None,
            Some(_) => {
                let steps = problem(&built.cost, JacobianChoice::Auto)?;
                match steps.refused_jacobian() {
                    None => Some((
                        false,
                        problem(&built.cost, JacobianChoice::Sensitivities)?
                            .jacobian(&at)
                            .map_err(|e| e.to_string())?,
                    )),
                    Some(refusal) => {
                        let message = "an interpolation over another column than the time on \
                                       the steps of the integrator";
                        let sensitivities = problem(&built.cost, JacobianChoice::Sensitivities)
                            .err()
                            .unwrap_or_default();
                        let differences = steps
                            .jacobian(&at)
                            .err()
                            .map(|e| e.to_string())
                            .unwrap_or_default();
                        for refused in [refusal, &sensitivities, &differences] {
                            if !refused.contains(message) {
                                found.push(format!(
                                    "point {p}: the jacobian of the engine is not refused: \
                                     '{refused}'"
                                ));
                            }
                        }
                        Some((
                            true,
                            steps.optimizer_jacobian(&at).map_err(|e| e.to_string())?,
                        ))
                    }
                }
            }
        };
        let derives = planned
            .request
            .conditions
            .iter()
            .any(|condition| condition.derive.is_some());
        let jacobian = match problem(planned, JacobianChoice::Sensitivities)
            .and_then(|p| p.jacobian(&at).map_err(|e| e.to_string()))
        {
            Ok(j) => j,
            Err(_) => {
                of = "differences";
                problem(planned, JacobianChoice::DifferenceQuotient)?
                    .jacobian(&at)
                    .map_err(|e| e.to_string())?
            }
        };
        // the central difference of the engine of a column at a step, and the larger
        // magnitude of the two residuals of every row, which bounds its rounding
        let difference = |c: usize, d: f64| -> Result<(Vec<f64>, Vec<f64>), String> {
            let mut ahead = x.clone();
            let mut behind = x.clone();
            ahead[c] += d;
            behind[c] -= d;
            let a = residuals(&built.cost, &point_of(&document, &ahead))?;
            let b = residuals(&built.cost, &point_of(&document, &behind))?;
            let quotient = a.iter().zip(&b).map(|(a, b)| (a - b) / (2.0 * d)).collect();
            let largest = a
                .iter()
                .zip(&b)
                .map(|(a, b)| a.abs().max(b.abs()))
                .collect();
            Ok((quotient, largest))
        };
        let scale = want.iter().flatten().fold(0.0_f64, |m, v| m.max(v.abs()));
        for c in 0..k {
            let d = h * x[c].abs().max(1.0);
            let (full, largest) = difference(c, d)?;
            let (half, _) = difference(c, d / 2.0)?;
            // the noise of the steps of the integrator in a difference of the residuals: the
            // bias `b` of the residuals on the steps against the ones on the uniform grid at
            // both ends of the step, which the difference carries as `(b+ - b-) / (x+ - x-)`
            let bias = |moved: f64| -> Result<Vec<f64>, String> {
                let Some(dense) = &dense else {
                    return Ok(vec![0.0; built.cost.rows.len()]);
                };
                let mut on = x.clone();
                on[c] += moved;
                let on = point_of(&document, &on);
                let steps = residuals(&built.cost, &on)?;
                let grid = residuals(dense, &on)?;
                Ok(steps.iter().zip(&grid).map(|(s, g)| s - g).collect())
            };
            let (ahead, behind) = (bias(d)?, bias(-d)?);
            let noise: Vec<f64> = ahead
                .iter()
                .zip(&behind)
                .map(|(a, b)| (a - b).abs() / (2.0 * d))
                .collect();
            // the forward difference of an optimizer without a jacobian of the engine at its own
            // step: the noise of the steps in it and its truncation, from the same difference on
            // the grid against the jacobian there
            let forward: Option<(Vec<f64>, f64)> = match (&on_the_steps, &dense) {
                (Some((true, _)), Some(dense)) => {
                    let e = problem(&built.cost, JacobianChoice::Auto)?.step(c, &x);
                    let (base, moved) = (bias(0.0)?, bias(e)?);
                    let mut on = x.clone();
                    on[c] += e;
                    let a = residuals(dense, &point_of(&document, &on))?;
                    let b = residuals(dense, &at)?;
                    let own = (0..built.cost.rows.len())
                        .map(|r| {
                            let quotient = (a[r] - b[r]) / e;
                            (moved[r] - base[r]).abs() / e.abs()
                                + (quotient - jacobian[r * k + c]).abs()
                        })
                        .collect();
                    Some((own, e))
                }
                _ => None,
            };
            for (r, &row) in built.cost.rows.iter().enumerate() {
                if row >= want.len() {
                    continue;
                }
                let recorded = want[row][c];
                // the rule of the residuals at both ends of the step, over the step: the
                // rounding of the larger residual and the error of the integration of the point
                let rounding = match point_rule.rounding {
                    Rounding::Bits => 8.0 * f64::EPSILON * largest[r] / d,
                    Rounding::Relative(share) => 2.0 * share * largest[r] / d,
                } + 2.0 * point_rule.error / d;
                if (full[r] - recorded).abs() > rounding {
                    found.push(format!(
                        "point {p} row {row} column {c}: the difference {} of the engine and \
                         {recorded} of the record",
                        full[r]
                    ));
                }
                // the truncation, the noise of the steps of the engine's own differences, and
                // the error of the integrations of the record's at both ends of its step, whose
                // steps are no longer the engine's
                let truncation = 4.0 / 3.0 * (full[r] - half[r]).abs();
                let tolerance = 2.0 * truncation
                    + 10.0 * rtol / h * scale
                    + noise[r]
                    + 2.0 * point_rule.error / d;
                let got = jacobian[r * k + c] * columns[c];
                // a problem which derives values of the host has no sensitivities: its jacobian
                // is the forward difference of its optimizer at `DIFF_STEP`, whose truncation is
                // no truncation of the central differences of the record, and the jacobian of
                // its analyses is the central differences of the engine at the step of the
                // record, the difference above (`tests/derived.rs`)
                if !derives && ((got - recorded).is_nan() || (got - recorded).abs() > tolerance) {
                    found.push(format!(
                        "point {p} row {row} column {c}: the {of} {got} and the record \
                         {recorded}, beyond {tolerance}"
                    ));
                }
                // the jacobian the fit computes on the steps of the integrator against the
                // record: the one of the engine within the error of the record and 1e-3 of the
                // scale (its rows held), and the forward difference of an optimizer without a
                // jacobian of the engine within the error of the record and its own (the noise
                // of the steps over its step, its truncation and the integration over its step)
                if let Some((refused, steps)) = &on_the_steps {
                    let fit = steps[r * k + c] * columns[c];
                    let allowed = match &forward {
                        Some((own, e)) if *refused => {
                            tolerance + own[r] + 10.0 * rtol / e.abs() * scale
                        }
                        _ => tolerance + 1e-3 * scale,
                    };
                    println!(
                        "{name}: point {p} row {row}: the jacobian of the fit on the steps {fit}, \
                         the record {recorded}, within {allowed}"
                    );
                    if (fit - recorded).is_nan() || (fit - recorded).abs() > allowed {
                        found.push(format!(
                            "point {p} row {row} column {c}: the jacobian of the fit on the \
                             steps {fit} and the record {recorded}, beyond {allowed}"
                        ));
                    }
                }
            }
        }
    }
    if found.is_empty() {
        Ok(of.to_string())
    } else {
        found.truncate(8);
        Err(found.join("\n  "))
    }
}

/// The rows of the uniform grid of the jacobian of a request on the steps of the integrator.
const DENSE: u32 = 10_000;

/// The request with every condition on a uniform grid of [`DENSE`] rows, for a request with a
/// condition which outputs the steps of the integrator, see [`jacobian_of`]; `None` for every
/// other request.
fn dense(planned: &sbmlsim_fitproblem::Planned) -> Option<sbmlsim_fitproblem::Planned> {
    let steps = planned
        .request
        .conditions
        .iter()
        .any(|c| c.request.output == sbmlsim_abi::Output::IntegratorSteps);
    if !steps {
        return None;
    }
    let mut dense = planned.clone();
    for condition in &mut dense.request.conditions {
        condition.request.output = sbmlsim_abi::Output::Uniform { steps: DENSE };
    }
    Some(dense)
}

#[test]
fn the_jacobian_of_a_closed_gap_is_the_one_python_recorded() {
    let mut failed = Vec::new();
    for name in cases() {
        if fate(&name) != Fate::Closed {
            continue;
        }
        match jacobian_of(&name) {
            Ok(of) => println!("{name}: the jacobian of the {of}"),
            Err(err) => failed.push(format!("{name}: {err}")),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn a_parameter_of_another_target_in_two_simulations_is_refused() {
    // the engine sets one entity per parameter in every condition: a parameter which writes
    // another entity in a group, or another factor of it, is refused with the words of
    // sbmlsim, where its request would hold that group at the value of the start
    let case = Case::read("two_models");
    let models = case.models();
    let mut other = case.document();
    other.groups[1].targets[0].factor = 2.0;
    let err = build(&other, &models).unwrap_err();
    assert!(
        err.gaps
            .iter()
            .any(|g| g.code == "parameter" && g.message.contains("in another one")),
        "{:?}",
        err.gaps
    );
}

#[test]
fn a_parameter_of_a_part_of_the_data_is_a_version() {
    // a parameter which writes its target in the simulations of one group and in none of the
    // other one is a version (sbmlsim's `FitParameter.mappings`): the request holds its value
    // in a constant of the models of the fit, and the conditions of the group it writes set
    // the target to it as a derived value, the ones of the other group leave the target at
    // the value of their model
    let case = Case::read("two_models");
    let models = case.models();
    let mut version = case.document();
    version.groups[1].targets.clear();
    let built = build(&version, &models).unwrap();
    let request = &built.cost.request;
    let parameter = &version.parameters[0];
    let holder = sbmlsim_fitproblem::names::external_holder(&parameter.id);
    assert_eq!(request.parameters[0].id, holder);
    let derived_of = |c: &sbmlsim_fit::ConditionRequest| {
        c.derived
            .iter()
            .flatten()
            .filter(|d| d.target == parameter.target)
            .map(|d| (d.terms.len(), d.terms[0].parameter, d.terms[0].factor))
            .collect::<Vec<_>>()
    };
    let groups = &built.cost.groups;
    for (condition, group) in request.conditions.iter().zip(groups) {
        let want = if *group == 1 {
            vec![]
        } else {
            vec![(1, 0, 1.0)]
        };
        assert_eq!(
            derived_of(condition),
            want,
            "the condition {}",
            condition.id
        );
    }
}

#[test]
fn a_correlated_prior_of_a_unit_factor_is_refused() {
    // the block of the correlated priors carries the location and the scale of the value of
    // the parameter, where the engine holds its target: refused in the words of sbmlsim, which
    // the planner scales for an independent prior only
    let case = Case::read("posterior_correlated");
    let mut document = case.document();
    document.groups[0].targets[0].factor = 2.0;
    let err = build(&document, &case.models()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Gap);
    assert_eq!(err.gaps.len(), 1, "{:?}", err.gaps);
    assert_eq!(err.gaps[0].code, "objective");
    assert_eq!(
        err.gaps[0].message,
        "the prior of 'p1' is a distribution of the value of the parameter, and the factor 2.0 \
         of the unit of its target 'p1' carries that value into the model, where the engine \
         holds it"
    );
}

#[test]
fn a_loss_is_carried_by_the_request_and_applied_by_the_fit_of_the_engine() {
    use support::engine::{close, loaded, point_of, residuals};
    let case = Case::read("gap_loss_function");
    let document = case.document();
    let built = build(&document, &case.models()).unwrap();
    assert_eq!(built.cost.request.loss.as_deref(), Some("soft_l1"));
    // the residuals of the engine are the ones through the loss, sbmlsim's, and the loss of
    // the crate is the one of the engine
    let point = &case.problem()["points"][0];
    let x: Vec<f64> = serde_json::from_value(point["x"].clone()).unwrap();
    let want: Vec<f64> = serde_json::from_value(point["residuals"].clone()).unwrap();
    let got = residuals(&built.cost, &point_of(&document, &x)).unwrap();
    // within the rule of the residuals, the error of the integration measured against the
    // residuals at tighter tolerances (`Rule::with_error`)
    let converged_document = case.converged_document();
    let converged = build(&converged_document, &case.models()).unwrap();
    let rule = case.rule().with_error(
        &got,
        &residuals(&converged.cost, &point_of(&converged_document, &x)).unwrap(),
    );
    for (r, &row) in built.cost.rows.iter().enumerate() {
        assert!(
            close(got[r], want[row], rule),
            "row {r}: {} != {}",
            got[r],
            want[row]
        );
    }
    let mut linear = document.clone();
    linear.settings.loss_function = sbmlsim_fitproblem::document::Loss::Linear;
    let before = build(&linear, &case.models()).unwrap();
    let raw = residuals(&before.cost, &point_of(&linear, &x)).unwrap();
    for (through, raw) in got.iter().zip(&raw) {
        assert_eq!(*through, loss(document.settings.loss_function, *raw));
    }
    // and the fit of the engine runs such a request
    let mut request = built.cost.request.clone();
    request.optimizer.max_iterations = 2;
    let answer = sbmlsim_fit::fit_models(
        &request,
        loaded(&built.cost),
        Some(1),
        &sbmlsim_fit::Stop::new(),
    )
    .unwrap();
    let cost = 0.5 * answer.residuals.iter().map(|r| r * r).sum::<f64>();
    assert!(
        (answer.cost - cost).abs() <= 1e-12 * cost,
        "{} {cost}",
        answer.cost
    );
    // a bound which is not finite carries no loss
    let case = Case::read("gap_parameter_bounds");
    let built = build(&case.document(), &case.models()).unwrap();
    assert_eq!(built.cost.request.loss, None);
}

#[test]
fn an_infinite_bound_keeps_the_refusal_of_a_logarithmic_scale() {
    let case = Case::read("gap_parameter_bounds");
    let mut document = case.document();
    document.parameters[0].lower = f64::NEG_INFINITY;
    document.parameters[0].upper = 1.0;
    document.parameters[0].scale = sbmlsim_fit::Scale::Log10;
    let err = build(&document, &case.models()).unwrap_err();
    assert!(
        err.gaps
            .iter()
            .any(|g| g.code == "parameter" && g.message.contains("which is not positive")),
        "{:?}",
        err.gaps
    );
}

#[test]
fn a_value_per_simulation_of_a_column_at_a_row_is_refused() {
    // `max(Aurine) / ke` reads `ke` outside of a reduction, a column at a row, which no value
    // per simulation of a curve reads: refused at construction, not by the engine later
    let case = Case::read("gap_observable_two_reductions");
    let document = case.document_replaced("max(Aurine) - min(Aurine)", "max(Aurine) / ke");
    let err = build(&document, &case.models()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Gap);
    assert!(
        err.gaps.iter().any(|g| g.code == "observable"
            && g.message
                .contains("is a value per simulation and reads 'ke' outside")),
        "{:?}",
        err.gaps
    );
}

#[test]
fn a_fitted_dose_which_may_be_zero_is_refused() {
    // sbmlsim doses the positive values the plan sets, so a dose which the search may take to
    // zero would change the doses of the analysis: refused at construction, naming the bound
    let case = Case::read("gap_observable_fitted_dose");
    let mut document = case.document();
    document.parameters[0].lower = 0.0;
    let err = build(&document, &case.models()).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Gap);
    assert!(
        err.gaps.iter().any(|g| g.code == "observable"
            && g.message.contains(
                "is the parameter 'PODOSE' of the fit, whose lower bound 0.0 is not positive"
            )),
        "{:?}",
        err.gaps
    );
}

#[test]
fn a_fit_of_a_custom_observable_asks_its_host_in_a_round_of_its_own() {
    // the fit of a page, ask/tell: the host simulates the conditions and then answers the
    // observables of the host of those simulations in a round of its own, and the fit is the
    // one of the native problem whose function of the host answers them, to the bit
    use sbmlsim_fit::{Ask, Asking, JacobianChoice, Settings};
    use support::engine::{loaded, observe, problem};
    let case = Case::read("gap_observable_custom");
    let built = build(&case.document(), &case.models()).unwrap();
    let settings = Settings {
        max_iterations: 4,
        ..Settings::default()
    };
    let native = problem(&built.cost, JacobianChoice::Auto).unwrap();
    let start = native.start();
    let want = native.optimize_from(&settings, &start).unwrap();
    // the same request without a function of the host: a problem of the batch is refused at
    // construction, and the fit ask/tell asks the host in a round of its own
    let request = built.cost.request.clone();
    let models = loaded(&built.cost);
    let refused = sbmlsim_fit::problem_of_models(&request, models.clone(), Some(1))
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("`observe=`") && refused.contains("ask/tell"),
        "{refused}"
    );
    let ids: Vec<String> = models.iter().map(|(id, _)| id.clone()).collect();
    let opening =
        sbmlsim_fit::Opening::new(sbmlsim_fit::definition(&request).unwrap(), &ids).unwrap();
    let mut asking = Asking::open(opening, settings, Vec::new());
    let mut rounds = 0;
    let got = loop {
        match asking.ask().unwrap() {
            Ask::Simulate(simulations) => {
                let results = simulations
                    .iter()
                    .map(|simulation| {
                        models[simulation.model]
                            .1
                            .instantiate_native()
                            .unwrap()
                            .simulate(&simulation.request)
                    })
                    .collect();
                asking.tell(results).unwrap();
            }
            Ask::Observe(question) => {
                rounds += 1;
                assert_eq!(question.observables, ["peak"]);
                asking.tell_observed(observe(&question).unwrap()).unwrap();
            }
            Ask::Done(fit) => break fit,
            _ => unreachable!("an ask of a later release"),
        }
    };
    assert!(rounds > 0);
    assert_eq!(got.x, want.x);
    assert_eq!(got.cost.to_bits(), want.cost.to_bits());
    assert_eq!(got.residuals, want.residuals);
    // the sensitivities of a curve of the host are the host's, refused with the reason
    let err = problem(&built.cost, JacobianChoice::Sensitivities).unwrap_err();
    assert!(err.contains("whose derivative is the host's"), "{err}");
}

#[test]
fn a_function_of_the_host_which_fails_fails_its_curve() {
    // `peak_below_20_litre` fails for a volume above 20: the rows of its curve are the
    // residual of a failed evaluation, as the ones of a failed integration
    use sbmlsim_fit::{FAILED_RESIDUAL, JacobianChoice};
    let case = Case::read("gap_observable_custom");
    let mut document = case.document();
    document.parameters[0].upper = 30.0;
    let built = build(&document, &case.models()).unwrap();
    let problem = support::engine::problem(&built.cost, JacobianChoice::Auto).unwrap();
    assert_eq!(problem.residuals(&[25.0]).unwrap(), [FAILED_RESIDUAL]);
    assert_ne!(problem.residuals(&[15.0]).unwrap(), [FAILED_RESIDUAL]);
}

#[test]
fn an_engine_fit_of_a_custom_observable_takes_its_host_or_is_refused() {
    // the fit of the contract `fit/1` of the engine: with a function of the host it fits, and
    // without one it is refused before a start runs, naming `observe=` and the fit ask/tell
    use std::sync::Arc;
    use support::engine::{loaded, observe};
    let case = Case::read("gap_observable_custom");
    let built = build(&case.document(), &case.models()).unwrap();
    let mut request = built.cost.request.clone();
    request.optimizer.max_iterations = 3;
    let stop = sbmlsim_fit::Stop::new();
    let err = sbmlsim_fit::fit_models(&request, loaded(&built.cost), Some(1), &stop)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("`observe=`") && err.contains("ask/tell"),
        "{err}"
    );
    let answer = sbmlsim_fit::fit_reporting_models_observed(
        &request,
        loaded(&built.cost),
        Some(1),
        &stop,
        None,
        Some(Arc::new(observe)),
    )
    .unwrap();
    assert!(answer.cost.is_finite(), "{}", answer.cost);
}

#[test]
fn an_interpolation_outside_of_its_column_fails_its_curve() {
    // `interp1d` of sbmlsim raises outside of the values of the column, which fails the
    // evaluation: the curve of the engine is a failed one, no `NaN` of the cost. An
    // elimination of `ke = 0.01` reaches no 99 mg of `Aelim` in 48 h.
    use sbmlsim_fit::{FAILED_RESIDUAL, JacobianChoice};
    let case = Case::read("gap_observable_x");
    let built = build(&case.document(), &case.models()).unwrap();
    let problem = support::engine::problem(&built.cost, JacobianChoice::Auto).unwrap();
    let inside = problem.residuals(&[0.2]).unwrap();
    assert!(
        inside
            .iter()
            .all(|r| r.is_finite() && *r != FAILED_RESIDUAL)
    );
    let outside = problem.residuals(&[0.01]).unwrap();
    assert!(outside.iter().all(|r| *r == FAILED_RESIDUAL), "{outside:?}");
}

#[test]
fn a_generation_of_an_evolution_asks_its_host_once() {
    // a generation of a differential evolution is one batch: the host simulates every member
    // of it and answers the observables of the host of all of them in one round, and the fit
    // is the one of the native problem whose function of the host answers them, to the bit
    use sbmlsim_fit::{Algorithm, Ask, Asking, Evolution, JacobianChoice, Settings};
    use support::engine::{loaded, observe, problem};
    let case = Case::read("gap_observable_custom");
    let built = build(&case.document(), &case.models()).unwrap();
    let members = 6;
    let settings = Settings {
        algorithm: Algorithm::DifferentialEvolution(Evolution {
            seed: 3,
            population: Some(members),
            polish: false,
            ..Evolution::default()
        }),
        max_iterations: 3,
        ..Settings::default()
    };
    let native = problem(&built.cost, JacobianChoice::Auto).unwrap();
    let want = native.optimize(&settings).unwrap();
    let request = built.cost.request.clone();
    let models = loaded(&built.cost);
    let ids: Vec<String> = models.iter().map(|(id, _)| id.clone()).collect();
    let opening =
        sbmlsim_fit::Opening::new(sbmlsim_fit::definition(&request).unwrap(), &ids).unwrap();
    let conditions = opening.simulations().len();
    let mut asking = Asking::open(opening, settings, Vec::new());
    let mut questions = Vec::new();
    let got = loop {
        match asking.ask().unwrap() {
            Ask::Simulate(simulations) => {
                let results = simulations
                    .iter()
                    .map(|simulation| {
                        models[simulation.model]
                            .1
                            .instantiate_native()
                            .unwrap()
                            .simulate(&simulation.request)
                    })
                    .collect();
                asking.tell(results).unwrap();
            }
            Ask::Observe(question) => {
                questions.push(question.points.len());
                asking.tell_observed(observe(&question).unwrap()).unwrap();
            }
            Ask::Done(fit) => break fit,
            _ => unreachable!("an ask of a later release"),
        }
    };
    // the population and every one of its three generations, a round of the host each, and
    // the residuals of the best member
    assert_eq!(questions.len(), 5, "{questions:?}");
    assert!(
        questions[..4]
            .iter()
            .all(|&points| points <= members * conditions && points > conditions),
        "{questions:?}"
    );
    assert_eq!(got.x, want.x);
    assert_eq!(got.cost.to_bits(), want.cost.to_bits());
    assert_eq!(got.residuals, want.residuals);
}

#[test]
fn a_differential_evolution_of_an_infinite_bound_is_refused_when_it_is_built() {
    // the population of an evolution is drawn in the box of the bounds: the fit of such a
    // document is refused by the planner, naming the parameter, and a request of it by the fit
    // of the engine before a run starts
    use sbmlsim_fitproblem::{FitAlgorithm, FitOptions, Options, Sampling, build_with};
    use support::engine::loaded;
    let case = Case::read("gap_parameter_bounds");
    let options = FitOptions {
        algorithm: FitAlgorithm::DifferentialEvolution,
        size: 1,
        seed: 1,
        sampling: Sampling::LoguniformLhs,
        min_bound: sbmlsim_fitproblem::MIN_BOUND,
        max_seconds: None,
        arguments: serde_json::Map::new(),
        indices: None,
    };
    let err = build_with(
        &case.document(),
        &case.models(),
        &Options {
            fit: Some(options),
            ..Options::default()
        },
    )
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Unsupported);
    assert!(
        err.message.contains("differential evolution")
            && err
                .message
                .contains("The parameter 'ke' has the bounds [0.01, inf]"),
        "{}",
        err.message
    );
    let built = build(&case.document(), &case.models()).unwrap();
    let mut request = built.cost.request.clone();
    request.optimizer.algorithm =
        sbmlsim_fit::Algorithm::DifferentialEvolution(sbmlsim_fit::Evolution::default());
    let reported = std::sync::atomic::AtomicUsize::new(0);
    let on_run = |_: usize, _: &sbmlsim_fit::RunAnswer| {
        reported.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    };
    let err = sbmlsim_fit::fit_reporting_models(
        &request,
        loaded(&built.cost),
        Some(1),
        &sbmlsim_fit::Stop::new(),
        Some(&on_run),
    )
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("differential evolution") && err.contains("'ke'"),
        "{err}"
    );
    assert_eq!(reported.load(std::sync::atomic::Ordering::Relaxed), 0);
}

#[test]
fn a_fisher_information_of_a_problem_without_a_jacobian_of_the_engine_is_refused_before_a_start() {
    // an interpolation over another column on the steps of the integrator has no jacobian of the
    // engine: a fit which asks for the Fisher information of its optimum is refused before a
    // start runs, and not after every start ran
    use std::sync::atomic::{AtomicUsize, Ordering};
    use support::engine::{loaded, observe};
    let case = Case::read("gap_observable_x");
    let built = build(&case.document(), &case.models()).unwrap();
    let mut request = built.cost.request.clone();
    request.optimizer.max_iterations = 3;
    request.identifiability = Some(sbmlsim_fit::Identifiability {
        profiles: false,
        ..sbmlsim_fit::Identifiability::default()
    });
    let runs = AtomicUsize::new(0);
    let counted = |_: usize, _: &sbmlsim_fit::RunAnswer| {
        runs.fetch_add(1, Ordering::Relaxed);
    };
    let err = sbmlsim_fit::fit_reporting_models_observed(
        &request,
        loaded(&built.cost),
        Some(1),
        &sbmlsim_fit::Stop::new(),
        Some(&counted),
        Some(std::sync::Arc::new(observe)),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("no jacobian of the engine"), "{err}");
    assert_eq!(runs.load(Ordering::Relaxed), 0);
}

#[test]
fn a_run_whose_host_fails_fails_alone_ask_tell_and_on_the_batch_alike() {
    // a function of the host which fails at the first question of the first run fails that run
    // alone, on the batch (one thread, the runs in their order) and in the fit of a page
    // (`Asking::fail`): the same failed run with the same message and its start as given (a
    // start of a logarithmic scale, 3.2, does not come back from its logarithm), the other runs
    // the same to the bit; a fit whose every run fails answers with its first run in both
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use sbmlsim_abi::{HostObservables, HostObserved};
    use sbmlsim_fit::{Ask, Asking, FAILED_RUN, Fit, FitAnswer, Scale, Settings, Stop};
    use support::engine::{loaded, observe};
    for scale in [Scale::Lin, Scale::Log10] {
        let case = Case::read("gap_observable_custom");
        let mut document = case.document();
        document.parameters[0].scale = scale;
        let built = build(&document, &case.models()).unwrap();
        let mut request = built.cost.request.clone();
        request.starts = vec![vec![3.2], vec![10.0], vec![15.0]];
        request.optimizer = Settings {
            max_iterations: 3,
            ..Settings::default()
        };
        let models = loaded(&built.cost);
        let failing = |always: bool| {
            let armed = Arc::new(AtomicBool::new(true));
            move |question: &HostObservables| -> Result<HostObserved, String> {
                if always || armed.swap(false, Ordering::SeqCst) {
                    return Err("the function of the test raised".to_string());
                }
                observe(question)
            }
        };
        let native = |always: bool| -> FitAnswer {
            let problem = sbmlsim_fit::problem_of_models_hosted(
                &request,
                models.clone(),
                Some(1),
                Some(Arc::new(failing(always))),
                None,
            )
            .unwrap();
            sbmlsim_fit::fit_reporting_problem(&problem, &request, &Stop::new(), None).unwrap()
        };
        // the fit, its runs, their messages and their starts
        type Page = (Fit, Vec<Fit>, Vec<Option<String>>, Vec<Vec<f64>>);
        let page = |always: bool| -> Page {
            let host = failing(always);
            let ids: Vec<String> = models.iter().map(|(id, _)| id.clone()).collect();
            let opening =
                sbmlsim_fit::Opening::new(sbmlsim_fit::definition(&request).unwrap(), &ids)
                    .unwrap();
            let mut asking =
                Asking::open(opening, request.optimizer.clone(), request.starts.clone());
            let fit = loop {
                match asking.ask().unwrap() {
                    Ask::Simulate(simulations) => {
                        let results = simulations
                            .iter()
                            .map(|simulation| {
                                models[simulation.model]
                                    .1
                                    .instantiate_native()
                                    .unwrap()
                                    .simulate(&simulation.request)
                            })
                            .collect();
                        asking.tell(results).unwrap();
                    }
                    Ask::Observe(question) => match host(&question) {
                        Ok(answer) => asking.tell_observed(answer).unwrap(),
                        Err(message) => asking.fail(&message),
                    },
                    Ask::Done(fit) => break fit,
                    _ => unreachable!("an ask of a later release"),
                }
            };
            (
                fit,
                asking.runs().to_vec(),
                asking.messages().to_vec(),
                asking.starts(),
            )
        };
        let want = native(false);
        let (fit, runs, messages, starts) = page(false);
        assert_eq!(want.runs.len(), 3);
        assert_eq!(want.runs[0].status, FAILED_RUN);
        let message = want.runs[0].message.clone().unwrap();
        assert!(
            message.contains("the function of the test raised"),
            "{message}"
        );
        assert_eq!(messages[0].as_deref(), Some(message.as_str()));
        assert!(messages[1..].iter().all(Option::is_none));
        // a failed run stays at its start as given, bit for bit
        assert_eq!(want.runs[0].values, vec![3.2]);
        assert_eq!(runs[0].values, vec![3.2]);
        for ((native, page), start) in want.runs.iter().zip(&runs).zip(&starts) {
            assert_eq!(&native.start, start);
            assert_eq!(native.status, page.status);
            assert_eq!(native.values, page.values);
            assert_eq!(native.cost.to_bits(), page.cost.to_bits());
            assert_eq!(native.iterations, page.iterations);
            assert_eq!(native.evaluations, page.evaluations);
        }
        assert!(want.cost.is_finite());
        assert_eq!(want.cost.to_bits(), fit.cost.to_bits());
        assert_eq!(want.residuals, fit.residuals);
        // every run fails: the first run as given, in both
        let want = native(true);
        let (fit, runs, messages, _) = page(true);
        assert_eq!(want.status, FAILED_RUN);
        assert_eq!(fit.status, FAILED_RUN);
        assert!(fit.cost.is_infinite() && want.cost.is_infinite());
        let values: Vec<f64> = want.parameters.iter().map(|p| p.value).collect();
        assert_eq!(values, vec![3.2]);
        assert_eq!(values, fit.values);
        let xs: Vec<f64> = want.parameters.iter().map(|p| p.x).collect();
        assert_eq!(xs, fit.x);
        assert!(runs.iter().all(|run| run.status == FAILED_RUN));
        assert!(messages.iter().all(Option::is_some));
    }
}

#[test]
fn a_host_which_fails_while_the_fit_of_a_page_opens_is_an_error_of_the_fit() {
    // before any run started the fit has no run to fail: the next ask answers with the error of
    // the host, and every ask after it
    use sbmlsim_fit::{Ask, Asking};
    use support::engine::loaded;
    let case = Case::read("gap_observable_custom");
    let built = build(&case.document(), &case.models()).unwrap();
    let request = built.cost.request.clone();
    let models = loaded(&built.cost);
    let ids: Vec<String> = models.iter().map(|(id, _)| id.clone()).collect();
    let opening =
        sbmlsim_fit::Opening::new(sbmlsim_fit::definition(&request).unwrap(), &ids).unwrap();
    let mut asking = Asking::open(opening, request.optimizer.clone(), request.starts.clone());
    let Ask::Simulate(_) = asking.ask().unwrap() else {
        panic!("the fit opens with the simulations at its start");
    };
    asking.fail("Error: the simulation of the page threw");
    for _ in 0..2 {
        let error = asking.ask().unwrap_err().to_string();
        assert!(
            error.contains("the host failed: Error: the simulation of the page threw"),
            "{error}"
        );
    }
}
