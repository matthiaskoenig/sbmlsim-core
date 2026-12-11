//! The store of the results of the analyses of a problem, the contract `results/1`.
//!
//! A store is one JSON document: the identity of the problem (the digest of its files, the
//! version of the engine and the ids of its estimated parameters) and a list of entries, each a
//! `kind`, an optional `name` and a `value`. The kinds `fit` ([`FitRuns`]), `profile`
//! ([`Profiles`]), `sample` ([`SampleAnswer`]), `ensemble` ([`EnsemblePrediction`]) and
//! `select` ([`SelectAnswer`]) are the answers of the analyses of [`crate::Executor`] (and of python and of a page), every other kind an opaque value which a
//! store keeps as it is, so another analysis adds its answers without a new contract.
//!
//! Every number reads back as the double it was, an infinity, a `NaN` and a negative zero
//! included:
//!
//! - an array of doubles, of any rectangular nesting, is the object `{"f64": "<base64>",
//!   "shape": [n, m, ...]}`: the base64 (RFC 4648, standard alphabet, `=` padding) of its
//!   doubles (IEEE 754 binary64, little endian) in row-major order, every bit kept; without
//!   `shape` it is one array of all of them, the encoded column of `figure/1`;
//! - a double which is not finite is the same object of the shape `[]`, one double;
//! - every other value is the one of JSON, a finite double a number and an integer an integer.
//!
//! The key `f64` is taken: an object with it is always an array of doubles.
//!
//! ```
//! use sbmlsim_petab::results::{Identity, Results};
//!
//! let identity = Identity {
//!     digest: "sha256:00".to_string(),
//!     engine: "0.80.0".to_string(),
//!     parameters: vec!["k1".to_string()],
//! };
//! let mut results = Results::new(identity);
//! results.push("bands", None, &vec![f64::NAN, 1.5, f64::NEG_INFINITY]).unwrap();
//! let text = results.to_json();
//! let read = Results::from_json(&text).unwrap();
//! let values: Vec<f64> = read.get("bands", None).unwrap().unwrap();
//! assert!(values[0].is_nan() && values[1] == 1.5 && values[2] == f64::NEG_INFINITY);
//! ```

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::de::{self, DeserializeOwned, IntoDeserializer, Visitor};
use serde::ser::{self, Serialize};
use serde::{Deserialize, Deserializer, Serializer};
use serde_json::{Map, Value};

use crate::PetabError;
use crate::plan::Plan;

pub use crate::analyses::Profiles;
pub use crate::ensemble::EnsemblePrediction;
pub use crate::sample::SampleAnswer;
pub use crate::select::SelectAnswer;
pub use crate::starts::FitRuns;

/// The contract of a store.
pub const RESULTS_CONTRACT: &str = "results/1";

/// The kind of the entry of a fit of several starts, a [`FitRuns`].
pub const FIT: &str = "fit";
/// The kind of the entry of profile likelihoods, a [`Profiles`].
pub const PROFILE: &str = "profile";
/// The kind of the entry of a sampling of the posterior, a [`SampleAnswer`].
pub const SAMPLE: &str = "sample";
/// The kind of the entry of the prediction bands of an ensemble, an [`EnsemblePrediction`].
pub const ENSEMBLE: &str = "ensemble";
/// The kind of the entry of a model selection, a [`SelectAnswer`].
pub const SELECT: &str = "select";

/// The version of the engine which writes a store, the version of the crates.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The key of an array of doubles.
const F64: &str = "f64";

/// The problem whose results a store holds.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    /// The digest of the files of the problem, [`crate::PetabProblem::digest`].
    pub digest: String,
    /// The version of the engine which computed the results.
    pub engine: String,
    /// The ids of the estimated parameters, the order of every point.
    pub parameters: Vec<String>,
}

