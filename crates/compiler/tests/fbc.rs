//! A model with the flux bounds of version 1 of the package `fbc` compiles: the bounds say what
//! a flux balance problem of the model is and play no part in the mathematics the compiler
//! builds, so the model compiles to what it compiles to without them.

use sbmlsim_compiler::{CompileOptions, compile};

/// The kinetic model with the flux bounds of version 1 of `testdata/models`.
const FBC_BOUNDS_V1: &str = include_str!("../../../testdata/models/fbc_bounds_v1.xml");

#[test]
fn a_model_with_the_flux_bounds_of_version_1_compiles_as_without_them() {
    let (head, rest) = FBC_BOUNDS_V1.split_once("<fbc:listOfFluxBounds>").unwrap();
    let (_, tail) = rest.split_once("</fbc:listOfFluxBounds>").unwrap();
    let without = format!("{head}{tail}");
    let options = CompileOptions::default();
    let compiled = compile(FBC_BOUNDS_V1, &options).unwrap();
    assert_eq!(compiled, compile(&without, &options).unwrap());
    assert_eq!(compiled.description.id, "fbc_bounds_v1");
}
