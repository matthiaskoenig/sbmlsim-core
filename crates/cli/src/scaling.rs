//! How a simulation scales with the output and with the columns it writes.
//!
//! The benchmark of `bench` measures one output grid per model and says what a simulation costs;
//! it says nothing about how that cost grows. This one measures the two things a caller changes
//! without changing the problem: the **number of output times** of a simulation and the **number
//! of selections** it writes. Both should cost linearly - a result of twice the rows or twice the
//! columns is twice the values to compute and to store, and nothing else - and a slope above one
//! is work which grows with the size of the answer rather than with the answer itself.
//!
//! Each sweep doubles its axis, which puts the measurements on a logarithmic grid.
//!
//! **The report is the straight line `time = constant + per_value * values`, not a slope on a
//! log-log plot.** A simulation costs its integration whatever the output is, and that constant
//! is most of the measurement until the output is large: a log-log slope over such a sweep reads
//! the constant as sublinear growth and says "the cost does not depend on the output" about an
//! engine which is perfectly linear in it. chen is the example: 1240 ms of integration against
//! 26 ms of output over its whole range of columns, a log-log slope of 0.00 and a marginal cost
//! of 1.3 ns a value. Published benchmarks have drawn flat curves this way.
//!
//! So a sweep reports the `constant` (what does not grow), `per_value` (the slope of the fit,
//! the cost of one more value), `tail_per_value` (the same from the two largest measurements
//! alone, which catches a curve that bends up only at the end), `bend` (the tail over the fit:
//! 1 is a straight line, above 1 grows faster than linearly) and `r2` (how well a straight line
//! describes the sweep at all).
//!
//! ```text
//! sbmlsim-core scaling bench/models.toml --only hctz --json target/scaling.json
//! ```
//!
//! The integration is held fixed across a sweep: the same model, the same start and end, the same
//! tolerances and the same solver, so a difference between two points of a sweep is the output
//! alone. A measurement whose integration differs (a different number of internal steps) is
//! reported with its steps, so a reader sees it.

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::Context;
use clap::Args;
use sbmlsim_abi::{
    IntegratorSettings, JacobianChoice, LinearSolver, ModelDescription, Output,
    SIMULATION_CONTRACT, SimulationRequest, Tolerance,
};
use sbmlsim_engine::Engine;
use serde::Serialize;

use crate::bench::{BenchModel, absolute_tolerance, checked_list, median, read_models};

/// The arguments of `scaling`.
#[derive(Args)]
pub struct ScalingArgs {
    /// The benchmark file (`bench/models.toml`).
    pub models: PathBuf,
    /// Only these models (comma separated names).
    #[arg(long)]
    pub only: Option<String>,
    /// Write the results as JSON.
    #[arg(long)]
    pub json: Option<PathBuf>,
    /// The smallest number of output times of the sweep over the output.
    #[arg(long, default_value_t = 8)]
    pub min_points: usize,
    /// The largest number of output times of the sweep over the output.
    #[arg(long, default_value_t = 131072)]
    pub max_points: usize,
    /// The output times of the sweep over the selections.
    #[arg(long, default_value_t = 8192)]
    pub selection_points: usize,
    /// The timed simulations of a round, the median of which is a round.
    #[arg(long, default_value_t = 5)]
    pub reps: usize,
    /// The rounds, the median of which is a measurement.
    #[arg(long, default_value_t = 5)]
    pub rounds: usize,
    /// The simulations before the timed ones of a round.
    #[arg(long, default_value_t = 2)]
    pub warmups: usize,
    /// The bend (the marginal cost at the end over the one of the fit) above which a sweep is
    /// reported as worse than linear.
    #[arg(long, default_value_t = 1.15)]
    pub slope_limit: f64,
    /// The values a result may hold, the limit of the engine: a sweep stops before the first
    /// measurement whose rows times columns would exceed it, so a model of many selections is
    /// measured as far as it fits instead of failing the benchmark.
    #[arg(long, default_value_t = 134_217_728)]
    pub max_values: usize,
}

/// One measurement of a sweep.
#[derive(Debug, Clone, Serialize)]
pub struct Point {
    /// The number of output times of the simulation.
    pub points: usize,
    /// The number of columns it writes, the time among them.
    pub columns: usize,
    /// The median of the rounds, seconds.
    pub median_s: f64,
    /// The median of every round, seconds.
    pub round_medians_s: Vec<f64>,
    /// The rows of the result.
    pub n_rows: usize,
    /// The internal steps of the integrator, which a sweep over the output holds fixed.
    pub steps: u64,
}

