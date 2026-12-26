//! The stochastic cases of the SBML Test Suite, the Discrete Stochastic Model Test Suite
//! (DSMTS, Evans, Gillespie and Wilkinson 2008) and the cases of the distributions of the
//! package distrib: the command `dsmts`.
//!
//! A case is a directory `NNNNN` of the suite as it is distributed (`scripts/dsmts.py
//! download`), with its model `NNNNN-sbml-l3v2.xml`, its settings `NNNNN-settings.txt` and the
//! expected means and standard deviations `NNNNN-results.csv`. The runner simulates `n`
//! replicates of the model, the points of one prepared request on the threads of a batch,
//! and compares the mean and the standard deviation of every variable at every output time
//! with the expected ones, by the two statistics of the suite:
//!
//! - `Z = sqrt(n) (mean - mu) / sigma`, which is to be in the `meanRange` of the settings,
//! - `Y = sqrt(n / 2) (S^2 / sigma^2 - 1)`, which is to be in their `sdRange`.
//!
//! An output of the mean alone whose results give no standard deviation (the cases of the
//! Cauchy distribution, which has none: the suite gives its median as the expected mean)
//! takes the standard deviation of the replicates as `sigma`, the statistic of Student. Of
//! the Cauchy distribution without bounds this statistic stays bounded but is a weak test, of
//! a shift of the location by about its scale or more.
//!
//! A point of the logarithm of a variable (`ln(X)-mean`) which is zero in every replicate, its
//! initial value before the first draw, is not compared where the results give the mean 0 and
//! the standard deviation 0: the logarithm has no value there (the cases 56 and 64 at the time
//! 0). With another expected value the point is outside.
//!
//! A point with an expected standard deviation of 0 (the initial state) is to have the mean
//! `mu` and the standard deviation 0. A statistic is outside of its range by chance now and
//! then, also for a correct method, and the points of one case are correlated in time, so a
//! run passes with at most 1 % of its points (rounded up) outside ([`allowed`]). A case whose
//! first run does not pass is run again with the next seed, and both runs are reported: a
//! case which passes then is `pass_rerun`, one which does not is `fail`.
//!
//! A model with reactions runs with the method of Gillespie. A model without reactions (a
//! case of the distributions) runs deterministically, its replicates the draws of distrib of
//! the child seeds of the points. A model the engine does not simulate is `refused` with the
//! diagnostic.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, bail};
use clap::Args;
use sbmlsim_abi::{EngineError, Method, NegativePropensity};
use sbmlsim_batch::{Workers, thread_count};
use serde::Serialize;

use crate::stochastic::{self, Replicate};
use crate::testsuite::parse_selection;

/// The version of the SBML Test Suite whose stochastic cases `scripts/dsmts.py` downloads.
pub const SUITE_VERSION: &str = "3.5.0";

/// The arguments of `dsmts`.
#[derive(Args)]
pub struct DsmtsArgs {
    /// The directory of the cases (`scripts/dsmts.py download` prints it).
    pub cases: PathBuf,
    /// The replicates of a case.
    #[arg(short = 'n', long, default_value_t = 10_000)]
    pub replicates: usize,
    /// The seed of the first run of every case; a case which does not pass runs again with
    /// the seeds after it.
    #[arg(long, default_value_t = 1)]
    pub seed: u64,
    /// The runs of a case which does not pass, after its first one.
    #[arg(long, default_value_t = 1)]
    pub reruns: u64,
    /// The threads of the batch; the CPUs of the machine without.
    #[arg(short, long)]
    pub threads: Option<usize>,
    /// Only these cases (numbers and ranges, e.g. `1-39,45`).
    #[arg(long)]
    pub only: Option<String>,
    /// The code of the functions of the models.
    #[arg(long, value_enum, default_value_t = crate::NativeBackendArg::Jit)]
    pub native_backend: crate::NativeBackendArg,
    /// Write the results as JSON.
    #[arg(long)]
    pub json: Option<PathBuf>,
    /// Write the table of the results as Markdown.
    #[arg(long)]
    pub markdown: Option<PathBuf>,
}

