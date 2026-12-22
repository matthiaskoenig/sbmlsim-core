//! Versioned byte interface shared by the Python, CLI and WebAssembly hosts.
pub use sbmlsim_utils::{
    Document, Error, MAX_INPUT, Result, annotation, build, comp, decode, edit, equation,
    extensions, flatten, formula, inspect, merge, pretty_xml, promote, unit_expression, validate,
};
use serde_json::{Value, json};

pub const CONTRACT: &str = "sbmlutils/1";
pub const MAX_RESPONSE: usize = 128 * 1024 * 1024;

fn request_error(err: serde_json::Error) -> Error {
    Error::Request(err.to_string())
}

/// Author a document from a JSON model definition.
pub fn build_json(definition: &[u8]) -> Result<String> {
    build::write(&parse_model(definition)?)
}

fn parse_model(definition: &[u8]) -> Result<build::Model> {
    if definition.len() > MAX_INPUT {
        return Err(Error::Limit("model exceeds 64 MiB".into()));
    }
    serde_json::from_slice(definition).map_err(request_error)
}

/// Merge plain definitions before writing a single document.
pub fn merge_json(definitions: &[u8]) -> Result<String> {
    if definitions.len() > MAX_INPUT {
        return Err(Error::Limit("models exceed 64 MiB".into()));
    }
    let models = serde_json::from_slice(definitions).map_err(request_error)?;
    build::write(&merge::definitions(models)?)
}

/// Submit all edits together, without serializing the input XML through JSON.
pub fn edit_json(xml: &str, changes: &[u8]) -> Result<String> {
    edit::apply(xml, &parse_edits(changes)?)
}

fn parse_edits(changes: &[u8]) -> Result<Vec<edit::Edit>> {
    if changes.len() > MAX_INPUT {
        return Err(Error::Limit("edits exceed 64 MiB".into()));
    }
    serde_json::from_slice(changes).map_err(request_error)
}

fn execute(input: &[u8]) -> Result<Value> {
    if input.len() > MAX_INPUT {
        return Err(Error::Limit("request exceeds 64 MiB".into()));
    }
    let mut request: Value = serde_json::from_slice(input).map_err(request_error)?;
    let fields = request
        .as_object_mut()
        .ok_or_else(|| Error::Request("expected a JSON object".into()))?;
    if let Some(contract) = fields.remove("contract")
        && contract != CONTRACT
    {
        return Err(Error::Request("unknown contract".into()));
    }
    let op = fields
        .remove("op")
        .ok_or_else(|| Error::Request("missing op".into()))?;
    let result = if matches!(
        op.as_str(),
        Some("parse_equation" | "parse_factory_equation" | "parse_unit" | "formula_mathml")
    ) {
        let Some(Value::String(text)) = fields.remove("text") else {
            return Err(Error::Request("expected text string".into()));
        };
        match op.as_str() {
            Some("parse_equation") => {
                serde_json::to_value(equation::parse(&text)?).map_err(request_error)?
            }
            Some("parse_factory_equation") => {
                serde_json::to_value(equation::parse_factory(&text)?).map_err(request_error)?
            }
            Some("parse_unit") => {
                serde_json::to_value(unit_expression::parse(&text)?).map_err(request_error)?
            }
            _ => {
                let symbols: Vec<String> = fields
                    .remove("symbols")
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(request_error)?
                    .unwrap_or_default();
                Value::String(formula::mathml(&text, &symbols)?)
            }
        }
    } else if op == "format_unit" {
        let factors: Vec<build::Factor> =
            serde_json::from_value(fields.remove("factors").unwrap_or(Value::Null))
                .map_err(request_error)?;
        let format = fields.remove("format").unwrap_or_else(|| json!("str"));
        Value::String(unit_expression::format(
            &factors,
            format
                .as_str()
                .ok_or_else(|| Error::Request("expected format string".into()))?,
        )?)
    } else if op == "build" {
        let model = fields
            .remove("model")
            .ok_or_else(|| Error::Request("missing model".into()))?;
        Value::String(build::write(
            &serde_json::from_value(model).map_err(request_error)?,
        )?)
    } else if op == "build_annotation" {
        let data = fields
            .remove("annotation")
            .ok_or_else(|| Error::Request("missing annotation".into()))?;
        let data = serde_json::from_value(data).map_err(request_error)?;
        let version = serde_json::from_value(fields.remove("version").unwrap_or(json!(2)))
            .map_err(request_error)?;
        let meta = fields.remove("meta_id").unwrap_or(json!(""));
        Value::String(annotation::build(
            &data,
            meta.as_str()
                .ok_or_else(|| Error::Request("expected meta_id".into()))?,
            version,
        )?)
    } else if op == "merge" {
        let models = fields
            .remove("models")
            .ok_or_else(|| Error::Request("missing models".into()))?;
        let models = serde_json::from_value(models).map_err(request_error)?;
        Value::String(build::write(&merge::definitions(models)?)?)
    } else {
        let Some(Value::String(xml)) = fields.remove("xml") else {
            return Err(Error::Request("expected xml string".into()));
        };
        match op.as_str() {
            Some("mathml_formula") => Value::String(formula::infix(&xml)?),
            Some("decode_annotation") => {
                let meta = fields.remove("meta_id").unwrap_or(json!(""));
                serde_json::to_value(annotation::decode(
                    &xml,
                    meta.as_str()
                        .ok_or_else(|| Error::Request("expected meta_id".into()))?,
                )?)
                .map_err(request_error)?
            }
            Some("annotation_terms") => {
                let Some(Value::String(meta)) = fields.remove("meta_id") else {
                    return Err(Error::Request("expected meta_id".into()));
                };
                serde_json::to_value(extensions::annotation_terms(&xml, &meta)?)
                    .map_err(request_error)?
            }
            Some("promote_local_variables") => {
                let suffix = match fields.remove("suffix") {
                    None => "_promoted".to_string(),
                    Some(Value::String(s)) => s,
                    _ => return Err(Error::Request("expected suffix string".into())),
                };
                Value::String(promote::promote_local_variables(&xml, &suffix)?)
            }
            Some("flatten") => {
                let sources = fields
                    .remove("sources")
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(request_error)?
                    .unwrap_or_default();
                let flat = flatten(&xml, &sources)?;
                Value::String(match indent(fields)? {
                    Some(indent) => pretty_xml(&flat, indent)?,
                    None => flat,
                })
            }
            Some("pretty_xml") => Value::String(pretty_xml(&xml, indent(fields)?.unwrap_or(2))?),
            Some("validate") => {
                let sources = fields
                    .remove("sources")
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(request_error)?
                    .unwrap_or_default();
                let options = fields
                    .remove("options")
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(request_error)?
                    .unwrap_or_default();
                serde_json::to_value(validate::validate_with_options(&xml, &sources, options)?)
                    .map_err(request_error)?
            }
            Some("summary") => inspect::summary(&xml)?,
            Some("annotation_resources") => inspect::annotation_resources(&xml)?,
            Some("inspect") => inspect::inspect(&xml)?,
            Some("decode_fbc_v2") => decode::fbc_v2(&xml)?,
            Some("decode_document") => decode::document(&xml)?,
            Some("decode") => decode::decode(&xml)?,
            Some("edit") => {
                let changes = fields
                    .remove("edits")
                    .ok_or_else(|| Error::Request("missing edits".into()))?;
                let edits: Vec<edit::Edit> =
                    serde_json::from_value(changes).map_err(request_error)?;
                Value::String(edit::apply(&xml, &edits)?)
            }
            _ => return Err(Error::Request("unknown operation".into())),
        }
    };
    if let Some(key) = fields.keys().next() {
        return Err(Error::Request(format!("unexpected field: {key}")));
    }
    Ok(result)
}

