//! Editable PEtab v2 tables. Keep cells as text until a problem is compiled so
//! that optional columns, identifiers and precision survive a round trip.

use std::collections::{BTreeMap, BTreeSet};

use serde_norway::Value;

use crate::Table;

/// A row keyed by PEtab column names. Empty cells are empty strings.
pub type Row = BTreeMap<String, String>;

/// Read YAML with the same numeric conventions as the PEtab compiler.
pub fn manifest(text: &str) -> Result<Value, String> {
    let value: Value = serde_norway::from_str(text).map_err(|e| e.to_string())?;
    if !value.is_mapping() {
        return Err("expected a PEtab YAML mapping".to_owned());
    }
    Ok(value)
}

/// Parse a table with the same reader as the runtime.
pub fn rows(file: &str, text: &str) -> Result<Vec<Row>, String> {
    let table = Table::read(file, text)?;
    if table.header.iter().collect::<BTreeSet<_>>().len() != table.header.len() {
        return Err(format!("duplicate column in '{file}'"));
    }
    Ok(table
        .rows
        .into_iter()
        .map(|row| table.header.iter().cloned().zip(row).collect())
        .collect())
}

const SCHEMA: &[(&str, &[&str])] = &[
    (
        "condition_files",
        &["conditionId", "targetId", "targetValue"],
    ),
    ("experiment_files", &["experimentId", "time", "conditionId"]),
    (
        "observable_files",
        &[
            "observableId",
            "observableFormula",
            "observableName",
            "noiseDistribution",
            "noiseFormula",
            "observablePlaceholders",
            "noisePlaceholders",
        ],
    ),
    (
        "measurement_files",
        &[
            "modelId",
            "experimentId",
            "observableId",
            "measurement",
            "time",
            "observableParameters",
            "noiseParameters",
        ],
    ),
    (
        "parameter_files",
        &[
            "parameterId",
            "lowerBound",
            "upperBound",
            "nominalValue",
            "estimate",
            "priorDistribution",
            "priorParameters",
        ],
    ),
    ("mapping_files", &["petabEntityId", "modelEntityId", "name"]),
];

fn append(text: &mut String, cell: &str) -> Result<(), String> {
    if cell.contains(['\n', '\r', '\t']) {
        return Err("a PEtab cell contains a tab or line break".into());
    }
    if cell.contains('"') || cell.trim() != cell {
        text.push('"');
        text.push_str(&cell.replace('"', "\"\""));
        text.push('"');
    } else {
        text.push_str(cell);
    }
    Ok(())
}

fn write_table(columns: &[&str], rows: &[Row]) -> Result<String, String> {
    let extras: BTreeSet<_> = rows
        .iter()
        .flat_map(|row| row.keys().map(String::as_str))
        .filter(|key| !columns.contains(key))
        .collect();
    let header: Vec<_> = columns.iter().copied().chain(extras).collect();
    let mut text = String::new();
    for row in std::iter::once(None).chain(rows.iter().map(Some)) {
        for (i, key) in header.iter().enumerate() {
            if i != 0 {
                text.push('\t');
            }
            let value = match row {
                None => *key,
                Some(row) => row.get(*key).map(String::as_str).unwrap_or_default(),
            };
            append(&mut text, value)?;
        }
        text.push('\n');
    }
    Ok(text)
}

/// Render the manifest and all referenced tables in memory before the caller
/// publishes any files. Model XML and extension assets are owned by the caller.
pub fn render(
    config: &Value,
    mut tables: BTreeMap<String, Vec<Row>>,
) -> Result<(String, BTreeMap<String, String>), String> {
    let version = config["format_version"].as_str().unwrap_or_default();
    if version != "2" && !version.starts_with("2.") {
        return Err("expected PEtab format_version 2".into());
    }
    let mut files = BTreeMap::new();
    for &(key, columns) in SCHEMA {
        let Some(names) = config.get(key) else {
            continue;
        };
        for name in names
            .as_sequence()
            .ok_or_else(|| format!("{key} must be a list"))?
        {
            let file = name
                .as_str()
                .ok_or_else(|| format!("invalid path in {key}"))?;
            let rows = tables
                .remove(file)
                .ok_or_else(|| format!("missing or duplicated table '{file}'"))?;
            files.insert(
                file.to_owned(),
                write_table(columns, &rows).map_err(|e| format!("'{file}': {e}"))?,
            );
        }
    }
    if let Some(key) = tables.keys().next() {
        return Err(format!("unreferenced table '{key}'"));
    }
    let yaml = serde_norway::to_string(config).map_err(|e| e.to_string())?;
    Ok((yaml, files))
}

/// Translate PEtab operators with PEtab precedence and logarithm conventions.
pub fn formula_mathml(formula: &str) -> Result<String, String> {
    let node = crate::math::parse(formula).map_err(|e| e.to_string())?;
    Ok(sbmlsim_sbml::math::to_mathml(&node))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_round_trip_with_extension_columns() {
        let config = manifest("format_version: 2.0.0\ncondition_files: [conditions.tsv]\nextensions: {net2: {required: false, tolerance: 1e-6}, net1: {}}").unwrap();
        let row: Row = [
            ("conditionId", "c1"),
            ("targetId", "x"),
            ("targetValue", "1.0000000000000002"),
            ("note", " \"edited\" "),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let (yaml, files) = render(
            &config,
            BTreeMap::from([("conditions.tsv".into(), vec![row.clone()])]),
        )
        .unwrap();
        assert_eq!(manifest(&yaml).unwrap(), config);
        assert!(yaml.find("net2").unwrap() < yaml.find("net1").unwrap());
        assert_eq!(
            rows("conditions.tsv", &files["conditions.tsv"]).unwrap(),
            vec![row]
        );
    }

    #[test]
    fn rejects_missing_or_ambiguous_values() {
        assert!(rows("x.tsv", "a\ta\n1\t2").is_err());
        assert!(
            render(
                &manifest("format_version: 2.0.0\ncondition_files: [c.tsv]").unwrap(),
                BTreeMap::new()
            )
            .is_err()
        );
        assert!(write_table(&["x"], &[Row::from([("x".into(), "a\tb".into())])]).is_err());
    }
}
