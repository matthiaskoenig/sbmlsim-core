//! The reductions of a curve: a value of the simulation of a condition which is no value of a
//! column at the row of a measurement but a function of the whole column over the time of the
//! simulation.
//!
//! A curve of a fit reads a column of its condition at the row of every measurement. The data
//! of a study is often a value per simulation instead, the largest concentration of a curve,
//! its mean over a dosing interval, the amount at the end of a collection or a parameter of the
//! non-compartmental analysis of a concentration (the area under the curve, the half-life),
//! and such a value depends on every row of the column and on the times of the rows. A curve
//! with a [`Reduction`] reads that value: every measurement of it is compared with the reduced
//! value of the column, or, for [`Reduction::At`], with the column interpolated at the time of
//! the measurement.
//!
//! The rows of such a curve are not resolved when the problem is built, so its condition may
//! output the steps of the integrator, whose times depend on the parameters: the reduction
//! reads whatever rows the simulation of an evaluation has. That is the output a host keeps for
//! a reduction, since its value depends on the rows it is computed over.
//!
//! The derivative of a reduction in the parameters is the reduction of the forward
//! sensitivities of the column, which the condition carries for the jacobian of the
//! sensitivities ([`crate::JacobianChoice::Sensitivities`]):
//!
//! - [`Reduction::Max`] and [`Reduction::Min`]: the sensitivity of the column at the row the
//!   extremum is at, the first one of a tie. That is the derivative at an extremum which stays
//!   at its row, which is every extremum of a column of the steps of the integrator up to the
//!   resolution of those steps, and the one-sided derivative of an extremum at the end of the
//!   simulation.
//! - [`Reduction::Mean`]: the trapezoid mean of the sensitivities over the same intervals.
//! - [`Reduction::At`]: the sensitivities interpolated with the weights of the value.
//! - [`Reduction::Pk`]: the analysis is no linear function of the column, so its derivative is
//!   the central difference of the analysis along the sensitivity of every parameter,
//!   `(P(c + h s) - P(c - h s)) / 2h`, of the column `c` and its sensitivity `s`, with a step
//!   `h` which moves the column by [`PK_STEP`] of its largest value. The analysis of a column is
//!   cheap against a simulation, so this is two analyses per parameter and no simulation, where
//!   a difference quotient of the condition would be one simulation per parameter.
//!
//! Every time a reduction reads is the time of the table plus its `time_shift`: a host whose
//! simulation runs on the time of its plan and whose data is on a shifted axis computes the
//! reduction on the shifted times, and so does the engine.

use pkpdutils_core::pkpdutils_abi::{AnalysisResult, Batch, NcaOptions, TerminalMethod};
use sbmlsim_timecourse::{Weight, grid_weights, kept_rows, padded_length};
use serde::{Deserialize, Serialize};

/// The relative size of the move of a column the derivative of a [`Reduction::Pk`] is the
/// central difference over: the step along the sensitivity of a parameter is chosen so that
/// the largest change of the column is this share of its largest absolute value.
///
/// The analysis is a piecewise smooth function of the column (the point of the maximum, the
/// points of the terminal regression), so the step is small enough that a move of the column
/// changes none of those choices and large enough that its rounding does not swamp the
/// difference.
pub const PK_STEP: f64 = 1e-6;

/// The factor of a reduction which does not give one.
fn one() -> f64 {
    1.0
}

/// How a curve reads a value of the whole column of its condition, see the module.
///
/// The value of every kind is multiplied by its `factor`, e.g. the factor of a declared unit
/// of a host, after it is reduced: `max(c) * factor`, which is the value a host computes when
/// it converts the value of a formula into the unit of its observable.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reduction {
    /// The largest value of the column over the rows of a finite time, ignoring `NaN`.
    Max {
        /// What the reduced value is multiplied by, one when it is absent.
        #[serde(default = "one")]
        factor: f64,
    },
    /// The smallest value of the column over the rows of a finite time, ignoring `NaN`.
    Min {
        /// What the reduced value is multiplied by, one when it is absent.
        #[serde(default = "one")]
        factor: f64,
    },
    /// The mean of the column over the time: the trapezoid integral of the column over its
    /// rows of a finite time, divided by the time between the first and the last of them; the
    /// value of the last row for a simulation of one time point. The two rows of the states
    /// before and after a change at its time are an interval without time, which adds nothing.
    Mean {
        /// What the reduced value is multiplied by, one when it is absent.
        #[serde(default = "one")]
        factor: f64,
        /// What is added to the time of every row, zero when it is absent.
        #[serde(default)]
        time_shift: f64,
    },
    /// The column interpolated linearly at the time of every measurement of the curve, its
    /// `times`, with the rule of the jumps of sbmlsim (`grid_weights` of
    /// `sbmlsim.result.timecourse`): the rows of a time which appears twice, at a change or
    /// at an event, are a jump, and a time of a measurement before a jump is interpolated
    /// toward the state before it, a time at a jump sees the state after it, unless its flag
    /// of `before` says it reads the state before it. A time outside of the rows of the
    /// simulation has no value (`NaN`).
    At {
        /// What the interpolated value is multiplied by, one when it is absent.
        #[serde(default = "one")]
        factor: f64,
        /// What is added to the time of every row, zero when it is absent.
        #[serde(default)]
        time_shift: f64,
        /// The resolution of the time: rows at most this far apart after a jump are a chain
        /// of jumps, see `grid_weights`; zero when it is absent, which makes a time which
        /// appears twice the only jump.
        #[serde(default)]
        tolerance: f64,
        /// The times of the changes of the condition after its start, in the time of the
        /// reduction; none when it is absent.
        #[serde(default)]
        changes: Vec<f64>,
        /// Whether the measurement at a jump reads the state before it, one flag per time;
        /// every measurement reads the state after a jump when it is absent.
        #[serde(default)]
        before: Option<Vec<bool>>,
    },
    /// A parameter of the non-compartmental analysis of the column, the analysis of
    /// pkpdutils (`pkpdutils_core`).
    Pk(Box<PkReduction>),
    /// A formula of columns and of reductions of columns, see [`FormulaReduction`]; the
    /// column of the curve is none of its arguments unless an argument names it.
    Formula(Box<FormulaReduction>),
    /// A value of a function of the host (sbmlsim's `Custom` observable), which the host
    /// answers at every evaluation, see [`HostReduction`].
    Host(Box<HostReduction>),
}

/// A value of a function of the host, sbmlsim's `Custom` observable `function(time, values)`,
/// whose value at every evaluation the host computes: the engine asks it with the time and
/// the columns of the simulation of the condition, in the shapes of the round of the
/// observables of a scan ([`sbmlsim_abi::HostObservables`], answered by
/// [`sbmlsim_abi::HostObserved`]), and compares every measurement with the answer. The core
/// computes nothing of the function: a native host gives the problem a function which answers
/// the question ([`crate::Problem::with_host`]), a host which simulates itself answers it in a
/// round of its own ([`crate::Ask::Observe`]).
///
/// The point of the question of a condition has the finite time points of its table, plus the
/// `time_shift`, and the values of every symbol of the observables of the host of its curves at
/// them; the host answers every observable of the question at every point, a value which it
/// does not answer, or answers with an error, at a point a curve reads fails that curve, whose
/// residuals are [`crate::FAILED_RESIDUAL`] as the ones of a failed integration.
///
/// The jacobian of such a curve is the one of the finite differences: a request of the
/// sensitivities of a fit with a curve of the host is refused, since the derivative of the
/// function is the host's and not the engine's.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HostReduction {
    /// The id of the observable of the host, which the question names.
    pub observable: String,
    /// The symbols the function reads, the names of the columns of the question.
    pub symbols: Vec<String>,
    /// The column of the condition of every symbol, which the condition selects.
    pub columns: Vec<String>,
    /// What the value is multiplied by, one when it is absent.
    #[serde(default = "one")]
    pub factor: f64,
    /// What is added to the time of every row of the question, zero when it is absent.
    #[serde(default)]
    pub time_shift: f64,
    /// The interpolation of a timecourse of the host, a value per time point, at the times of
    /// the curve, as [`Reduction::At`] interpolates a column; `None` for a value per
    /// simulation, one number, which every measurement is compared with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Interpolation>,
}

