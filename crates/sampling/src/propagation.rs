//! The contract `propagation/1`: the propagation of uncertain values through simulations as an
//! ask/tell driver, the numbers of `sbmlsim.uncertainty.propagation`.
//!
//! The driver knows no simulation. It asks for blocks of draws of the variables, one scenario
//! at a time ([`Propagation::ask`]), the host simulates every draw of a block (the values of a
//! dimension `draw` of a scan), reduces every output to one number per draw (a failed draw
//! `NaN`) and tells them ([`Propagation::tell`]). The driver judges the draws and decides to stop
//! or to double, and gives the summaries with their Monte Carlo errors
//! ([`Propagation::summary`]), the probability statements of the hypotheses
//! ([`Propagation::report`]) and the record. Checkpoints, the scans and their results stay with
//! the host.
//!
//! # The request
//!
//! - `scenarios`: the names of the scenarios, a list; every block is asked for in every
//!   scenario, with the same points (common random numbers, Glasserman 2003).
//! - `variables`: a list of `{key, distribution, by_scenario}`: the key of the variable, the
//!   dictionary of its distribution (`to_dict` of sbmlsim) and the distributions of the
//!   scenarios where its marginal differs (`Variable.by_scenario`), drawn at the same quantile.
//!   The fields `targets`, `kind` and `source` of the host pass into the record.
//! - `covariance`: the covariances and correlations of the variables, a list of
//!   `{targets, matrix, kind, scale, units}` (`Covariance.to_dict()`), which correlate the
//!   normal scores of the draws (a Gaussian copula, `normal_score_correlation` of sbmlsim).
//! - `references`: scenario to `{key: reference}`, the reference of a variable whose
//!   distribution is relative to its target (the value after the pre-initialization of the
//!   scenario, computed by the engine core), a number or `{value, unit}`.
//! - `design`: `sobol`, `lhs` (only with `n`) or `random`; by default `random` with hypotheses,
//!   whose statements assume independent draws, else `sobol`. The points come from the streams
//!   of sbmlsim-core (`sbmlsim_stats::draws::unit_points`).
//! - `seed`: the seed, an integer of `[0, 2^64)`; the host draws the one of `seed=None`.
//! - `n`: the number of draws, `null` for the adaptive number; `block_size`: the draws of a block
//!   of `n` (one block of `n` without).
//! - `rel_tol` (0.1), `n_start` (256), `n_max` (16384): the adaptive number of draws, which
//!   doubles from `n_start` until the half widths of the 95 % intervals of the mean, the
//!   standard deviation and the 5 % and 95 % quantiles of every output are at most `rel_tol`
//!   times its standard deviation (JCGM 101:2008, 7.9) and every hypothesis is decided.
//! - `outputs`: the outputs of the stopping and of the summary, `null` for every output told
//!   (none with hypotheses).
//! - `hypotheses`: a list of `Hypothesis.to_dict()` (`output`, `greater`/`less`/`between`,
//!   `at_least`, `scenario`, `contrast`, `kind`, `margin`, `level`), the bounds numbers in the
//!   unit of the output; `adjust`: `bonferroni` (the default) or `none`.
//! - `unit_definitions`: the units the host defines, name to expression in the order of their
//!   definitions (`units` of `scan/1` and of `design/1`, a name `units` has here already),
//!   which every quantity of the propagation converts with ([`crate::units`]).
//! - `units`, `short_units`: output to its unit (the column `unit` of the summary) and to the
//!   short text of its unit (the statements, `P(cmax:high > 12 mg/l) >= 0.5`).
//!
//! # The asks and the tells
//!
//! [`Ask::Draws`] are the draws of one block of one scenario, the values of every variable with
//! its unit; the blocks of `n` are asked for one after the other, every scenario in its order,
//! before any is told; a round of the adaptive number of draws is asked for in every scenario,
//! then the driver waits for its outputs, [`Ask::Pending`] names the blocks it waits for, and
//! [`Ask::Done`] ends the propagation. A tell gives the outputs of one block in every scenario,
//! by scenario and output, a value per draw.
//!
//! A host which keeps the request, the number of its asks and its tells (e.g. in a checkpoint)
//! makes the propagation of them again with [`replay`], which counts the asks without drawing
//! them. The points of a given `n` are drawn once, at the first ask, and kept, so the blocks of a
//! propagation draw the cube and its copula once whatever their number.
//!
//! # Numbers
//!
//! The draws are the ones of sbmlsim 0.56 for a Sobol' and a random design (the points of the
//! streams of sbmlsim-core, the copula and the distributions of the crate, the arithmetic of
//! sbmlsim), and a Latin hypercube of sbmlsim-core's stream. The statistics are those of
//! `sbmlsim_stats` (`mean_se`, `sd_se`, `quantile_ci`, `precise`), the statements the beta-binomial
//! confidence sequence and the anytime-valid decisions of `sbmlsim_stats::testing`, at the level
//! of Bonferroni of their report. A failed draw is excluded and counted.
//!
//! Glasserman P (2003). Monte Carlo Methods in Financial Engineering. Springer. JCGM 101:2008.
//! Evaluation of measurement data, Supplement 1 to the GUM: propagation of distributions using a
//! Monte Carlo method.

// the checks of sbmlsim are `not 0 < x < 1`, which refuse a not a number as well
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use sbmlsim_stats::correlation::{self, Marginal};
use sbmlsim_stats::draws::{self, Design};
use sbmlsim_stats::python::{
    math_exp, python_format_g, python_max_of, python_min, python_pow, python_repr, python_str_list,
    python_str_repr,
};
use sbmlsim_stats::testing::{self, Decision as Shown, Side};
use sbmlsim_stats::uncertainty::{mean_se, precise, quantile_ci, sd_se};

use crate::datum::{Datum, Number};
use crate::distributions::{Distribution, Quantity, Shape, unit_factor};
use crate::units::{Units, units_of, with_units};
use crate::{ErrorKind, Result, SamplingError};

/// The name of the contract.
pub const PROPAGATION_CONTRACT: &str = "propagation/1";

/// The designs of the draws.
pub const DESIGNS: [&str; 3] = ["sobol", "lhs", "random"];

/// The quantiles of a summary by default.
pub const QUANTILES: [f64; 5] = [0.025, 0.05, 0.5, 0.95, 0.975];

/// The tolerance of the adaptive number of draws by default.
pub const REL_TOL: f64 = 0.1;

/// The draws of the first round of the adaptive number of draws by default.
pub const N_START: i64 = 256;

/// The most draws of the adaptive number of draws by default.
pub const N_MAX: i64 = 16384;

/// The margin of the threshold of a hypothesis by default.
pub const MARGIN: f64 = testing::MARGIN;

/// The relative tolerance of the variances of a covariance against the marginals.
pub const VARIANCE_RTOL: f64 = 1e-6;

/// The fields of a request.
const FIELDS: [&str; 18] = [
    "contract",
    "scenarios",
    "variables",
    "covariance",
    "references",
    "design",
    "seed",
    "n",
    "block_size",
    "rel_tol",
    "n_start",
    "n_max",
    "outputs",
    "hypotheses",
    "adjust",
    "units",
    "short_units",
    "unit_definitions",
];

/// The outputs of a block: scenario to its outputs, output to its value per draw.
pub type Outputs = [(String, Vec<(String, Vec<f64>)>)];

/// The outputs of a block as a host collects them, see [`Outputs`].
pub type Told = Vec<(String, Vec<(String, Vec<f64>)>)>;

/// The draws of a block of a scenario, see [`Ask`].
#[derive(Debug, Clone, PartialEq)]
pub struct Draws {
    /// The scenario.
    pub scenario: String,
    /// The first draw of the block.
    pub start: usize,
    /// The draw after the last one of the block.
    pub stop: usize,
    /// The values of every variable by its key, in the order of the variables, with its unit.
    pub values: Vec<(String, Quantity)>,
}

/// What the propagation asks for, see the module.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// The draws of a block of a scenario, to be simulated.
    Draws(Draws),
    /// The blocks `(start, stop)` asked for whose outputs the propagation waits for.
    Pending(Vec<(usize, usize)>),
    /// The propagation is done.
    Done,
}

/// A variable of the analysis.
#[derive(Debug, Clone)]
struct Variable {
    key: String,
    distribution: Distribution,
    by_scenario: Vec<(String, Distribution)>,
    datum: Datum,
}

impl Variable {
    /// The marginal of a scenario, `Variable.marginal`.
    fn marginal(&self, scenario: &str) -> &Distribution {
        self.by_scenario
            .iter()
            .find(|(name, _)| name == scenario)
            .map_or(&self.distribution, |(_, d)| d)
    }
}

/// The hypothesis of a statement.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Test {
    Greater(f64),
    Less(f64),
    Between(f64, f64),
}

/// A hypothesis about an output, `Hypothesis` of sbmlsim.
#[derive(Debug, Clone)]
struct Hypothesis {
    output: String,
    test: Test,
    at_least: Option<f64>,
    scenario: Option<String>,
    contrast: Option<(String, String)>,
    ratio: bool,
    margin: f64,
    level: f64,
    datum: Datum,
}

/// A block of draws and its outputs once told: by scenario in the order of the scenarios and
/// by output in the order of the outputs.
#[derive(Debug, Clone)]
struct Block {
    start: usize,
    stop: usize,
    told: Option<Vec<Vec<Vec<f64>>>>,
}

/// The precision of an output of a scenario in a round.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// The scenario.
    pub scenario: String,
    /// The output.
    pub output: String,
    /// Whether its statistics are precise enough.
    pub precise: bool,
    /// The largest half width relative to its standard deviation.
    pub precision: f64,
}