/// A sweep over one axis.
#[derive(Debug, Clone, Serialize)]
pub struct Sweep {
    /// `points` or `selections`.
    pub axis: &'static str,
    /// The measurements, ascending by the axis.
    pub points: Vec<Point>,
    /// The intercept of the least squares line: the cost which does not grow with the output,
    /// the integration of the model, seconds.
    pub constant_s: f64,
    /// The slope of that line: the cost of one more value of the result, seconds.
    pub per_value_s: f64,
    /// The cost of one more value between the two largest measurements alone, seconds, `None`
    /// without two of them: a sweep which bends up only at its end shows it here first.
    pub tail_per_value_s: Option<f64>,
    /// `tail_per_value_s / per_value_s`: 1 is a straight line, above 1 grows faster than
    /// linearly, `None` without a tail or a positive slope.
    pub bend: Option<f64>,
    /// How well a straight line describes the sweep, 1 is exact.
    pub r2: f64,
    /// Whether the integration was the same at every measurement of the sweep, so the difference
    /// between two of its points is the output alone.
    pub same_integration: bool,
}

/// The least squares line `y = constant + slope * x` and how well it describes the points.
///
/// Returns the constant, the slope and `r2`; a sweep of fewer than two measurements or of one
/// value of `x` has no line (`NaN`).
pub fn line(x: &[f64], y: &[f64]) -> (f64, f64, f64) {
    let n = x.len().min(y.len());
    if n < 2 {
        return (f64::NAN, f64::NAN, f64::NAN);
    }
    let k = n as f64;
    let (mx, my) = (
        x[..n].iter().sum::<f64>() / k,
        y[..n].iter().sum::<f64>() / k,
    );
    let sxy: f64 = x[..n]
        .iter()
        .zip(&y[..n])
        .map(|(a, b)| (a - mx) * (b - my))
        .sum();
    let sxx: f64 = x[..n].iter().map(|a| (a - mx) * (a - mx)).sum();
    if sxx == 0.0 {
        return (f64::NAN, f64::NAN, f64::NAN);
    }
    let slope = sxy / sxx;
    let constant = my - slope * mx;
    let syy: f64 = y[..n].iter().map(|b| (b - my) * (b - my)).sum();
    let r2 = if syy == 0.0 {
        1.0
    } else {
        sxy * sxy / (sxx * syy)
    };
    (constant, slope, r2)
}

/// The sweeps of one model.
#[derive(Debug, Clone, Serialize)]
pub struct ModelScaling {
    pub name: String,
    pub states: usize,
    pub selections: usize,
    pub sweeps: Vec<Sweep>,
}

/// The result of the benchmark.
#[derive(Debug, Clone, Serialize)]
pub struct ScalingResult {
    pub rounds: usize,
    pub reps: usize,
    pub warmups: usize,
    pub models: Vec<ModelScaling>,
}

/// The slope of a least squares line through the logarithms of the larger half of a sweep.
///
/// The larger half is where the cost of the output dominates the constant cost of the
/// integration; a slope over the whole sweep would read the constant as sublinear growth. A
/// sweep of fewer than four measurements takes all of them, and one of fewer than two has no
/// slope (`NaN`).
pub fn slope(x: &[f64], y: &[f64]) -> f64 {
    let n = x.len().min(y.len());
    if n < 2 {
        return f64::NAN;
    }
    let from = if n >= 4 { n / 2 } else { 0 };
    let (xs, ys) = (&x[from..n], &y[from..n]);
    let k = xs.len() as f64;
    let (lx, ly): (Vec<f64>, Vec<f64>) = (
        xs.iter().map(|v| v.ln()).collect(),
        ys.iter().map(|v| v.ln()).collect(),
    );
    let (mx, my) = (lx.iter().sum::<f64>() / k, ly.iter().sum::<f64>() / k);
    let num: f64 = lx.iter().zip(&ly).map(|(a, b)| (a - mx) * (b - my)).sum();
    let den: f64 = lx.iter().map(|a| (a - mx) * (a - mx)).sum();
    if den == 0.0 { f64::NAN } else { num / den }
}

/// The cost of one more value at the large end of a sweep: the difference of the two largest
/// measurements over the difference of the values they write.
fn per_value(points: &[Point]) -> Option<f64> {
    let [.., a, b] = points else { return None };
    let values = |p: &Point| (p.n_rows * p.columns) as f64;
    let (dv, dt) = (values(b) - values(a), b.median_s - a.median_s);
    (dv > 0.0).then_some(dt / dv)
}

