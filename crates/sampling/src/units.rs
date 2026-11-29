//! The units of the host: the units a host defines (sbmlsim's `define_unit`, the unit
//! definitions of a model whose factor is no prefix), which the registry of pint of
//! `sbmlsim-units` does not have.
//!
//! A request gives them as `units`, the name and the expression of every unit in the order of
//! their definitions (a later definition may name an earlier one), as `units` of `scan/1`;
//! [`with_units`] defines them in a registry of its own before anything of the request is read
//! and converts every quantity of the call with it, so a distribution of `IU_x` converts a
//! bound in `milliIU_x`. A call without units converts with the registry of pint alone. The
//! registry of the units of the last call is kept per thread, so the calls of one host with
//! the same units define them once.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::LazyLock;

use sbmlsim_units::{Registry, UnitError};

use crate::datum::Datum;
use crate::{Result, SamplingError};

/// The units of the host: the name and the expression of every unit, in the order of their
/// definitions.
pub type Units = Vec<(String, String)>;

/// The registry of the units of pint, which converts the quantities of a call without units.
static BUILTIN: LazyLock<Registry> = LazyLock::new(Registry::new);

thread_local! {
    /// The registry of the units of the call which runs on this thread, see [`with_units`].
    static CURRENT: RefCell<Option<Rc<Registry>>> = const { RefCell::new(None) };
    /// The units of the last calls with units and their registries, the most recent first, at
    /// most [`KEPT`]: a host which alternates between a few sets of units (two models of a
    /// run) builds each registry once.
    static LAST: RefCell<Vec<(Units, Rc<Registry>)>> = const { RefCell::new(Vec::new()) };
}

/// The units of a field `units` of a request: a dictionary of names to expressions, in its
/// order; `None` (absent) is no unit.
///
/// # Errors
///
/// A `TypeError` of a value which is no dictionary of strings.
pub fn units_of(datum: Option<&Datum>) -> Result<Units> {
    match datum {
        None | Some(Datum::Null) => Ok(Vec::new()),
        Some(Datum::Map(entries)) => entries
            .iter()
            .map(|(name, expression)| match expression {
                Datum::Text(expression) => Ok((name.clone(), expression.clone())),
                other => Err(SamplingError::r#type(format!(
                    "The expression of the unit '{name}' of the host is a string, not {}.",
                    other.repr()
                ))),
            })
            .collect(),
        Some(other) => Err(SamplingError::r#type(format!(
            "The units of the host are a dictionary of names to expressions, not {}.",
            other.repr()
        ))),
    }
}

/// The registries of the units of the host a thread keeps, see `LAST`.
const KEPT: usize = 4;

/// The registry of the units of pint with the units of the host.
fn registry_of(units: &[(String, String)]) -> Result<Rc<Registry>> {
    if let Some(registry) = LAST.with(|last| {
        let mut last = last.borrow_mut();
        let at = last.iter().position(|(kept, _)| kept.as_slice() == units)?;
        // the one used now becomes the most recent
        let entry = last.remove(at);
        let registry = Rc::clone(&entry.1);
        last.insert(0, entry);
        Some(registry)
    }) {
        return Ok(registry);
    }
    let mut registry = BUILTIN.clone();
    for (name, expression) in units {
        registry.define(name, expression).map_err(|error| {
            SamplingError::value(format!(
                "The unit '{name}' = '{expression}' of the host: {error}"
            ))
        })?;
    }
    let registry = Rc::new(registry);
    LAST.with(|last| {
        let mut last = last.borrow_mut();
        last.insert(0, (units.to_vec(), Rc::clone(&registry)));
        last.truncate(KEPT);
    });
    Ok(registry)
}

/// Sets the registry of the current call back when the call ends, also when it fails.
struct Restore(Option<Rc<Registry>>);

impl Drop for Restore {
    fn drop(&mut self) {
        let previous = self.0.take();
        CURRENT.with(|current| *current.borrow_mut() = previous);
    }
}

/// Runs `f` with the units of the host defined, see the module; without units `f` converts
/// with the registry of the call around it, the registry of pint at the top.
///
/// # Errors
///
/// A `ValueError` of a definition the registry refuses (a name which is no identifier, an
/// expression which does not parse, a name of a unit of another factor or other dimensions),
/// naming the unit, and the errors of `f`.
pub fn with_units<T>(units: &[(String, String)], f: impl FnOnce() -> Result<T>) -> Result<T> {
    if units.is_empty() {
        return f();
    }
    let registry = registry_of(units)?;
    let previous = CURRENT.with(|current| current.borrow_mut().replace(registry));
    let _restore = Restore(previous);
    f()
}

/// The factor of a unit into another one, as pint converts it, with the units of the host of
/// the current call.
pub(crate) fn factor(from: &str, to: &str) -> std::result::Result<f64, UnitError> {
    CURRENT.with(|current| match current.borrow().as_ref() {
        Some(registry) => registry.factor(from, to),
        None => BUILTIN.factor(from, to),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(pairs: &[(&str, &str)]) -> Units {
        pairs
            .iter()
            .map(|(n, e)| ((*n).to_owned(), (*e).to_owned()))
            .collect()
    }

    #[test]
    fn a_unit_of_the_host_converts_inside_the_call_only() {
        let host = units(&[("IU_x", "0.6 * microgram")]);
        assert!(factor("IU_x", "milliIU_x").is_err());
        let found = with_units(&host, || Ok(factor("IU_x", "milliIU_x").unwrap())).unwrap();
        assert!((found - 1000.0).abs() < 1e-9);
        assert!(factor("IU_x", "milliIU_x").is_err());
    }

    #[test]
    fn a_later_definition_names_an_earlier_one() {
        let host = units(&[("weird", "7.3 * second"), ("twice", "2 * weird")]);
        let found = with_units(&host, || Ok(factor("twice", "second").unwrap())).unwrap();
        assert!((found - 14.6).abs() < 1e-12);
    }

    #[test]
    fn a_definition_the_registry_refuses_names_the_unit() {
        let error = with_units(&units(&[("second", "2 * second")]), || Ok(())).unwrap_err();
        assert!(
            error
                .message
                .starts_with("The unit 'second' = '2 * second' of the host:"),
            "{}",
            error.message
        );
        let error = with_units(&units(&[("a b", "second")]), || Ok(())).unwrap_err();
        assert!(error.message.starts_with("The unit 'a b' = 'second'"));
    }

    #[test]
    fn the_units_of_a_request_keep_their_order() {
        let datum = Datum::Map(vec![
            ("b".into(), Datum::Text("second".into())),
            ("a".into(), Datum::Text("2 * b".into())),
        ]);
        assert_eq!(
            units_of(Some(&datum)).unwrap(),
            units(&[("b", "second"), ("a", "2 * b")])
        );
        assert!(units_of(Some(&Datum::Int(1))).is_err());
        assert!(units_of(None).unwrap().is_empty());
    }
}