/// The decision of a hypothesis in a round, at the level of its report.
#[derive(Debug, Clone, PartialEq)]
pub struct RoundDecision {
    /// The hypothesis in words.
    pub hypothesis: String,
    /// `accepted`, `rejected`, `equivalent`, `undecided` or `estimate`.
    pub decision: &'static str,
    /// The draws which satisfy it.
    pub k: usize,
    /// The draws which did not fail.
    pub n: usize,
    /// The draws which failed.
    pub n_failed: usize,
    /// The level of the decision.
    pub level: f64,
}

/// A round of the adaptive number of draws, an entry of the history and its details.
#[derive(Debug, Clone, PartialEq)]
pub struct Round {
    /// The draws of the round and before.
    pub n: usize,
    /// Whether the statistics are precise and the hypotheses decided.
    pub converged: bool,
    /// The largest relative half width of the outputs, `None` without outputs.
    pub precision: Option<f64>,
    /// The hypotheses which are undecided, `None` without hypotheses.
    pub undecided: Option<usize>,
    /// The precision of every output of every scenario.
    pub checks: Vec<Check>,
    /// The decision of every hypothesis.
    pub decisions: Vec<RoundDecision>,
}

impl Round {
    /// The entry of the history of the record: `n`, `converged` and `precision` and `undecided`
    /// where the round has them.
    #[must_use]
    pub fn history(&self) -> Datum {
        let mut entries = vec![
            ("n".to_owned(), int(self.n)),
            ("converged".to_owned(), Datum::Bool(self.converged)),
        ];
        if let Some(precision) = self.precision {
            entries.push(("precision".to_owned(), Datum::Float(precision)));
        }
        if let Some(undecided) = self.undecided {
            entries.push(("undecided".to_owned(), int(undecided)));
        }
        Datum::Map(entries)
    }

    /// The round as a dictionary, with its checks and decisions.
    #[must_use]
    pub fn to_datum(&self) -> Datum {
        Datum::Map(vec![
            ("n".into(), int(self.n)),
            ("converged".into(), Datum::Bool(self.converged)),
            (
                "precision".into(),
                self.precision.map_or(Datum::Null, Datum::Float),
            ),
            ("undecided".into(), self.undecided.map_or(Datum::Null, int)),
            (
                "checks".into(),
                Datum::List(
                    self.checks
                        .iter()
                        .map(|c| {
                            Datum::Map(vec![
                                ("scenario".into(), Datum::Text(c.scenario.clone())),
                                ("output".into(), Datum::Text(c.output.clone())),
                                ("precise".into(), Datum::Bool(c.precise)),
                                ("precision".into(), Datum::Float(c.precision)),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "decisions".into(),
                Datum::List(
                    self.decisions
                        .iter()
                        .map(|d| {
                            Datum::Map(vec![
                                ("hypothesis".into(), Datum::Text(d.hypothesis.clone())),
                                ("decision".into(), Datum::Text(d.decision.to_owned())),
                                ("k".into(), int(d.k)),
                                ("n".into(), int(d.n)),
                                ("n_failed".into(), int(d.n_failed)),
                                ("level".into(), Datum::Float(d.level)),
                            ])
                        })
                        .collect(),
                ),
            ),
        ])
    }
}

/// A row of the summary: an output of a scenario with its Monte Carlo errors.
#[derive(Debug, Clone, PartialEq)]
pub struct SummaryRow {
    /// The scenario.
    pub scenario: String,
    /// The output.
    pub output: String,
    /// The unit of the output, of the request.
    pub unit: String,
    /// The draws which did not fail.
    pub n: usize,
    /// The draws which failed.
    pub n_failed: usize,
    /// The mean.
    pub mean: f64,
    /// Its standard error.
    pub mean_se: f64,
    /// The standard deviation.
    pub sd: f64,
    /// Its standard error.
    pub sd_se: f64,
    /// Every quantile: its probability, its estimate and the ends of its interval.
    pub quantiles: Vec<(f64, f64, f64, f64)>,
}

impl SummaryRow {
    /// The row as sbmlsim's `summary` has it: the quantile of the probability `q` as `q<q>`
    /// with `q<q>_low` and `q<q>_high`.
    #[must_use]
    pub fn to_datum(&self) -> Datum {
        let mut entries = vec![
            ("scenario".into(), Datum::Text(self.scenario.clone())),
            ("output".into(), Datum::Text(self.output.clone())),
            ("unit".into(), Datum::Text(self.unit.clone())),
            ("n".into(), int(self.n)),
            ("n_failed".into(), int(self.n_failed)),
            ("mean".into(), Datum::Float(self.mean)),
            ("mean_se".into(), Datum::Float(self.mean_se)),
            ("sd".into(), Datum::Float(self.sd)),
            ("sd_se".into(), Datum::Float(self.sd_se)),
        ];
        for &(q, estimate, low, high) in &self.quantiles {
            let name = format!("q{}", python_format_g(q, 6));
            entries.push((format!("{name}_low"), Datum::Float(low)));
            entries.push((format!("{name}_high"), Datum::Float(high)));
            entries.insert(entries.len() - 2, (name, Datum::Float(estimate)));
        }
        Datum::Map(entries)
    }
}

/// A row of the report of the hypotheses, `TestReport.table()` of sbmlsim.
#[derive(Debug, Clone, PartialEq)]
pub struct ReportRow {
    /// The hypothesis in words.
    pub hypothesis: String,
    /// The fraction of the draws which satisfy it.
    pub estimate: f64,
    /// The lower end of its confidence sequence at the level of the report.
    pub low: f64,
    /// The upper end.
    pub high: f64,
    /// The draws which did not fail.
    pub n: usize,
    /// The draws which failed.
    pub n_failed: usize,
    /// The threshold, `None` for an estimate.
    pub threshold: Option<f64>,
    /// The level of the report of the statement.
    pub level: f64,
    /// The p-value of the decision.
    pub p_value: f64,
    /// The p-value times the number of statements with a threshold, at most 1.
    pub p_adjusted: f64,
    /// `accepted`, `rejected`, `equivalent`, `undecided` or `estimate`.
    pub decision: &'static str,
    /// The draws at which the decision was first shown.
    pub n_decided: Option<usize>,
    /// The draws an undecided statement needs at its estimate.
    pub n_needed: Option<u64>,
}

impl ReportRow {
    /// The row as a dictionary, a missing number `None`.
    #[must_use]
    pub fn to_datum(&self) -> Datum {
        Datum::Map(vec![
            ("hypothesis".into(), Datum::Text(self.hypothesis.clone())),
            ("estimate".into(), Datum::Float(self.estimate)),
            ("low".into(), Datum::Float(self.low)),
            ("high".into(), Datum::Float(self.high)),
            ("n".into(), int(self.n)),
            ("n_failed".into(), int(self.n_failed)),
            (
                "threshold".into(),
                self.threshold.map_or(Datum::Null, Datum::Float),
            ),
            ("level".into(), Datum::Float(self.level)),
            ("p_value".into(), Datum::Float(self.p_value)),
            ("p_adjusted".into(), Datum::Float(self.p_adjusted)),
            ("decision".into(), Datum::Text(self.decision.to_owned())),
            ("n_decided".into(), self.n_decided.map_or(Datum::Null, int)),
            (
                "n_needed".into(),
                self.n_needed
                    .map_or(Datum::Null, |n| Datum::Int(i128::from(n))),
            ),
        ])
    }
}

/// A count as an integer of a dictionary.
fn int(n: usize) -> Datum {
    Datum::Int(n as i128)
}

/// A probability statement, `TestResult` of sbmlsim.
#[derive(Debug, Clone)]
struct Statement {
    hypothesis: String,
    estimate: f64,
    low: f64,
    high: f64,
    n: usize,
    n_failed: usize,
    k: usize,
    threshold: Option<f64>,
    margin: f64,
    decision: &'static str,
    n_needed: Option<u64>,
    n_decided: Option<usize>,
    level: f64,
    p_greater: f64,
    p_less: f64,
    p_equivalent: f64,
    satisfied: Vec<bool>,
}

impl Statement {
    /// The statement of the draws which satisfy a hypothesis, `_statement` of sbmlsim.
    fn of(
        hypothesis: String,
        satisfied: Vec<bool>,
        n_failed: usize,
        threshold: Option<f64>,
        margin: f64,
        level: f64,
    ) -> Result<Self> {
        let n = satisfied.len();
        let k = satisfied.iter().filter(|&&s| s).count();
        let alpha = 1.0 - level;
        let (low, high) = testing::confidence_sequence(&satisfied, alpha)?;
        #[allow(clippy::cast_precision_loss)]
        let estimate = k as f64 / n as f64;
        let mut statement = Self {
            hypothesis,
            estimate,
            low,
            high,
            n,
            n_failed,
            k,
            threshold,
            margin,
            decision: "estimate",
            n_needed: None,
            n_decided: None,
            level,
            p_greater: f64::NAN,
            p_less: f64::NAN,
            p_equivalent: f64::NAN,
            satisfied,
        };
        let Some(p0) = threshold else {
            return Ok(statement);
        };
        let s = &statement.satisfied;
        let greater = testing::p_values(s, p0, Side::Greater, margin);
        let less = testing::p_values(s, p0, Side::Less, margin);
        let equivalent = testing::p_values(s, p0, Side::Equivalent, margin);
        let (shown, n_decided) = testing::decision(&greater, &less, &equivalent, alpha);
        statement.decision = match shown {
            Shown::Accepted => "accepted",
            Shown::Rejected => "rejected",
            Shown::Equivalent => "equivalent",
            Shown::Undecided => "undecided",
        };
        statement.n_decided = n_decided;
        if shown == Shown::Undecided {
            statement.n_needed = testing::needed(estimate, n as u64, p0, margin, alpha)?;
        }
        statement.p_greater = greater[greater.len() - 1];
        statement.p_less = less[less.len() - 1];
        statement.p_equivalent = equivalent[equivalent.len() - 1];
        Ok(statement)
    }

    /// The statement at another level, `TestResult.at_level`.
    fn at_level(&self, level: f64) -> Result<Self> {
        Self::of(
            self.hypothesis.clone(),
            self.satisfied.clone(),
            self.n_failed,
            self.threshold,
            self.margin,
            level,
        )
    }

    /// The p-value of the decision, the smallest one of an undecided statement, `p_value`.
    fn p_value(&self) -> f64 {
        match (self.threshold, self.decision) {
            (None, _) => f64::NAN,
            (_, "accepted") => self.p_greater,
            (_, "rejected") => self.p_less,
            (_, "equivalent") => self.p_equivalent,
            _ => python_min(python_min(self.p_greater, self.p_less), self.p_equivalent),
        }
    }
}

/// A covariance or a correlation of the request, `Covariance` of sbmlsim.
#[derive(Debug, Clone)]
struct Covariance {
    targets: Vec<String>,
    matrix: Vec<f64>,
    correlation: bool,
    log: bool,
    units: Option<Vec<Option<String>>>,
}

/// The propagation of a request, see the module.
#[derive(Debug, Clone)]
pub struct Propagation {
    scenarios: Vec<String>,
    variables: Vec<Variable>,
    covariance: Datum,
    correlation: Vec<f64>,
    references: Vec<Vec<Option<Number>>>,
    design: Design,
    design_name: &'static str,
    seed: u64,
    n: Option<usize>,
    rel_tol: f64,
    n_max: usize,
    outputs: Option<Vec<String>>,
    hypotheses: Vec<Hypothesis>,
    bonferroni: bool,
    units: Vec<(String, String)>,
    short_units: Vec<(String, String)>,
    /// The units of the host, which every quantity of the propagation converts with.
    unit_definitions: Units,
    blocks: Vec<Block>,
    asked: usize,
    names: Option<Vec<String>>,
    rounds: Vec<Round>,
    done: bool,
    warnings: Vec<String>,
    cube: Option<Vec<f64>>,
    /// The draws of the cube of `n`, one at most.
    cube_draws: usize,
}

/// A field of a request, `None` where it is absent or `None`.
fn field<'a>(entries: &'a [(String, Datum)], name: &str) -> Option<&'a Datum> {
    entries
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
        .filter(|value| !matches!(value, Datum::Null))
}

/// An integer of a request.
fn integer(datum: Option<&Datum>, what: &str) -> Result<Option<i64>> {
    match datum {
        None => Ok(None),
        Some(Datum::Int(i)) => i64::try_from(*i).map(Some).map_err(|_| {
            SamplingError::value(format!("The {what} {i} is past the integers of 64 bits."))
        }),
        Some(other) => Err(SamplingError::r#type(format!(
            "The {what} of a propagation is an integer, not {}.",
            other.repr()
        ))),
    }
}

/// A float of a request: a float or an integer.
fn float(datum: Option<&Datum>, what: &str) -> Result<Option<f64>> {
    match datum {
        None => Ok(None),
        Some(datum @ (Datum::Int(_) | Datum::Float(_))) => Ok(datum.as_f64()),
        Some(other) => Err(SamplingError::r#type(format!(
            "The {what} is a number, not {}.",
            other.repr()
        ))),
    }
}