impl Identity {
    /// The identity of the problem of a plan, of this engine.
    #[must_use]
    pub fn of(plan: &Plan) -> Identity {
        Identity {
            digest: plan.digest.clone(),
            engine: ENGINE_VERSION.to_string(),
            parameters: plan
                .estimated()
                .into_iter()
                .map(|k| plan.parameters[k].id.clone())
                .collect(),
        }
    }
}

/// An entry of a store: the answer of an analysis.
#[derive(Clone, Debug, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// The kind, [`FIT`], [`PROFILE`], [`SAMPLE`] or the kind of another analysis.
    pub kind: String,
    /// The name the session gave it, to tell entries of one kind apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The answer.
    pub value: Tree,
}

/// A store of results, see the module.
#[derive(Clone, Debug, PartialEq, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Results {
    /// `results/1`.
    pub contract: String,
    /// The problem.
    pub problem: Identity,
    /// The entries, in the order they were added.
    pub entries: Vec<Entry>,
}

/// What [`Results::check`] finds of a store and a problem which differ in their engine alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineMismatch {
    /// The version of the engine of the store.
    pub stored: String,
    /// The version of this engine.
    pub current: String,
}

fn invalid(message: impl std::fmt::Display) -> PetabError {
    PetabError::Invalid(format!("{RESULTS_CONTRACT}: {message}"))
}

impl Results {
    /// An empty store of the results of a problem.
    #[must_use]
    pub fn new(problem: Identity) -> Results {
        Results {
            contract: RESULTS_CONTRACT.to_string(),
            problem,
            entries: Vec::new(),
        }
    }

    /// Adds an answer of a kind.
    ///
    /// # Errors
    ///
    /// An answer serde cannot write.
    pub fn push<T: Serialize + ?Sized>(
        &mut self,
        kind: &str,
        name: Option<&str>,
        value: &T,
    ) -> Result<(), PetabError> {
        let value = Tree::of(value)?;
        self.entries.push(Entry {
            kind: kind.to_string(),
            name: name.map(str::to_string),
            value,
        });
        Ok(())
    }

    /// The first entry of a kind (and of a name, where one is given), read as a `T`; `None`
    /// without one.
    ///
    /// # Errors
    ///
    /// An entry which is no `T`.
    pub fn get<T: DeserializeOwned>(
        &self,
        kind: &str,
        name: Option<&str>,
    ) -> Option<Result<T, PetabError>> {
        self.entries
            .iter()
            .find(|entry| entry.kind == kind && (name.is_none() || entry.name.as_deref() == name))
            .map(|entry| entry.value.read())
    }

    /// The store as JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a store is JSON")
    }

    /// Reads a store from JSON.
    ///
    /// # Errors
    ///
    /// A text which is no store of `results/1`: another contract, a field which is not one of
    /// it, and an array of doubles whose base64 or shape is wrong.
    pub fn from_json(text: &str) -> Result<Results, PetabError> {
        let value: Value = serde_json::from_str(text).map_err(invalid)?;
        match value.get("contract") {
            Some(Value::String(contract)) if contract == RESULTS_CONTRACT => {}
            Some(other) => {
                return Err(invalid(format!(
                    "the contract {other} is not {RESULTS_CONTRACT}"
                )));
            }
            None => return Err(invalid("the store has no contract")),
        }
        serde_json::from_value(value).map_err(invalid)
    }

    /// Checks that the store holds the results of the problem of a plan: the digest of its
    /// files and its estimated parameters are the ones of the plan. A store of another version
    /// of the engine is the problem's (its results may differ in their last digits from the
    /// ones this engine computes), which the answer says.
    ///
    /// # Errors
    ///
    /// A store of another problem.
    pub fn check(&self, plan: &Plan) -> Result<Option<EngineMismatch>, PetabError> {
        let identity = Identity::of(plan);
        if self.problem.digest != identity.digest {
            return Err(invalid(format!(
                "the store holds the results of the problem {}, not of this one, {}",
                self.problem.digest, identity.digest
            )));
        }
        if self.problem.parameters != identity.parameters {
            return Err(invalid(format!(
                "the store estimates the parameters {:?}, the problem {:?}",
                self.problem.parameters, identity.parameters
            )));
        }
        Ok(
            (self.problem.engine != identity.engine).then(|| EngineMismatch {
                stored: self.problem.engine.clone(),
                current: identity.engine,
            }),
        )
    }
}