/// A statistic of a variable the settings of a case ask for.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// The variable, a selection of the model.
    pub variable: String,
    /// Whether the statistic is the one of the natural logarithm of the variable.
    pub log: bool,
    /// Whether the mean is compared (`Z`).
    pub mean: bool,
    /// Whether the standard deviation is compared (`Y`).
    pub sd: bool,
}

impl Output {
    /// The name of the output in the settings and the results, without `-mean` and `-sd`.
    pub fn name(&self) -> String {
        if self.log {
            format!("ln({})", self.variable)
        } else {
            self.variable.clone()
        }
    }
}

/// The settings of a case (`NNNNN-settings.txt`).
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub start: f64,
    pub duration: f64,
    pub steps: u32,
    pub outputs: Vec<Output>,
    /// The range of `Z`.
    pub mean_range: (f64, f64),
    /// The range of `Y`.
    pub sd_range: (f64, f64),
}

fn range(text: &str) -> anyhow::Result<(f64, f64)> {
    let inner = text
        .trim()
        .strip_prefix('(')
        .and_then(|t| t.strip_suffix(')'))
        .with_context(|| format!("{text} is no range (low, high)"))?;
    let (low, high) = inner
        .split_once(',')
        .with_context(|| format!("{text} is no range (low, high)"))?;
    Ok((low.trim().parse()?, high.trim().parse()?))
}

impl Settings {
    /// Reads the settings of a case.
    pub fn parse(text: &str) -> anyhow::Result<Settings> {
        let fields: BTreeMap<&str, &str> = text
            .lines()
            .filter_map(|line| line.split_once(':'))
            .map(|(key, value)| (key.trim(), value.trim()))
            .collect();
        let field = |key: &str| {
            fields
                .get(key)
                .copied()
                .with_context(|| format!("the settings have no {key}"))
        };
        let mut outputs: Vec<Output> = Vec::new();
        for name in field("output")?.split(',').map(str::trim) {
            let (name, mean) = match (name.strip_suffix("-mean"), name.strip_suffix("-sd")) {
                (Some(name), _) => (name, true),
                (_, Some(name)) => (name, false),
                _ => bail!("the output {name} is neither a mean nor a standard deviation"),
            };
            let (variable, log) = match name.strip_prefix("ln(").and_then(|n| n.strip_suffix(')')) {
                Some(variable) => (variable, true),
                None => (name, false),
            };
            let at = match outputs
                .iter()
                .position(|o| o.variable == variable && o.log == log)
            {
                Some(at) => at,
                None => {
                    outputs.push(Output {
                        variable: variable.to_string(),
                        log,
                        mean: false,
                        sd: false,
                    });
                    outputs.len() - 1
                }
            };
            if mean {
                outputs[at].mean = true;
            } else {
                outputs[at].sd = true;
            }
        }
        Ok(Settings {
            start: field("start")?.parse()?,
            duration: field("duration")?.parse()?,
            steps: field("steps")?.parse()?,
            outputs,
            mean_range: range(field("meanRange")?)?,
            sd_range: range(field("sdRange")?)?,
        })
    }
}

/// The expected values of a case (`NNNNN-results.csv`): per output of the settings the mean
/// and the standard deviation at every output time.
pub struct Expected {
    /// `mean[output][row]`.
    pub mean: Vec<Vec<f64>>,
    /// `sd[output][row]`; `None` for an output of the mean alone whose results have no
    /// standard deviation (a Cauchy distribution has none).
    pub sd: Vec<Option<Vec<f64>>>,
}

