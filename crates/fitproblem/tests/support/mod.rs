//! The cases of the oracle fixtures of the fits, `testdata/fit` (sbmlsim's
//! `tests/data/fit_fixtures`), and the comparison of their JSON by the bits of the numbers.

#![allow(dead_code)]

use std::path::PathBuf;

use sbmlsim_fitproblem::{FitProblem, ModelInput};
use serde_json::Value;

#[cfg(not(target_arch = "wasm32"))]
pub mod engine;

/// What becomes of a case: a problem sbmlsim 0.57 fitted in the engine, a gap of sbmlsim 0.57
/// the planner closes (its residuals are the ones python computed), or one it refuses with an
/// error naming the feature, by the codes of its gaps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fate {
    Engine,
    Closed,
    Refused(Vec<String>),
}

/// The fates of the gaps, `js/test/fixtures/fitproblem_fates.json`, which the tests of python
/// and of JavaScript read as well.
fn fates() -> &'static Value {
    static FATES: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    FATES.get_or_init(|| {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../js/test/fixtures/fitproblem_fates.json");
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    })
}

/// The fate of a case, see [`Fate`]; every case of a gap has one.
pub fn fate(name: &str) -> Fate {
    let fates = fates();
    let codes = |value: &Value| -> Vec<String> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_str().unwrap().to_string())
            .collect()
    };
    if fates["closed"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c.as_str() == Some(name))
    {
        return Fate::Closed;
    }
    if let Some(codes_of) = fates["refused"].get(name) {
        return Fate::Refused(codes(codes_of));
    }
    assert!(!name.starts_with("gap_"), "the case {name} has no fate");
    Fate::Engine
}

/// The directory of the fixtures.
pub fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/fit")
}

/// The names of every case, sorted.
pub fn cases() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(fixtures())
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".json").map(str::to_string)
        })
        .collect();
    names.sort();
    names
}

/// The models of their SBML by id compiled, as a host gives them.
/// The models of SBML texts compiled, as a host gives them.
pub fn compiled(sbml: Vec<(String, String)>) -> Vec<ModelInput> {
    sbml.into_iter()
        .map(|(id, sbml)| {
            let compiled =
                sbmlsim_compiler::compile(&sbml, &sbmlsim_compiler::CompileOptions::default())
                    .unwrap();
            ModelInput {
                id,
                sbml,
                description: compiled.description,
            }
        })
        .collect()
}

/// A case.
pub struct Case {
    pub name: String,
    pub record: Value,
    text: String,
}

/// The document of a record read from its text, so that every mapping keeps its order (a
/// `serde_json::Value` sorts the keys of an object).
#[derive(serde::Deserialize)]
struct Record {
    problem: Section,
}

#[derive(serde::Deserialize)]
struct Section {
    problem: FitProblem,
}

impl Case {
    pub fn read(name: &str) -> Case {
        let text = std::fs::read_to_string(fixtures().join(format!("{name}.json"))).unwrap();
        Case::of_text(name, &text)
    }

    /// A case of the text of its record, e.g. compiled into a test of wasm, which reads no file.
    pub fn of_text(name: &str, text: &str) -> Case {
        Case {
            name: name.to_string(),
            record: serde_json::from_str(text).unwrap(),
            text: text.to_string(),
        }
    }

    pub fn problem(&self) -> &Value {
        &self.record["problem"]
    }

    /// The document with every `from` of the text of the record replaced by `to`.
    pub fn document_replaced(&self, from: &str, to: &str) -> FitProblem {
        let text = self.text.replace(from, to);
        let record: Record = serde_json::from_str(&text)
            .unwrap_or_else(|err| panic!("{}: the document: {err}", self.name));
        record.problem.problem
    }

    pub fn document(&self) -> FitProblem {
        let record: Record = serde_json::from_str(&self.text)
            .unwrap_or_else(|err| panic!("{}: the document: {err}", self.name));
        record.problem.problem
    }

    /// The SBML of every model of the case, by its id.
    pub fn sbml(&self) -> Vec<(String, String)> {
        self.record["models"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(id, model)| {
                let file = model["file"].as_str().unwrap();
                let text = std::fs::read_to_string(fixtures().join("models").join(file)).unwrap();
                (id.clone(), text)
            })
            .collect()
    }

    /// The models of the case compiled, as a host gives them.
    pub fn models(&self) -> Vec<ModelInput> {
        compiled(self.sbml())
    }