/// A string of a request.
fn text(datum: Option<&Datum>, what: &str) -> Result<Option<String>> {
    match datum {
        None => Ok(None),
        Some(Datum::Text(text)) => Ok(Some(text.clone())),
        Some(other) => Err(SamplingError::r#type(format!(
            "The {what} is a string, not {}.",
            other.repr()
        ))),
    }
}

/// A list of strings of a request.
fn texts(datum: Option<&Datum>, what: &str) -> Result<Option<Vec<String>>> {
    match datum {
        None => Ok(None),
        Some(Datum::List(items)) => items
            .iter()
            .map(|item| match item {
                Datum::Text(text) => Ok(text.clone()),
                other => Err(SamplingError::r#type(format!(
                    "The {what} are strings, not {}.",
                    other.repr()
                ))),
            })
            .collect::<Result<Vec<_>>>()
            .map(Some),
        Some(other) => Err(SamplingError::r#type(format!(
            "The {what} are a list, not {}.",
            other.repr()
        ))),
    }
}

/// The entries of a dictionary of a request, none of `None`.
fn dict<'a>(datum: Option<&'a Datum>, what: &str) -> Result<&'a [(String, Datum)]> {
    match datum {
        None => Ok(&[]),
        Some(Datum::Map(entries)) => Ok(entries),
        Some(other) => Err(SamplingError::r#type(format!(
            "The {what} are a dictionary, not {}.",
            other.repr()
        ))),
    }
}

/// The items of a list of a request, none of `None`.
fn items<'a>(datum: Option<&'a Datum>, what: &str) -> Result<&'a [Datum]> {
    match datum {
        None => Ok(&[]),
        Some(Datum::List(items)) => Ok(items),
        Some(other) => Err(SamplingError::r#type(format!(
            "The {what} are a list, not {}.",
            other.repr()
        ))),
    }
}

/// A map of strings to strings of a request, `units` and `short_units`.
fn names(datum: Option<&Datum>, what: &str) -> Result<Vec<(String, String)>> {
    dict(datum, what)?
        .iter()
        .filter(|(_, value)| !matches!(value, Datum::Null))
        .map(|(key, value)| Ok((key.clone(), text(Some(value), what)?.unwrap_or_default())))
        .collect()
}

/// The seed of a propagation; the host draws the one of `seed=None`.
fn seed(datum: Option<&Datum>) -> Result<u64> {
    match datum {
        None => Err(SamplingError::value(
            "A propagation of sbmlsim-core draws from its seed: the host draws the seed of \
             `seed=None` and gives it.",
        )),
        Some(Datum::Int(i)) if *i < 0 => Err(SamplingError::value(format!(
            "The seed of a propagation is not negative, not {i}."
        ))),
        Some(Datum::Int(i)) => u64::try_from(*i).map_err(|_| {
            SamplingError::value(format!(
                "The seed of a propagation is below 2**64, not {i}."
            ))
        }),
        Some(other) => Err(SamplingError::r#type(format!(
            "The seed of a propagation is an integer, not {}.",
            other.repr()
        ))),
    }
}

/// A bound of a hypothesis, a number in the unit of its output.
fn bound(datum: &Datum, output: &str) -> Result<f64> {
    match Number::from_datum(datum)? {
        Some(Number {
            unit: None, value, ..
        }) => Ok(value),
        Some(number) => Err(SamplingError::r#type(format!(
            "The bound {} of the hypothesis about '{output}' has a unit: give it as a number \
             in the unit of the output.",
            number.text()
        ))),
        None => unreachable!("a bound which is given"),
    }
}

/// A hypothesis of its dictionary, checked as `Hypothesis.__post_init__` checks it.
fn hypothesis(datum: &Datum) -> Result<Hypothesis> {
    const KEYS: [&str; 10] = [
        "output", "greater", "less", "between", "at_least", "scenario", "contrast", "kind",
        "margin", "level",
    ];
    let Datum::Map(entries) = datum else {
        return Err(SamplingError::r#type(format!(
            "A hypothesis is a dictionary of `Hypothesis.to_dict()`, not {}.",
            datum.repr()
        )));
    };
    if let Some((key, _)) = entries
        .iter()
        .find(|(key, _)| !KEYS.contains(&key.as_str()))
    {
        return Err(SamplingError::r#type(format!(
            "Hypothesis.__init__() got an unexpected keyword argument {}",
            python_str_repr(key)
        )));
    }
    let output = text(field(entries, "output"), "output of a hypothesis")?.ok_or_else(|| {
        SamplingError::r#type(
            "Hypothesis.__init__() missing 1 required positional argument: 'output'",
        )
    })?;
    let scenario = text(field(entries, "scenario"), "scenario of a hypothesis")?;
    let contrast = match texts(field(entries, "contrast"), "scenarios of a contrast")? {
        None => None,
        Some(pair) => match pair.as_slice() {
            [a, b] => Some((a.clone(), b.clone())),
            _ => {
                return Err(SamplingError::value(format!(
                    "A contrast is a pair of scenarios, not {}.",
                    python_str_list(&pair)
                )));
            }
        },
    };
    if scenario.is_some() && contrast.is_some() {
        return Err(SamplingError::value(
            "A hypothesis is about a scenario or a contrast, not both.",
        ));
    }
    let greater = field(entries, "greater");
    let less = field(entries, "less");
    let between = field(entries, "between");
    if [greater, less, between]
        .iter()
        .filter(|d| d.is_some())
        .count()
        != 1
    {
        return Err(SamplingError::value(
            "A probability needs exactly one of greater, less and between.",
        ));
    }
    let at_least = float(field(entries, "at_least"), "threshold")?;
    if let Some(p0) = at_least
        && !(0.0 < p0 && p0 < 1.0)
    {
        return Err(SamplingError::value(format!(
            "The threshold {} must be in (0, 1).",
            python_repr(p0)
        )));
    }
    let margin = float(field(entries, "margin"), "margin")?.unwrap_or(MARGIN);
    if !(0.0..0.5).contains(&margin) {
        return Err(SamplingError::value(format!(
            "The margin {} must be in [0, 0.5).",
            python_repr(margin)
        )));
    }
    let kind = text(field(entries, "kind"), "kind of a contrast")?.unwrap_or("ratio".into());
    if kind != "ratio" && kind != "difference" {
        return Err(SamplingError::value(format!(
            "The kind {} is none of 'ratio' and 'difference'.",
            python_str_repr(&kind)
        )));
    }
    let level = float(field(entries, "level"), "level")?.unwrap_or(0.95);
    if !(0.0 < level && level < 1.0) {
        return Err(SamplingError::value(format!(
            "The level {} must be in (0, 1).",
            python_repr(level)
        )));
    }
    let test = if let Some(greater) = greater {
        Test::Greater(bound(greater, &output)?)
    } else if let Some(less) = less {
        Test::Less(bound(less, &output)?)
    } else {
        match between {
            Some(Datum::List(pair)) if pair.len() == 2 => {
                Test::Between(bound(&pair[0], &output)?, bound(&pair[1], &output)?)
            }
            other => {
                return Err(SamplingError::r#type(format!(
                    "The bounds `between` of a hypothesis are a pair, not {}.",
                    other.map_or("None".to_owned(), Datum::repr)
                )));
            }
        }
    };
    Ok(Hypothesis {
        output,
        test,
        at_least,
        scenario,
        contrast,
        ratio: kind == "ratio",
        margin,
        level,
        datum: datum.clone(),
    })
}

