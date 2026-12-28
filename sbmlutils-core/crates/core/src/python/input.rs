//! Feed Python containers straight to the same Serde schema as the portable API.
//! Exact builtins only. In particular, PyBool must never be treated as PyInt.
use super::{core, encode, failure};
use pyo3::exceptions::{PyOverflowError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyInt, PyIterator, PyList, PyString};
use serde::de::value::{Error, MapDeserializer, SeqDeserializer};
use serde::de::{Deserialize, Deserializer, Error as _, IntoDeserializer, Visitor};
use std::cell::Cell;

pub(super) fn model(value: &Bound<'_, PyAny>) -> PyResult<core::build::Model> {
    if let Ok(rows) = value.cast::<PyIterator>() {
        return records(rows);
    }
    extract(value, &Cell::new(core::MAX_INPUT), 128)
}

fn extract<T: serde::de::DeserializeOwned>(
    value: &Bound<'_, PyAny>,
    budget: &Cell<usize>,
    depth: u8,
) -> PyResult<T> {
    let before = budget.get();
    let input = || Input {
        value: value.clone(),
        depth,
        budget,
    };
    let schema_error = match T::deserialize(input()) {
        Ok(model) => return Ok(model),
        Err(error) => error,
    };
    // A schema error can precede a cyclic or nonfinite value. On failure
    // only, check the rest of the input to preserve input-limit diagnostics.
    if budget.get() != 0 {
        budget.set(before);
        let error = serde::de::IgnoredAny::deserialize(input())
            .err()
            .unwrap_or(schema_error);
        if budget.get() != 0 {
            return Err(PyValueError::new_err(format!("invalid request: {error}")));
        }
    }
    // Preserve the wire format for tuples, subclasses and unusually large rows.
    let text = encode(value)?;
    // Previous records were charged conservatively. A streaming caller
    // can retry through the full mapping to measure the exact byte count.
    let remaining = before.checked_sub(text.len()).ok_or_else(|| {
        if depth == 128 {
            PyValueError::new_err("model exceeds 64 MiB")
        } else {
            PyOverflowError::new_err("factory record budget exhausted")
        }
    })?;
    budget.set(remaining);
    serde_json::from_str(&text).map_err(|e| failure(core::request_error(e)))
}

/// Consume the model header followed by its collections in source order.
/// Only the current row needs to be live on the Python side.
fn records(rows: &Bound<'_, PyIterator>) -> PyResult<core::build::Model> {
    let mut rows = rows.clone();
    let header = rows
        .next()
        .transpose()?
        .ok_or_else(|| PyValueError::new_err("missing model header"))?;
    let (key, header): (Bound<'_, PyString>, Bound<'_, PyDict>) = header.extract()?;
    if key.to_str()? != "model" {
        return Err(PyValueError::new_err("expected model header"));
    }
    let budget = Cell::new(core::MAX_INPUT);
    let mut model: core::build::Model = extract(header.as_any(), &budget, 128)?;
    // Include the enclosing model and list in each row's depth and charge
    // space for collection names, list delimiters and record separators.
    for item in rows {
        let item = item?;
        let (key, row): (Bound<'_, PyString>, Bound<'_, PyDict>) = item.extract()?;
        let key = key.to_str()?;
        let overhead = key.len().saturating_add(6);
        budget.set(
            budget
                .get()
                .checked_sub(overhead)
                .ok_or_else(|| PyOverflowError::new_err("factory record budget exhausted"))?,
        );
        match key {
            "units" => model.units.push(extract(row.as_any(), &budget, 126)?),
            "compartments" => model
                .compartments
                .push(extract(row.as_any(), &budget, 126)?),
            "species" => model.species.push(extract(row.as_any(), &budget, 126)?),
            "parameters" => model.parameters.push(extract(row.as_any(), &budget, 126)?),
            "functions" => model.functions.push(extract(row.as_any(), &budget, 126)?),
            "assignments" => model.assignments.push(extract(row.as_any(), &budget, 126)?),
            "rules" => model.rules.push(extract(row.as_any(), &budget, 126)?),
            "constraints" => model.constraints.push(extract(row.as_any(), &budget, 126)?),
            "reactions" => model.reactions.push(extract(row.as_any(), &budget, 126)?),
            "events" => model.events.push(extract(row.as_any(), &budget, 126)?),
            _ => return Err(PyValueError::new_err("unknown model collection")),
        }
    }
    Ok(model)
}

struct Input<'a, 'py> {
    value: Bound<'py, PyAny>,
    depth: u8,
    budget: &'a Cell<usize>,
}

impl<'py> Input<'_, 'py> {
    fn child(&self, value: Bound<'py, PyAny>) -> Self {
        Self {
            value,
            depth: self.depth - 1,
            budget: self.budget,
        }
    }

    fn legacy(&self) -> Error {
        self.budget.set(0);
        Error::custom("requires JSON encoding")
    }

    fn charge(&self, bytes: usize) -> Result<(), Error> {
        if self.depth == 0 {
            return Err(Error::custom("model exceeds nesting limit"));
        }
        let left = self.budget.get().saturating_sub(bytes);
        if left == 0 {
            return Err(self.legacy());
        }
        self.budget.set(left);
        Ok(())
    }

    fn text(&self) -> Result<&str, Error> {
        let s = self
            .value
            .cast_exact::<PyString>()
            .map_err(|_| self.legacy())?
            .to_str()
            .map_err(Error::custom)?;
        self.charge(s.len().saturating_mul(6).saturating_add(4))?;
        Ok(s)
    }
}

impl<'de> IntoDeserializer<'de, Error> for Input<'_, '_> {
    type Deserializer = Self;
    fn into_deserializer(self) -> Self {
        self
    }
}

impl<'de> Deserializer<'de> for Input<'_, '_> {
    type Error = Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        // Bound each scalar, container and separator before entering children.
        self.charge(25)?;
        let value = &self.value;
        if value.is_none() {
            visitor.visit_unit()
        } else if value.is_exact_instance_of::<PyString>() {
            visitor.visit_str(self.text()?)
        } else if let Ok(b) = value.cast_exact::<PyBool>() {
            visitor.visit_bool(b.is_true())
        } else if let Ok(i) = value.cast_exact::<PyInt>() {
            visitor.visit_i64(i.extract().map_err(|_| self.legacy())?)
        } else if let Ok(f) = value.cast_exact::<PyFloat>() {
            if !f.value().is_finite() {
                return Err(Error::custom(
                    "use explicit SBML strings for nonfinite values",
                ));
            }
            visitor.visit_f64(f.value())
        } else if let Ok(dict) = value.cast_exact::<PyDict>() {
            let pairs = dict.iter().map(|(k, v)| (self.child(k), self.child(v)));
            visitor.visit_map(MapDeserializer::new(pairs))
        } else if let Ok(list) = value.cast_exact::<PyList>() {
            visitor.visit_seq(SeqDeserializer::new(list.iter().map(|v| self.child(v))))
        } else {
            Err(self.legacy())
        }
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_str(self.text()?)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_enum(self.text()?.into_deserializer())
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if self.value.is_none() {
            self.charge(5)?;
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf unit
        unit_struct newtype_struct seq tuple tuple_struct map struct ignored_any
    }
}