impl Expected {
    /// Reads the expected values of the outputs of `settings`.
    pub fn parse(text: &str, settings: &Settings) -> anyhow::Result<Expected> {
        let mut lines = text.lines().filter(|line| !line.trim().is_empty());
        let header: Vec<&str> = lines
            .next()
            .context("the results are empty")?
            .split(',')
            .map(str::trim)
            .collect();
        let rows: Vec<Vec<f64>> = lines
            .map(|line| {
                line.split(',')
                    .map(|value| value.trim().parse::<f64>().map_err(anyhow::Error::from))
                    .collect()
            })
            .collect::<anyhow::Result<_>>()?;
        let n_rows = settings.steps as usize + 1;
        if rows.len() != n_rows {
            bail!("the results have {} rows, not {n_rows}", rows.len());
        }
        let column = |name: String| -> anyhow::Result<Vec<f64>> {
            let at = header
                .iter()
                .position(|h| *h == name)
                .with_context(|| format!("the results have no column {name}"))?;
            rows.iter()
                .map(|row| {
                    row.get(at)
                        .copied()
                        .with_context(|| format!("a row of the results has no {name}"))
                })
                .collect()
        };
        let (mut mean, mut sd) = (Vec::new(), Vec::new());
        for output in &settings.outputs {
            mean.push(column(format!("{}-mean", output.name()))?);
            // Z needs the expected standard deviation, also where Y is not asked for; the
            // results of an output of the mean alone may have none
            let name = format!("{}-sd", output.name());
            sd.push(if output.sd || header.contains(&name.as_str()) {
                Some(column(name)?)
            } else {
                None
            });
        }
        Ok(Expected { mean, sd })
    }
}

/// The most points of a run which may be outside of their ranges for the run to pass: 1 % of
/// its points, rounded up.
pub fn allowed(points: usize) -> usize {
    points.div_ceil(100)
}

/// A statistic outside of its range.
#[derive(Debug, Clone, Serialize)]
pub struct Outside {
    /// The output, e.g. `X` or `ln(X)`.
    pub output: String,
    /// `Z` (the mean) or `Y` (the standard deviation).
    pub statistic: char,
    /// The output time.
    pub time: f64,
    /// The value of the statistic; not finite for a point of the expected standard deviation
    /// 0 which is not matched.
    #[serde(serialize_with = "number_or_text")]
    pub value: f64,
}

/// A number, as text where JSON has none for it (an infinity, a NaN).
fn number_or_text<S: serde::Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    if value.is_finite() {
        serializer.serialize_f64(*value)
    } else {
        serializer.serialize_str(&value.to_string())
    }
}

/// One run of a case: its replicates of one seed and their statistics.
#[derive(Debug, Clone, Serialize)]
pub struct Run {
    pub seed: u64,
    pub replicates: usize,
    /// The points compared: a statistic of an output at an output time.
    pub points: usize,
    /// The points of `Z` and how many of them are outside of the range of the mean.
    pub mean_points: usize,
    pub mean_outside: usize,
    /// The points of `Y` and how many of them are outside of the range of the standard
    /// deviation.
    pub sd_points: usize,
    pub sd_outside: usize,
    /// The largest absolute values of the statistics which are finite.
    pub max_abs_z: f64,
    pub max_abs_y: f64,
    /// Whether the run passes: at most [`allowed`] points outside.
    pub pass: bool,
    /// The points outside of their ranges.
    pub outside: Vec<Outside>,
    /// The time of the replicates in seconds, the firings of their reactions and both per
    /// second.
    pub seconds: f64,
    pub firings: u64,
    pub replicates_per_second: f64,
    pub firings_per_second: f64,
}

/// The sums of the replicates of one output at one row, of the deviations from the expected
/// mean.
#[derive(Clone, Copy, Default)]
struct Sums {
    sum: f64,
    squares: f64,
    /// The replicates whose value is zero, of an output of a logarithm.
    zeros: usize,
}