/// A value of an entry: the data of JSON with every double as it is, which serde writes from
/// any answer and reads into it again, see the module.
#[derive(Clone, Debug, PartialEq)]
pub enum Tree {
    /// `null`, and a `None`.
    Null,
    /// A boolean.
    Bool(bool),
    /// An integer.
    Integer(i128),
    /// A double, finite or not.
    Float(f64),
    /// A text.
    String(String),
    /// An array.
    Array(Vec<Tree>),
    /// An object, its keys in their order.
    Map(Vec<(String, Tree)>),
}

impl Tree {
    /// The tree of a value of serde.
    ///
    /// # Errors
    ///
    /// A value serde cannot write, or a map whose keys are no texts.
    pub fn of<T: Serialize + ?Sized>(value: &T) -> Result<Tree, PetabError> {
        value.serialize(TreeSerializer).map_err(invalid)
    }

    /// The value of serde of a tree.
    ///
    /// # Errors
    ///
    /// A tree which is no `T`.
    pub fn read<T: DeserializeOwned>(&self) -> Result<T, PetabError> {
        T::deserialize(Reader(self.clone())).map_err(invalid)
    }

    /// The doubles and the shape of an array of doubles of any rectangular nesting, `None`
    /// for another tree (an empty array, an array of another value, a ragged one).
    fn column(&self) -> Option<(Vec<f64>, Vec<usize>)> {
        let Tree::Array(items) = self else {
            return None;
        };
        if items.is_empty() {
            return None;
        }
        if items.iter().all(|item| matches!(item, Tree::Float(_))) {
            let values = items
                .iter()
                .map(|item| match item {
                    Tree::Float(x) => *x,
                    _ => unreachable!(),
                })
                .collect();
            return Some((values, vec![items.len()]));
        }
        let mut values = Vec::new();
        let mut inner: Option<Vec<usize>> = None;
        for item in items {
            let (part, shape) = item.column()?;
            if inner.as_ref().is_some_and(|inner| *inner != shape) {
                return None;
            }
            values.extend(part);
            inner = Some(shape);
        }
        let mut shape = vec![items.len()];
        shape.extend(inner.unwrap_or_default());
        Some((values, shape))
    }

    /// The JSON of the tree, see the module.
    fn encode(&self) -> Value {
        match self {
            Tree::Null => Value::Null,
            Tree::Bool(b) => Value::Bool(*b),
            Tree::Integer(i) => {
                if let Ok(i) = i64::try_from(*i) {
                    Value::from(i)
                } else if let Ok(u) = u64::try_from(*i) {
                    Value::from(u)
                } else {
                    // beyond 64 bits, which no answer has: the double of JSON
                    Value::from(*i as f64)
                }
            }
            Tree::Float(x) => match serde_json::Number::from_f64(*x) {
                Some(number) if x.is_finite() => Value::Number(number),
                _ => column_value(&[*x], &[]),
            },
            Tree::String(text) => Value::String(text.clone()),
            Tree::Array(items) => match self.column() {
                Some((values, shape)) => column_value(&values, &shape),
                None => Value::Array(items.iter().map(Tree::encode).collect()),
            },
            Tree::Map(entries) => Value::Object(
                entries
                    .iter()
                    .map(|(key, value)| (key.clone(), value.encode()))
                    .collect::<Map<String, Value>>(),
            ),
        }
    }