    /// Whether the record of the case holds to its bits: where the C library is glibc, the
    /// library of the record, and where every model of the case takes the dense solver (at most
    /// `SPARSE_THRESHOLD` states, the linear solver `auto` of the documents). The record of a
    /// model which takes the sparse solver was computed with KLU of SuiteSparse, the sparse
    /// solver of the engine until it got its own (`sbmlsim-sparse-lu`), whose rounding the
    /// record carries as it carries the one of its C library: such a case holds to the rule
    /// of another C library.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn bitwise(&self) -> bool {
        cfg!(all(target_os = "linux", target_env = "gnu")) && !self.sparse()
    }

    /// Whether a model of the case takes the sparse solver (more than `SPARSE_THRESHOLD`
    /// states, the linear solver `auto` of the documents).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sparse(&self) -> bool {
        self.models()
            .iter()
            .any(|model| model.description.states.len() > sbmlsim_engine::SPARSE_THRESHOLD)
    }

    /// The rule by which a residual of the engine agrees with the one of the record, see
    /// [`engine::Rule`].
    #[cfg(not(target_arch = "wasm32"))]
    pub fn rule(&self) -> engine::Rule {
        if self.sparse() {
            engine::Rule::Solver {
                share: 10.0 * self.document().settings.relative_tolerance,
                field: 0.0,
            }
        } else if self.bitwise() {
            engine::Rule::Bits
        } else {
            engine::Rule::Relative(1e-7)
        }
    }

    /// The models of the case compiled, their SBML found by its file among `files` (the file
    /// and its text), so that a test of wasm reads no file.
    pub fn models_of(&self, files: &[(&str, &str)]) -> Vec<ModelInput> {
        let sbml = self.record["models"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(id, model)| {
                let file = model["file"].as_str().unwrap();
                let text = files
                    .iter()
                    .find(|(f, _)| *f == file)
                    .unwrap_or_else(|| panic!("{}: the model {file}", self.name))
                    .1;
                (id.clone(), text.to_string())
            })
            .collect();
        compiled(sbml)
    }

    /// The gaps of the record, their codes and messages.
    pub fn gaps(&self) -> Vec<(String, String)> {
        self.problem()["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| {
                (
                    g["code"].as_str().unwrap().to_string(),
                    g["message"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }
}

/// A number of the JSON of a record: a number, `null` for `NaN`, `"inf"` and `"-inf"`.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::Null => Some(f64::NAN),
        Value::String(s) if s == "inf" => Some(f64::INFINITY),
        Value::String(s) if s == "-inf" => Some(f64::NEG_INFINITY),
        Value::String(s) if s == "NaN" => Some(f64::NAN),
        _ => None,
    }
}

/// Whether a path is one of the synthetic values of the batch of a PK reduction, the probe of
/// sbmlsim's `pk_batch`, which the engine replaces with the values of every simulation: they are
/// differences of the exponentials of libm, the same bits on every target, whose exponentials
/// differ from the ones of numpy by a unit in the last place where these are not correctly
/// rounded, so the values within 8 units in the last place.
fn probe_value(path: &str) -> bool {
    path.contains(".batch.values[")
}

/// The distance of two doubles in units in the last place.
fn ulps(a: f64, b: f64) -> f64 {
    let larger = a.abs().max(b.abs());
    if larger == 0.0 {
        return 0.0;
    }
    let ulp = f64::from_bits(larger.to_bits() + 1) - larger;
    (a - b).abs() / ulp
}

/// Where two values of JSON differ, every number by its bits (`NaN` equal to itself), the
/// keys of an object in any order; a synthetic value of the batch of a PK reduction within 8
/// units in the last place, see [`probe_value`].
pub fn differences(got: &Value, want: &Value, path: &str, out: &mut Vec<String>) {
    match (got, want) {
        (Value::Object(a), Value::Object(b)) => {
            let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                match (a.get(key), b.get(key)) {
                    (Some(x), Some(y)) => differences(x, y, &format!("{path}.{key}"), out),
                    (x, y) => out.push(format!("{path}.{key}: {x:?} != {y:?}")),
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                out.push(format!("{path}: lengths {} != {}", a.len(), b.len()));
                return;
            }
            for (k, (x, y)) in a.iter().zip(b).enumerate() {
                differences(x, y, &format!("{path}[{k}]"), out);
            }
        }
        _ => match (number(got), number(want)) {
            (Some(a), Some(b)) => {
                let same = a.to_bits() == b.to_bits()
                    || (a.is_nan() && b.is_nan())
                    || (probe_value(path) && ulps(a, b) <= 8.0);
                if !same {
                    out.push(format!("{path}: {got} != {want}"));
                }
            }
            _ => {
                if got != want {
                    out.push(format!("{path}: {got} != {want}"));
                }
            }
        },
    }
}

/// The request of a record read as the engine reads it and written again, so that the
/// defaults of the contract are written on both sides.
///
/// The reader of the engine denies no unknown field of a request, so a field of the record
/// which the engine does not know would be dropped here, and the comparison would not see it:
/// every field of the record which is not `null` is a field of the request written again.
pub fn normalized(request: &Value) -> Value {
    let mut request = request.clone();
    batches(&mut request);
    let read: sbmlsim_fit::FitRequest = serde_json::from_value(request.clone()).unwrap();
    let written = serde_json::to_value(&read).unwrap();
    let mut dropped = Vec::new();
    kept_fields(&request, &written, "request", &mut dropped);
    assert!(
        dropped.is_empty(),
        "fields of the record the engine does not read: {}",
        dropped.join(", ")
    );
    written
}