impl HostReduction {
    /// Checks the reduction of a curve of `values` measurements at `times`.
    fn check(&self, times: &[f64], values: usize) -> Result<(), String> {
        if self.observable.is_empty() {
            return Err("reduces by an observable of the host without an id".to_string());
        }
        if self.symbols.len() != self.columns.len() {
            return Err(format!(
                "reads {} symbols of the host and {} columns",
                self.symbols.len(),
                self.columns.len()
            ));
        }
        match &self.at {
            None if !times.is_empty() => Err(
                "is a value per simulation of the host and has times: the measurements of such \
                 a reduction have none"
                    .to_string(),
            ),
            None => Ok(()),
            Some(at) if at.over.is_some() => Err(
                "interpolates a timecourse of the host over a column, which it reads at the \
                 times of its rows only"
                    .to_string(),
            ),
            Some(at) => at.at(self.factor).check(times, values),
        }
    }

    /// The value of every measurement of a curve from the answer of the host at a point: the
    /// one value of a value per simulation, or the value per time point of a timecourse at
    /// the finite rows `time` of the point (in the time of the reduction), interpolated at the
    /// times of the curve; with the factor applied. `None` for an answer which does not fit,
    /// one value of a value per simulation or one per time point of a timecourse.
    pub(crate) fn values(
        &self,
        answer: &[f64],
        time: &[f64],
        grid: &[f64],
        n: usize,
    ) -> Option<Vec<f64>> {
        let scaled = |value: f64| {
            if self.factor == 1.0 {
                value
            } else {
                value * self.factor
            }
        };
        match &self.at {
            None => (answer.len() == 1).then(|| vec![scaled(answer[0]); n]),
            Some(at) => {
                if answer.len() != time.len() {
                    return None;
                }
                let column = Column {
                    times: time.to_vec(),
                    shift: 0.0,
                    values: answer,
                    columns: 1,
                    column: 0,
                };
                at.at(self.factor).values(&column, grid, n).ok()
            }
        }
    }
}

/// A formula of the values a curve reads, see [`crate::formula`]: a value per simulation of
/// reductions of columns (`max(A) - min(A)`), or without [`FormulaReduction::at`] none of
/// them per row, or a timecourse: the formula at every row of the table, the columns at the
/// row and the reductions of the whole column, interpolated at the times of the curve as
/// [`Reduction::At`] interpolates a column (`A / max(A)`).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FormulaReduction {
    /// What the value is multiplied by, one when it is absent.
    #[serde(default = "one")]
    pub factor: f64,
    /// The expression of the arguments.
    pub expression: crate::formula::Expression,
    /// The arguments of the expression, in the order it reads them by.
    pub arguments: Vec<FormulaArgument>,
    /// The interpolation of the formula at every row at the times of the curve; `None` for a
    /// value per simulation, whose arguments are all reductions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Interpolation>,
}

/// An argument of a [`FormulaReduction`]: a column at a row, or the reduction of a column.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FormulaArgument {
    /// The column of the condition, which it selects.
    pub column: String,
    /// The reduction of the column, `max`, `min`, `mean` or `at` (of one time), which is one
    /// value of the simulation; the column at the row when it is absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reduction: Option<Reduction>,
    /// The time an `at` reduces the column at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
    /// The times of the simulation whose rows the reduction of the argument skips, see
    /// [`crate::CurveRequest::skip`]; every row when it is empty, and refused on an argument of
    /// no reduction.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        with = "crate::numbers::many"
    )]
    pub skip: Vec<f64>,
}

/// The rows of a column a reduction reads without the rows at the times `skip` (times of the
/// simulation, without the shift of the column), see [`crate::CurveRequest::skip`]: the kept
/// rows of the table, with their times and values, which a [`Skipped::column`] reads as one
/// column.
///
/// A time is matched by its bits against the time of the table (its column `0`), not against
/// the shifted time of the column, whose shift does not come back exactly (`(t + 24) - 24` of
/// `t = 0.1` is `0.10000000000000142`).
pub(crate) struct Skipped {
    /// The rows of the table which are kept, in their order.
    pub rows: Vec<usize>,
    times: Vec<f64>,
    values: Vec<f64>,
    shift: f64,
}

impl Skipped {
    /// The kept rows of a column of a table (whose column `0` is the time), `None` without
    /// times to skip.
    ///
    /// # Errors
    ///
    /// A time of `skip` which is the time of no row of the table: the host added it to the
    /// output of the condition, which has a row there, so a time which matches none is no time
    /// of the condition, and a reduction over it would reduce rows the host meant to skip.
    pub(crate) fn of(column: &Column<'_>, skip: &[f64]) -> Result<Option<Skipped>, String> {
        if skip.is_empty() {
            return Ok(None);
        }
        let time = |row: usize| column.values[row * column.columns];
        if let Some(missing) = skip
            .iter()
            .find(|s| !(0..column.rows()).any(|row| time(row).to_bits() == s.to_bits()))
        {
            return Err(format!(
                "skips the rows at the time {missing}, which is the time of no row of its \
                 condition"
            ));
        }
        let rows: Vec<usize> = (0..column.rows())
            .filter(|&row| !skip.iter().any(|s| s.to_bits() == time(row).to_bits()))
            .collect();
        Ok(Some(Skipped {
            times: rows.iter().map(|&row| column.times[row]).collect(),
            values: rows.iter().map(|&row| column.at(row)).collect(),
            rows,
            shift: column.shift,
        }))
    }

    /// The kept rows as a column of their own, whose row `k` is the row `rows[k]` of the table.
    pub(crate) fn column(&self) -> Column<'_> {
        Column {
            times: self.times.clone(),
            shift: self.shift,
            values: &self.values,
            columns: 1,
            column: 0,
        }
    }
}

/// The interpolation of a timecourse at the times of a curve, the fields of
/// [`Reduction::At`] but its factor.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Interpolation {
    /// What is added to the time of every row, zero when it is absent.
    #[serde(default)]
    pub time_shift: f64,
    /// The resolution of the time, see [`Reduction::At`].
    #[serde(default)]
    pub tolerance: f64,
    /// The times of the changes of the condition after its start, in the time of the
    /// reduction.
    #[serde(default)]
    pub changes: Vec<f64>,
    /// Whether the measurement at a jump reads the state before it, one flag per time.
    #[serde(default)]
    pub before: Option<Vec<bool>>,
    /// The argument of the formula whose column is the x the formula is interpolated over, a
    /// column at a row; the time of the rows when it is absent.
    ///
    /// A timecourse over another x than the time, e.g. a concentration over the amount
    /// eliminated, is the formula at every row interpolated at the x of every measurement
    /// (the `times` of the curve) over the values of that column at the rows, as sbmlsim
    /// interpolates it (`interp1d` of scipy, which is `numpy.interp` of the column in the
    /// order of the rows, its arithmetic operation for operation, see [`numpy_interp`]): no
    /// jump of a change is read, so `tolerance`, `changes` and `before` are none. An x outside
    /// of the first and the last value of the column, where `interp1d` raises and sbmlsim
    /// fails the evaluation (residuals `5 * y`), fails the curve: its residuals are
    /// [`crate::FAILED_RESIDUAL`], as the ones of a failed integration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<usize>,
}