/// A covariance of its dictionary, validated as `Covariance` validates it.
fn covariance(datum: &Datum) -> Result<Covariance> {
    let entries = dict(Some(datum), "fields of a covariance")?;
    let targets = texts(field(entries, "targets"), "targets of a covariance")?.unwrap_or_default();
    let rows = items(
        field(entries, "matrix"),
        "rows of the matrix of a covariance",
    )?;
    let mut matrix = Vec::new();
    let mut shape = vec![rows.len()];
    for row in rows {
        let values = items(Some(row), "values of a row of the matrix of a covariance")?;
        if shape.len() == 1 {
            shape.push(values.len());
        } else if shape[1] != values.len() {
            return Err(SamplingError::value(format!(
                "The rows of the matrix of {} are not of one length.",
                python_str_list(&targets)
            )));
        }
        for value in values {
            matrix.push(float(Some(value), "value of a covariance")?.unwrap_or(f64::NAN));
        }
    }
    let kind = text(field(entries, "kind"), "kind of a covariance")?.unwrap_or("covariance".into());
    let scale = text(field(entries, "scale"), "scale of a covariance")?.unwrap_or("linear".into());
    let units = match field(entries, "units") {
        None => None,
        Some(Datum::List(units)) => Some(
            units
                .iter()
                .map(|u| text(Some(u).filter(|u| !matches!(u, Datum::Null)), "unit"))
                .collect::<Result<Vec<_>>>()?,
        ),
        Some(other) => {
            return Err(SamplingError::r#type(format!(
                "The units of a covariance are a list, not {}.",
                other.repr()
            )));
        }
    };
    if kind != "covariance" && kind != "correlation" {
        return Err(SamplingError::value(format!(
            "The kind {} of a covariance is none of 'covariance' and 'correlation'.",
            python_str_repr(&kind)
        )));
    }
    if scale != "linear" && scale != "log" {
        return Err(SamplingError::value(format!(
            "The scale {} of a covariance is none of 'linear' and 'log'.",
            python_str_repr(&scale)
        )));
    }
    let names: Vec<&str> = targets.iter().map(String::as_str).collect();
    correlation::validate(
        &matrix,
        &shape,
        &names,
        kind == "correlation",
        units.as_ref().map(Vec::len),
    )?;
    Ok(Covariance {
        targets,
        matrix,
        correlation: kind == "correlation",
        log: scale == "log",
        units,
    })
}

/// A number of a distribution in the unit of a covariance, `_magnitude` of
/// `sbmlsim.uncertainty.draws`: a quantity converted where a unit is given.
fn magnitude(number: &Number, unit: Option<&str>) -> Result<f64> {
    match (number.unit.as_deref(), unit.filter(|u| !u.is_empty())) {
        (Some(from), Some(to)) if from != to => unit_factor(from, to)
            .map(|factor| number.value * factor)
            .map_err(|error| {
                SamplingError::value(format!(
                    "The value {} of a covariance in {to}: {error}",
                    number.text()
                ))
            }),
        _ => Ok(number.value),
    }
}

/// The family, the mean and the standard deviation of the marginal of a variable of a
/// covariance, `_moments` of `sbmlsim.uncertainty.draws`: of a log-normal the arithmetic mean
/// and the standard deviation of the logarithm.
fn moments(variable: &Variable, unit: Option<&str>) -> Result<(&'static str, f64, f64)> {
    let d = &variable.distribution;
    if d.is_relative() {
        return Err(SamplingError::value(format!(
            "The variable '{}' is relative to the reference of its target; a covariance needs \
             marginals with a location.",
            variable.key
        )));
    }
    match d.shape() {
        Shape::Normal {
            mean: Some(mean),
            sd,
            cv,
        } => {
            let mean = magnitude(mean, unit)?;
            let sd = match sd {
                Some(sd) => magnitude(sd, unit)?,
                None => cv.map_or(0.0, |cv| cv.value) * mean.abs(),
            };
            Ok(("normal", mean, sd))
        }
        Shape::LogNormal {
            median: Some(median),
            cv,
        } => {
            let sigma = libm::sqrt(libm::log1p(python_pow(cv.map_or(0.0, |cv| cv.value), 2)?));
            let mean = magnitude(median, unit)? * math_exp(python_pow(sigma, 2)? / 2.0)?;
            Ok(("log-normal", mean, sigma))
        }
        _ => Err(SamplingError::value(format!(
            "The covariance of '{}' needs a normal or log-normal marginal, not {d}; give a \
             correlation for other marginals.",
            variable.key
        ))),
    }
}

/// `math.isclose(a, b, rel_tol=rtol)` of python.
fn is_close(a: f64, b: f64, rtol: f64) -> bool {
    a == b || (a - b).abs() <= rtol * a.abs().max(b.abs())
}

/// The correlation of the normal scores of the variables, `normal_score_correlation` of
/// `sbmlsim.uncertainty.draws`, row-major.
fn normal_score_correlation(variables: &[Variable], covariance: &[Covariance]) -> Result<Vec<f64>> {
    let d = variables.len();
    let keys: Vec<&str> = variables.iter().map(|v| v.key.as_str()).collect();
    let index = |target: &str| keys.iter().position(|key| *key == target);
    let mut r = vec![0.0; d * d];
    for i in 0..d {
        r[i * d + i] = 1.0;
    }
    let mut covered: Vec<&str> = Vec::new();
    for cov in covariance {
        let unknown: Vec<&str> = cov
            .targets
            .iter()
            .map(String::as_str)
            .filter(|t| index(t).is_none())
            .collect();
        if !unknown.is_empty() {
            return Err(SamplingError::value(format!(
                "The covariance of {} names {}, which are no variables of the analysis: {}.",
                python_str_list(&cov.targets),
                python_str_list(&unknown),
                python_str_list(&keys)
            )));
        }
        let mut twice: Vec<&str> = cov
            .targets
            .iter()
            .map(String::as_str)
            .filter(|t| covered.contains(t))
            .collect();
        if !twice.is_empty() {
            twice.sort_unstable();
            twice.dedup();
            return Err(SamplingError::value(format!(
                "The variables {} are in two covariances.",
                python_str_list(&twice)
            )));
        }
        covered.extend(cov.targets.iter().map(String::as_str));
        let k = cov.targets.len();
        let rows: Vec<usize> = cov.targets.iter().filter_map(|t| index(t)).collect();
        if cov.correlation {
            for a in 0..k {
                for b in 0..k {
                    r[rows[a] * d + rows[b]] = cov.matrix[a * k + b];
                }
            }
            continue;
        }
        let varying: Vec<&str> = cov
            .targets
            .iter()
            .map(String::as_str)
            .filter(|t| !variables[index(t).unwrap_or(0)].by_scenario.is_empty())
            .collect();
        if !varying.is_empty() {
            return Err(SamplingError::value(format!(
                "The variables {} of the covariance of {} have the marginals of its scenarios, \
                 whose variances differ; give a correlation instead.",
                python_str_list(&varying),
                python_str_list(&cov.targets)
            )));
        }
        let moments = rows
            .iter()
            .enumerate()
            .map(|(a, &row)| {
                let unit = cov.units.as_ref().and_then(|units| units[a].as_deref());
                moments(&variables[row], unit)
            })
            .collect::<Result<Vec<_>>>()?;
        if moments.iter().any(|(family, _, _)| *family != moments[0].0) {
            return Err(SamplingError::value(format!(
                "The covariance of {} mixes normal and log-normal marginals; give a correlation \
                 instead.",
                python_str_list(&cov.targets)
            )));
        }
        let family = moments[0].0;
        for (a, &(_, mean, sd)) in moments.iter().enumerate() {
            let expected = if family == "normal" || cov.log {
                python_pow(sd, 2)?
            } else {
                python_pow(mean * libm::sqrt(libm::expm1(python_pow(sd, 2)?)), 2)?
            };
            if cov.log && family == "normal" {
                return Err(SamplingError::value(format!(
                    "The covariance of {} is on the log scale, its marginals are normal.",
                    python_str_list(&cov.targets)
                )));
            }
            let variance = cov.matrix[a * k + a];
            if !is_close(variance, expected, VARIANCE_RTOL) {
                return Err(SamplingError::value(format!(
                    "The variance {} of '{}' in the covariance differs from the variance {} of \
                     its marginal (the standard deviation of the distribution); the marginals \
                     define the variances.",
                    python_format_g(variance, 6),
                    cov.targets[a],
                    python_format_g(expected, 6)
                )));
            }
        }
        let scale = if cov.log { "log" } else { "linear" };
        let marginals = moments
            .iter()
            .map(|&(family, mean, sd)| sbmlsim_stats::binding::marginal(family, mean, sd, scale))
            .collect::<std::result::Result<Vec<Marginal>, _>>()?;
        for a in 0..k {
            for b in 0..k {
                if a != b {
                    r[rows[a] * d + rows[b]] = correlation::normal_score_rho(
                        cov.matrix[a * k + b],
                        marginals[a],
                        marginals[b],
                    )?;
                }
            }
        }
    }
    let mut symmetric = vec![0.0; d * d];
    for i in 0..d {
        for j in 0..d {
            symmetric[i * d + j] = (r[i * d + j] + r[j * d + i]) / 2.0;
        }
    }
    correlation::validate(&symmetric, &[d, d], &keys, true, None)?;
    Ok(symmetric)
}