/// The statistics of the replicates `values` (each the table of a replicate, row major with
/// the time in its first column and the variables of the outputs after it, in their order).
pub fn statistics(
    settings: &Settings,
    expected: &Expected,
    values: &[Vec<f64>],
) -> (Vec<Outside>, [usize; 2], [f64; 2]) {
    let n_rows = settings.steps as usize + 1;
    let n_outputs = settings.outputs.len();
    let columns = n_outputs + 1;
    let mut sums = vec![Sums::default(); n_rows * n_outputs];
    for table in values {
        for row in 0..n_rows {
            for (k, output) in settings.outputs.iter().enumerate() {
                let x = table[row * columns + 1 + k];
                let at = &mut sums[row * n_outputs + k];
                if output.log && x == 0.0 {
                    at.zeros += 1;
                }
                let x = if output.log { x.ln() } else { x };
                let d = x - expected.mean[k][row];
                at.sum += d;
                at.squares += d * d;
            }
        }
    }
    let n = values.len() as f64;
    let mut outside = Vec::new();
    let mut points = [0; 2];
    let mut largest = [0.0f64; 2];
    for row in 0..n_rows {
        let time = settings.start + settings.duration * row as f64 / f64::from(settings.steps);
        for (k, output) in settings.outputs.iter().enumerate() {
            let Sums {
                sum,
                squares,
                zeros,
            } = sums[row * n_outputs + k];
            // the logarithm of a variable which is zero in every replicate (its initial
            // value, before the first draw) has no value: the results give 0 and 0 there,
            // and the point is not compared
            let unspecified = expected.mean[k][row] == 0.0
                && expected.sd[k].as_ref().is_none_or(|sd| sd[row] == 0.0);
            if zeros == values.len() && unspecified {
                continue;
            }
            let deviation = sum / n;
            let variance = (squares - sum * sum / n) / (n - 1.0);
            // without an expected standard deviation, the one of the replicates
            let sigma = match &expected.sd[k] {
                Some(sd) => sd[row],
                None => variance.sqrt(),
            };
            let z = if sigma == 0.0 {
                // a point without noise: the mean is the expected one
                if deviation == 0.0 { 0.0 } else { f64::INFINITY }
            } else {
                n.sqrt() * deviation / sigma
            };
            let y = if sigma == 0.0 {
                if variance == 0.0 { 0.0 } else { f64::INFINITY }
            } else {
                (n / 2.0).sqrt() * (variance / (sigma * sigma) - 1.0)
            };
            for (at, asked, statistic, value, (low, high)) in [
                (0, output.mean, 'Z', z, settings.mean_range),
                (1, output.sd, 'Y', y, settings.sd_range),
            ] {
                if !asked {
                    continue;
                }
                points[at] += 1;
                if value.is_finite() {
                    largest[at] = largest[at].max(value.abs());
                }
                // also a NaN is outside
                if !(value > low && value < high) {
                    outside.push(Outside {
                        output: output.name(),
                        statistic,
                        time,
                        value,
                    });
                }
            }
        }
    }
    (outside, points, largest)
}

/// The status of a case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// The first run passes.
    Pass,
    /// The first run does not pass, a run of another seed does.
    PassRerun,
    /// No run passes.
    Fail,
    /// The engine does not simulate the model; `message` is its diagnostic.
    Refused,
    /// The case cannot be read or a replicate fails; `message` says why.
    Error,
}

/// The result of a case.
#[derive(Debug, Clone, Serialize)]
pub struct Case {
    /// The number of the case, `NNNNN`.
    pub case: String,
    /// The name of the case in the DSMTS (`dsmts-001-01`), for the cases which are of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dsmts: Option<String>,
    pub status: Status,
    /// The method of the simulation, `gillespie` or `deterministic`; none for a case which
    /// did not run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The runs, the first one of the seed of the command.
    pub runs: Vec<Run>,
}

/// Where the results were measured.
#[derive(Debug, Clone, Serialize)]
pub struct Host {
    /// The model of the CPU (`/proc/cpuinfo`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<String>,
    /// The job of Slurm the command ran in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slurm_job_id: Option<String>,
    /// The node of Slurm the command ran on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slurm_node: Option<String>,
    /// The day of the run, UTC.
    pub date: String,
}

/// The civil date of a count of days since 1970-01-01 (the algorithm of Howard Hinnant).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

impl Host {
    /// The host of this process.
    pub fn here() -> Host {
        let cpu = fs::read_to_string("/proc/cpuinfo").ok().and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("model name"))
                .and_then(|line| line.split_once(':'))
                .map(|(_, name)| name.trim().to_string())
        });
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let (year, month, day) = civil((seconds / 86_400) as i64);
        Host {
            cpu,
            slurm_job_id: std::env::var("SLURM_JOB_ID").ok(),
            slurm_node: std::env::var("SLURMD_NODENAME").ok(),
            date: format!("{year:04}-{month:02}-{day:02}"),
        }
    }
}

