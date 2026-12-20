//! Keep generated XML coordinates separate from diagnostics on the original source.
use super::{
    Report, document, numeric,
    packages::{COMP, items},
    schema, symbols, units,
};
use roxmltree::Node;
use serde::Serialize;
use std::{cell::RefCell, collections::HashMap};

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Hierarchy {
    Flattened { report: Box<Report> },
    Unresolved { source: String },
    Failed { message: String },
}

pub(super) fn check_definitions(root: Node, out: &mut Report) {
    for def in items(root, COMP, "listOfModelDefinitions", "modelDefinition") {
        schema::check_definition(root, def, out);
        numeric::check(root, def, out);
        symbols::check(root, def, out);
        units::check_definition(def, out);
    }
}

pub(super) fn check(
    root: Node,
    model: Node,
    sources: &HashMap<String, String>,
    comp_errors: bool,
    out: &mut Report,
) {
    if !root.children().any(|n| {
        n.has_tag_name((COMP, "listOfModelDefinitions"))
            || n.has_tag_name((COMP, "listOfExternalModelDefinitions"))
    }) && !model
        .children()
        .any(|n| n.has_tag_name((COMP, "listOfSubmodels")))
    {
        // A document can expose ports without instantiating any submodels.
        if comp_errors {
            location_warning(root, out);
        }
        return;
    }
    let before = (out.findings.len(), out.warnings.len());
    check_definitions(root, out);
    if !out.options.comp_flat_model {
        out.skipped.push("flattened model validation disabled");
        if comp_errors || before != (out.findings.len(), out.warnings.len()) {
            location_warning(root, out);
        }
        return;
    }
    let missing = RefCell::new(None);
    let flat = flatten(root, sources, &missing)
        .and_then(|xml| document(&xml, None, out.options).map_err(|e| e.to_string()));
    out.hierarchy = Some(match flat {
        Ok(report) => {
            // The comp pass validates the instantiated model after structural
            // checks succeed. Strict units are a separate pass on each view.
            // Never mix generated XML offsets into the original document.
            if out.findings.iter().all(|f| f.strict_unit) {
                if report
                    .findings
                    .iter()
                    .any(|f| f.severity == "error" && !f.strict_unit)
                {
                    out.error(model, 1090105, "The flattened model contains errors.");
                }
                for f in report.findings.iter().filter(|f| !f.strict_unit) {
                    out.push(
                        model,
                        f.code,
                        f.severity,
                        format!(
                            "Flattened {} '{}': {}",
                            f.element,
                            f.id.as_deref().unwrap_or_default(),
                            f.message
                        ),
                    );
                }
            }
            out.truncated |= report.truncated;
            Hierarchy::Flattened {
                report: Box::new(report),
            }
        }
        Err(message) => {
            out.skipped.push("flattened model validation");
            match missing.into_inner() {
                Some(source) => Hierarchy::Unresolved { source },
                None => {
                    let message: String = message.chars().take(2048).collect();
                    if out.options.specification || !comp_errors {
                        out.error(
                            model,
                            1090104,
                            format!("Could not flatten model: {message}"),
                        );
                    }
                    Hierarchy::Failed { message }
                }
            }
        }
    });
    if comp_errors || before != (out.findings.len(), out.warnings.len()) {
        location_warning(root, out);
    }
}

fn location_warning(root: Node, out: &mut Report) {
    out.warning(
        root,
        1090106,
        "Locations for instantiated elements may differ from the original source.",
    );
}

pub(super) fn flatten(
    root: Node,
    sources: &HashMap<String, String>,
    missing: &RefCell<Option<String>>,
) -> Result<String, String> {
    let resolve = |path: &str| {
        let Some(xml) = sources.get(path) else {
            *missing.borrow_mut() = Some(path.to_owned());
            return Err("source was not supplied".into());
        };
        let doc = crate::parse_xml(xml).map_err(|e| e.to_string())?;
        let ns = super::core_namespace(doc.root_element()).map_err(|e| e.to_string())?;
        if root.tag_name().namespace() != Some(ns) {
            return Err(format!(
                "External source {path} has a different SBML level or version."
            ));
        }
        Ok(xml.clone())
    };
    sbmlsim_sbml::flatten_comp_bounded(root.document(), &resolve, crate::MAX_INPUT)
        .map_err(|e| e.to_string())
}