impl Propagation {
    /// The propagation of a request, checked as sbmlsim checks a `Propagation`, see the module.
    ///
    /// # Errors
    ///
    /// The `ValueError` of sbmlsim of a request it refuses, with its message (a number of draws,
    /// a block size, `n_start` or `n_max` which is not positive, a block size without `n`, a
    /// Latin hypercube of an adaptive number of draws, no variables, a hypothesis of an unknown
    /// scenario or which is not valid, a covariance which does not fit the marginals), and a
    /// `TypeError` of a field the request does not have or of a value of another type.
    pub fn open(request: &Datum) -> Result<Self> {
        let definitions = match request {
            Datum::Map(entries) => units_of(field(entries, "unit_definitions"))?,
            _ => Vec::new(),
        };
        with_units(&definitions, || Self::open_in_units(request))
    }

    /// The propagation of a request, its units of the host defined, see [`Propagation::open`].
    fn open_in_units(request: &Datum) -> Result<Self> {
        let Datum::Map(entries) = request else {
            return Err(SamplingError::r#type(format!(
                "A request of {PROPAGATION_CONTRACT} is a dictionary, not {}.",
                request.repr()
            )));
        };
        if let Some((key, _)) = entries
            .iter()
            .find(|(key, _)| !FIELDS.contains(&key.as_str()))
        {
            return Err(SamplingError::r#type(format!(
                "A request of {PROPAGATION_CONTRACT} has no field {}.",
                python_str_repr(key)
            )));
        }
        if let Some(contract) = text(field(entries, "contract"), "contract")?
            && contract != PROPAGATION_CONTRACT
        {
            return Err(SamplingError::value(format!(
                "The contract {} is not '{PROPAGATION_CONTRACT}'.",
                python_str_repr(&contract)
            )));
        }
        let scenarios = texts(field(entries, "scenarios"), "scenarios")?.unwrap_or_default();
        if scenarios.is_empty() {
            return Err(SamplingError::value(
                "A propagation needs a scenario, the name of a simulation.",
            ));
        }
        if let Some(twice) = scenarios
            .iter()
            .enumerate()
            .find(|(k, s)| scenarios[..*k].contains(s))
        {
            return Err(SamplingError::value(format!(
                "The scenario '{}' is given twice.",
                twice.1
            )));
        }
        let hypotheses = items(field(entries, "hypotheses"), "hypotheses")?
            .iter()
            .map(hypothesis)
            .collect::<Result<Vec<_>>>()?;
        let design_name = match text(field(entries, "design"), "design")? {
            None if hypotheses.is_empty() => "sobol",
            None => "random",
            Some(name) => match DESIGNS.iter().find(|d| **d == name) {
                Some(design) => design,
                None => {
                    return Err(SamplingError::value(format!(
                        "The design {} is none of 'sobol', 'lhs' and 'random'.",
                        python_str_repr(&name)
                    )));
                }
            },
        };
        let design = match design_name {
            "sobol" => Design::Sobol,
            "lhs" => Design::Lhs,
            _ => Design::Random,
        };
        let n = integer(field(entries, "n"), "number of draws `n`")?;
        let n_start =
            integer(field(entries, "n_start"), "first round `n_start`")?.unwrap_or(N_START);
        let n_max = integer(field(entries, "n_max"), "most draws `n_max`")?.unwrap_or(N_MAX);
        let block_size = integer(field(entries, "block_size"), "block size")?;
        if let Some(n) = n
            && n < 1
        {
            return Err(SamplingError::value(format!(
                "The number of draws `n` {n} must be positive."
            )));
        }
        if n_start < 1 {
            return Err(SamplingError::value(format!(
                "The first round `n_start` {n_start} must be positive."
            )));
        }
        if n_max < 1 {
            return Err(SamplingError::value(format!(
                "The most draws `n_max` {n_max} must be positive."
            )));
        }
        if n.is_none() && design == Design::Lhs {
            return Err(SamplingError::value(
                "A Latin hypercube has no continuation, its points of more draws are another \
                 hypercube: give the number of draws `n`, or use 'sobol' or 'random' for the \
                 adaptive number of draws.",
            ));
        }
        if let Some(size) = block_size {
            if size < 1 {
                return Err(SamplingError::value(format!(
                    "The block size {size} must be positive."
                )));
            }
            if n.is_none() {
                return Err(SamplingError::value(
                    "A block size needs the number of draws `n`: the blocks of the adaptive \
                     number of draws are its rounds.",
                ));
            }
        }
        for h in &hypotheses {
            let named: Vec<&String> = match (&h.contrast, &h.scenario) {
                (Some((a, b)), _) => vec![a, b],
                (None, Some(s)) => vec![s],
                (None, None) => vec![],
            };
            let unknown: Vec<&str> = named
                .into_iter()
                .filter(|s| !scenarios.contains(s))
                .map(String::as_str)
                .collect();
            if !unknown.is_empty() {
                return Err(SamplingError::value(format!(
                    "The hypothesis about '{}' names the scenarios {}, which are none of {}.",
                    h.output,
                    python_str_list(&unknown),
                    python_str_list(&scenarios)
                )));
            }
            if h.contrast.is_none() && h.scenario.is_none() && scenarios.len() != 1 {
                return Err(SamplingError::value(format!(
                    "The result has the scenarios {}, name one.",
                    python_str_list(&scenarios)
                )));
            }
        }
        let variables = Self::variables(entries, &scenarios)?;
        let covariances = items(field(entries, "covariance"), "covariances")?
            .iter()
            .map(covariance)
            .collect::<Result<Vec<_>>>()?;
        let correlation = normal_score_correlation(&variables, &covariances)?;
        let references = Self::references(entries, &scenarios, &variables)?;
        let adjust = text(field(entries, "adjust"), "adjustment")?.unwrap_or("bonferroni".into());
        if adjust != "bonferroni" && adjust != "none" {
            return Err(SamplingError::value(format!(
                "The adjustment {} is none of 'bonferroni' and 'none'.",
                python_str_repr(&adjust)
            )));
        }
        let rel_tol = float(field(entries, "rel_tol"), "tolerance `rel_tol`")?.unwrap_or(REL_TOL);
        let to_size = |x: i64| usize::try_from(x).unwrap_or(usize::MAX);
        let blocks = match n {
            Some(n) => {
                let (n, size) = (to_size(n), to_size(block_size.unwrap_or(n)));
                (0..n)
                    .step_by(size)
                    .map(|start| Block {
                        start,
                        stop: n.min(start.saturating_add(size)),
                        told: None,
                    })
                    .collect()
            }
            None => vec![Block {
                start: 0,
                stop: to_size(n_start.min(n_max)),
                told: None,
            }],
        };
        Ok(Self {
            scenarios,
            variables,
            covariance: field(entries, "covariance")
                .cloned()
                .unwrap_or(Datum::List(Vec::new())),
            correlation,
            references,
            design,
            design_name,
            seed: seed(field(entries, "seed"))?,
            n: n.map(to_size),
            rel_tol,
            n_max: to_size(n_max),
            outputs: texts(field(entries, "outputs"), "outputs")?,
            hypotheses,
            bonferroni: adjust == "bonferroni",
            units: names(field(entries, "units"), "units of the outputs")?,
            short_units: names(field(entries, "short_units"), "short units of the outputs")?,
            unit_definitions: units_of(field(entries, "unit_definitions"))?,
            blocks,
            asked: 0,
            names: None,
            rounds: Vec::new(),
            done: false,
            warnings: Vec::new(),
            cube: None,
            cube_draws: 0,
        })
    }

    /// The variables of a request.
    fn variables(entries: &[(String, Datum)], scenarios: &[String]) -> Result<Vec<Variable>> {
        const KEYS: [&str; 6] = [
            "key",
            "distribution",
            "by_scenario",
            "targets",
            "kind",
            "source",
        ];
        let mut variables: Vec<Variable> = Vec::new();
        for datum in items(field(entries, "variables"), "variables")? {
            let fields = dict(Some(datum), "fields of a variable")?;
            if let Some((key, _)) = fields.iter().find(|(key, _)| !KEYS.contains(&key.as_str())) {
                return Err(SamplingError::r#type(format!(
                    "A variable has no field {}.",
                    python_str_repr(key)
                )));
            }
            let key = text(field(fields, "key"), "key of a variable")?
                .ok_or_else(|| SamplingError::r#type("A variable needs its key."))?;
            if variables.iter().any(|v| v.key == key) {
                return Err(SamplingError::value(format!(
                    "The variable '{key}' is given twice."
                )));
            }
            let distribution =
                Distribution::from_datum(field(fields, "distribution").ok_or_else(|| {
                    SamplingError::r#type(format!("The variable '{key}' needs its distribution."))
                })?)?;
            let by_scenario = dict(
                field(fields, "by_scenario"),
                "distributions of the scenarios of a variable",
            )?
            .iter()
            .map(|(scenario, d)| {
                if !scenarios.contains(scenario) {
                    return Err(SamplingError::value(format!(
                        "The variable '{key}' has a distribution of the scenario '{scenario}', \
                         which is none of {}.",
                        python_str_list(scenarios)
                    )));
                }
                Ok((scenario.clone(), Distribution::from_datum(d)?))
            })
            .collect::<Result<Vec<_>>>()?;
            variables.push(Variable {
                key,
                distribution,
                by_scenario,
                datum: datum.clone(),
            });
        }
        if variables.is_empty() {
            return Err(SamplingError::value(
                "The analysis has no uncertain values: declare inputs as `Uncertain` or give \
                 parameters with their distributions.",
            ));
        }
        Ok(variables)
    }

    /// The references of the relative distributions, by scenario and variable.
    fn references(
        entries: &[(String, Datum)],
        scenarios: &[String],
        variables: &[Variable],
    ) -> Result<Vec<Vec<Option<Number>>>> {
        let given = dict(field(entries, "references"), "references")?;
        if let Some((scenario, _)) = given.iter().find(|(s, _)| !scenarios.contains(s)) {
            return Err(SamplingError::value(format!(
                "The references of the scenario '{scenario}' are of none of {}.",
                python_str_list(scenarios)
            )));
        }
        scenarios
            .iter()
            .map(|scenario| {
                let of = dict(
                    given.iter().find(|(s, _)| s == scenario).map(|(_, d)| d),
                    "references of a scenario",
                )?;
                let mut missing = Vec::new();
                let references = variables
                    .iter()
                    .map(|v| {
                        let reference = match field(of, &v.key) {
                            Some(datum) => Number::from_datum(datum)?,
                            None => None,
                        };
                        if reference.is_none() && v.marginal(scenario).is_relative() {
                            missing.push(v.key.as_str());
                        }
                        Ok(reference)
                    })
                    .collect::<Result<Vec<_>>>()?;
                if !missing.is_empty() {
                    return Err(SamplingError::value(format!(
                        "The variables {} are relative to the references of their targets: give \
                         their references of the scenario '{scenario}'.",
                        python_str_list(&missing)
                    )));
                }
                Ok(references)
            })
            .collect()
    }

    /// The position `(block, scenario)` of the next ask, `None` if the next block is not known
    /// before a tell or there is none.
    fn next_position(&self) -> Option<(usize, usize)> {
        let s = self.scenarios.len();
        let block = self.asked / s;
        (block < self.blocks.len()).then_some((block, self.asked % s))
    }

    /// Whether every scenario of a block was asked for.
    fn is_asked(&self, block: usize) -> bool {
        self.asked >= (block + 1) * self.scenarios.len()
    }

    /// The next ask, see [`Ask`].
    ///
    /// # Errors
    ///
    /// The errors of the draws: of a correlation of the normal scores, of a distribution (its
    /// `ValueError` named by the key of the variable, `'ka': ...`) and of the points.
    pub fn ask(&mut self) -> Result<Ask> {
        let definitions = self.unit_definitions.clone();
        with_units(&definitions, || self.ask_in_units())
    }

    /// [`Propagation::ask`] with the units of the host defined.
    fn ask_in_units(&mut self) -> Result<Ask> {
        if let Some((block, scenario)) = self.next_position() {
            let draws = self.draws(block, scenario)?;
            self.asked += 1;
            return Ok(Ask::Draws(draws));
        }
        let pending: Vec<(usize, usize)> = self
            .blocks
            .iter()
            .filter(|b| b.told.is_none())
            .map(|b| (b.start, b.stop))
            .collect();
        Ok(if pending.is_empty() {
            Ask::Done
        } else {
            Ask::Pending(pending)
        })
    }

    /// The points of the unit cube of the draws `start..stop` after the copula, row-major: of
    /// `n` the rows of the `n` points drawn once, so a Latin hypercube is one hypercube in
    /// every block, else the points of the continued sequence.
    fn points(&mut self, start: usize, stop: usize) -> Result<Vec<f64>> {
        let d = self.variables.len();
        if let Some(n) = self.n {
            if self.cube.is_none() {
                let mut cube = draws::unit_points(d, n, self.design, self.seed, 0)?;
                draws::copula(&mut cube, n, d, &self.correlation)?;
                self.cube = Some(cube);
                self.cube_draws += 1;
            }
            let cube = self.cube.as_ref().expect("the cube was drawn");
            return Ok(cube[start * d..stop * d].to_vec());
        }
        let mut points = draws::unit_points(d, stop - start, self.design, self.seed, start as u64)?;
        draws::copula(&mut points, stop - start, d, &self.correlation)?;
        Ok(points)
    }

    /// The draws of a block of a scenario, `_draws` of sbmlsim.
    fn draws(&mut self, block: usize, scenario: usize) -> Result<Draws> {
        let (start, stop) = (self.blocks[block].start, self.blocks[block].stop);
        let points = self.points(start, stop)?;
        let d = self.variables.len();
        let name = &self.scenarios[scenario];
        let values = self
            .variables
            .iter()
            .enumerate()
            .map(|(k, variable)| {
                let column: Vec<f64> = points.iter().skip(k).step_by(d).copied().collect();
                let reference = self.references[scenario][k].as_ref();
                let values = variable
                    .marginal(name)
                    .ppf(&column, reference)
                    .map_err(|error| match error.kind {
                        ErrorKind::Value => {
                            SamplingError::value(format!("'{}': {}", variable.key, error.message))
                        }
                        _ => error,
                    })?;
                Ok((variable.key.clone(), values))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Draws {
            scenario: name.clone(),
            start,
            stop,
            values,
        })
    }

    /// Tells the outputs of a block of draws in every scenario, see the module; a round of the
    /// adaptive number of draws is judged once it is told.
    ///
    /// # Errors
    ///
    /// A block which was not asked for in every scenario or was told already, outputs of an
    /// unknown or a missing scenario, outputs which are not the ones told before or which are
    /// not a value per draw of the block, outputs of the request or of a hypothesis which are
    /// not told (`_check_outputs` of sbmlsim), and the errors of the judgement of a round: an
    /// output of no draw which did not fail or with infinite draws, and no outputs and no
    /// hypotheses.
    pub fn tell(&mut self, start: usize, stop: usize, outputs: &Outputs) -> Result<()> {
        let definitions = self.unit_definitions.clone();
        with_units(&definitions, || self.tell_in_units(start, stop, outputs))
    }

    /// [`Propagation::tell`] with the units of the host defined.
    fn tell_in_units(&mut self, start: usize, stop: usize, outputs: &Outputs) -> Result<()> {
        let index = self
            .blocks
            .iter()
            .position(|b| b.start == start && b.stop == stop)
            .filter(|&k| self.is_asked(k))
            .ok_or_else(|| {
                SamplingError::value(format!(
                    "The draws {start}-{stop} were not asked for in every scenario."
                ))
            })?;
        if self.blocks[index].told.is_some() {
            return Err(SamplingError::value(format!(
                "The draws {start}-{stop} are told already."
            )));
        }
        if let Some((scenario, _)) = outputs
            .iter()
            .find(|(scenario, _)| !self.scenarios.contains(scenario))
        {
            return Err(SamplingError::value(format!(
                "The scenario '{scenario}' is none of {}.",
                python_str_list(&self.scenarios)
            )));
        }
        let mut by_scenario = Vec::with_capacity(self.scenarios.len());
        for scenario in &self.scenarios {
            let found: Vec<_> = outputs.iter().filter(|(s, _)| s == scenario).collect();
            match found.as_slice() {
                [(_, outputs)] => by_scenario.push(outputs),
                [] => {
                    return Err(SamplingError::value(format!(
                        "The outputs of the scenario '{scenario}' of the draws {start}-{stop} are \
                         not told."
                    )));
                }
                _ => {
                    return Err(SamplingError::value(format!(
                        "The outputs of the scenario '{scenario}' are told twice."
                    )));
                }
            }
        }
        let names: Vec<String> = match &self.names {
            Some(names) => names.clone(),
            None => by_scenario[0]
                .iter()
                .map(|(name, _)| name.clone())
                .collect(),
        };
        let mut told = Vec::with_capacity(self.scenarios.len());
        for (scenario, outputs) in self.scenarios.iter().zip(&by_scenario) {
            let mut sorted: Vec<&str> = outputs.iter().map(|(n, _)| n.as_str()).collect();
            let mut expected: Vec<&str> = names.iter().map(String::as_str).collect();
            sorted.sort_unstable();
            expected.sort_unstable();
            if sorted != expected {
                return Err(SamplingError::value(format!(
                    "The scenario '{scenario}' has the outputs {}, not {}.",
                    python_str_list(&sorted),
                    python_str_list(&expected)
                )));
            }
            let mut values = Vec::with_capacity(names.len());
            for name in &names {
                let (_, v) = outputs
                    .iter()
                    .find(|(n, _)| n == name)
                    .expect("the outputs were compared");
                if v.len() != stop - start {
                    return Err(SamplingError::value(format!(
                        "The output '{name}' of the scenario '{scenario}' has {} values for the \
                         {} draws {start}-{stop}.",
                        v.len(),
                        stop - start
                    )));
                }
                values.push(v.clone());
            }
            told.push(values);
        }
        if self.names.is_none() {
            let mut known: Vec<&str> = names.iter().map(String::as_str).collect();
            known.sort_unstable();
            if let Some(outputs) = &self.outputs {
                let unknown: Vec<&str> = outputs
                    .iter()
                    .map(String::as_str)
                    .filter(|o| !names.iter().any(|n| n == o))
                    .collect();
                if !unknown.is_empty() {
                    return Err(SamplingError::value(format!(
                        "The outputs {} are no variables of the result: {}.",
                        python_str_list(&unknown),
                        python_str_list(&known)
                    )));
                }
            }
            if let Some(h) = self.hypotheses.iter().find(|h| !names.contains(&h.output)) {
                return Err(SamplingError::value(format!(
                    "The output '{}' is none of {}.",
                    h.output,
                    python_str_list(&known)
                )));
            }
        }
        // the outputs of a first tell are the outputs of the propagation once it is kept
        let first = self.names.is_none();
        self.names = Some(names);
        self.blocks[index].told = Some(told);
        if self.n.is_none() && index + 1 == self.blocks.len() && !self.done {
            match self.judge(stop) {
                Ok(round) => self.next_round(round),
                Err(error) => {
                    // a refused tell is not kept: its block and its outputs
                    self.blocks[index].told = None;
                    if first {
                        self.names = None;
                    }
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    /// Keeps a judged round and plans the next one, `run` of sbmlsim: the draws doubled up to
    /// `n_max`, a warning at `n_max` without convergence.
    fn next_round(&mut self, round: Round) {
        let total = round.n;
        let converged = round.converged;
        let (undecided, precision) = (round.undecided, round.precision);
        self.rounds.push(round);
        if converged {
            self.done = true;
            return;
        }
        if total >= self.n_max {
            self.warnings.push(format!(
                "The propagation reached {total} draws without its tolerance {} or with {} \
                 undecided hypotheses, the largest half width of an interval is {} standard \
                 deviations.",
                python_repr(self.rel_tol),
                undecided.unwrap_or(0),
                precision.map_or("None".to_owned(), python_repr)
            ));
            self.done = true;
            return;
        }
        self.blocks.push(Block {
            start: total,
            stop: total + total.min(self.n_max - total),
            told: None,
        });
    }

    /// The number of blocks told from the first draw on without a gap.
    fn told_blocks(&self) -> Result<usize> {
        let k = self.blocks.iter().take_while(|b| b.told.is_some()).count();
        if k == 0 {
            return Err(SamplingError::value(
                "No draws of the propagation are told yet.",
            ));
        }
        if let Some(b) = self.blocks[k..].iter().find(|b| b.told.is_some()) {
            let gap = &self.blocks[k];
            return Err(SamplingError::value(format!(
                "The draws {}-{} are told, the draws {}-{} before them are not.",
                b.start, b.stop, gap.start, gap.stop
            )));
        }
        Ok(k)
    }

    /// The values of an output of a scenario over the first `blocks` blocks.
    fn values(&self, scenario: usize, output: &str, blocks: usize) -> Result<Vec<f64>> {
        let names = self.names.as_deref().unwrap_or_default();
        let Some(o) = names.iter().position(|n| n == output) else {
            let mut known: Vec<&str> = names.iter().map(String::as_str).collect();
            known.sort_unstable();
            return Err(SamplingError::value(format!(
                "The output '{output}' is none of {}.",
                python_str_list(&known)
            )));
        };
        Ok(self.blocks[..blocks]
            .iter()
            .flat_map(|b| {
                b.told.as_ref().expect("a told block")[scenario][o]
                    .iter()
                    .copied()
            })
            .collect())
    }

    /// The short unit of an output for the statements.
    fn short_unit(&self, output: &str) -> &str {
        fn find<'a>(map: &'a [(String, String)], output: &str) -> Option<&'a str> {
            map.iter()
                .find(|(name, _)| name == output)
                .map(|(_, unit)| unit.as_str())
        }
        find(&self.short_units, output)
            .or_else(|| find(&self.units, output))
            .unwrap_or("")
    }

    /// The statement of a hypothesis about the first `blocks` blocks at a level, `evaluate`
    /// of `Hypothesis` on `hypothesis_values` and `probability` of sbmlsim.
    fn statement(&self, h: &Hypothesis, level: f64, blocks: usize) -> Result<Statement> {
        let scenario = |name: &str| {
            self.scenarios
                .iter()
                .position(|s| s == name)
                .expect("a scenario of the request")
        };
        let (name, values, unit) = match (&h.contrast, &h.scenario) {
            (Some((a, b)), _) => {
                let x = self.values(scenario(a), &h.output, blocks)?;
                let y = self.values(scenario(b), &h.output, blocks)?;
                if h.ratio {
                    (
                        format!("{}:{a}/{b}", h.output),
                        x.iter().zip(&y).map(|(x, y)| x / y).collect::<Vec<_>>(),
                        "",
                    )
                } else {
                    (
                        format!("{}:{a}-{b}", h.output),
                        x.iter().zip(&y).map(|(x, y)| x - y).collect(),
                        self.short_unit(&h.output),
                    )
                }
            }
            (None, Some(s)) => (
                format!("{}:{s}", h.output),
                self.values(scenario(s), &h.output, blocks)?,
                self.short_unit(&h.output),
            ),
            (None, None) => (
                h.output.clone(),
                self.values(0, &h.output, blocks)?,
                self.short_unit(&h.output),
            ),
        };
        let valid: Vec<f64> = values.iter().copied().filter(|x| !x.is_nan()).collect();
        if valid.is_empty() {
            return Err(SamplingError::value(format!(
                "The output '{name}' has no draw which did not fail."
            )));
        }
        let shown = if unit.is_empty() {
            String::new()
        } else {
            format!(" {unit}")
        };
        let g = |x: f64| python_format_g(x, 6);
        let (satisfied, mut text): (Vec<bool>, String) = match h.test {
            Test::Greater(bound) => (
                valid.iter().map(|&x| x > bound).collect(),
                format!("{name} > {}{shown}", g(bound)),
            ),
            Test::Less(bound) => (
                valid.iter().map(|&x| x < bound).collect(),
                format!("{name} < {}{shown}", g(bound)),
            ),
            Test::Between(low, high) => (
                valid.iter().map(|&x| x >= low && x <= high).collect(),
                format!("{} <= {name} <= {}{shown}", g(low), g(high)),
            ),
        };
        if let Some(p0) = h.at_least {
            text = format!("P({text}) >= {}", g(p0));
        }
        Statement::of(
            text,
            satisfied,
            values.len() - valid.len(),
            h.at_least,
            h.margin,
            level,
        )
    }

    /// The number of hypotheses with a threshold, the family of the decisions.
    fn family(&self) -> usize {
        self.hypotheses
            .iter()
            .filter(|h| h.at_least.is_some())
            .count()
    }

    /// The level of a statement with a threshold in a family of `m`, `family_level`.
    fn family_level(&self, level: f64, m: usize) -> f64 {
        if self.bonferroni {
            testing::family_level(level, i64::try_from(m).unwrap_or(i64::MAX))
        } else {
            level
        }
    }

    /// Judges the draws of a round, `_judge` of sbmlsim.
    fn judge(&self, total: usize) -> Result<Round> {
        let blocks = self.blocks.len();
        let names: Vec<String> = match &self.outputs {
            Some(outputs) => outputs.clone(),
            None if self.hypotheses.is_empty() => self.names.clone().unwrap_or_default(),
            None => Vec::new(),
        };
        if names.is_empty() && self.hypotheses.is_empty() {
            return Err(SamplingError::value(
                "The adaptive propagation needs outputs which are a value per simulation, e.g. \
                 of a `PK` observable, or hypotheses; give `outputs`, `hypotheses` or `n`.",
            ));
        }
        let mut checks = Vec::new();
        for (s, scenario) in self.scenarios.iter().enumerate() {
            for name in &names {
                let values = self.values(s, name, blocks)?;
                if values.iter().all(|x| x.is_nan()) {
                    return Err(SamplingError::value(format!(
                        "The output '{name}' of the scenario '{scenario}' has no draw which did \
                         not fail, see the attribute 'errors' of its result."
                    )));
                }
                if values.iter().any(|x| x.is_infinite()) {
                    return Err(SamplingError::value(format!(
                        "The output '{name}' of the scenario '{scenario}' has infinite draws, \
                         whose mean and standard deviation the adaptive stopping cannot judge: \
                         give `n` or hypotheses about it."
                    )));
                }
                let (ok, precision) = precise(&values, self.rel_tol)?;
                checks.push(Check {
                    scenario: scenario.clone(),
                    output: name.clone(),
                    precise: ok,
                    precision,
                });
            }
        }
        let m = self.family();
        let mut decisions = Vec::new();
        for h in &self.hypotheses {
            let level = if h.at_least.is_some() {
                self.family_level(h.level, m)
            } else {
                h.level
            };
            let statement = self.statement(h, level, blocks)?;
            decisions.push(RoundDecision {
                hypothesis: statement.hypothesis,
                decision: statement.decision,
                k: statement.k,
                n: statement.n,
                n_failed: statement.n_failed,
                level,
            });
        }
        let undecided = decisions
            .iter()
            .filter(|d| d.decision == "undecided")
            .count();
        let precisions: Vec<f64> = checks.iter().map(|c| c.precision).collect();
        Ok(Round {
            n: total,
            converged: checks.iter().all(|c| c.precise) && undecided == 0,
            precision: (!precisions.is_empty()).then(|| python_max_of(&precisions)),
            undecided: (!self.hypotheses.is_empty()).then_some(undecided),
            checks,
            decisions,
        })
    }

    /// The summaries of outputs with their Monte Carlo errors, `UncertaintyResult.summary` of
    /// sbmlsim: a row per scenario and output, of the draws told from the first one on.
    ///
    /// `outputs` are the outputs, every output told by default (in the order of the first
    /// tell); `quantiles` the probabilities of the quantiles and `level` the level of their
    /// distribution-free intervals.
    ///
    /// # Errors
    ///
    /// No draws told, a gap in the draws told, an output which is not told and the errors of
    /// the statistics.
    pub fn summary(
        &self,
        outputs: Option<&[String]>,
        quantiles: &[f64],
        level: f64,
    ) -> Result<Vec<SummaryRow>> {
        with_units(&self.unit_definitions, || {
            self.summary_in_units(outputs, quantiles, level)
        })
    }

    /// [`Propagation::summary`] with the units of the host defined.
    fn summary_in_units(
        &self,
        outputs: Option<&[String]>,
        quantiles: &[f64],
        level: f64,
    ) -> Result<Vec<SummaryRow>> {
        let blocks = self.told_blocks()?;
        let names: Vec<String> = match outputs {
            Some(outputs) => outputs.to_vec(),
            None => self.names.clone().unwrap_or_default(),
        };
        let mut rows = Vec::new();
        for (s, scenario) in self.scenarios.iter().enumerate() {
            for output in &names {
                let values = self.values(s, output, blocks)?;
                let (mean, mean_error, n) = mean_se(&values);
                let (sd, sd_error, _) = sd_se(&values)?;
                let quantiles = quantiles
                    .iter()
                    .map(|&q| {
                        let (estimate, low, high, _) = quantile_ci(&values, q, level)?;
                        Ok((q, estimate, low, high))
                    })
                    .collect::<Result<Vec<_>>>()?;
                rows.push(SummaryRow {
                    scenario: scenario.clone(),
                    output: output.clone(),
                    unit: self
                        .units
                        .iter()
                        .find(|(name, _)| name == output)
                        .map(|(_, unit)| unit.clone())
                        .unwrap_or_default(),
                    n,
                    n_failed: values.len() - n,
                    mean,
                    mean_se: mean_error,
                    sd,
                    sd_se: sd_error,
                    quantiles,
                });
            }
        }
        Ok(rows)
    }

    /// The report of the hypotheses of the request on the draws told from the first one on,
    /// `UncertaintyResult.test(hypotheses, adjust).table()` of sbmlsim: every statement at the
    /// level of its hypothesis, adjusted to the level of Bonferroni of its report. No rows
    /// without hypotheses.
    ///
    /// # Errors
    ///
    /// No draws told, a gap in the draws told, an output of no draw which did not fail, and
    /// the errors of the statements.
    pub fn report(&self) -> Result<Vec<ReportRow>> {
        let definitions = self.unit_definitions.clone();
        with_units(&definitions, || self.report_in_units())
    }

    /// [`Propagation::report`] with the units of the host defined.
    fn report_in_units(&self) -> Result<Vec<ReportRow>> {
        if self.hypotheses.is_empty() {
            return Ok(Vec::new());
        }
        let blocks = self.told_blocks()?;
        let m = self.family();
        let adjust = self.bonferroni && m > 1;
        let factor = if self.bonferroni { m } else { 1 };
        let mut rows = Vec::new();
        for h in &self.hypotheses {
            let test = self.statement(h, h.level, blocks)?;
            let result = if adjust && test.threshold.is_some() {
                test.at_level(self.family_level(test.level, m))?
            } else {
                test.clone()
            };
            #[allow(clippy::cast_precision_loss)]
            let p_adjusted = python_min(1.0, factor as f64 * result.p_value());
            rows.push(ReportRow {
                hypothesis: test.hypothesis.clone(),
                estimate: test.estimate,
                low: result.low,
                high: result.high,
                n: test.n,
                n_failed: test.n_failed,
                threshold: test.threshold,
                level: result.level,
                p_value: result.p_value(),
                p_adjusted,
                decision: result.decision,
                n_decided: result.n_decided,
                n_needed: result.n_needed,
            });
        }
        Ok(rows)
    }

    /// The record of the propagation, the `record` of sbmlsim's `UncertaintyResult`: the seed,
    /// the design, the number of draws, the tolerance (`None` of `n`), the history of the
    /// rounds, the variables and the covariances as the request gives them, the scenarios, the
    /// hypotheses and the adjustment.
    #[must_use]
    pub fn record(&self) -> Datum {
        Datum::Map(vec![
            ("seed".into(), Datum::Int(i128::from(self.seed))),
            ("design".into(), Datum::Text(self.design_name.to_owned())),
            ("n".into(), int(self.n())),
            (
                "rel_tol".into(),
                if self.n.is_none() {
                    Datum::Float(self.rel_tol)
                } else {
                    Datum::Null
                },
            ),
            (
                "history".into(),
                Datum::List(self.rounds.iter().map(Round::history).collect()),
            ),
            (
                "variables".into(),
                Datum::List(self.variables.iter().map(|v| v.datum.clone()).collect()),
            ),
            ("covariance".into(), self.covariance.clone()),
            (
                "scenarios".into(),
                Datum::List(self.scenarios.iter().cloned().map(Datum::Text).collect()),
            ),
            (
                "hypotheses".into(),
                Datum::List(self.hypotheses.iter().map(|h| h.datum.clone()).collect()),
            ),
            (
                "adjust".into(),
                Datum::Text(
                    if self.bonferroni {
                        "bonferroni"
                    } else {
                        "none"
                    }
                    .to_owned(),
                ),
            ),
        ])
    }

    /// The number of draws: of the last block planned, `n` or the draws of the last round.
    #[must_use]
    pub fn n(&self) -> usize {
        self.blocks.last().map_or(0, |b| b.stop)
    }

    /// The rounds of the adaptive number of draws judged so far.
    #[must_use]
    pub fn rounds(&self) -> &[Round] {
        &self.rounds
    }

    /// The warnings of the propagation, which sbmlsim logs: the most draws reached without
    /// the tolerance or with undecided hypotheses.
    #[must_use]
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The scenarios, in their order.
    #[must_use]
    pub fn scenarios(&self) -> &[String] {
        &self.scenarios
    }

    /// The outputs told, in the order of the first tell; empty before it.
    #[must_use]
    pub fn outputs(&self) -> &[String] {
        self.names.as_deref().unwrap_or_default()
    }

    /// The blocks `(start, stop)` planned so far, in their order.
    #[must_use]
    pub fn blocks(&self) -> Vec<(usize, usize)> {
        self.blocks.iter().map(|b| (b.start, b.stop)).collect()
    }

    /// The number of asks of draws so far.
    #[must_use]
    pub fn asks(&self) -> usize {
        self.asked
    }

    /// The correlation of the normal scores of the variables, row-major in the order of the
    /// variables: `normal_score_correlation` of sbmlsim of the covariances of the request.
    #[must_use]
    pub fn correlation(&self) -> &[f64] {
        &self.correlation
    }

    /// The seed.
    #[must_use]
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// The design, `sobol`, `lhs` or `random`.
    #[must_use]
    pub fn design(&self) -> &'static str {
        self.design_name
    }
}

/// A told block of a replay: its first draw, the draw after its last one and its outputs.
pub type Tell = (usize, usize, Told);

/// The propagation of a request after `asks` asks of draws and the tells, in their order, see
/// the module: every tell is made once its block was asked for in every scenario, the draws of
/// the asks are not drawn again.
///
/// # Errors
///
/// The errors of [`Propagation::open`] and [`Propagation::tell`], more asks than the
/// propagation has before its next tell and a tell of draws which were not asked for.
pub fn replay(request: &Datum, asks: usize, tells: &[Tell]) -> Result<Propagation> {
    let mut propagation = Propagation::open(request)?;
    let mut tells = tells.iter().peekable();
    loop {
        if let Some((start, stop, outputs)) = tells.peek() {
            let asked = propagation
                .blocks
                .iter()
                .position(|b| b.start == *start && b.stop == *stop)
                .is_some_and(|k| propagation.is_asked(k));
            if asked {
                propagation.tell(*start, *stop, outputs)?;
                tells.next();
                continue;
            }
        }
        if propagation.asked < asks {
            if propagation.next_position().is_none() {
                return Err(SamplingError::value(format!(
                    "The replay asks {asks} times, the propagation has {} asks before its next \
                     tell.",
                    propagation.asked
                )));
            }
            propagation.asked += 1;
            continue;
        }
        break;
    }
    if let Some((start, stop, _)) = tells.next() {
        return Err(SamplingError::value(format!(
            "The replay tells the draws {start}-{stop}, which were not asked for in every \
             scenario."
        )));
    }
    Ok(propagation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cube_of_a_given_number_of_draws_is_drawn_once() {
        let request: Datum = serde_json::from_str(
            r#"{"scenarios": ["a", "b"], "seed": 1, "n": 4096, "block_size": 64,
                "variables": [{"key": "k", "distribution": {"type": "Uniform", "lower": 0.0, "upper": 1.0}}]}"#,
        )
        .unwrap();
        let mut propagation = Propagation::open(&request).unwrap();
        let mut asks = 0;
        while let Ask::Draws(_) = propagation.ask().unwrap() {
            asks += 1;
        }
        assert_eq!((asks, propagation.cube_draws), (128, 1));
    }
}