    /// The tree of the JSON of a value, see the module.
    fn decode(value: Value) -> Result<Tree, String> {
        Ok(match value {
            Value::Null => Tree::Null,
            Value::Bool(b) => Tree::Bool(b),
            Value::Number(number) => {
                if let Some(i) = number.as_i64() {
                    Tree::Integer(i128::from(i))
                } else if let Some(u) = number.as_u64() {
                    Tree::Integer(i128::from(u))
                } else {
                    Tree::Float(number.as_f64().ok_or("a number which is no double")?)
                }
            }
            Value::String(text) => Tree::String(text),
            Value::Array(items) => Tree::Array(
                items
                    .into_iter()
                    .map(Tree::decode)
                    .collect::<Result<_, _>>()?,
            ),
            Value::Object(map) if map.contains_key(F64) => decode_column(map)?,
            Value::Object(map) => Tree::Map(
                map.into_iter()
                    .map(|(key, value)| Ok((key, Tree::decode(value)?)))
                    .collect::<Result<_, String>>()?,
            ),
        })
    }
}

/// The object of an array of doubles of a shape, see the module: one of the shape `[n]` has no
/// `shape`.
fn column_value(values: &[f64], shape: &[usize]) -> Value {
    let bytes: Vec<u8> = values.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut map = Map::new();
    map.insert(F64.to_string(), Value::String(STANDARD.encode(bytes)));
    if shape.len() != 1 {
        map.insert(
            "shape".to_string(),
            Value::Array(shape.iter().map(|&n| Value::from(n)).collect()),
        );
    }
    Value::Object(map)
}

/// The tree of an object of an array of doubles: the doubles nested by the shape, a double of
/// the shape `[]`.
fn decode_column(mut map: Map<String, Value>) -> Result<Tree, String> {
    let Some(Value::String(text)) = map.remove(F64) else {
        return Err("`f64` holds no text of base64".to_string());
    };
    let shape = match map.remove("shape") {
        None => None,
        Some(Value::Array(sizes)) => Some(
            sizes
                .iter()
                .map(|size| {
                    size.as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or_else(|| format!("the shape {sizes:?} is no list of sizes"))
                })
                .collect::<Result<Vec<usize>, String>>()?,
        ),
        Some(other) => return Err(format!("the shape {other} is no list of sizes")),
    };
    if let Some(key) = map.keys().next() {
        return Err(format!("an array of doubles has no field {key}"));
    }
    let bytes = STANDARD
        .decode(text.as_bytes())
        .map_err(|err| format!("`f64` is no base64: {err}"))?;
    if bytes.len() % 8 != 0 {
        return Err(format!(
            "`f64` holds {} bytes, which are no whole doubles of 8 bytes",
            bytes.len()
        ));
    }
    let values: Vec<f64> = bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| f64::from_le_bytes(*chunk))
        .collect();
    let shape = shape.unwrap_or_else(|| vec![values.len()]);
    let size = shape
        .iter()
        .try_fold(1usize, |size, &n| size.checked_mul(n))
        .ok_or("the shape is too large")?;
    if size != values.len() {
        return Err(format!(
            "the shape {shape:?} holds {size} doubles, `f64` {}",
            values.len()
        ));
    }
    if shape.is_empty() {
        return Ok(Tree::Float(values[0]));
    }
    Ok(nest(&values, &shape))
}

/// The doubles of a row-major array of a shape of at least one dimension as nested arrays.
fn nest(values: &[f64], shape: &[usize]) -> Tree {
    if shape.len() == 1 {
        return Tree::Array(values.iter().map(|&x| Tree::Float(x)).collect());
    }
    let stride: usize = shape[1..].iter().product();
    Tree::Array(
        (0..shape[0])
            .map(|k| nest(&values[k * stride..(k + 1) * stride], &shape[1..]))
            .collect(),
    )
}