/// The results of the command.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// The version of sbmlsim-core.
    pub version: &'static str,
    /// The version of the SBML Test Suite of the cases.
    pub suite: String,
    pub replicates: usize,
    pub seed: u64,
    pub reruns: u64,
    pub threads: usize,
    /// `native-jit` or `native-c`.
    pub engine: &'static str,
    pub host: Host,
    /// The cases by their status.
    pub summary: BTreeMap<String, usize>,
    pub cases: Vec<Case>,
}

fn status_name(status: Status) -> &'static str {
    match status {
        Status::Pass => "pass",
        Status::PassRerun => "pass_rerun",
        Status::Fail => "fail",
        Status::Refused => "refused",
        Status::Error => "error",
    }
}

/// The name of the case in the DSMTS, from its file `dsmts-YYY-ZZ.mod`.
fn dsmts_name(dir: &Path) -> Option<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter_map(|name| name.strip_suffix(".mod").map(str::to_string))
        .filter(|name| name.starts_with("dsmts-"))
        .collect();
    names.sort();
    names.into_iter().next()
}

/// Whether the engine refuses the model or the request, and does not fail at it.
fn refusal(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<EngineError>(),
        Some(EngineError::Unsupported(_))
    )
}

/// Runs the case of the directory `dir` on `threads` threads.
pub fn run_case(dir: &Path, args: &DsmtsArgs, threads: usize) -> Case {
    let case = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut result = Case {
        dsmts: dsmts_name(dir),
        case,
        status: Status::Error,
        method: None,
        message: None,
        runs: Vec::new(),
    };
    match run_case_inner(dir, args, threads, &mut result) {
        Ok(status) => result.status = status,
        Err(error) => {
            result.status = if refusal(&error) {
                Status::Refused
            } else {
                Status::Error
            };
            result.message = Some(format!("{error:#}"));
        }
    }
    result
}

fn run_case_inner(
    dir: &Path,
    args: &DsmtsArgs,
    threads: usize,
    result: &mut Case,
) -> anyhow::Result<Status> {
    let cid = &result.case;
    let read = |name: String| {
        let path = dir.join(name);
        fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))
    };
    let settings = Settings::parse(&read(format!("{cid}-settings.txt"))?)?;
    let sbml = stochastic::read_sbml(&dir.join(format!("{cid}-sbml-l3v2.xml")))?;
    let model = match stochastic::load(&sbml, args.native_backend.backend()) {
        Ok(model) => model,
        Err(error) => {
            // a model the compiler does not compile is one the engine does not simulate
            result.message = Some(format!("{error:#}"));
            return Ok(Status::Refused);
        }
    };
    let expected = Expected::parse(&read(format!("{cid}-results.csv"))?, &settings)?;
    let method = if model.description().stochastic.is_some() {
        Method::Gillespie
    } else {
        Method::Deterministic
    };
    result.method = Some(match method {
        Method::Gillespie => "gillespie",
        Method::Deterministic => "deterministic",
    });
    let variables: Vec<String> = settings
        .outputs
        .iter()
        .map(|output| output.variable.clone())
        .collect();
    let workers = Workers::new(model, threads)?;
    for rerun in 0..=args.reruns {
        let seed = args.seed + rerun;
        let mut req = stochastic::request(
            settings.start + settings.duration,
            settings.steps,
            &variables,
            seed,
            NegativePropensity::Error,
        );
        req.start = settings.start;
        req.settings.method = method;
        let started = Instant::now();
        let outcomes = stochastic::ensemble(&workers, &req, args.replicates, |r| r.values)?;
        let seconds = started.elapsed().as_secs_f64();
        let mut values = Vec::with_capacity(outcomes.len());
        let mut firings = 0;
        for (replicate, outcome) in outcomes.into_iter().enumerate() {
            match outcome {
                Ok(Replicate { kept, firings: n }) => {
                    values.push(kept);
                    firings += n;
                }
                Err(failure) => bail!("the replicate {replicate} of the seed {seed}: {failure}"),
            }
        }
        let (outside, [mean_points, sd_points], [max_abs_z, max_abs_y]) =
            statistics(&settings, &expected, &values);
        let points = mean_points + sd_points;
        let pass = outside.len() <= allowed(points);
        result.runs.push(Run {
            seed,
            replicates: values.len(),
            points,
            mean_points,
            mean_outside: outside.iter().filter(|o| o.statistic == 'Z').count(),
            sd_points,
            sd_outside: outside.iter().filter(|o| o.statistic == 'Y').count(),
            max_abs_z,
            max_abs_y,
            pass,
            outside,
            seconds,
            firings,
            replicates_per_second: values.len() as f64 / seconds,
            firings_per_second: firings as f64 / seconds,
        });
        if pass {
            return Ok(if rerun == 0 {
                Status::Pass
            } else {
                Status::PassRerun
            });
        }
    }
    Ok(Status::Fail)
}