/// Where `numpy.interp` finds a point `x` in the values `xp` of a column, in the order of its
/// rows, see [`numpy_interp`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Found {
    /// Below the first value or above the last one, which sbmlsim refuses (`NaN`).
    Outside,
    /// The value of the row itself: `x` is the value of the row, or the row is the last one.
    Row(usize),
    /// Between the row and the next one.
    Between(usize),
}

/// The row of a sorted array at or below a key, `binary_search_with_guess` of numpy (the
/// search of `numpy.interp`), from the result of the key before; `-1` below the first value
/// and `len` above the last one. For values which do not decrease every guess finds the same
/// row, the last whose value is at most the key; the guess is kept so that values which do
/// decrease (the noise of an integrator) are found as numpy finds them.
fn binary_search_with_guess(key: f64, arr: &[f64], guess: isize) -> isize {
    const LIKELY_IN_CACHE_SIZE: isize = 8;
    let len = arr.len() as isize;
    let at = |i: isize| arr[i as usize];
    let mut imin: isize = 0;
    let mut imax: isize = len;
    if key > at(len - 1) {
        return len;
    } else if key < at(0) {
        return -1;
    }
    if len <= 4 {
        let mut i = 1;
        while i < len && key >= at(i) {
            i += 1;
        }
        return i - 1;
    }
    let guess = guess.min(len - 3).max(1);
    if key < at(guess) {
        if key < at(guess - 1) {
            imax = guess - 1;
            if guess > LIKELY_IN_CACHE_SIZE && key >= at(guess - LIKELY_IN_CACHE_SIZE) {
                imin = guess - LIKELY_IN_CACHE_SIZE;
            }
        } else {
            return guess - 1;
        }
    } else if key < at(guess + 1) {
        return guess;
    } else if key < at(guess + 2) {
        return guess + 1;
    } else {
        imin = guess + 2;
        if guess < len - LIKELY_IN_CACHE_SIZE - 1 && key < at(guess + LIKELY_IN_CACHE_SIZE) {
            imax = guess + LIKELY_IN_CACHE_SIZE;
        }
    }
    while imin < imax {
        let imid = imin + ((imax - imin) >> 1);
        if key >= at(imid) {
            imin = imid + 1;
        } else {
            imax = imid;
        }
    }
    imin - 1
}

/// Where `numpy.interp` finds every point of `x` in `xp`, in the order of `x`, with the guess
/// of each search the row of the point before (`arr_interp` of numpy), and a point below the
/// first value or above the last one [`Found::Outside`], the bounds of `interp1d`.
pub(crate) fn numpy_found(x: &[f64], xp: &[f64]) -> Vec<Found> {
    let len = xp.len();
    let mut guess: isize = 0;
    x.iter()
        .map(|&key| {
            if len == 0 || key.is_nan() || key < xp[0] || key > xp[len - 1] {
                return Found::Outside;
            }
            if len == 1 {
                return Found::Row(0);
            }
            let j = binary_search_with_guess(key, xp, guess);
            guess = j;
            let j = j as usize;
            if j == len - 1 || xp[j] == key {
                Found::Row(j)
            } else {
                Found::Between(j)
            }
        })
        .collect()
}

/// `numpy.interp(x, xp, fp)` within the bounds of `interp1d`, operation for operation: the
/// slope of the rows around a point and the step from the lower row, from the upper one where
/// that is `NaN`, and the value of the lower row where both are and the values are equal;
/// `NaN` outside of `[xp[0], xp[last]]`.
pub(crate) fn numpy_interp(x: &[f64], xp: &[f64], fp: &[f64]) -> Vec<f64> {
    numpy_found(x, xp)
        .iter()
        .zip(x)
        .map(|(found, &x)| match *found {
            Found::Outside => f64::NAN,
            Found::Row(j) => fp[j],
            Found::Between(j) => {
                let slope = (fp[j + 1] - fp[j]) / (xp[j + 1] - xp[j]);
                let value = slope * (x - xp[j]) + fp[j];
                if !value.is_nan() {
                    return value;
                }
                let value = slope * (x - xp[j + 1]) + fp[j + 1];
                if value.is_nan() && fp[j] == fp[j + 1] {
                    fp[j]
                } else {
                    value
                }
            }
        })
        .collect()
}

impl Interpolation {
    /// The reduction of a column which interpolates it so.
    fn at(&self, factor: f64) -> Reduction {
        Reduction::At {
            factor,
            time_shift: self.time_shift,
            tolerance: self.tolerance,
            changes: self.changes.clone(),
            before: self.before.clone(),
        }
    }
}

impl FormulaReduction {
    /// Checks the formula: its expression, a reduction of a value of every argument which
    /// reduces, the arguments of a value per simulation which are all reductions.
    fn check(&self, times: &[f64], values: usize) -> Result<(), String> {
        self.expression.check(self.arguments.len())?;
        for argument in &self.arguments {
            match &argument.reduction {
                None => {}
                Some(Reduction::Max { .. } | Reduction::Min { .. } | Reduction::Mean { .. }) => {
                    if argument.time.is_some() {
                        return Err("reduces an argument to one value at a time".to_string());
                    }
                }
                Some(Reduction::At { .. }) if argument.time.is_some_and(f64::is_finite) => {}
                Some(_) => {
                    return Err(
                        "reduces an argument by other than `max`, `min`, `mean` and `at` of a \
                         finite time"
                            .to_string(),
                    );
                }
            }
            if let Some(reduction) = &argument.reduction {
                reduction.check(argument.time.as_slice(), 1)?;
            }
        }
        match &self.at {
            Some(Interpolation {
                over: Some(over),
                tolerance,
                changes,
                before,
                ..
            }) => {
                if self
                    .arguments
                    .get(*over)
                    .is_none_or(|argument| argument.reduction.is_some())
                {
                    return Err(format!(
                        "interpolates over the argument {over}, which is no column at a row of \
                         its {} arguments",
                        self.arguments.len()
                    ));
                }
                if *tolerance != 0.0 || !changes.is_empty() || before.is_some() {
                    return Err(
                        "interpolates over a column and reads the jumps of the time, which an \
                         x other than the time has none of"
                            .to_string(),
                    );
                }
                if times.len() != values {
                    return Err(format!("has {} x and {} values", times.len(), values));
                }
                if let Some(x) = times.iter().find(|x| !x.is_finite()) {
                    return Err(format!("measures at x = {x}, which is not finite"));
                }
                Ok(())
            }
            Some(at) => at.at(self.factor).check(times, values),
            None => {
                if self
                    .expression
                    .reads(&|k| self.arguments[k].reduction.is_none())
                {
                    return Err("is a value per simulation and reads a column at a row".to_string());
                }
                if !times.is_empty() {
                    return Err("is a value per simulation and has times".to_string());
                }
                Ok(())
            }
        }
    }