impl Serialize for Tree {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.encode().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Tree {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Tree, D::Error> {
        Tree::decode(Value::deserialize(deserializer)?).map_err(de::Error::custom)
    }
}

/// Why a value is no tree or a tree no value.
#[derive(Debug)]
struct TreeError(String);

impl std::fmt::Display for TreeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TreeError {}

impl ser::Error for TreeError {
    fn custom<T: std::fmt::Display>(message: T) -> TreeError {
        TreeError(message.to_string())
    }
}

impl de::Error for TreeError {
    fn custom<T: std::fmt::Display>(message: T) -> TreeError {
        TreeError(message.to_string())
    }
}

/// The serializer of serde which writes a [`Tree`]: every double as it is, which
/// `serde_json` would write as `null` where it is not finite.
struct TreeSerializer;

/// The elements of an array or a tuple being written.
struct SeqWriter(Vec<Tree>);

/// The elements of a variant of a tuple being written, `{variant: [...]}`.
struct VariantSeqWriter(String, Vec<Tree>);

/// The entries of a map or a struct being written, and the key of the next value of a map.
struct MapWriter(Vec<(String, Tree)>, Option<String>);

/// The fields of a variant of a struct being written, `{variant: {...}}`.
struct VariantMapWriter(String, Vec<(String, Tree)>);

impl Serializer for TreeSerializer {
    type Ok = Tree;
    type Error = TreeError;
    type SerializeSeq = SeqWriter;
    type SerializeTuple = SeqWriter;
    type SerializeTupleStruct = SeqWriter;
    type SerializeTupleVariant = VariantSeqWriter;
    type SerializeMap = MapWriter;
    type SerializeStruct = MapWriter;
    type SerializeStructVariant = VariantMapWriter;