/// The optional number of spaces per level of nesting of a laid out document.
fn indent(fields: &mut serde_json::Map<String, Value>) -> Result<Option<u8>> {
    match fields.remove("indent") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => serde_json::from_value(value)
            .map(Some)
            .map_err(|_| Error::Request("expected indent of 0 to 255 spaces".into())),
    }
}

fn fail(error: Error) -> Vec<u8> {
    let kind = match error {
        Error::Request(_) => "request",
        Error::Unsupported(_) => "unsupported",
        Error::Invalid(_) => "invalid",
        Error::Limit(_) => "limit",
    };
    let message: String = error.to_string().chars().take(2048).collect();
    json!({"ok":false,"error":{"kind":kind,"message":message}})
        .to_string()
        .into_bytes()
}

/// Return a UTF-8 JSON envelope on success and failure.
pub fn run(input: &[u8]) -> Vec<u8> {
    run_with_status(input).0
}

/// Return the envelope and success flag for command-line clients.
pub fn run_with_status(input: &[u8]) -> (Vec<u8>, bool) {
    match execute(input) {
        Ok(result) => {
            let mut out = br#"{"ok":true,"result":"#.to_vec();
            if let Err(e) = serde_json::to_writer(&mut out, &result) {
                return (fail(request_error(e)), false);
            }
            out.push(b'}');
            if out.len() > MAX_RESPONSE {
                return (fail(Error::Limit("response exceeds 128 MiB".into())), false);
            }
            (out, true)
        }
        Err(error) => (fail(error), false),
    }
}

/// Inspect a document without encoding the source as a JSON string.
pub fn query(operation: &str, xml: &str) -> Result<Vec<u8>> {
    let value = match operation {
        "validate" => return serde_json::to_vec(&validate::validate(xml)?).map_err(request_error),
        "annotation_resources" => inspect::annotation_resources(xml)?,
        "inspect" => inspect::inspect(xml)?,
        "summary" => inspect::summary(xml)?,
        "decode_fbc_v2" => decode::fbc_v2(xml)?,
        "decode_document" => decode::document(xml)?,
        "parse_equation" => {
            return serde_json::to_vec(&equation::parse(xml)?).map_err(request_error);
        }
        "parse_factory_equation" => {
            return serde_json::to_vec(&equation::parse_factory(xml)?).map_err(request_error);
        }
        "parse_unit" => {
            return serde_json::to_vec(&unit_expression::parse(xml)?).map_err(request_error);
        }
        "decode" => decode::decode(xml)?,
        _ => return Err(Error::Request("unknown query".into())),
    };
    serde_json::to_vec(&value).map_err(request_error)
}

#[cfg(feature = "pyo3")]
pub mod python;
