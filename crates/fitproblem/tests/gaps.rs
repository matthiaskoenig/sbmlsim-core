//! The gaps of sbmlsim 0.57: every case of the record which sbmlsim fitted in python is closed
//! (the planner builds its request, whose residuals are python's, `residuals.rs`, and whose
//! jacobian agrees with the central differences python recorded within their error), refused
//! with an error which names the feature (a problem whose residuals in sbmlsim are degenerate
//! or an error), or refused as a matter of the optimizer (the loss function, a bound which is
//! not finite), whose residuals the planner builds when the refusal is lifted.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::{ErrorKind, Options, build, build_with, loss};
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
        Fate::Refused(codes) | Fate::Optimizer(codes) => codes,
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
/// A curve which interpolates over another column than the time reads the steps of the
/// integrator, whose rows move with the parameters: its residual is the interpolation of those
/// steps, whose error jumps where the integrator takes another step, and the recorded central
/// difference is a secant over such jumps (`gap_observable_x`, the second measurement: the
/// central differences of the engine are `-1.807` at the step of the record and its half,
/// `-1.70` below `1e-4`, where no step moves, and the derivative of the solution `-1.800`). Its
/// jacobian is compared on a uniform grid of [`DENSE`] rows of the same conditions, where the
/// interpolation of the rows is the solution within the tolerances and the sensitivities are
/// its derivative; on the steps of the integrator they are the derivative of the interpolation
/// with the rows held (`-1.740`).
fn jacobian_of(name: &str) -> Result<String, String> {
    use sbmlsim_fit::JacobianChoice;
    use support::engine::{column_factors, point_of, problem, residuals};
    let case = Case::read(name);
    let document = case.document();
    let built = build(&document, &case.models()).map_err(|e| e.message)?;
    let columns = column_factors(&document);
    let k = document.parameters.len();
    let rtol = document.settings.relative_tolerance;
    let glibc = cfg!(all(target_os = "linux", target_env = "gnu"));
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
        let dense = dense(&built.cost);
        if dense.is_some() {
            of = "sensitivities on a uniform grid";
        }
        let planned = dense.as_ref().unwrap_or(&built.cost);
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
            for (r, &row) in built.cost.rows.iter().enumerate() {
                if row >= want.len() {
                    continue;
                }
                let recorded = want[row][c];
                // the rule of the residuals at both ends of the step, over the step
                let rule = if glibc { 8.0 * f64::EPSILON } else { 2e-7 };
                let rounding = rule * largest[r] / d;
                if (full[r] - recorded).abs() > rounding {
                    found.push(format!(
                        "point {p} row {row} column {c}: the difference {} of the engine and \
                         {recorded} of the record",
                        full[r]
                    ));
                }
                let truncation = 4.0 / 3.0 * (full[r] - half[r]).abs();
                let tolerance = 2.0 * truncation + 10.0 * rtol / h * scale;
                let got = jacobian[r * k + c] * columns[c];
                if (got - recorded).is_nan() || (got - recorded).abs() > tolerance {
                    found.push(format!(
                        "point {p} row {row} column {c}: the {of} {got} and the record \
                         {recorded}, beyond {tolerance}"
                    ));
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

/// The rows of the uniform grid of the jacobian of a curve over another column.
const DENSE: u32 = 20_000;

/// The request with every condition on a uniform grid of [`DENSE`] rows, for a request with a
/// curve which interpolates over another column than the time, see [`jacobian_of`]; `None` for
/// every other request.
fn dense(planned: &sbmlsim_fitproblem::Planned) -> Option<sbmlsim_fitproblem::Planned> {
    let over = planned.request.curves.iter().any(|curve| {
        matches!(&curve.reduction, Some(sbmlsim_fit::Reduction::Formula(formula))
            if formula.at.as_ref().is_some_and(|at| at.over.is_some()))
    });
    if !over {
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

/// The residuals of a case of the optimizer with its refusal lifted, through the loss of its
/// settings, against the ones python computed at both points.
fn lifted(name: &str) -> Result<usize, String> {
    use support::engine::{close, point_of, residuals};
    let case = Case::read(name);
    let document = case.document();
    let built = build_with(&document, &case.models(), &Options { optimizer: true })
        .map_err(|e| e.message)?;
    let mut found = Vec::new();
    let mut compared = 0;
    for (p, point) in case.problem()["points"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let x: Vec<f64> = serde_json::from_value(point["x"].clone()).unwrap();
        let want: Vec<f64> = serde_json::from_value(point["residuals"].clone()).unwrap();
        let got = residuals(&built.cost, &point_of(&document, &x))?;
        for (r, &row) in built.cost.rows.iter().enumerate() {
            let got = loss(document.settings.loss_function, got[r]);
            compared += 1;
            if !close(got, want[row]) {
                found.push(format!("point {p} row {r}: {got} != {}", want[row]));
            }
        }
    }
    if found.is_empty() {
        Ok(compared)
    } else {
        found.truncate(8);
        Err(found.join("\n  "))
    }
}

#[test]
fn the_residuals_of_a_refusal_of_the_optimizer_lifted_are_the_ones_of_sbmlsim() {
    let mut failed = Vec::new();
    for name in cases() {
        if !matches!(fate(&name), Fate::Optimizer(_)) {
            continue;
        }
        match lifted(&name) {
            Ok(0) => failed.push(format!("{name}: no residual compared")),
            Ok(_) => {}
            Err(err) => failed.push(format!("{name}: {err}")),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn a_parameter_of_other_targets_in_two_simulations_is_refused() {
    // the engine sets one entity per parameter in every condition: a parameter which writes
    // none in a group (one of a part of the data), or another entity there, is refused with
    // the words of sbmlsim, where its request would hold that group at the value of the start
    let case = Case::read("two_models");
    let models = case.models();
    let mut none = case.document();
    none.groups[1].targets.clear();
    let err = build(&none, &models).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Gap);
    assert!(
        err.gaps
            .iter()
            .any(|g| g.code == "parameter" && g.message.contains("and none in another one")),
        "{:?}",
        err.gaps
    );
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
fn a_lifted_loss_is_carried_by_the_request_and_refused_by_the_fit_of_the_engine() {
    use support::engine::loaded;
    let case = Case::read("gap_loss_function");
    let lifted = Options { optimizer: true };
    let built = build_with(&case.document(), &case.models(), &lifted).unwrap();
    assert_eq!(built.cost.request.loss.as_deref(), Some("soft_l1"));
    let err = sbmlsim_fit::fit_models(
        &built.cost.request,
        loaded(&built.cost),
        Some(1),
        &sbmlsim_fit::Stop::new(),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("the loss function 'soft_l1'"), "{err}");
    // a bound which is not finite carries no loss
    let case = Case::read("gap_parameter_bounds");
    let built = build_with(&case.document(), &case.models(), &lifted).unwrap();
    assert_eq!(built.cost.request.loss, None);
}

#[test]
fn a_lifted_bound_keeps_the_refusal_of_a_logarithmic_scale() {
    let case = Case::read("gap_parameter_bounds");
    let mut document = case.document();
    document.parameters[0].lower = f64::NEG_INFINITY;
    document.parameters[0].upper = 1.0;
    document.parameters[0].scale = sbmlsim_fit::Scale::Log10;
    let err = build_with(&document, &case.models(), &Options { optimizer: true }).unwrap_err();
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