/// The counts of a sweep: `min`, doubled, up to and including `max`.
fn doubling(min: usize, max: usize) -> Vec<usize> {
    let mut counts = Vec::new();
    let mut n = min.max(1);
    while n <= max {
        counts.push(n);
        n *= 2;
    }
    if counts.last() != Some(&max) && max >= min {
        counts.push(max);
    }
    counts
}

/// The request of one measurement: the model with `points` output times and `columns` selections.
fn request(
    model: &BenchModel,
    desc: &ModelDescription,
    atol: &Tolerance,
    points: usize,
    columns: usize,
) -> SimulationRequest {
    let selections = std::iter::once("time".to_string())
        .chain(
            desc.selections
                .iter()
                .map(|s| s.id.clone())
                .take(columns.saturating_sub(1)),
        )
        .collect();
    SimulationRequest {
        sensitivities: vec![],
        linear_sensitivities: Vec::new(),
        local_errors: false,
        root_guard: None,
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: model.end,
        output: Output::Uniform {
            steps: points.saturating_sub(1).max(1) as u32,
        },
        preinit: model.preinit.clone(),
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        selections,
        settings: IntegratorSettings {
            relative_tolerance: model.relative_tolerance,
            absolute_tolerance: atol.clone(),
            maximum_num_steps: 20_000_000,
            stiff: true,
            linear_solver: LinearSolver::Dense,
            jacobian: JacobianChoice::Analytic,
            ..IntegratorSettings::default()
        },
        seed: None,
    }
}

/// One measurement: the median of the rounds, each the median of its timed simulations.
fn measure(
    engine: &mut Engine,
    req: &SimulationRequest,
    args: &ScalingArgs,
) -> anyhow::Result<(f64, Vec<f64>, usize, u64)> {
    for _ in 0..args.warmups {
        engine.simulate(req)?;
    }
    let mut rounds = Vec::with_capacity(args.rounds);
    let (mut n_rows, mut steps) = (0, 0);
    for _ in 0..args.rounds.max(1) {
        let mut times = Vec::with_capacity(args.reps);
        for _ in 0..args.reps.max(1) {
            let start = Instant::now();
            let result = engine.simulate(req)?;
            times.push(start.elapsed().as_secs_f64());
            n_rows = result.n_rows;
        }
        steps = engine.stats().steps;
        rounds.push(median(&times));
    }
    Ok((median(&rounds), rounds, n_rows, steps))
}

/// Runs the benchmark.
pub fn run(args: &ScalingArgs) -> anyhow::Result<bool> {
    let models = read_models(&args.models)?;
    let names: Vec<&str> = models.iter().map(|(n, _)| n.as_str()).collect();
    let only = args
        .only
        .as_deref()
        .map(|o| checked_list("--only", o, &names))
        .transpose()?;
    let mut result = ScalingResult {
        rounds: args.rounds,
        reps: args.reps,
        warmups: args.warmups,
        models: Vec::new(),
    };
    for (name, model) in &models {
        if only.as_ref().is_some_and(|o| !o.contains(name)) {
            continue;
        }
        let sbml = fs::read_to_string(&model.sbml).with_context(|| {
            format!(
                "cannot read {} (prepare it: uv run scripts/prepare_model.py --bench {})",
                model.sbml.display(),
                args.models.display()
            )
        })?;
        let source = sbmlsim_c::generate(&sbml)?;
        let tmp = tempfile::tempdir()?;
        let mut opts = sbmlsim_c::BuildOptions::from_env()?;
        opts.cache_dir = tmp.path().to_owned();
        let library = sbmlsim_c::Library::build_with(&source.code, &opts)?;
        let desc = source.description;
        let native = sbmlsim_c::CModel::new(library, &desc)?;
        let mut engine = Engine::new(Box::new(native), desc.clone())?;
        let (atol, _per_state) = absolute_tolerance(model, &desc)?;
        let all = desc.selections.len() + 1;

        let mut sweeps = Vec::new();
        for (axis, counts) in [
            ("points", doubling(args.min_points, args.max_points)),
            ("selections", doubling(2, all)),
        ] {
            let mut points = Vec::new();
            for count in counts {
                let (p, columns) = match axis {
                    "points" => (count, all),
                    _ => (args.selection_points, count),
                };
                // the engine refuses a result past its limit of values; a sweep stops there
                // rather than failing, so a model of many selections is measured as far as the
                // memory of a result reaches
                if p.saturating_mul(columns) > args.max_values {
                    break;
                }
                let req = request(model, &desc, &atol, p, columns);
                let (median_s, round_medians_s, n_rows, steps) =
                    measure(&mut engine, &req, args)
                        .with_context(|| format!("{name}: {p} output times, {columns} columns"))?;
                points.push(Point {
                    points: p,
                    columns,
                    median_s,
                    round_medians_s,
                    n_rows,
                    steps,
                });
            }
            let x: Vec<f64> = points
                .iter()
                .map(|p| (p.n_rows * p.columns) as f64)
                .collect();
            let y: Vec<f64> = points.iter().map(|p| p.median_s).collect();
            let same_integration = points.windows(2).all(|w| w[0].steps == w[1].steps);
            let (constant_s, per_value_s, r2) = line(&x, &y);
            let tail_per_value_s = per_value(&points);
            let bend = tail_per_value_s
                .filter(|_| per_value_s > 0.0)
                .map(|tail| tail / per_value_s);
            sweeps.push(Sweep {
                axis,
                constant_s,
                per_value_s,
                tail_per_value_s,
                bend,
                r2,
                same_integration,
                points,
            });
        }
        result.models.push(ModelScaling {
            name: name.clone(),
            states: desc.states.len(),
            selections: desc.selections.len(),
            sweeps,
        });
        drop(tmp);
    }
    print!("{}", markdown(&result));
    if let Some(path) = &args.json {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).ok();
        }
        fs::write(path, serde_json::to_string_pretty(&result)?)
            .with_context(|| format!("cannot write {}", path.display()))?;
    }
    Ok(result.models.iter().flat_map(|m| &m.sweeps).all(|s| {
        // a bend which is not a number (a sweep of one measurement) is not a failure
        s.bend
            .unwrap_or(1.0)
            .partial_cmp(&args.slope_limit)
            .is_none_or(|order| order != std::cmp::Ordering::Greater)
    }))
}

