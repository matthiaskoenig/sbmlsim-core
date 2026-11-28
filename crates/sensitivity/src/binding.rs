//! The designs and estimators as the bindings take their arguments: the signed integers of
//! python and of JavaScript, a seed or given resamples with their shape, checked with the
//! messages of `sbmlsim_core.sensitivity`.
//!
//! The python bindings (`crates/python/src/sensitivity.rs`) and the JavaScript ones
//! (`crates/wasm/src/sensitivity.rs`, `js/sensitivity.mjs`) convert their arguments into slices,
//! shapes and integers and call these, so a refused argument gives one message in both. What is
//! particular to a language stays in its binding: the conversion of its objects and the text of
//! a seed which is no integer.

use crate::{
    Bootstrap, FastIndices, Matrix, MatrixRef, MorrisEffects, Resamples, Result, SensitivityError,
    SobolIndices,
};

/// The number of resamples of a bootstrap without a number, the default of SALib.
pub const NUM_RESAMPLES: usize = 100;

/// A count of a binding: a positive integer.
///
/// # Errors
///
/// For a count below 1.
pub fn count(value: i64, what: &str) -> Result<usize> {
    usize::try_from(value)
        .ok()
        .filter(|&value| value >= 1)
        .ok_or_else(|| SensitivityError::new(format!("{what} is a positive integer, not {value}.")))
}

/// Given resamples: an array of non-negative integers of `ndim` dimensions whose shape passes
/// `check`, `describe` the shape it should have, flattened in C order.
///
/// # Errors
///
/// For another shape and for a negative index.
pub fn given(
    resamples: &[i64],
    shape: &[usize],
    ndim: usize,
    describe: &str,
    check: impl Fn(&[usize]) -> bool,
) -> Result<Vec<usize>> {
    if shape.len() != ndim || !check(shape) {
        return Err(SensitivityError::new(format!(
            "The resamples are an array {describe}, not of the shape {shape:?}."
        )));
    }
    resamples
        .iter()
        .map(|&index| {
            usize::try_from(index).map_err(|_| {
                SensitivityError::new(format!("A resample draws no negative index, not {index}."))
            })
        })
        .collect()
}

/// The resamples of a bootstrap: `num_resamples` (100 without) drawn from `seed`, or the
/// given ones, which have their number.
///
/// # Errors
///
/// For a number of resamples below 1, a number with given resamples, both a seed and given
/// resamples, and neither.
pub fn resamples<'a>(
    num_resamples: Option<i64>,
    seed: Option<u64>,
    given: Option<&'a [usize]>,
) -> Result<Resamples<'a>> {
    match (seed, given) {
        (Some(seed), None) => Ok(Resamples::Seeded {
            count: num_resamples.map_or(Ok(NUM_RESAMPLES), |n| count(n, "num_resamples"))?,
            seed,
        }),
        (None, Some(given)) if num_resamples.is_none() => Ok(Resamples::Given(given)),
        (None, Some(_)) => Err(SensitivityError::new(
            "The given resamples have their number: give num_resamples with a seed only.",
        )),
        (Some(_), Some(_)) => Err(SensitivityError::new(
            "The resamples are drawn from a seed or given, not both.",
        )),
        (None, None) => Err(SensitivityError::new(
            "The bootstrap needs a seed of its resamples or the resamples.",
        )),
    }
}

/// The points `skip..skip + n` of the Sobol' sequence of `d` dimensions, see
/// [`crate::sobol_sequence`].
///
/// # Errors
///
/// For a count below 1 and the errors of the sequence.
pub fn sobol_sequence(d: i64, n: i64, seed: Option<u64>, skip: u64) -> Result<Matrix> {
    crate::sobol_sequence(count(d, "d")?, count(n, "n")?, seed, skip)
}

/// The matrix of Saltelli, see [`crate::saltelli`].
///
/// # Errors
///
/// For a count below 1 and the errors of the design.
pub fn saltelli(
    d: i64,
    n: i64,
    second_order: bool,
    seed: Option<u64>,
    skip: u64,
) -> Result<Matrix> {
    crate::saltelli(count(d, "d")?, count(n, "n")?, second_order, seed, skip)
}

/// The design of the extended FAST with the phases of the stream of `seed` or the given ones,
/// see [`crate::fast_sample`].
///
/// # Errors
///
/// For a count below 1, both or neither of a seed and phases, and the errors of the design.
pub fn fast_sample(
    d: i64,
    n: i64,
    m: i64,
    seed: Option<u64>,
    phases: Option<&[f64]>,
) -> Result<Matrix> {
    let (d, n, m) = (count(d, "d")?, count(n, "n")?, count(m, "m")?);
    match (seed, phases) {
        (Some(seed), None) => crate::fast_sample(d, n, m, seed),
        (None, Some(phases)) => crate::fast_sample_with_phases(d, n, m, phases),
        _ => Err(SensitivityError::new(
            "A FAST design takes the seed of its phases or the phases, one of them.",
        )),
    }
}