/// The directories of the cases of `dir`, the ones of `only` when given, in their order.
pub fn case_dirs(dir: &Path, only: Option<&str>) -> anyhow::Result<Vec<PathBuf>> {
    let ranges = only.map(parse_selection).transpose()?;
    let mut dirs: Vec<(u32, PathBuf)> = fs::read_dir(dir)
        .with_context(|| format!("cannot read {}", dir.display()))?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            let number: u32 = entry.file_name().to_str()?.parse().ok()?;
            Some((number, entry.path()))
        })
        .filter(|(number, _)| {
            ranges.as_ref().is_none_or(|ranges| {
                ranges
                    .iter()
                    .any(|(low, high)| (low..=high).contains(&number))
            })
        })
        .collect();
    dirs.sort();
    if dirs.is_empty() {
        bail!(
            "{} has no cases (directories NNNNN): `scripts/dsmts.py download` prints the \
             directory of the cases",
            dir.display()
        );
    }
    Ok(dirs.into_iter().map(|(_, path)| path).collect())
}

/// The table of the results as Markdown.
pub fn markdown(report: &Report) -> String {
    let mut out = String::new();
    let host = &report.host;
    out.push_str(&format!(
        "SBML Test Suite {}, {} replicates per case, seed {}, {} on {} threads, sbmlsim-core \
         {}. Measured on {}{}{}.\n\n",
        report.suite,
        report.replicates,
        report.seed,
        report.engine,
        report.threads,
        report.version,
        host.date,
        host.slurm_job_id
            .as_ref()
            .map_or(String::new(), |job| format!(", Slurm job {job}")),
        host.cpu
            .as_ref()
            .map_or(String::new(), |cpu| format!(", {cpu}")),
    ));
    let summary: Vec<String> = report
        .summary
        .iter()
        .map(|(status, count)| format!("{count} {status}"))
        .collect();
    out.push_str(&format!(
        "{} cases: {}.\n\n",
        report.cases.len(),
        summary.join(", ")
    ));
    out.push_str(
        "| case | DSMTS | method | status | points | Z outside | Y outside | max \\|Z\\| | max \
         \\|Y\\| | replicates/s | firings/s |\n|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    for case in &report.cases {
        let name = case.dsmts.as_deref().unwrap_or("");
        let method = case.method.unwrap_or("");
        let status = status_name(case.status);
        // the run which decided the status: the last one
        match case.runs.last() {
            Some(run) => out.push_str(&format!(
                "| {} | {name} | {method} | {status} | {} | {} | {} | {:.2} | {:.2} | {:.0} | {:.0} |\n",
                case.case,
                run.points,
                run.mean_outside,
                run.sd_outside,
                run.max_abs_z,
                run.max_abs_y,
                run.replicates_per_second,
                run.firings_per_second,
            )),
            None => out.push_str(&format!(
                "| {} | {name} | {method} | {status} | | | | | | | |\n",
                case.case
            )),
        }
    }
    let reruns: Vec<&Case> = report.cases.iter().filter(|c| c.runs.len() > 1).collect();
    if !reruns.is_empty() {
        out.push_str(
            "\nThe cases which ran more than once, every run:\n\n| case | seed | Z outside | Y \
             outside | max \\|Z\\| | max \\|Y\\| | pass |\n|---|---:|---:|---:|---:|---:|---|\n",
        );
        for case in reruns {
            for run in &case.runs {
                out.push_str(&format!(
                    "| {} | {} | {} | {} | {:.2} | {:.2} | {} |\n",
                    case.case,
                    run.seed,
                    run.mean_outside,
                    run.sd_outside,
                    run.max_abs_z,
                    run.max_abs_y,
                    if run.pass { "yes" } else { "no" },
                ));
            }
        }
    }
    let messages: Vec<&Case> = report
        .cases
        .iter()
        .filter(|c| c.message.is_some())
        .collect();
    if !messages.is_empty() {
        out.push_str("\nThe cases which did not run:\n\n| case | status | why |\n|---|---|---|\n");
        for case in messages {
            out.push_str(&format!(
                "| {} | {} | {} |\n",
                case.case,
                status_name(case.status),
                case.message
                    .as_deref()
                    .unwrap_or("")
                    .replace('|', "\\|")
                    .replace('\n', " "),
            ));
        }
    }
    out
}