/// The fields of `recorded` which are not `null` and not fields of `written`, by their path.
fn kept_fields(recorded: &Value, written: &Value, path: &str, dropped: &mut Vec<String>) {
    match (recorded, written) {
        (Value::Object(a), Value::Object(b)) => {
            for (key, value) in a {
                let at = format!("{path}.{key}");
                match b.get(key) {
                    Some(inner) => kept_fields(value, inner, &at, dropped),
                    None if value.is_null() => {}
                    None => dropped.push(at),
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for (k, (x, y)) in a.iter().zip(b).enumerate() {
                kept_fields(x, y, &format!("{path}[{k}]"), dropped);
            }
        }
        _ => {}
    }
}

/// The batches of pkpdutils of a request, whose `NaN` the record writes as `null` and the
/// contract of the batch as `"NaN"`.
fn batches(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map.iter_mut() {
                if key == "batch" {
                    if let Value::Object(batch) = inner {
                        for field in batch.values_mut() {
                            if let Value::Array(items) = field {
                                for item in items.iter_mut() {
                                    if item.is_null() {
                                        *item = Value::String("NaN".to_string());
                                    }
                                }
                            }
                        }
                    }
                } else {
                    batches(inner);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(batches),
        _ => {}
    }
}

/// The numbers of a value of JSON which is a number or an array of them, nested, in order;
/// `None` for any other value.
fn leaves(value: &Value) -> Option<Vec<f64>> {
    match value {
        Value::Array(items) => {
            let mut out = Vec::new();
            for item in items {
                out.extend(leaves(item)?);
            }
            Some(out)
        }
        other => number(other).map(|n| vec![n]),
    }
}

/// Whether two numbers agree within `tolerance` of the scale of their field.
fn within(a: f64, b: f64, scale: f64, tolerance: f64) -> bool {
    if a.is_nan() || b.is_nan() {
        return a.is_nan() && b.is_nan();
    }
    if a.is_infinite() || b.is_infinite() {
        return a == b;
    }
    (a - b).abs() <= tolerance * scale
}

/// Where two values of JSON differ by the rule of the analyses of the record (`README.md`, the
/// comparison by meaning): the texts, the booleans and the lengths as they are and every number
/// within `tolerance` of the largest magnitude of the innermost key it is under (a whole array
/// or matrix, a number of its own relative to itself), every column of a table (`columns` and
/// `rows`) a field of its own.
pub fn field_differences(
    got: &Value,
    want: &Value,
    path: &str,
    tolerance: f64,
    out: &mut Vec<String>,
) {
    if let (Some(g), Some(w)) = (leaves(got), leaves(want))
        && !(want.is_array() && want.as_array().unwrap().is_empty() && !got.is_array())
    {
        if g.len() != w.len() {
            out.push(format!("{path}: lengths {} != {}", g.len(), w.len()));
            return;
        }
        let scale = w
            .iter()
            .filter(|v| v.is_finite())
            .fold(0.0_f64, |m, v| m.max(v.abs()));
        for (k, (a, b)) in g.iter().zip(&w).enumerate() {
            if !within(*a, *b, scale, tolerance) {
                out.push(format!("{path}[{k}]: {a} != {b} (scale {scale})"));
            }
        }
        return;
    }
    match (got, want) {
        (Value::Object(a), Value::Object(b)) => {
            if let (Some(Value::Array(rows_a)), Some(Value::Array(rows_b)), Some(columns)) =
                (a.get("rows"), b.get("rows"), b.get("columns"))
            {
                if a.get("columns") != Some(columns) {
                    out.push(format!(
                        "{path}.columns: {:?} != {columns}",
                        a.get("columns")
                    ));
                    return;
                }
                if rows_a.len() != rows_b.len() {
                    out.push(format!(
                        "{path}.rows: lengths {} != {}",
                        rows_a.len(),
                        rows_b.len()
                    ));
                    return;
                }
                let n = columns.as_array().unwrap().len();
                for c in 0..n {
                    let column = |rows: &[Value]| -> Value {
                        Value::Array(rows.iter().map(|r| r[c].clone()).collect())
                    };
                    let name = columns[c].as_str().unwrap_or_default();
                    field_differences(
                        &column(rows_a),
                        &column(rows_b),
                        &format!("{path}.{name}"),
                        tolerance,
                        out,
                    );
                }
                return;
            }
            for (key, value) in b {
                match a.get(key) {
                    Some(x) => {
                        field_differences(x, value, &format!("{path}.{key}"), tolerance, out);
                    }
                    None => out.push(format!("{path}.{key}: missing")),
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                out.push(format!("{path}: lengths {} != {}", a.len(), b.len()));
                return;
            }
            for (k, (x, y)) in a.iter().zip(b).enumerate() {
                field_differences(x, y, &format!("{path}[{k}]"), tolerance, out);
            }
        }
        _ => {
            if got != want {
                out.push(format!("{path}: {got} != {want}"));
            }
        }
    }
}
