//! The numbers of the request `fit/1` which may be infinite or `NaN`, as JSON writes the numbers
//! of sbmlsim: a number, `null` for `NaN` and the strings `"inf"` and `"-inf"` (also `"NaN"`)
//! for what JSON has no number of. Every form is read back as the double it is, a number of a
//! host which has infinities (pythonize) as well, so a request reads back bitwise.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A number as JSON writes it.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Number {
    Finite(f64),
    Text(String),
    Null(()),
}

fn encode(x: f64) -> Number {
    if x.is_finite() {
        Number::Finite(x)
    } else if x.is_nan() {
        Number::Null(())
    } else if x > 0.0 {
        Number::Text("inf".to_string())
    } else {
        Number::Text("-inf".to_string())
    }
}

fn decode<E: serde::de::Error>(number: Number) -> Result<f64, E> {
    match number {
        Number::Finite(x) => Ok(x),
        Number::Null(()) => Ok(f64::NAN),
        Number::Text(text) => match text.as_str() {
            "inf" | "Infinity" => Ok(f64::INFINITY),
            "-inf" | "-Infinity" => Ok(f64::NEG_INFINITY),
            "NaN" | "nan" => Ok(f64::NAN),
            other => Err(E::custom(format!("'{other}' is no number"))),
        },
    }
}

/// A number.
pub mod one {
    use super::*;

    /// Writes the number(s).
    pub fn serialize<S: Serializer>(x: &f64, serializer: S) -> Result<S::Ok, S::Error> {
        encode(*x).serialize(serializer)
    }

    /// Reads the number(s).
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
        decode(Number::deserialize(deserializer)?)
    }
}

/// A list of numbers.
pub mod many {
    use super::*;

    /// Writes the number(s).
    pub fn serialize<S: Serializer>(xs: &[f64], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(xs.iter().map(|x| encode(*x)))
    }

    /// Reads the number(s).
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<f64>, D::Error> {
        Vec::<Number>::deserialize(deserializer)?
            .into_iter()
            .map(decode)
            .collect()
    }
}

/// The rows of a matrix, every number as [`many`] writes it.
pub mod rows {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct Row(#[serde(with = "super::many")] Vec<f64>);

    /// Writes the rows.
    pub fn serialize<S: Serializer>(rows: &[Vec<f64>], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(rows.iter().map(|row| Row(row.clone())))
    }

    /// Reads the rows.
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<Vec<f64>>, D::Error> {
        let rows: Vec<Row> = Vec::deserialize(deserializer)?;
        Ok(rows.into_iter().map(|row| row.0).collect())
    }
}

/// A list of numbers which may be absent.
pub mod optional {
    use super::*;

    #[allow(clippy::ref_option)]
    /// Writes the number(s).
    pub fn serialize<S: Serializer>(
        xs: &Option<Vec<f64>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match xs {
            None => serializer.serialize_none(),
            Some(xs) => serializer.collect_seq(xs.iter().map(|x| encode(*x))),
        }
    }

    /// Reads the number(s).
    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Vec<f64>>, D::Error> {
        Option::<Vec<Number>>::deserialize(deserializer)?
            .map(|xs| xs.into_iter().map(decode).collect())
            .transpose()
    }
}
