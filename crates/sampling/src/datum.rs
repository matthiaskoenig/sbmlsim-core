//! The values a host gives and takes: [`Datum`], the value of a dictionary of python or of a
//! JSON value, and [`Number`], a number or a quantity of a distribution.
//!
//! A dictionary of sbmlsim (`to_dict` of a distribution) reaches the crate through serde, from
//! python (`pythonize`) or from JSON. [`Datum`] keeps what JSON and `serde_json::Value` lose:
//! the order of the keys of a dictionary, an integer apart from a float (python writes `1`
//! where it was given the int 1 and `1.0` for the float) and the doubles which JSON cannot
//! hold. In JSON these are the strings `"inf"`, `"-inf"` and `"nan"` ([`Datum::to_json`]), and
//! a number of a distribution is read from such a string as well.

use sbmlsim_stats::python::{python_repr, python_str_repr};
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::{Result, SamplingError};

/// A value of a dictionary of python or of a JSON document.
#[derive(Debug, Clone, PartialEq)]
pub enum Datum {
    /// `None`, `null`.
    Null,
    /// A boolean.
    Bool(bool),
    /// An integer, of 128 bits, so every seed of 64 bits and one past them are exact.
    Int(i128),
    /// A float.
    Float(f64),
    /// A string.
    Text(String),
    /// A list or a tuple.
    List(Vec<Datum>),
    /// A dictionary, its keys in their order.
    Map(Vec<(String, Datum)>),
}