    /// Whether a measurement of a curve which interpolates over a column is outside of the
    /// values of that column, `[x[0], x[last]]`, where sbmlsim's `interp1d` raises and fails
    /// the evaluation: the curve is then a failed one ([`crate::FAILED_RESIDUAL`]), as the
    /// curve of a failed integration is, and no `NaN` of a cost. `false` for every other
    /// formula.
    pub(crate) fn outside<'a>(&self, column: &dyn Fn(usize) -> Column<'a>, grid: &[f64]) -> bool {
        let Some(over) = self.at.as_ref().and_then(|at| at.over) else {
            return false;
        };
        let x = column(over);
        let xp: Vec<f64> = (0..x.rows()).map(|row| x.at(row)).collect();
        numpy_found(grid, &xp).contains(&Found::Outside)
    }

    /// The value of every measurement of a curve, with the factor applied: `column(k)` is the
    /// column of the argument `k`.
    pub(crate) fn values<'a>(
        &self,
        column: &dyn Fn(usize) -> Column<'a>,
        grid: &[f64],
        n: usize,
    ) -> Result<Vec<f64>, String> {
        let reduced = self.reduced(column)?;
        let scaled = |value: f64| {
            if self.factor == 1.0 {
                value
            } else {
                value * self.factor
            }
        };
        let Some(at) = &self.at else {
            return Ok(vec![scaled(self.expression.value(&reduced)); n]);
        };
        let rows = self.rows(column);
        let mut arguments = reduced.clone();
        let per_row: Vec<f64> = (0..rows.len())
            .map(|row| {
                for (k, argument) in self.arguments.iter().enumerate() {
                    if argument.reduction.is_none() {
                        arguments[k] = column(k).at(row);
                    }
                }
                self.expression.value(&arguments)
            })
            .collect();
        if let Some(over) = at.over {
            let xp: Vec<f64> = (0..rows.len()).map(|row| column(over).at(row)).collect();
            return Ok(numpy_interp(grid, &xp, &per_row)
                .into_iter()
                .map(scaled)
                .collect());
        }
        let synthetic = Column {
            times: rows,
            shift: 0.0,
            values: &per_row,
            columns: 1,
            column: 0,
        };
        at.at(self.factor).values(&synthetic, grid, n)
    }

    /// The derivative of every measurement in every target, `n * targets` row major:
    /// `sensitivity(k, row)` is the derivative of the column of the argument `k` at a row.
    pub(crate) fn derivatives<'a, 's>(
        &self,
        column: &dyn Fn(usize) -> Column<'a>,
        grid: &[f64],
        n: usize,
        targets: usize,
        sensitivity: &dyn Fn(usize, usize) -> &'s [f64],
    ) -> Result<Vec<f64>, String> {
        let reduced = self.reduced(column)?;
        // the derivative of every reduced argument, zeros for an argument of a row
        let mut dreduced: Vec<Vec<f64>> = Vec::with_capacity(self.arguments.len());
        for (k, argument) in self.arguments.iter().enumerate() {
            dreduced.push(match &argument.reduction {
                None => vec![0.0; targets],
                Some(reduction) => {
                    let full = column(k);
                    match Skipped::of(&full, &argument.skip)? {
                        None => reduction.derivatives(
                            &full,
                            argument.time.as_slice(),
                            1,
                            targets,
                            |row| sensitivity(k, row),
                        )?,
                        Some(kept) => reduction.derivatives(
                            &kept.column(),
                            argument.time.as_slice(),
                            1,
                            targets,
                            |row| sensitivity(k, kept.rows[row]),
                        )?,
                    }
                }
            });
        }
        let Some(at) = &self.at else {
            let borrowed: Vec<&[f64]> = dreduced.iter().map(Vec::as_slice).collect();
            let (_, d) = self.expression.gradient(&reduced, &borrowed, targets);
            let one: Vec<f64> = d.iter().map(|x| x * self.factor).collect();
            let mut out = Vec::with_capacity(n * targets);
            for _ in 0..n {
                out.extend_from_slice(&one);
            }
            return Ok(out);
        };
        let rows = self.rows(column);
        let n_rows = rows.len();
        let mut arguments = reduced.clone();
        let mut per_row = Vec::with_capacity(n_rows);
        let mut dper_row = Vec::with_capacity(n_rows * targets);
        for row in 0..n_rows {
            let mut borrowed: Vec<&[f64]> = Vec::with_capacity(self.arguments.len());
            for (k, argument) in self.arguments.iter().enumerate() {
                if argument.reduction.is_none() {
                    arguments[k] = column(k).at(row);
                    borrowed.push(sensitivity(k, row));
                } else {
                    borrowed.push(&dreduced[k]);
                }
            }
            let (value, d) = self.expression.gradient(&arguments, &borrowed, targets);
            per_row.push(value);
            dper_row.extend(d);
        }
        if let Some(over) = at.over {
            // the interpolation between two rows of the values `v` of the formula over the
            // values `x` of the column, `v_j + s (x* - x_j)` of the slope `s`, follows both:
            // `dv_j + ds (x* - x_j) - s dx_j`, of the derivative `ds` of the slope
            let xp: Vec<f64> = (0..n_rows).map(|row| column(over).at(row)).collect();
            let dv = |row: usize| &dper_row[row * targets..(row + 1) * targets];
            let mut out = vec![0.0; n * targets];
            for (at, (found, x)) in numpy_found(grid, &xp).iter().zip(grid).enumerate() {
                let into = &mut out[at * targets..(at + 1) * targets];
                match *found {
                    Found::Outside => {}
                    Found::Row(j) => into.copy_from_slice(dv(j)),
                    Found::Between(j) => {
                        let width = xp[j + 1] - xp[j];
                        let slope = (per_row[j + 1] - per_row[j]) / width;
                        let (dx0, dx1) = (sensitivity(over, j), sensitivity(over, j + 1));
                        for target in 0..targets {
                            let dslope = ((dv(j + 1)[target] - dv(j)[target])
                                - slope * (dx1[target] - dx0[target]))
                                / width;
                            into[target] =
                                dv(j)[target] + dslope * (x - xp[j]) - slope * dx0[target];
                        }
                    }
                }
                if self.factor != 1.0 {
                    into.iter_mut().for_each(|d| *d *= self.factor);
                }
            }
            return Ok(out);
        }
        let synthetic = Column {
            times: rows,
            shift: 0.0,
            values: &per_row,
            columns: 1,
            column: 0,
        };
        at.at(self.factor)
            .derivatives(&synthetic, grid, n, targets, |row| {
                &dper_row[row * targets..(row + 1) * targets]
            })
    }

    /// The curve of a timecourse formula over the rows of a table of its condition, the curve
    /// of a report: per finite row the x (its time with the time shift of the interpolation, or
    /// the value of the column of `at.over`) and the formula at that row times its factor, the
    /// reductions among its arguments of the whole table, as the measurements of the curve read
    /// them before they are interpolated.
    ///
    /// # Errors
    ///
    /// A formula which is no timecourse (it has no `at`), an argument whose column the table
    /// has not, and a reduction which fails.
    pub fn curve(
        &self,
        table: &sbmlsim_abi::SimulationResult,
    ) -> Result<(Vec<f64>, Vec<f64>), String> {
        let Some(at) = &self.at else {
            return Err("is a value per simulation and no timecourse".to_string());
        };
        let width = table.columns.len();
        let mut indices = Vec::with_capacity(self.arguments.len());
        for argument in &self.arguments {
            let at = table
                .columns
                .iter()
                .position(|c| *c == argument.column)
                .ok_or_else(|| {
                    format!(
                        "reads the column '{}', which the table has not",
                        argument.column
                    )
                })?;
            indices.push(at);
        }
        let column = |k: usize| {
            let shift = self.arguments[k]
                .reduction
                .as_ref()
                .map_or(0.0, Reduction::time_shift);
            Column {
                times: (0..table.n_rows)
                    .map(|row| table.values[row * width] + shift)
                    .collect(),
                shift,
                values: &table.values,
                columns: width,
                column: indices[k],
            }
        };
        let reduced = self.reduced(&column)?;
        let mut arguments = reduced.clone();
        let mut x = Vec::with_capacity(table.n_rows);
        let mut y = Vec::with_capacity(table.n_rows);
        for row in 0..table.n_rows {
            let time = table.values[row * width];
            if !time.is_finite() {
                continue;
            }
            for (k, argument) in self.arguments.iter().enumerate() {
                if argument.reduction.is_none() {
                    arguments[k] = table.values[row * width + indices[k]];
                }
            }
            let value = self.expression.value(&arguments);
            y.push(if self.factor == 1.0 {
                value
            } else {
                value * self.factor
            });
            x.push(match at.over {
                Some(over) => table.values[row * width + indices[over]],
                None => time + at.time_shift,
            });
        }
        Ok((x, y))
    }

    /// The values of the reduced arguments, `NaN` for an argument of a row.
    fn reduced<'a>(&self, column: &dyn Fn(usize) -> Column<'a>) -> Result<Vec<f64>, String> {
        self.arguments
            .iter()
            .enumerate()
            .map(|(k, argument)| match &argument.reduction {
                None => Ok(f64::NAN),
                Some(reduction) => {
                    let full = column(k);
                    let kept = Skipped::of(&full, &argument.skip)?;
                    let reduced = match &kept {
                        None => reduction.values(&full, argument.time.as_slice(), 1)?,
                        Some(kept) => {
                            reduction.values(&kept.column(), argument.time.as_slice(), 1)?
                        }
                    };
                    Ok(reduced.first().copied().unwrap_or(f64::NAN))
                }
            })
            .collect()
    }

    /// The times of the rows of the table in the time of the interpolation.
    fn rows<'a>(&self, column: &dyn Fn(usize) -> Column<'a>) -> Vec<f64> {
        let shift = self.at.as_ref().map_or(0.0, |at| at.time_shift);
        let first = column(0);
        first
            .times
            .iter()
            .map(|t| t - first.shift + shift)
            .collect()
    }
}