/// The table of a result.
pub fn markdown(result: &ScalingResult) -> String {
    let mut text = String::from(
        "### How a simulation scales with its output\n\n\
         `time = constant + per value * values`. The constant is the integration, which does not \
         grow with the output; `ns per value` is the cost of one more value of the result and \
         `tail` the same from the two largest measurements alone. `bend` is the tail over the \
         fit: 1 is a straight line, above 1 grows faster than linearly.\n\n\
         | model | axis | from | to | constant ms | ns per value | tail ns | bend | R² | same integration |\n\
         |---|---|---:|---:|---:|---:|---:|---:|---:|:--:|\n",
    );
    for model in &result.models {
        for sweep in &model.sweeps {
            let (first, last) = (sweep.points.first(), sweep.points.last());
            let span = |p: Option<&Point>| {
                p.map_or_else(
                    || "-".to_string(),
                    |p| match sweep.axis {
                        "points" => format!("{} rows", p.n_rows),
                        _ => format!("{} columns", p.columns),
                    },
                )
            };
            text.push_str(&format!(
                "| {} | {} | {} | {} | {:.2} | {:.2} | {} | {} | {:.4} | {} |\n",
                model.name,
                sweep.axis,
                span(first),
                span(last),
                sweep.constant_s * 1e3,
                sweep.per_value_s * 1e9,
                sweep
                    .tail_per_value_s
                    .map_or_else(|| "-".to_string(), |s| format!("{:.2}", s * 1e9)),
                sweep
                    .bend
                    .map_or_else(|| "-".to_string(), |b| format!("{b:.2}")),
                sweep.r2,
                if sweep.same_integration { "yes" } else { "no" },
            ));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_recovers_the_constant_and_the_cost_of_a_value() {
        // the shape of a real sweep: an integration which does not grow and a cost per value
        let x: Vec<f64> = (0..10).map(|k| (1u64 << k) as f64 * 100.0).collect();
        let y: Vec<f64> = x.iter().map(|v| 1.24 + 1.3e-9 * v).collect();
        let (constant, per_value, r2) = line(&x, &y);
        assert!((constant - 1.24).abs() < 1e-9, "{constant}");
        assert!((per_value - 1.3e-9).abs() < 1e-18, "{per_value}");
        assert!((r2 - 1.0).abs() < 1e-12, "{r2}");
    }

    #[test]
    fn a_large_constant_does_not_make_a_linear_sweep_look_flat() {
        // chen: 1240 ms of integration against 26 ms of output over the whole sweep. The
        // log-log slope of the larger half reads that as no growth at all, which is the
        // reading this benchmark must not publish; the line reads the cost of a value.
        let x: Vec<f64> = (0..11).map(|k| (1u64 << k) as f64 * 16384.0).collect();
        let y: Vec<f64> = x.iter().map(|v| 1.24 + 1.27e-9 * v).collect();
        assert!(slope(&x, &y) < 0.2, "{}", slope(&x, &y));
        let (_constant, per_value, r2) = line(&x, &y);
        assert!((per_value - 1.27e-9).abs() < 1e-18, "{per_value}");
        assert!(r2 > 0.999, "{r2}");
    }

    #[test]
    fn a_sweep_which_bends_up_is_not_a_straight_line() {
        let x: Vec<f64> = (0..10).map(|k| (1u64 << k) as f64 * 100.0).collect();
        let y: Vec<f64> = x.iter().map(|v| 1.0 + 1e-9 * v * v).collect();
        let (_constant, per_value, r2) = line(&x, &y);
        assert!(r2 < 0.999, "a parabola is no straight line: {r2}");
        assert!(per_value > 0.0);
    }

    #[test]
    fn a_line_needs_two_measurements_of_two_sizes() {
        assert!(line(&[1.0], &[1.0]).1.is_nan());
        assert!(line(&[2.0, 2.0], &[1.0, 3.0]).1.is_nan());
    }

    #[test]
    fn a_linear_sweep_has_the_slope_one() {
        let x: Vec<f64> = (0..8).map(|k| (1u64 << k) as f64).collect();
        let y: Vec<f64> = x.iter().map(|v| 3e-9 * v).collect();
        assert!((slope(&x, &y) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_quadratic_sweep_has_the_slope_two() {
        let x: Vec<f64> = (0..8).map(|k| (1u64 << k) as f64).collect();
        let y: Vec<f64> = x.iter().map(|v| 3e-9 * v * v).collect();
        assert!((slope(&x, &y) - 2.0).abs() < 1e-9);
    }

    #[test]
    fn the_slope_reads_the_larger_half_and_so_reads_less_of_the_constant_cost() {
        // a cost of a constant and a linear term: a slope over the whole sweep reads the
        // constant, which does not grow, as sublinear growth. The larger half reads less of it
        // and is therefore closer to the growth the benchmark asks about
        let x: Vec<f64> = (0..10).map(|k| (1u64 << k) as f64).collect();
        let y: Vec<f64> = x.iter().map(|v| 1e-3 + 1e-5 * v).collect();
        let whole = {
            let (lx, ly): (Vec<f64>, Vec<f64>) = (
                x.iter().map(|v| v.ln()).collect(),
                y.iter().map(|v| v.ln()).collect(),
            );
            let k = lx.len() as f64;
            let (mx, my) = (lx.iter().sum::<f64>() / k, ly.iter().sum::<f64>() / k);
            let num: f64 = lx.iter().zip(&ly).map(|(a, b)| (a - mx) * (b - my)).sum();
            let den: f64 = lx.iter().map(|a| (a - mx) * (a - mx)).sum();
            num / den
        };
        assert!(
            slope(&x, &y) > whole,
            "{} is not above {whole}",
            slope(&x, &y)
        );
    }

    #[test]
    fn a_sweep_far_past_its_constant_cost_reads_as_linear() {
        // the same cost measured until the linear term is a thousand times the constant: the
        // slope of the larger half is 1, which is what a linear engine must show
        let x: Vec<f64> = (0..22).map(|k| (1u64 << k) as f64).collect();
        let y: Vec<f64> = x.iter().map(|v| 1e-3 + 1e-5 * v).collect();
        assert!(slope(&x, &y) > 0.99, "{}", slope(&x, &y));
    }

    #[test]
    fn a_sweep_of_one_measurement_has_no_slope() {
        assert!(slope(&[1.0], &[1.0]).is_nan());
    }

    #[test]
    fn the_counts_double_and_end_at_the_maximum() {
        assert_eq!(doubling(8, 64), vec![8, 16, 32, 64]);
        assert_eq!(doubling(2, 10), vec![2, 4, 8, 10]);
        assert_eq!(doubling(2, 2), vec![2]);
    }

    #[test]
    fn the_cost_of_a_value_is_the_difference_of_the_two_largest() {
        let point = |n_rows: usize, median_s: f64| Point {
            points: n_rows,
            columns: 2,
            median_s,
            round_medians_s: vec![median_s],
            n_rows,
            steps: 0,
        };
        let points = vec![point(100, 1e-4), point(200, 1.5e-4)];
        // 100 more rows of 2 columns, 5e-5 s: 250 ns a value
        let found = per_value(&points).unwrap();
        assert!((found - 2.5e-7).abs() < 1e-12, "{found}");
    }
}
