//! The sampling of sbmlsim-core: the designs of a scan, their distributions, the grammar of the
//! distrib formulas and the domains of the quantities of a model, which replace the python of
//! `sbmlsim.simulation.sampling`, `sbmlsim.distrib` and `sbmlsim.domains`.
//!
//! The crate knows no simulation: a function takes numbers, a dictionary of a distribution or
//! the text of an SBML model and returns numbers, and the caller (the python bindings, the
//! JavaScript ones of `compiler.wasm`) keeps the flow. The modules:
//!
//! - [`design`]: the contract `design/1`, the designs of a scan (`local`, `random`, `lhs`,
//!   `sobol`, `fast`, `morris`, `population` and the designs of a fit, [`fit`]) with the values of
//!   their targets and their records, and the unit cube of a recorded design; the reordering of
//!   Iman and Conover of a correlated hypercube is [`iman_conover`]. The designs draw from the
//!   streams of sbmlsim-core; the references of their targets come from the engine core
//!   (`sbmlsim_scan::references_request`), which the crate does not depend on.
//! - [`distributions`]: the distributions (`Uniform`, `LogUniform`, `Normal`, `LogNormal`,
//!   `Truncated`, `Empirical`, `Fixed`), built from the dictionary of their `to_dict` of
//!   sbmlsim, with their quantiles (`ppf`), distribution functions (`cdf`) and units.
//! - [`distrib`]: the formulas of the distributions of the fitted parameters of distrib
//!   (`normal(mean, sd[, lower, upper])`, `lognormal(mu, sigma[, lower, upper])`,
//!   `uniform(lower, upper)`), their support and their distributions.
//! - [`domains`]: the domain of a quantity, its interval and value set, the clip of a value and
//!   of an interval onto it, and the domains an SBML model states with distrib.
//! - [`local`]: the local sensitivity index of a scan over a local design, the central
//!   differences of its values over the steps of its targets (`raw` and `normalized`).
//! - [`units`]: the units a host defines (`units` of a request, name to expression), which
//!   every quantity of a call converts with ([`units::with_units`]).
//! - [`datum`]: the values a host gives and takes, a dictionary of python or JSON
//!   ([`Datum`]), and a number or a quantity of a distribution ([`Number`]).
//!
//! # Accuracy
//!
//! The tests hold every function to the values and the errors of sbmlsim 0.56, computed once
//! by `scripts/sampling_fixtures.py` of sbmlsim and stored in `testdata/sampling`
//! (`tests/fixtures.rs`, `tests/designs.rs`; the draws of the designs which sbmlsim drew with
//! numpy are held to their statistics instead): the bits where sbmlsim computes with the same operations (the
//! uniform, normal, truncated normal, empirical and fixed distributions, whose normal
//! distribution sbmlsim took from sbmlsim-core already, the grammar and the domains), and 4
//! units in the last place where numpy or the C library computed a logarithm, a power or an
//! exponential (the log-uniform and the log-normal distribution).
//!
//! # Errors and sizes
//!
//! An error is a [`SamplingError`]: the message of the exception sbmlsim raised and its
//! [`ErrorKind`], the class of that exception (a `ValueError` mostly, a `TypeError` of a field
//! a distribution does not have), set where the error is made. A message names a distribution
//! as python writes it (`Normal(mean=1, sd=0, cv=None) needs a positive standard deviation.`).
//! An array a function makes is reserved as numpy reserves it (`sbmlsim_stats::size`), so one
//! past what an array holds is numpy's `ValueError` (`array is too big`).
//!
//! # Determinism
//!
//! Every transcendental function comes from the crate libm, so one input gives the same bits on
//! every target, natively and in wasm: the tests hold the hashes of the bits of the values of
//! every fixture, natively and under wasmtime (`--target wasm32-wasip1`).

pub mod datum;
pub mod design;
mod designs;
pub mod distrib;
pub mod distributions;
pub mod domains;
mod error;
pub mod fit;
pub mod iman_conover;
pub mod local;
pub mod propagation;
pub mod uncertain;
pub mod units;

pub use datum::{Datum, Number};
pub use distributions::{Distribution, EPS, Quantity};
pub use error::{ErrorKind, Result, SamplingError};