/// A parameter of the non-compartmental analysis of a column, see [`Reduction::Pk`].
///
/// The analysis is the one a host runs on the simulation of the condition: the batch of one
/// sample of the contract `batch/1` of pkpdutils, whose time points and values are the rows of
/// the column, and the options of the analysis. The host gives the batch it analyses, with its
/// units, its doses and its route, and the engine replaces the time points and the values of
/// its one sample with the ones of every evaluation:
///
/// - the state before a change at the time of one of `changes` is left out, the analysis takes
///   a time once (`without_states_before` of sbmlsim), and so is every row of a time which is
///   not finite;
/// - the sample is padded with `NaN` to the next power of two of its number of time points,
///   and to at least [`MIN_PADDED_LENGTH`], as sbmlsim pads it (`evaluate_pk`), unless the
///   terminal phase of the options is given by the indices of its points, which count from
///   the end of the sample.
///
/// The value is the column of `parameter` in the result, `NaN` where the analysis has none.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PkReduction {
    /// What the parameter is multiplied by, one when it is absent.
    #[serde(default = "one")]
    pub factor: f64,
    /// What is added to the time of every row, zero when it is absent.
    #[serde(default)]
    pub time_shift: f64,
    /// The times of the changes of the condition after its start, in the time of the
    /// reduction, whose states before the change are left out; none when it is absent.
    #[serde(default)]
    pub changes: Vec<f64>,
    /// The name of the parameter of the result, e.g. `cmax` or `auc_inf_obs`.
    pub parameter: String,
    /// The batch of one sample of the analysis, see the struct; its time points and values
    /// are replaced.
    pub batch: Batch,
    /// The options of the analysis.
    pub options: NcaOptions,
    /// The column of the target of the doses when the fit moves them, e.g. a dose which is a
    /// parameter of the fit: the amount of every dose of the batch is the value of that column
    /// at the last row of the time of the dose (the state after the change which gives it, the
    /// time in the time of the reduction), so the analysis follows the dose of the simulation,
    /// and its derivative follows the sensitivity of the dose; the amounts of the batch when it
    /// is absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dose_column: Option<String>,
}

/// The kinds of a [`Reduction`] this build fits, which a host reads to know whether it may
/// send a curve of a reduction: a release before the field does not deny it, see
/// [`crate::CurveRequest::reduction`].
pub const REDUCTIONS: &[&str] = &["max", "min", "mean", "at", "pk", "formula", "host"];

/// The shortest length of the padded sample of a [`Reduction::Pk`], `MIN_PADDED_LENGTH` of
/// `sbmlsim.simulator.pk`.
pub const MIN_PADDED_LENGTH: usize = sbmlsim_timecourse::MIN_PADDED_LENGTH;

/// The rows of one column of a table, with the time of every row in the time of a reduction.
pub(crate) struct Column<'a> {
    /// The time of every row, shifted.
    pub times: Vec<f64>,
    /// What the times are shifted by.
    pub shift: f64,
    /// The table, row major.
    pub values: &'a [f64],
    /// The number of columns of the table.
    pub columns: usize,
    /// The column which is reduced.
    pub column: usize,
}

impl Column<'_> {
    /// The value of the column at a row.
    pub(crate) fn at(&self, row: usize) -> f64 {
        self.values[row * self.columns + self.column]
    }

    /// The rows of the table.
    pub(crate) fn rows(&self) -> usize {
        self.times.len()
    }
}

impl Reduction {
    /// The factor the reduced value is multiplied by.
    fn factor(&self) -> f64 {
        match self {
            Reduction::Max { factor }
            | Reduction::Min { factor }
            | Reduction::Mean { factor, .. }
            | Reduction::At { factor, .. } => *factor,
            Reduction::Pk(pk) => pk.factor,
            Reduction::Formula(formula) => formula.factor,
            Reduction::Host(host) => host.factor,
        }
    }

    /// What is added to the time of a row.
    pub(crate) fn time_shift(&self) -> f64 {
        match self {
            Reduction::Max { .. } | Reduction::Min { .. } => 0.0,
            Reduction::Mean { time_shift, .. } | Reduction::At { time_shift, .. } => *time_shift,
            Reduction::Pk(pk) => pk.time_shift,
            Reduction::Formula(formula) => formula.at.as_ref().map_or(0.0, |at| at.time_shift),
            Reduction::Host(host) => host.time_shift,
        }
    }