/// Runs the cases of `args` and reports them.
pub fn report(args: &DsmtsArgs) -> anyhow::Result<Report> {
    let threads = thread_count(args.threads.map(|t| t as i64))?;
    let dirs = case_dirs(&args.cases, args.only.as_deref())?;
    let mut cases = Vec::with_capacity(dirs.len());
    for dir in &dirs {
        let case = run_case(dir, args, threads);
        let run = case.runs.last();
        eprintln!(
            "{} {}{}{}",
            case.case,
            status_name(case.status),
            run.map_or(String::new(), |run| format!(
                ": {} of {} points outside, {:.0} replicates/s",
                run.outside.len(),
                run.points,
                run.replicates_per_second
            )),
            case.message
                .as_ref()
                .map_or(String::new(), |message| format!(": {message}")),
        );
        cases.push(case);
    }
    let mut summary = BTreeMap::new();
    for case in &cases {
        *summary
            .entry(status_name(case.status).to_string())
            .or_insert(0) += 1;
    }
    Ok(Report {
        version: env!("CARGO_PKG_VERSION"),
        suite: fs::read_to_string(args.cases.join("SUITE_VERSION"))
            .map_or_else(|_| "unknown".to_string(), |text| text.trim().to_string()),
        replicates: args.replicates,
        seed: args.seed,
        reruns: args.reruns,
        threads,
        engine: args.native_backend.backend().name(),
        host: Host::here(),
        summary,
        cases,
    })
}

