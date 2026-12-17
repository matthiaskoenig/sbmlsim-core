//! The cases of the oracle fixtures of the fits, `testdata/fit` (sbmlsim's
//! `tests/data/fit_fixtures`), and the comparison of their JSON by the bits of the numbers.

#![allow(dead_code)]

use std::path::PathBuf;

use sbmlsim_fitproblem::{FitProblem, ModelInput};
use serde_json::Value;

#[cfg(not(target_arch = "wasm32"))]
pub mod engine;

/// The factor by which [`Case::converged_document`] tightens the tolerances of the integration.
pub const TIGHTER: f64 = 1e4;

/// The finest relative tolerance [`Case::converged_document`] asks for, 64 units of rounding:
/// below it CVODES answers that the tolerance is too fine for the precision of a double.
pub const FINEST: f64 = 64.0 * f64::EPSILON;

/// The factor of the error of the engine's integration of a field which bounds its difference
/// from the record. The record's integration at the same tolerances carries an error of the
/// same kind, which `Case::converged_document` measures as well: it is at most 3 times the
/// engine's in every field of every case but `hctz_pk`, whose record was integrated with KLU,
/// the sparse solver of the engine until it got its own, and is the less accurate of the two:
/// 14.7 times the engine's in its residuals, 35 in the summary NRMSE of its metrics and 76 in
/// the R2 of a mapping whose R2 is -1998.
pub const SAFETY: f64 = 100.0;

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

    /// The document of the case with the tolerances of every integration divided by
    /// [`TIGHTER`], or down to the relative tolerance [`FINEST`] where that is closer: the
    /// solution the integrations of the record and of the engine converge to, against which the
    /// error of the integration of the engine is measured.
    pub fn converged_document(&self) -> FitProblem {
        let mut document = self.document();
        let tighten = |settings: &mut sbmlsim_abi::IntegratorSettings| {
            let factor = (settings.relative_tolerance / FINEST).clamp(1.0, TIGHTER);
            settings.relative_tolerance /= factor;
            match &mut settings.absolute_tolerance {
                sbmlsim_abi::Tolerance::Scalar(atol) => *atol /= factor,
                sbmlsim_abi::Tolerance::PerState(atol) => {
                    atol.iter_mut().for_each(|a| *a /= factor)
                }
            }
        };
        for group in &mut document.groups {
            tighten(&mut group.scan.settings);
            group
                .scan
                .model_settings
                .0
                .iter_mut()
                .for_each(|(_, s)| tighten(s));
        }
        document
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

    /// Whether the C library is glibc, the one of the record, whose rounding the engine
    /// reproduces to the bits of every value which no integration reaches.
    pub fn glibc() -> bool {
        cfg!(all(target_os = "linux", target_env = "gnu"))
    }

    /// The rule by which a residual of the engine agrees with the one of the record, see
    /// [`engine::Rule`]: the rounding of the C library, and the error of the integration of
    /// the field once it is measured ([`engine::Rule::with_error`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn rule(&self) -> engine::Rule {
        engine::Rule::of(if Self::glibc() {
            engine::Rounding::Bits
        } else {
            engine::Rounding::Relative(1e-7)
        })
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

/// Whether two numbers agree within `tolerance` of the scale of their field and `error`.
fn within(a: f64, b: f64, scale: f64, tolerance: f64, error: f64) -> bool {
    if a.is_nan() || b.is_nan() {
        return a.is_nan() && b.is_nan();
    }
    if a.is_infinite() || b.is_infinite() {
        return a == b;
    }
    (a - b).abs() <= tolerance * scale + error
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
    converged_field_differences(got, None, want, path, tolerance, out);
}

/// [`field_differences`] of a value of the engine whose integrations take other steps than the
/// record's, which agrees with the record within the error of the integrations as well: every
/// number within [`SAFETY`] times the largest difference of its field from `converged`,
/// the same value at tolerances of the integration [`TIGHTER`] times tighter
/// (`Case::converged_document`, `engine::Rule`). Without `converged` the rule of the field alone.
pub fn converged_field_differences(
    got: &Value,
    converged: Option<&Value>,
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
        let error = match converged.and_then(leaves) {
            Some(c) if c.len() == g.len() => {
                SAFETY
                    * g.iter()
                        .zip(&c)
                        .map(|(a, b)| (a - b).abs())
                        .filter(|d| d.is_finite())
                        .fold(0.0_f64, f64::max)
            }
            _ => 0.0,
        };
        for (k, (a, b)) in g.iter().zip(&w).enumerate() {
            if !within(*a, *b, scale, tolerance, error) {
                out.push(format!(
                    "{path}[{k}]: {a} != {b} (scale {scale}, error {error})"
                ));
            }
        }
        return;
    }
    let at = |key: &str| converged.and_then(|c| c.get(key));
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
                let rows_c = at("rows").and_then(Value::as_array);
                let n = columns.as_array().unwrap().len();
                for c in 0..n {
                    let column = |rows: &[Value]| -> Value {
                        Value::Array(rows.iter().map(|r| r[c].clone()).collect())
                    };
                    let name = columns[c].as_str().unwrap_or_default();
                    converged_field_differences(
                        &column(rows_a),
                        rows_c.map(|rows| column(rows)).as_ref(),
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
                    Some(x) => converged_field_differences(
                        x,
                        at(key),
                        value,
                        &format!("{path}.{key}"),
                        tolerance,
                        out,
                    ),
                    None => out.push(format!("{path}.{key}: missing")),
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                out.push(format!("{path}: lengths {} != {}", a.len(), b.len()));
                return;
            }
            let c = converged.and_then(Value::as_array);
            for (k, (x, y)) in a.iter().zip(b).enumerate() {
                converged_field_differences(
                    x,
                    c.and_then(|c| c.get(k)),
                    y,
                    &format!("{path}[{k}]"),
                    tolerance,
                    out,
                );
            }
        }
        _ => {
            if got != want {
                out.push(format!("{path}: {got} != {want}"));
            }
        }
    }
}