    /// Checks the reduction of a curve of `values` measurements at `times`, which are the
    /// times of an [`Reduction::At`] and none for every other kind.
    pub(crate) fn check(&self, times: &[f64], values: usize) -> Result<(), String> {
        if !self.factor().is_finite() {
            return Err(format!(
                "has the factor {} of its reduction, which is not finite",
                self.factor()
            ));
        }
        if !self.time_shift().is_finite() {
            return Err(format!(
                "has the time shift {} of its reduction, which is not finite",
                self.time_shift()
            ));
        }
        match self {
            Reduction::Formula(formula) => formula.check(times, values)?,
            Reduction::Host(host) => host.check(times, values)?,
            Reduction::At {
                tolerance, before, ..
            } => {
                if times.len() != values {
                    return Err(format!("has {} times and {} values", times.len(), values));
                }
                if !tolerance.is_finite() || *tolerance < 0.0 {
                    return Err(format!(
                        "has the tolerance {tolerance} of its reduction, which is no \
                         resolution of a time"
                    ));
                }
                if let Some(before) = before
                    && before.len() != times.len()
                {
                    return Err(format!(
                        "has {} times and {} flags of the state before a jump",
                        times.len(),
                        before.len()
                    ));
                }
                if let Some(time) = times.iter().find(|time| !time.is_finite()) {
                    return Err(format!("measures at t = {time}, which is not finite"));
                }
            }
            _ if !times.is_empty() => {
                return Err(
                    "reduces its column to one value and has times: the measurements of such \
                     a reduction have none"
                        .to_string(),
                );
            }
            Reduction::Pk(pk) => pk.check()?,
            _ => {}
        }
        Ok(())
    }

    /// The value of every measurement of a curve on a column, with the factor applied.
    ///
    /// `grid` is the times of the measurements of a [`Reduction::At`]; every other kind has
    /// one value, which every one of its `n` measurements is compared with.
    pub(crate) fn values(
        &self,
        column: &Column<'_>,
        grid: &[f64],
        n: usize,
    ) -> Result<Vec<f64>, String> {
        let factor = self.factor();
        let scaled = |value: f64| if factor == 1.0 { value } else { value * factor };
        let one = |value: f64| vec![scaled(value); n];
        Ok(match self {
            Reduction::Max { .. } => one(extreme(column, true).0),
            Reduction::Min { .. } => one(extreme(column, false).0),
            Reduction::Mean { .. } => one(mean(column, |row| column.at(row))),
            Reduction::At { .. } => self
                .weights(column, grid)
                .iter()
                .map(|weight| {
                    scaled(weight.apply(column.at(weight.lower), column.at(weight.upper)))
                })
                .collect(),
            Reduction::Pk(pk) => one(pk.analyse(column, |row| column.at(row))?),
            Reduction::Formula(_) => {
                return Err("a formula reads the columns of its arguments".to_string());
            }
            Reduction::Host(_) => {
                return Err("a reduction of the host reads the answer of the host".to_string());
            }
        })
    }

    /// The derivative of every measurement of a curve on a column in every target of the
    /// sensitivities, `n * targets` row major, with the factor applied.
    ///
    /// `sensitivity(row)` is the derivative of the column at a row in every target.
    pub(crate) fn derivatives<'s>(
        &self,
        column: &Column<'_>,
        grid: &[f64],
        n: usize,
        targets: usize,
        sensitivity: impl Fn(usize) -> &'s [f64],
    ) -> Result<Vec<f64>, String> {
        let factor = self.factor();
        let mut one = vec![0.0; targets];
        match self {
            Reduction::Max { .. } | Reduction::Min { .. } => {
                let max = matches!(self, Reduction::Max { .. });
                if let (_, Some(row)) = extreme(column, max) {
                    one.copy_from_slice(sensitivity(row));
                }
            }
            Reduction::Mean { .. } => {
                for (target, value) in one.iter_mut().enumerate() {
                    *value = mean(column, |row| sensitivity(row)[target]);
                }
            }
            Reduction::At { .. } => {
                let weights = self.weights(column, grid);
                let mut out = vec![0.0; n * targets];
                for (at, weight) in weights.iter().enumerate() {
                    if !weight.valid {
                        continue;
                    }
                    let (lower, upper) = (sensitivity(weight.lower), sensitivity(weight.upper));
                    for target in 0..targets {
                        out[at * targets + target] =
                            weight.apply(lower[target], upper[target]) * factor;
                    }
                }
                return Ok(out);
            }
            Reduction::Formula(_) => {
                return Err("a formula reads the columns of its arguments".to_string());
            }
            Reduction::Host(_) => {
                return Err(
                    "a reduction of the host has no sensitivities, its jacobian is the finite \
                     differences"
                        .to_string(),
                );
            }
            Reduction::Pk(pk) => {
                let scale = (0..column.rows())
                    .filter(|&row| column.times[row].is_finite())
                    .map(|row| column.at(row).abs())
                    .filter(|value| value.is_finite())
                    .fold(0.0, f64::max);
                for (target, value) in one.iter_mut().enumerate() {
                    let largest = (0..column.rows())
                        .map(|row| sensitivity(row)[target].abs())
                        .filter(|value| value.is_finite())
                        .fold(0.0, f64::max);
                    if largest == 0.0 || scale == 0.0 {
                        continue;
                    }
                    let h = PK_STEP * scale / largest;
                    let above =
                        pk.analyse(column, |row| column.at(row) + h * sensitivity(row)[target])?;
                    let below =
                        pk.analyse(column, |row| column.at(row) - h * sensitivity(row)[target])?;
                    *value = (above - below) / (2.0 * h);
                }
            }
        }
        let mut out = Vec::with_capacity(n * targets);
        for _ in 0..n {
            out.extend(one.iter().map(|value| value * factor));
        }
        Ok(out)
    }

    /// The weights of the times of the measurements of a [`Reduction::At`] on the rows of a
    /// column; none for every other kind.
    pub(crate) fn weights(&self, column: &Column<'_>, grid: &[f64]) -> Vec<Weight> {
        let Reduction::At {
            tolerance,
            changes,
            before,
            ..
        } = self
        else {
            return Vec::new();
        };
        let left = before.clone().unwrap_or_else(|| vec![false; grid.len()]);
        grid_weights(&column.times, grid, *tolerance, changes, Some(&left))
    }
}

impl PkReduction {
    /// Checks the batch of the analysis: one sample of the contract of the kernel, whose time
    /// points the engine sets, so nothing of it may be a value per time point.
    fn check(&self) -> Result<(), String> {
        let batch = &self.batch;
        if batch.n_samples() != 1 {
            return Err(format!(
                "analyses a batch of {} samples, where its reduction is one sample",
                batch.n_samples()
            ));
        }
        for (field, set) in [
            ("sd", batch.sd.is_some()),
            ("se", batch.se.is_some()),
            ("n", batch.n.is_some()),
            ("nominal_time", batch.nominal_time.is_some()),
        ] {
            if set {
                return Err(format!(
                    "analyses a batch with the values per time point '{field}', which no \
                     column of a simulation has"
                ));
            }
        }
        Ok(())
    }

    /// The parameter of the analysis of the values of the rows of a column, with the time
    /// points of the column; `NaN` where the analysis has no value of it.
    fn analyse(&self, column: &Column<'_>, value: impl Fn(usize) -> f64) -> Result<f64, String> {
        self.analyse_dosed(column, value, None)
    }