    fn serialize_bool(self, v: bool) -> Result<Tree, TreeError> {
        Ok(Tree::Bool(v))
    }
    fn serialize_i8(self, v: i8) -> Result<Tree, TreeError> {
        Ok(Tree::Integer(i128::from(v)))
    }
    fn serialize_i16(self, v: i16) -> Result<Tree, TreeError> {
        Ok(Tree::Integer(i128::from(v)))
    }
    fn serialize_i32(self, v: i32) -> Result<Tree, TreeError> {
        Ok(Tree::Integer(i128::from(v)))
    }
    fn serialize_i64(self, v: i64) -> Result<Tree, TreeError> {
        Ok(Tree::Integer(i128::from(v)))
    }
    fn serialize_i128(self, v: i128) -> Result<Tree, TreeError> {
        Ok(Tree::Integer(v))
    }
    fn serialize_u8(self, v: u8) -> Result<Tree, TreeError> {
        Ok(Tree::Integer(i128::from(v)))
    }
    fn serialize_u16(self, v: u16) -> Result<Tree, TreeError> {
        Ok(Tree::Integer(i128::from(v)))
    }
    fn serialize_u32(self, v: u32) -> Result<Tree, TreeError> {
        Ok(Tree::Integer(i128::from(v)))
    }
    fn serialize_u64(self, v: u64) -> Result<Tree, TreeError> {
        Ok(Tree::Integer(i128::from(v)))
    }
    fn serialize_f32(self, v: f32) -> Result<Tree, TreeError> {
        Ok(Tree::Float(f64::from(v)))
    }
    fn serialize_f64(self, v: f64) -> Result<Tree, TreeError> {
        Ok(Tree::Float(v))
    }
    fn serialize_char(self, v: char) -> Result<Tree, TreeError> {
        Ok(Tree::String(v.to_string()))
    }
    fn serialize_str(self, v: &str) -> Result<Tree, TreeError> {
        Ok(Tree::String(v.to_string()))
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<Tree, TreeError> {
        Ok(Tree::Array(
            v.iter().map(|&b| Tree::Integer(i128::from(b))).collect(),
        ))
    }
    fn serialize_none(self) -> Result<Tree, TreeError> {
        Ok(Tree::Null)
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Tree, TreeError> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<Tree, TreeError> {
        Ok(Tree::Null)
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<Tree, TreeError> {
        Ok(Tree::Null)
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
    ) -> Result<Tree, TreeError> {
        Ok(Tree::String(variant.to_string()))
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Tree, TreeError> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Tree, TreeError> {
        Ok(Tree::Map(vec![(
            variant.to_string(),
            value.serialize(TreeSerializer)?,
        )]))
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<SeqWriter, TreeError> {
        Ok(SeqWriter(Vec::with_capacity(len.unwrap_or(0))))
    }
    fn serialize_tuple(self, len: usize) -> Result<SeqWriter, TreeError> {
        Ok(SeqWriter(Vec::with_capacity(len)))
    }
    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<SeqWriter, TreeError> {
        Ok(SeqWriter(Vec::with_capacity(len)))
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<VariantSeqWriter, TreeError> {
        Ok(VariantSeqWriter(
            variant.to_string(),
            Vec::with_capacity(len),
        ))
    }
    fn serialize_map(self, len: Option<usize>) -> Result<MapWriter, TreeError> {
        Ok(MapWriter(Vec::with_capacity(len.unwrap_or(0)), None))
    }
    fn serialize_struct(self, _name: &'static str, len: usize) -> Result<MapWriter, TreeError> {
        Ok(MapWriter(Vec::with_capacity(len), None))
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<VariantMapWriter, TreeError> {
        Ok(VariantMapWriter(
            variant.to_string(),
            Vec::with_capacity(len),
        ))
    }
}

impl ser::SerializeSeq for SeqWriter {
    type Ok = Tree;
    type Error = TreeError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), TreeError> {
        self.0.push(value.serialize(TreeSerializer)?);
        Ok(())
    }
    fn end(self) -> Result<Tree, TreeError> {
        Ok(Tree::Array(self.0))
    }
}

impl ser::SerializeTuple for SeqWriter {
    type Ok = Tree;
    type Error = TreeError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), TreeError> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Tree, TreeError> {
        ser::SerializeSeq::end(self)
    }
}

impl ser::SerializeTupleStruct for SeqWriter {
    type Ok = Tree;
    type Error = TreeError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), TreeError> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Tree, TreeError> {
        ser::SerializeSeq::end(self)
    }
}

impl ser::SerializeTupleVariant for VariantSeqWriter {
    type Ok = Tree;
    type Error = TreeError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), TreeError> {
        self.1.push(value.serialize(TreeSerializer)?);
        Ok(())
    }
    fn end(self) -> Result<Tree, TreeError> {
        Ok(Tree::Map(vec![(self.0, Tree::Array(self.1))]))
    }
}

impl ser::SerializeMap for MapWriter {
    type Ok = Tree;
    type Error = TreeError;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), TreeError> {
        self.1 = Some(match key.serialize(TreeSerializer)? {
            Tree::String(text) => text,
            Tree::Integer(i) => i.to_string(),
            other => {
                return Err(TreeError(format!(
                    "a key of a map is a text, not {other:?}"
                )));
            }
        });
        Ok(())
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), TreeError> {
        let key = self
            .1
            .take()
            .ok_or_else(|| TreeError("a value of a map without its key".to_string()))?;
        self.0.push((key, value.serialize(TreeSerializer)?));
        Ok(())
    }
    fn end(self) -> Result<Tree, TreeError> {
        Ok(Tree::Map(self.0))
    }
}

impl ser::SerializeStruct for MapWriter {
    type Ok = Tree;
    type Error = TreeError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), TreeError> {
        self.0
            .push((key.to_string(), value.serialize(TreeSerializer)?));
        Ok(())
    }
    fn end(self) -> Result<Tree, TreeError> {
        Ok(Tree::Map(self.0))
    }
}

impl ser::SerializeStructVariant for VariantMapWriter {
    type Ok = Tree;
    type Error = TreeError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), TreeError> {
        self.1
            .push((key.to_string(), value.serialize(TreeSerializer)?));
        Ok(())
    }
    fn end(self) -> Result<Tree, TreeError> {
        Ok(Tree::Map(vec![(self.0, Tree::Map(self.1))]))
    }
}

/// A tree read by serde, see [`Tree::read`].
struct Reader(Tree);

impl<'de> IntoDeserializer<'de, TreeError> for Reader {
    type Deserializer = Reader;
    fn into_deserializer(self) -> Reader {
        self
    }
}

impl<'de> Deserializer<'de> for Reader {
    type Error = TreeError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TreeError> {
        match self.0 {
            Tree::Null => visitor.visit_unit(),
            Tree::Bool(b) => visitor.visit_bool(b),
            Tree::Integer(i) => {
                if let Ok(u) = u64::try_from(i) {
                    visitor.visit_u64(u)
                } else if let Ok(i) = i64::try_from(i) {
                    visitor.visit_i64(i)
                } else {
                    visitor.visit_i128(i)
                }
            }
            Tree::Float(x) => visitor.visit_f64(x),
            Tree::String(text) => visitor.visit_string(text),
            Tree::Array(items) => visitor.visit_seq(de::value::SeqDeserializer::new(
                items.into_iter().map(Reader),
            )),
            Tree::Map(entries) => visitor.visit_map(de::value::MapDeserializer::new(
                entries.into_iter().map(|(key, value)| (key, Reader(value))),
            )),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TreeError> {
        match self.0 {
            Tree::Null => visitor.visit_none(),
            other => visitor.visit_some(Reader(other)),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, TreeError> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, TreeError> {
        match self.0 {
            Tree::String(variant) => visitor.visit_enum(variant.into_deserializer()),
            Tree::Map(mut entries) if entries.len() == 1 => {
                let (variant, value) = entries.remove(0);
                visitor.visit_enum(VariantTree(variant, Reader(value)))
            }
            other => Err(TreeError(format!(
                "a variant is a text or a map of one entry, not {other:?}"
            ))),
        }
    }

    /// An integer of a double without a fraction, as a host without integers (JavaScript)
    /// writes it.
    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TreeError> {
        match self.0 {
            Tree::Float(x) if x.fract() == 0.0 && x >= 0.0 && x < 2f64.powi(64) => {
                visitor.visit_u64(x as u64)
            }
            other => Reader(other).deserialize_any(visitor),
        }
    }

    fn deserialize_u32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TreeError> {
        self.deserialize_u64(visitor)
    }

    fn deserialize_i64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TreeError> {
        match self.0 {
            Tree::Float(x) if x.fract() == 0.0 && x.abs() < 2f64.powi(63) => {
                visitor.visit_i64(x as i64)
            }
            other => Reader(other).deserialize_any(visitor),
        }
    }

    fn deserialize_i32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, TreeError> {
        self.deserialize_i64(visitor)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i128 u8 u16 u128 f32 f64 char str string bytes byte_buf unit
        unit_struct seq tuple tuple_struct map struct identifier ignored_any
    }
}

/// A variant of an enum of a map of one entry and its content.
struct VariantTree(String, Reader);

impl<'de> de::EnumAccess<'de> for VariantTree {
    type Error = TreeError;
    type Variant = Reader;
    fn variant_seed<V: de::DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Reader), TreeError> {
        let variant = seed.deserialize(self.0.into_deserializer())?;
        Ok((variant, self.1))
    }
}

impl<'de> de::VariantAccess<'de> for Reader {
    type Error = TreeError;
    fn unit_variant(self) -> Result<(), TreeError> {
        Ok(())
    }
    fn newtype_variant_seed<T: de::DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<T::Value, TreeError> {
        seed.deserialize(self)
    }
    fn tuple_variant<V: Visitor<'de>>(
        self,
        _len: usize,
        visitor: V,
    ) -> Result<V::Value, TreeError> {
        self.deserialize_any(visitor)
    }
    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, TreeError> {
        self.deserialize_any(visitor)
    }
}