/// The command `dsmts`: whether no case fails.
pub fn run(args: &DsmtsArgs) -> anyhow::Result<bool> {
    if args.replicates < 2 {
        bail!("the statistics of a case need 2 replicates or more");
    }
    let report = report(args)?;
    let table = markdown(&report);
    if let Some(path) = &args.json {
        let mut json = serde_json::to_string_pretty(&report)?;
        json.push('\n');
        fs::write(path, json).with_context(|| format!("cannot write {}", path.display()))?;
    }
    match &args.markdown {
        Some(path) => {
            fs::write(path, &table).with_context(|| format!("cannot write {}", path.display()))?
        }
        None => println!("{table}"),
    }
    Ok(report
        .cases
        .iter()
        .all(|case| !matches!(case.status, Status::Fail | Status::Error)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: &str = "start: 0\nduration: 2\nsteps: 2\nvariables: X\nabsolute: \n\
                            relative: \namount: X\nconcentration: \noutput: X-mean, X-sd, \
                            ln(P)-mean\nmeanRange: (-3, 3)\nsdRange: (-5, 5)\n";

    #[test]
    fn the_settings_name_the_outputs_and_their_ranges() {
        let settings = Settings::parse(SETTINGS).unwrap();
        assert_eq!(
            (settings.start, settings.duration, settings.steps),
            (0.0, 2.0, 2)
        );
        assert_eq!(settings.mean_range, (-3.0, 3.0));
        assert_eq!(settings.sd_range, (-5.0, 5.0));
        let names: Vec<(String, bool, bool)> = settings
            .outputs
            .iter()
            .map(|o| (o.name(), o.mean, o.sd))
            .collect();
        assert_eq!(
            names,
            [
                ("X".to_string(), true, true),
                ("ln(P)".to_string(), true, false)
            ]
        );
    }

    #[test]
    fn the_statistics_are_the_ones_of_the_suite() {
        let settings = Settings::parse(
            "start: 0\nduration: 1\nsteps: 1\noutput: X-mean, X-sd\nmeanRange: (-3, 3)\n\
             sdRange: (-5, 5)\n",
        )
        .unwrap();
        let expected = Expected::parse("time,X-mean,X-sd\n0,10,0\n1,5,2\n", &settings).unwrap();
        // four replicates of X(1) = 3, 5, 5, 7: the mean 5 and the variance 8 / 3
        let values: Vec<Vec<f64>> = [3.0, 5.0, 5.0, 7.0]
            .iter()
            .map(|x| vec![0.0, 10.0, 1.0, *x])
            .collect();
        let (outside, points, largest) = statistics(&settings, &expected, &values);
        assert!(outside.is_empty(), "{outside:?}");
        assert_eq!(points, [2, 2]);
        assert_eq!(largest[0], 0.0);
        // Y = sqrt(4 / 2) (8 / 3 / 4 - 1)
        assert!(
            (largest[1] - 2f64.sqrt() / 3.0).abs() < 1e-15,
            "{largest:?}"
        );
        // a mean which is off, and an initial state which is not the expected one
        let values: Vec<Vec<f64>> = [3.0, 5.0, 5.0, 7.0]
            .iter()
            .map(|x| vec![0.0, 11.0, 1.0, *x + 4.0])
            .collect();
        let (outside, _, largest) = statistics(&settings, &expected, &values);
        let found: Vec<(char, f64)> = outside.iter().map(|o| (o.statistic, o.time)).collect();
        assert_eq!(found, [('Z', 0.0), ('Z', 1.0)]);
        assert_eq!(largest[0], 4.0);
    }

    #[test]
    fn the_logarithm_of_an_initial_zero_is_not_compared() {
        let settings = Settings::parse(
            "start: 0\nduration: 1\nsteps: 1\noutput: ln(X)-mean, ln(X)-sd\n\
             meanRange: (-3, 3)\nsdRange: (-5, 5)\n",
        )
        .unwrap();
        let values: Vec<Vec<f64>> = [1.0f64, 2.0, 3.0, 4.0]
            .iter()
            .map(|x| vec![0.0, 0.0, 1.0, x.exp()])
            .collect();
        // the results give 0 and 0 for the logarithm of the initial 0
        let expected =
            Expected::parse("time,ln(X)-mean,ln(X)-sd\n0,0,0\n1,2.5,1.3\n", &settings).unwrap();
        let (outside, points, _) = statistics(&settings, &expected, &values);
        assert!(outside.is_empty(), "{outside:?}");
        assert_eq!(points, [1, 1]);
        // an expected value there is not met by a variable which is zero
        let expected =
            Expected::parse("time,ln(X)-mean,ln(X)-sd\n0,1,0\n1,2.5,1.3\n", &settings).unwrap();
        let (outside, points, _) = statistics(&settings, &expected, &values);
        assert_eq!(outside.len(), 2, "{outside:?}");
        assert_eq!(points, [2, 2]);
    }

    #[test]
    fn one_percent_of_the_points_may_be_outside() {
        assert_eq!(
            [allowed(51), allowed(100), allowed(102), allowed(306)],
            [1, 1, 2, 4]
        );
    }

    #[test]
    fn the_date_is_the_civil_one() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(19_782), (2024, 2, 29));
        assert_eq!(civil(20_813), (2026, 12, 26));
    }
}