    /// The parameter of the analysis of the values of the rows of a column with the amounts of
    /// the doses of the batch replaced by `doses` (see [`PkReduction::dose_column`]).
    fn analyse_dosed(
        &self,
        column: &Column<'_>,
        value: impl Fn(usize) -> f64,
        doses: Option<&[f64]>,
    ) -> Result<f64, String> {
        Ok(self
            .run(column, value, doses)?
            .and_then(|result| {
                result
                    .parameters
                    .into_iter()
                    .find(|parameter| parameter.name == self.parameter)
            })
            .and_then(|parameter| parameter.values.first().copied())
            .unwrap_or(f64::NAN))
    }

    /// Whether the analysis of a column has the parameter of the reduction; a column of no
    /// time point has no analysis and is taken to have it.
    pub(crate) fn derives(
        &self,
        column: &Column<'_>,
        dose: Option<&Column<'_>>,
    ) -> Result<bool, String> {
        let doses = dose.map(|dose| self.doses(dose)).transpose()?;
        Ok(self
            .run(column, |row| column.at(row), doses.as_deref())?
            .is_none_or(|result| {
                result
                    .parameters
                    .iter()
                    .any(|parameter| parameter.name == self.parameter)
            }))
    }

    /// The analysis of the sample of a column, padded as sbmlsim pads it; `None` for a sample
    /// of no time point, which sbmlsim does not analyse.
    fn run(
        &self,
        column: &Column<'_>,
        value: impl Fn(usize) -> f64,
        doses: Option<&[f64]>,
    ) -> Result<Option<AnalysisResult>, String> {
        let (times, values) = self.sample(&column.times, value);
        let points = times.len();
        if points == 0 {
            return Ok(None);
        }
        let manual = self.options.terminal.method == TerminalMethod::Manual;
        let length = if manual {
            points
        } else {
            padded_length(points)
        };
        let mut batch = self.batch.clone();
        batch.n_time = length;
        batch.times = times;
        batch.values = values;
        batch.times.resize(length, f64::NAN);
        batch.values.resize(length, f64::NAN);
        if let Some(doses) = doses {
            batch.dose_amount[..doses.len()].copy_from_slice(doses);
        }
        pkpdutils_core::analyze_batch_in_shards(&batch, &self.options, 1)
            .map(Some)
            .map_err(|error| format!("the analysis of its column failed: {error}"))
    }

    /// The amount of every dose of the batch read from the column of its target, see
    /// [`PkReduction::dose_column`]: the value at the last row of the time of the dose.
    ///
    /// # Errors
    ///
    /// A dose at a time which is no row of the column.
    pub(crate) fn doses(&self, dose: &Column<'_>) -> Result<Vec<f64>, String> {
        let n = self.batch.max_doses.min(self.batch.dose_time.len());
        self.batch.dose_time[..n]
            .iter()
            .map(|time| {
                (0..dose.rows())
                    .rev()
                    .find(|&row| dose.times[row] == *time)
                    .map(|row| dose.at(row))
                    .ok_or_else(|| {
                        format!(
                            "reads the dose at t = {time} of its column, which is no time of a \
                             row of its condition"
                        )
                    })
            })
            .collect()
    }

    /// The value of the reduction with the doses of its column, with the factor applied.
    pub(crate) fn dosed_value(
        &self,
        column: &Column<'_>,
        dose: &Column<'_>,
    ) -> Result<f64, String> {
        let doses = self.doses(dose)?;
        let value = self.analyse_dosed(column, |row| column.at(row), Some(&doses))?;
        Ok(if self.factor == 1.0 {
            value
        } else {
            value * self.factor
        })
    }

    /// The derivative of the reduction with the doses of its column in every target, with the
    /// factor applied: the central difference of the analysis along the sensitivities of the
    /// column and of the doses together, the step moving the larger of the two by at most
    /// [`PK_STEP`] of its largest value. `sensitivity(row)` and `dose_sensitivity(row)` are the
    /// derivatives of the column and of the column of the doses at a row.
    pub(crate) fn dosed_derivatives<'s>(
        &self,
        column: &Column<'_>,
        dose: &Column<'_>,
        targets: usize,
        sensitivity: impl Fn(usize) -> &'s [f64],
        dose_sensitivity: impl Fn(usize) -> &'s [f64],
    ) -> Result<Vec<f64>, String> {
        let doses = self.doses(dose)?;
        let rows: Vec<usize> = self.batch.dose_time[..doses.len()]
            .iter()
            .map(|time| {
                (0..dose.rows())
                    .rev()
                    .find(|&row| dose.times[row] == *time)
                    .expect("a row of every dose, see `doses`")
            })
            .collect();
        let largest_of = |values: &mut dyn Iterator<Item = f64>| {
            values
                .map(f64::abs)
                .filter(|value| value.is_finite())
                .fold(0.0, f64::max)
        };
        let scale = largest_of(
            &mut (0..column.rows())
                .filter(|&row| column.times[row].is_finite())
                .map(|row| column.at(row)),
        );
        let dose_scale = largest_of(&mut doses.iter().copied());
        let mut out = vec![0.0; targets];
        for (target, value) in out.iter_mut().enumerate() {
            let moved = largest_of(&mut (0..column.rows()).map(|row| sensitivity(row)[target]));
            let dosed = largest_of(&mut rows.iter().map(|&row| dose_sensitivity(row)[target]));
            // the relative move of the column and of the doses per unit of the step
            let relative = |largest: f64, of: f64| if of > 0.0 { largest / of } else { 0.0 };
            let rate = relative(moved, scale).max(relative(dosed, dose_scale));
            if rate == 0.0 {
                continue;
            }
            let h = PK_STEP / rate;
            let shifted = |sign: f64| -> Vec<f64> {
                doses
                    .iter()
                    .zip(&rows)
                    .map(|(amount, &row)| amount + sign * h * dose_sensitivity(row)[target])
                    .collect()
            };
            let above = self.analyse_dosed(
                column,
                |row| column.at(row) + h * sensitivity(row)[target],
                Some(&shifted(1.0)),
            )?;
            let below = self.analyse_dosed(
                column,
                |row| column.at(row) - h * sensitivity(row)[target],
                Some(&shifted(-1.0)),
            )?;
            *value = (above - below) / (2.0 * h) * self.factor;
        }
        Ok(out)
    }

    /// The time points and the values of the sample of a column: the rows of a finite time
    /// without the state before a change at the time of one of the changes, which is the first
    /// of two rows of the same time (`without_states_before` of sbmlsim).
    fn sample(&self, times: &[f64], value: impl Fn(usize) -> f64) -> (Vec<f64>, Vec<f64>) {
        let rows = kept_rows(times, &self.changes);
        (
            rows.iter().map(|&row| times[row]).collect(),
            rows.iter().map(|&row| value(row)).collect(),
        )
    }
}

/// The largest or the smallest value of a column over its rows of a finite time and the first
/// row it is at, see [`sbmlsim_timecourse::extreme`].
fn extreme(column: &Column<'_>, max: bool) -> (f64, Option<usize>) {
    sbmlsim_timecourse::extreme(&column.times, max, |row| column.at(row))
}