impl Datum {
    /// The value of a key of a dictionary, `None` of a key it does not have or of another
    /// value.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Datum> {
        match self {
            Self::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The value as JSON: a double which JSON cannot hold is the string `"inf"`, `"-inf"` or
    /// `"nan"`.
    #[must_use]
    pub fn to_json(&self) -> Value {
        match self {
            Self::Null => Value::Null,
            Self::Bool(b) => Value::Bool(*b),
            Self::Int(i) => int_json(*i),
            Self::Float(x) => float_json(*x),
            Self::Text(s) => Value::String(s.clone()),
            Self::List(items) => Value::Array(items.iter().map(Self::to_json).collect()),
            Self::Map(entries) => Value::Object(
                entries
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_json()))
                    .collect(),
            ),
        }
    }

    /// The text python writes the value with, `repr`.
    #[must_use]
    pub fn repr(&self) -> String {
        match self {
            Self::Null => "None".to_owned(),
            Self::Bool(b) => if *b { "True" } else { "False" }.to_owned(),
            Self::Int(i) => i.to_string(),
            Self::Float(x) => python_repr(*x),
            Self::Text(s) => python_str_repr(s),
            Self::List(items) => format!(
                "[{}]",
                items.iter().map(Self::repr).collect::<Vec<_>>().join(", ")
            ),
            Self::Map(entries) => format!(
                "{{{}}}",
                entries
                    .iter()
                    .map(|(k, v)| format!("{}: {}", python_str_repr(k), v.repr()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// The double of a number, of a float, an integer or one of the strings of the doubles
    /// JSON cannot hold; `None` of another value.
    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            // an integer of python is converted as `float` converts it, to the nearest double
            #[allow(clippy::cast_precision_loss)]
            Self::Int(i) => Some(*i as f64),
            Self::Float(x) => Some(*x),
            Self::Text(s) => match s.as_str() {
                "inf" | "Infinity" => Some(f64::INFINITY),
                "-inf" | "-Infinity" => Some(f64::NEG_INFINITY),
                "nan" | "NaN" => Some(f64::NAN),
                _ => None,
            },
            _ => None,
        }
    }

    /// The rows of a matrix of numbers, a list of lists of numbers (see [`Datum::as_f64`]);
    /// `None` of another value.
    #[must_use]
    pub fn as_rows(&self) -> Option<Vec<Vec<f64>>> {
        let Self::List(rows) = self else {
            return None;
        };
        rows.iter()
            .map(|row| match row {
                Self::List(items) => items.iter().map(Self::as_f64).collect(),
                _ => None,
            })
            .collect()
    }
}

/// An integer as JSON: one of 64 bits as itself, a larger one as the nearest double, which JSON
/// readers take a number of so many digits as.
fn int_json(i: i128) -> Value {
    if let Ok(i) = i64::try_from(i) {
        Value::from(i)
    } else if let Ok(u) = u64::try_from(i) {
        Value::from(u)
    } else {
        #[allow(clippy::cast_precision_loss)]
        float_json(i as f64)
    }
}

/// A double as JSON, the strings of the ones JSON cannot hold.
pub(crate) fn float_json(x: f64) -> Value {
    if x.is_nan() {
        Value::String("nan".into())
    } else if x.is_infinite() {
        Value::String(if x > 0.0 { "inf" } else { "-inf" }.into())
    } else {
        Value::from(x)
    }
}

impl Serialize for Datum {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        match self {
            Self::Null => serializer.serialize_none(),
            Self::Bool(b) => serializer.serialize_bool(*b),
            Self::Int(i) => match i64::try_from(*i) {
                Ok(i) => serializer.serialize_i64(i),
                Err(_) => serializer.serialize_i128(*i),
            },
            Self::Float(x) => serializer.serialize_f64(*x),
            Self::Text(s) => serializer.serialize_str(s),
            Self::List(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Self::Map(entries) => {
                let mut map = serializer.serialize_map(Some(entries.len()))?;
                for (k, v) in entries {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for Datum {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        deserializer.deserialize_any(DatumVisitor)
    }
}

/// The visitor of a [`Datum`], of any value.
struct DatumVisitor;

impl<'de> Visitor<'de> for DatumVisitor {
    type Value = Datum;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a value of a dictionary of python or of JSON")
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> std::result::Result<Datum, E> {
        Ok(Datum::Bool(v))
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<Datum, E> {
        Ok(Datum::Int(i128::from(v)))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<Datum, E> {
        // an integer past the integers of 64 bits is the float python converts it to
        #[allow(clippy::cast_precision_loss)]
        Ok(Datum::Int(i128::from(v)))
    }

    fn visit_i128<E: de::Error>(self, v: i128) -> std::result::Result<Datum, E> {
        Ok(Datum::Int(v))
    }

    fn visit_u128<E: de::Error>(self, v: u128) -> std::result::Result<Datum, E> {
        // an integer past the integers of 128 bits is the float python converts it to
        #[allow(clippy::cast_precision_loss)]
        Ok(i128::try_from(v).map_or(Datum::Float(v as f64), Datum::Int))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<Datum, E> {
        Ok(Datum::Float(v))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<Datum, E> {
        Ok(Datum::Text(v.to_owned()))
    }

    fn visit_string<E: de::Error>(self, v: String) -> std::result::Result<Datum, E> {
        Ok(Datum::Text(v))
    }

    fn visit_none<E: de::Error>(self) -> std::result::Result<Datum, E> {
        Ok(Datum::Null)
    }

    fn visit_unit<E: de::Error>(self) -> std::result::Result<Datum, E> {
        Ok(Datum::Null)
    }

    fn visit_some<D: Deserializer<'de>>(self, d: D) -> std::result::Result<Datum, D::Error> {
        Datum::deserialize(d)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<Datum, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            items.push(item);
        }
        Ok(Datum::List(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Datum, A::Error> {
        let mut entries: Vec<(String, Datum)> = Vec::new();
        while let Some((key, value)) = map.next_entry::<String, Datum>()? {
            // a key given twice keeps its first place and its last value, as a dict of python
            match entries.iter_mut().find(|(k, _)| *k == key) {
                Some(entry) => entry.1 = value,
                None => entries.push((key, value)),
            }
        }
        Ok(Datum::Map(entries))
    }
}

/// A number of a distribution: a float or an integer of python, or a quantity, a number with
/// its unit (`{"value": 2.0, "unit": "milligram"}`, `_encode` of sbmlsim).
///
/// An integer is kept apart from a float only for the text python writes it with (`1` and
/// `1.0`); the crate computes with the double.
#[derive(Debug, Clone, PartialEq)]
pub struct Number {
    /// The double of the number, the magnitude of a quantity.
    pub value: f64,
    /// The unit of a quantity, `None` of a plain number.
    pub unit: Option<String>,
    /// Whether the number (the magnitude of a quantity) is an integer of python.
    pub integer: bool,
}

impl Number {
    /// A plain float.
    #[must_use]
    pub fn float(value: f64) -> Self {
        Self {
            value,
            unit: None,
            integer: false,
        }
    }

    /// A quantity of a float and its unit.
    #[must_use]
    pub fn quantity(value: f64, unit: impl Into<String>) -> Self {
        Self {
            value,
            unit: Some(unit.into()),
            integer: false,
        }
    }

    /// The number of a value: `None` of `None`, a float or an integer, a string of a double JSON
    /// cannot hold, or a quantity, a dictionary of exactly the keys `value` and `unit`.
    ///
    /// # Errors
    ///
    /// A `TypeError` of any other value.
    pub fn from_datum(datum: &Datum) -> Result<Option<Self>> {
        if let Datum::Null = datum {
            return Ok(None);
        }
        if let Datum::Map(entries) = datum
            && entries.len() == 2
            && let (Some(value), Some(Datum::Text(unit))) = (datum.get("value"), datum.get("unit"))
        {
            let magnitude = Self::plain(value).ok_or_else(|| not_a_number(datum))?;
            return Ok(Some(Self {
                unit: Some(unit.clone()),
                ..magnitude
            }));
        }
        Self::plain(datum)
            .map(Some)
            .ok_or_else(|| not_a_number(datum))
    }

    /// A plain number of a value, `None` of another value.
    fn plain(datum: &Datum) -> Option<Self> {
        Some(Self {
            value: datum.as_f64()?,
            unit: None,
            integer: matches!(datum, Datum::Int(_)),
        })
    }

    /// The number as the value of a dictionary, `_encode` of sbmlsim.
    #[must_use]
    pub fn to_datum(&self) -> Datum {
        let magnitude = self.magnitude_datum();
        match &self.unit {
            Some(unit) => Datum::Map(vec![
                ("value".into(), magnitude),
                ("unit".into(), Datum::Text(unit.clone())),
            ]),
            None => magnitude,
        }
    }

    /// The magnitude as a value: an integer where python has one.
    fn magnitude_datum(&self) -> Datum {
        if self.integer {
            // an integer of python which a double holds exactly
            #[allow(clippy::cast_possible_truncation)]
            let int = self.value as i64;
            #[allow(clippy::cast_precision_loss)]
            if int as f64 == self.value {
                return Datum::Int(i128::from(int));
            }
        }
        Datum::Float(self.value)
    }

    /// The text of the magnitude as python writes it: `2` of an integer, `2.0` of a float.
    fn magnitude_text(&self) -> String {
        match self.magnitude_datum() {
            Datum::Int(i) => i.to_string(),
            _ => python_repr(self.value),
        }
    }

    /// The text python writes the number with in the `repr` of a distribution: `2.0`, `2` or
    /// `Quantity(2.0, "milligram")`.
    #[must_use]
    pub fn repr(&self) -> String {
        match &self.unit {
            Some(unit) => format!("Quantity({}, \"{unit}\")", self.magnitude_text()),
            None => self.magnitude_text(),
        }
    }

    /// The text python writes the number with in an f-string, `str`: `2.0` or `2.0 milligram`.
    #[must_use]
    pub fn text(&self) -> String {
        match &self.unit {
            Some(unit) => format!("{} {unit}", self.magnitude_text()),
            None => self.magnitude_text(),
        }
    }
}

/// The error of a value which is no number.
fn not_a_number(datum: &Datum) -> SamplingError {
    SamplingError::r#type(format!(
        "{} is no number and no quantity {{\"value\": ..., \"unit\": ...}}",
        datum.repr()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_datum_keeps_the_order_the_integers_and_the_doubles_json_cannot_hold() {
        let datum: Datum =
            serde_json::from_str(r#"{"b": 1, "a": 1.0, "c": "-inf", "d": null}"#).unwrap();
        let Datum::Map(entries) = &datum else {
            panic!("a map")
        };
        assert_eq!(entries[0], ("b".into(), Datum::Int(1)));
        assert_eq!(entries[1], ("a".into(), Datum::Float(1.0)));
        assert_eq!(
            datum.get("c").and_then(Datum::as_f64),
            Some(f64::NEG_INFINITY)
        );
        assert_eq!(
            Datum::Float(f64::NAN).to_json(),
            Value::String("nan".into())
        );
        assert_eq!(datum.repr(), "{'b': 1, 'a': 1.0, 'c': '-inf', 'd': None}");
    }

    #[test]
    fn a_number_is_written_as_python_writes_it() {
        let int = Number::from_datum(&Datum::Int(2)).unwrap().unwrap();
        assert_eq!((int.repr(), int.text()), ("2".into(), "2".into()));
        let quantity: Datum = serde_json::from_str(r#"{"value": 1e-05, "unit": "mg"}"#).unwrap();
        let q = Number::from_datum(&quantity).unwrap().unwrap();
        assert_eq!(q.repr(), "Quantity(1e-05, \"mg\")");
        assert_eq!(q.text(), "1e-05 mg");
        assert_eq!(q.to_datum(), quantity);
        assert_eq!(Number::from_datum(&Datum::Null).unwrap(), None);
        let error = Number::from_datum(&Datum::Text("x".into())).unwrap_err();
        assert_eq!(error.kind, crate::ErrorKind::Type);
    }
}
