//! The functions of the expansion as the bindings take their arguments: the signed integers of
//! python and of JavaScript and arrays with their shapes, checked with the messages of
//! `sbmlsim_core.chaos`.
//!
//! The python bindings (`crates/python/src/chaos.rs`) and the JavaScript ones
//! (`crates/wasm/src/chaos.rs`, `js/chaos.mjs`) convert their arguments into slices, shapes and
//! integers and call these, so a refused argument gives one message in both.

use crate::{Basis, ChaosError, ChaosFit, FitOptions, POINTS_PER_TERM, Shape};

/// Whether `n` points support a basis of `terms` terms, see [`crate::supported`], with the
/// comparisons python makes of integers of any sign.
#[must_use]
pub fn supported(n: i64, terms: i64) -> bool {
    match (usize::try_from(n), usize::try_from(terms)) {
        (Ok(n), Ok(terms)) => crate::supported(n, terms),
        // python compares the int with the float `POINTS_PER_TERM * terms`
        #[allow(clippy::cast_precision_loss)]
        _ => n as f64 >= POINTS_PER_TERM * terms as f64 && i128::from(n) > i128::from(terms) + 1,
    }
}

/// The multi-indices of a truncated basis, see [`crate::expansion`].
///
/// # Errors
///
/// For no input, a negative degree, a `q` outside of `(0, 1]`, a cap below 1 and a basis of
/// more than [`crate::MAX_TERMS`] terms.
pub fn expansion(
    d: i64,
    degree: i64,
    q: f64,
    max_interaction: Option<i64>,
) -> Result<Basis, ChaosError> {
    let inputs = usize::try_from(d)
        .ok()
        .filter(|&inputs| inputs >= 1)
        .ok_or_else(|| {
            ChaosError::Argument(format!("The basis needs at least one input, not {d}."))
        })?;
    let degree = u32::try_from(degree).map_err(|_| {
        if degree < 0 {
            ChaosError::Argument(format!("The degree must not be negative, not {degree}."))
        } else {
            // a degree past the integers of u32 has more terms than any basis is allowed
            ChaosError::Terms {
                degree: u32::MAX,
                inputs,
            }
        }
    })?;
    let max_interaction = max_interaction
        .map(|cap| {
            usize::try_from(cap)
                .ok()
                .filter(|&cap| cap >= 1)
                .ok_or(ChaosError::Interaction(cap))
        })
        .transpose()?;
    crate::expansion(inputs, degree, q, max_interaction)
}

/// The basis of multi-indices of a shape, a row of degrees per term.
///
/// # Errors
///
/// For multi-indices which are not two-dimensional and for a negative degree.
pub fn basis(multi_indices: &[i64], shape: &[usize]) -> Result<Basis, ChaosError> {
    let [_, inputs] = *shape else {
        return Err(two_dimensional());
    };
    let degrees = multi_indices
        .iter()
        .map(|&degree| {
            u32::try_from(degree).map_err(|_| {
                ChaosError::Argument(format!(
                    "A degree of the multi-indices must not be negative, not {degree}."
                ))
            })
        })
        .collect::<Result<Vec<u32>, ChaosError>>()?;
    Basis::from_multi_indices(inputs, &degrees)
}

/// The error of points or multi-indices which are not two-dimensional.
fn two_dimensional() -> ChaosError {
    ChaosError::Argument("The points and the multi-indices are two-dimensional.".into())
}

/// The number of points of a shape for a basis, a row of its inputs per point.
fn points(shape: &[usize], basis: &Basis) -> Result<usize, ChaosError> {
    let [n, inputs] = *shape else {
        return Err(two_dimensional());
    };
    if inputs != basis.inputs() {
        return Err(ChaosError::Argument(format!(
            "The points have {inputs} inputs, the multi-indices {}.",
            basis.inputs()
        )));
    }
    Ok(n)
}

/// The design matrix of the basis of multi-indices at points, row major, and its rows and
/// columns, see [`Basis::design_matrix`].
///
/// # Errors
///
/// For points or multi-indices which are not two-dimensional or whose inputs differ.
pub fn design_matrix(
    u: &[f64],
    u_shape: &[usize],
    multi_indices: &[i64],
    multi_shape: &[usize],
    threads: usize,
) -> Result<(Vec<f64>, [usize; 2]), ChaosError> {
    let basis = basis(multi_indices, multi_shape)?;
    let n = points(u_shape, &basis)?;
    Ok((basis.design_matrix(u, threads)?, [n, basis.len()]))
}

/// The values of an expansion at points, row major, and their shape: a row per point and a
/// column per element for coefficients of a row per term, a value per point for coefficients
/// of a value per term, see [`Basis::predict`].
///
/// # Errors
///
/// For points or multi-indices which are not two-dimensional or whose inputs differ, and for
/// coefficients which are not of a value or a row per term.
pub fn predict(
    u: &[f64],
    u_shape: &[usize],
    multi_indices: &[i64],
    multi_shape: &[usize],
    coefficients: &[f64],
    coefficients_shape: &[usize],
    threads: usize,
) -> Result<(Vec<f64>, Vec<usize>), ChaosError> {
    let basis = basis(multi_indices, multi_shape)?;
    let n = points(u_shape, &basis)?;
    let (terms, elements) = match *coefficients_shape {
        [terms] => (terms, None),
        [terms, elements] => (terms, Some(elements)),
        _ => {
            return Err(ChaosError::Argument(
                "The coefficients are one value per term or a row per term.".into(),
            ));
        }
    };
    if terms != basis.len() {
        return Err(ChaosError::Argument(format!(
            "The basis has {} terms, the coefficients {terms}.",
            basis.len()
        )));
    }
    let predicted = basis.predict(u, coefficients, elements.unwrap_or(1), threads)?;
    let shape = match elements {
        Some(elements) => vec![n, elements],
        None => vec![n],
    };
    Ok((predicted, shape))
}

/// The fit of an expansion of the values `y` at the points `u`, both of their shapes, see
/// [`crate::fit()`].
///
/// # Errors
///
/// For points or values which are not two-dimensional and the errors of the fit.
pub fn fit(
    u: &[f64],
    u_shape: &[usize],
    y: &[f64],
    y_shape: &[usize],
    options: &FitOptions,
) -> Result<ChaosFit, ChaosError> {
    let (&[points, inputs], &[rows, elements]) = (u_shape, y_shape) else {
        return Err(ChaosError::Argument(
            "The points and the values are two-dimensional.".into(),
        ));
    };
    let shape = Shape {
        points,
        inputs,
        rows,
        elements,
    };
    crate::fit(u, y, shape, options)
}
