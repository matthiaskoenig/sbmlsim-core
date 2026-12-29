//! The place of [burn-tch](https://crates.io/crates/burn-tch), the LibTorch backend of burn.
//!
//! `burn-dispatch` names it as an optional dependency. No feature of the workspace enables it,
//! so it is never built, but cargo writes it and what it depends on into `Cargo.lock`: `tch`,
//! `torch-sys` and through them `zip` 0.6, whose advisories (GHSA-m665-v7pm-7grj,
//! GHSA-8hxf-qr8p-62x4) have no fix within the versions burn-tch 0.22 accepts. This crate
//! replaces it (`[patch.crates-io]`), so none of them is in the lock. It can go when the burn
//! of the workspace needs no `zip` below 9.0.5.

compile_error!(
    "the LibTorch backend of burn is not part of sbmlsim-core, see crates/burn-tch/src/lib.rs"
);