/// The trapezoid mean of the values of the rows of a column, see [`sbmlsim_timecourse::mean`].
fn mean(column: &Column<'_>, value: impl Fn(usize) -> f64) -> f64 {
    sbmlsim_timecourse::mean(&column.times, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_derivative_of_an_interpolation_over_a_column_follows_both_columns() {
        // y over x of the rows `x_r = r (1 + p / 10)`, `y_r = r^2 p`, at two x: the
        // derivative in `p` of the sensitivities of both columns is the one of the values
        let formula = FormulaReduction {
            factor: 2.0,
            expression: crate::Expression::Argument(0),
            arguments: vec![
                FormulaArgument {
                    column: "y".to_string(),
                    reduction: None,
                    time: None,
                    skip: Vec::new(),
                },
                FormulaArgument {
                    column: "x".to_string(),
                    reduction: None,
                    time: None,
                    skip: Vec::new(),
                },
            ],
            at: Some(Interpolation {
                time_shift: 0.0,
                tolerance: 0.0,
                changes: Vec::new(),
                before: None,
                over: Some(1),
            }),
        };
        let grid = [1.5, 3.2];
        formula.check(&grid, 2).unwrap();
        let table = |p: f64| -> Vec<f64> {
            (0..6)
                .flat_map(|r| {
                    let r = f64::from(r);
                    [r, r * r * p, r * (1.0 + p / 10.0)]
                })
                .collect()
        };
        let values = |p: f64| {
            let rows = table(p);
            formula
                .values(
                    &|k| Column {
                        times: (0..6).map(f64::from).collect(),
                        shift: 0.0,
                        values: &rows,
                        columns: 3,
                        column: k + 1,
                    },
                    &grid,
                    2,
                )
                .unwrap()
        };
        let p = 0.7;
        let rows = table(p);
        let sensitivities: Vec<[f64; 1]> = (0..6)
            .flat_map(|r| {
                let r = f64::from(r);
                [[0.0], [r * r], [r / 10.0]]
            })
            .collect();
        let derivatives = formula
            .derivatives(
                &|k| Column {
                    times: (0..6).map(f64::from).collect(),
                    shift: 0.0,
                    values: &rows,
                    columns: 3,
                    column: k + 1,
                },
                &grid,
                2,
                1,
                &|k, row| &sensitivities[row * 3 + k + 1],
            )
            .unwrap();
        let h = 1e-6;
        let (up, down) = (values(p + h), values(p - h));
        for k in 0..2 {
            let numeric = (up[k] - down[k]) / (2.0 * h);
            assert!(
                (derivatives[k] - numeric).abs() < 1e-7,
                "{k}: {} != {numeric}",
                derivatives[k]
            );
        }
    }

    #[test]
    fn an_interpolation_over_a_column_is_the_one_of_numpy() {
        // `numpy.interp(x, xp, fp)` of numpy 2 on values which repeat and decrease, as the
        // values of a column of the steps of an integrator may, so the guess of its search
        // decides the row: the bits of numpy
        let xp = [
            0.0, 0.0, 1.0, 2.5, 2.5, 2.4, 4.0, 7.0, 7.0, 9.0, 12.0, 13.0, 20.0,
        ];
        let fp = [
            1.0,
            2.0,
            0.5,
            3.0,
            4.0,
            -1.0,
            0.25,
            8.0,
            9.0,
            1e-3,
            7.0,
            3.0,
            f64::INFINITY,
        ];
        let x = [
            0.0, 0.3, 2.5, 2.45, 3.0, 7.0, 10.0, 19.0, 20.0, 1.0, 12.5, 6.0,
        ];
        let numpy = [
            2.0,
            1.55,
            -0.921_874_999_999_999_9,
            -0.960_937_499_999_999_8,
            -0.53125,
            9.0,
            2.333_999_999_999_999_6,
            f64::INFINITY,
            f64::INFINITY,
            0.5,
            5.0,
            5.416_666_666_666_667,
        ];
        let got = numpy_interp(&x, &xp, &fp);
        for (k, (got, want)) in got.iter().zip(numpy).enumerate() {
            assert_eq!(got.to_bits(), want.to_bits(), "{k}: {got} != {want}");
        }
        // outside of the first and the last value, which `interp1d` refuses
        assert!(
            numpy_interp(&[-1.0, 21.0], &xp, &fp)
                .iter()
                .all(|v| v.is_nan())
        );
    }

    #[test]
    fn a_reduction_skips_the_rows_at_the_times_it_is_given() {
        // the rows of a change at 2 a host added to the output of a run of the times 0, 1, 3:
        // the maximum and the mean of the run itself, without them, and the derivative of the
        // maximum the sensitivity of the row of the run it is at
        let table = [0.0, 1.0, 1.0, 2.0, 2.0, 9.0, 2.0, 0.0, 3.0, 4.0];
        let column = Column {
            times: vec![0.0, 1.0, 2.0, 2.0, 3.0],
            shift: 0.0,
            values: &table,
            columns: 2,
            column: 1,
        };
        let kept = Skipped::of(&column, &[2.0]).unwrap().unwrap();
        assert_eq!(kept.rows, vec![0, 1, 4]);
        let max = Reduction::Max { factor: 1.0 };
        assert_eq!(max.values(&column, &[], 1).unwrap(), vec![9.0]);
        assert_eq!(max.values(&kept.column(), &[], 1).unwrap(), vec![4.0]);
        let mean = Reduction::Mean {
            factor: 1.0,
            time_shift: 0.0,
        };
        // the trapezoid over 0, 1, 3 of 1, 2, 4: (1.5 + 2 * 3) / 3
        assert_eq!(mean.values(&kept.column(), &[], 1).unwrap(), vec![2.5]);
        let sensitivities = [[10.0], [20.0], [30.0], [40.0], [50.0]];
        let d = max
            .derivatives(&kept.column(), &[], 1, 1, |row| {
                &sensitivities[kept.rows[row]]
            })
            .unwrap();
        assert_eq!(d, vec![50.0]);
        assert!(Skipped::of(&column, &[]).unwrap().is_none());
        // a time of no row is an error, not a reduction over every row
        let err = Skipped::of(&column, &[2.5]).err().unwrap();
        assert!(err.contains("the time 2.5"), "{err}");
        // a time is matched against the time of the table, not the shifted one: a shift of 24
        // moves 1/3 in its last bits, `(1/3 + 24) - 24` is not `1/3`
        let third = 1.0 / 3.0;
        let shifted = [0.0, 1.0, third, 2.0, third, 0.0, 1.0, 4.0];
        let column = Column {
            times: [0.0, third, third, 1.0].iter().map(|t| t + 24.0).collect(),
            shift: 24.0,
            values: &shifted,
            columns: 2,
            column: 1,
        };
        assert_ne!((third + 24.0) - 24.0, third);
        let kept = Skipped::of(&column, &[third]).unwrap().unwrap();
        assert_eq!(kept.rows, vec![0, 3]);
    }

    #[test]
    fn an_extreme_and_a_mean_of_a_column_ignore_the_rows_of_no_finite_time() {
        let values = [1.0, f64::NAN, 3.0, 9.0];
        let column = Column {
            times: vec![0.0, 1.0, 2.0, f64::INFINITY],
            shift: 0.0,
            values: &values,
            columns: 1,
            column: 0,
        };
        assert_eq!(extreme(&column, true), (3.0, Some(2)));
        assert_eq!(extreme(&column, false), (1.0, Some(0)));
        let values = [1.0, 1.0, 3.0, 3.0];
        let column = Column {
            times: vec![0.0, 1.0, 1.0, 2.0],
            shift: 0.0,
            values: &values,
            columns: 1,
            column: 0,
        };
        assert_eq!(mean(&column, |row| values[row]), 2.0);
    }
}