/// The design of Morris, see [`crate::morris_sample`].
///
/// # Errors
///
/// For a count below 1 and the errors of the design.
pub fn morris_sample(d: i64, trajectories: i64, levels: i64, seed: u64) -> Result<Matrix> {
    let (d, trajectories) = (count(d, "d")?, count(trajectories, "trajectories")?);
    crate::morris_sample(d, trajectories, count(levels, "levels")?, seed)
}

/// The bootstrap of an estimator: its level and resamples, a seed or the given ones of their
/// shape, `check` and `describe` the shape the estimator takes.
pub struct BootstrapArguments<'a> {
    /// The level of the intervals.
    pub conf_level: f64,
    /// The number of resamples drawn from the seed, 100 without.
    pub num_resamples: Option<i64>,
    /// The seed of the resamples.
    pub seed: Option<u64>,
    /// The given resamples and their shape.
    pub resamples: Option<(&'a [i64], &'a [usize])>,
}

impl BootstrapArguments<'_> {
    /// Calls `estimate` with the bootstrap of the arguments, the given resamples checked to be
    /// of `ndim` dimensions which pass `check`.
    fn with<T>(
        &self,
        ndim: usize,
        describe: &str,
        check: impl Fn(&[usize]) -> bool,
        estimate: impl FnOnce(&Bootstrap<'_>) -> Result<T>,
    ) -> Result<T> {
        let given = self
            .resamples
            .map(|(values, shape)| given(values, shape, ndim, describe, check))
            .transpose()?;
        let bootstrap = Bootstrap {
            conf_level: self.conf_level,
            resamples: resamples(self.num_resamples, self.seed, given.as_deref())?,
        };
        estimate(&bootstrap)
    }
}

/// The two dimensions of a matrix of a binding.
fn rows_and_columns(shape: &[usize], what: &str) -> Result<(usize, usize)> {
    match *shape {
        [rows, columns] => Ok((rows, columns)),
        _ => Err(SensitivityError::new(format!(
            "The {what} are a matrix, not an array of the shape {shape:?}."
        ))),
    }
}

/// The Sobol indices of the values `y` (a row per point of a matrix of Saltelli and a column
/// per element), see [`crate::sobol_indices`].
///
/// # Errors
///
/// For values which are no matrix of the design, a count below 1 and the errors of the
/// bootstrap.
pub fn sobol_indices(
    y: &[f64],
    shape: &[usize],
    d: i64,
    second_order: bool,
    bootstrap: &BootstrapArguments<'_>,
    threads: usize,
) -> Result<SobolIndices> {
    let d = count(d, "d")?;
    let (rows, elements) = rows_and_columns(shape, "values")?;
    let step = if second_order { 2 * d + 2 } else { d + 2 };
    let n = rows / step;
    bootstrap.with(
        2,
        "(resamples, n) of the samples",
        |s| s[1] == n,
        |bootstrap| {
            let values = MatrixRef::new(y, rows, elements)?;
            crate::sobol_indices(values, d, second_order, bootstrap, threads)
        },
    )
}

/// The indices of the extended FAST of the values `y` (a row per point of a FAST design and a
/// column per element), see [`crate::fast_indices`].
///
/// # Errors
///
/// For values which are no blocks of the design, a count below 1 and the errors of the
/// bootstrap.
pub fn fast_indices(
    y: &[f64],
    shape: &[usize],
    d: i64,
    m: i64,
    bootstrap: &BootstrapArguments<'_>,
    threads: usize,
) -> Result<FastIndices> {
    let (d, m) = (count(d, "d")?, count(m, "m")?);
    let (rows, elements) = rows_and_columns(shape, "values")?;
    bootstrap.with(
        2,
        "(d, resamples) of the starts of the windows",
        |s| s[0] == d,
        |bootstrap| {
            let values = MatrixRef::new(y, rows, elements)?;
            crate::fast_indices(values, d, m, bootstrap, threads)
        },
    )
}

/// The elementary effects of the values `y` of the trajectories `cube` of a Morris design, see
/// [`crate::morris_effects`].
///
/// # Errors
///
/// For points or values which are no trajectories of the design, a count below 1 and the
/// errors of the bootstrap.
pub fn morris_effects(
    cube: &[f64],
    cube_shape: &[usize],
    y: &[f64],
    shape: &[usize],
    levels: i64,
    bootstrap: &BootstrapArguments<'_>,
    threads: usize,
) -> Result<MorrisEffects> {
    let levels = count(levels, "levels")?;
    let (rows, d) = rows_and_columns(cube_shape, "points")?;
    let (value_rows, elements) = rows_and_columns(shape, "values")?;
    let trajectories = rows / (d + 1);
    bootstrap.with(
        3,
        "(d, resamples, trajectories) of the drawn trajectories",
        |s| s[0] == d && s[2] == trajectories,
        |bootstrap| {
            let points = MatrixRef::new(cube, rows, d)?;
            let values = MatrixRef::new(y, value_rows, elements)?;
            crate::morris_effects(points, values, levels, bootstrap, threads)
        },
    )
}
