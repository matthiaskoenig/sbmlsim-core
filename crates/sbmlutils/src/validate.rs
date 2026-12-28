//! Partial, in-memory checks for SBML Level 3 Core. See VALIDATION.md.
mod dependencies;
mod equations;
mod hierarchy;
mod numeric;
mod options;
pub use options::ValidationOptions;
mod packages;
pub use packages::NAMESPACES as PACKAGE_NAMESPACES;
mod sbo;
mod schema;
mod symbols;
mod units;
mod xml_id;
use crate::{Error, Result, parse_xml};
pub use hierarchy::Hierarchy;
use roxmltree::Node;
use serde::Serialize;
use std::collections::HashMap;
use symbols::attr;

/// Default maximum number of findings returned per document.
pub const MAX_FINDINGS: usize = 1024;

#[derive(Debug, Serialize)]
pub struct Finding {
    #[serde(skip)]
    offset: usize,
    #[serde(skip)]
    strict_unit: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<&'static str>,
    pub code: u32,
    pub severity: &'static str,
    pub line: u32,
    pub column: u32,
    pub element: String,
    pub id: Option<String>,
    pub message: String,
}

/// Empty findings never certify a document. Inspect coverage and truncation.
#[derive(Debug, Serialize)]
pub struct Report {
    #[serde(skip)]
    options: ValidationOptions,
    pub profile: &'static str,
    pub complete: bool,
    pub findings: Vec<Finding>,
    pub skipped: Vec<&'static str>,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hierarchy: Option<Hierarchy>,
    #[serde(skip)]
    warnings: Vec<Finding>,
}

impl Report {
    fn limit(&self) -> usize {
        if self.options.extended_report {
            16 * MAX_FINDINGS
        } else {
            MAX_FINDINGS
        }
    }

    fn push(&mut self, node: Node, code: u32, severity: &'static str, message: String) {
        if !self.options.enabled(code) {
            return;
        }
        // Preserve room for errors found after a large number of warnings.
        let limit = self.limit();
        let buffer = if severity == "warning" {
            &mut self.warnings
        } else {
            &mut self.findings
        };
        if buffer.len() >= limit {
            self.truncated = true;
            return;
        }

        buffer.push(Finding {
            package: match code {
                1_200_000..=1_299_999 => Some("spatial"),
                1_400_000..=1_499_999 => Some("l3v2extendedmath"),
                1_300_000..=1_399_999 => Some("render"),
                3_000_000..=3_099_999 => Some("qual"),
                4_000_000..=4_099_999 => Some("groups"),
                6_000_000..=6_099_999 => Some("layout"),
                7_000_000..=7_099_999 => Some("multi"),
                1_000_000..=1_099_999 => Some("comp"),
                1_500_000..=1_599_999 => Some("distrib"),
                2_000_000..=2_099_999 => Some("fbc"),
                _ => None,
            },
            code,
            severity,
            offset: node.range().start,
            strict_unit: false,
            line: 0,
            column: 0,
            element: node.tag_name().name().into(),
            id: attr(node, "id").map(|s| s.chars().take(512).collect()),
            message: message.chars().take(2048).collect(),
        });
    }

    // Convert source offsets in one forward scan, including non-ASCII columns.
    // Repeated text_pos_at calls would scan the same XML prefix per finding.
    fn locate(&mut self, xml: &str) {
        let remaining = self.limit() - self.findings.len();
        self.truncated |= self.warnings.len() > remaining;
        self.findings.extend(
            std::mem::take(&mut self.warnings)
                .into_iter()
                .take(remaining),
        );
        self.findings.sort_by_key(|f| f.offset);
        let (mut cursor, mut line, mut column) = (0, 1, 1);
        for f in &mut self.findings {
            for c in xml[cursor..f.offset].chars() {
                if c == '\n' {
                    line += 1;
                    column = 1;
                } else {
                    column += 1;
                }
            }
            cursor = f.offset;
            f.line = line;
            f.column = column;
        }
    }

    fn error(&mut self, node: Node, code: u32, message: impl Into<String>) {
        self.push(node, code, "error", message.into());
    }

    // Identifier strings survive parsing even when they violate SId or ID
    // syntax. The same defect is visible to both validation phases.
    fn persistent_id_error(&mut self, node: Node, code: u32, message: impl Into<String>) {
        let message = message.into();
        if self.options.internal_consistency {
            self.error(node, code, format!("Internal consistency: {message}"));
        }
        self.error(node, code, message);
    }

    // A normalized model can only retain set attributes. Empty strings,
    // rejected numeric values and unknown unit kinds can disappear on
    // serialization, even though the attribute was present in the input.
    fn unset(&mut self, node: Node, field: &str, code: u32, reader_error: bool) {
        if reader_error {
            self.error(
                node,
                code,
                format!("Missing or invalid required attribute '{field}'."),
            );
        }
        if self.options.internal_consistency {
            self.error(
                node,
                code,
                format!("Required field '{field}' is unset in the model."),
            );
        }
    }

    fn warning(&mut self, node: Node, code: u32, message: impl Into<String>) {
        self.push(node, code, "warning", message.into());
    }
}

/// Check supported Core rules without invoking libSBML, reading files or resolving URLs.
pub fn validate(xml: &str) -> Result<Report> {
    validate_with_sources(xml, &HashMap::new())
}

/// Check a composition using only explicitly provided source names and XML.
/// Nested references use the containing document's directory.
pub fn validate_with_sources(xml: &str, sources: &HashMap<String, String>) -> Result<Report> {
    validate_with_options(xml, sources, ValidationOptions::full())
}

/// Run the requested consistency passes on both source and instantiated models.
pub fn validate_with_options(
    xml: &str,
    sources: &HashMap<String, String>,
    options: ValidationOptions,
) -> Result<Report> {
    check_sources(xml, sources)?;
    document(xml, Some(sources), options)
}

pub(crate) fn check_sources(xml: &str, sources: &HashMap<String, String>) -> Result<()> {
    let mut bytes = xml.len();
    if sources.len() > 4096
        || sources.iter().any(|(path, text)| {
            bytes = bytes.saturating_add(path.len()).saturating_add(text.len());
            bytes > crate::MAX_INPUT
        })
    {
        return Err(Error::Limit(
            "composition exceeds 4096 sources or 64 MiB".into(),
        ));
    }
    Ok(())
}

/// Instantiate the top-level model from caller-supplied documents, without I/O.
/// Uses the same expansion and input limits as hierarchical validation.
pub fn flatten(xml: &str, sources: &HashMap<String, String>) -> Result<String> {
    check_sources(xml, sources)?;
    let doc = parse_xml(xml)?;
    flatten_root(doc.root_element(), sources)
}

pub(crate) fn flatten_root(root: Node, sources: &HashMap<String, String>) -> Result<String> {
    let xml = root.document().input_text();
    core_namespace(root)?;
    if !root.namespaces().any(|ns| ns.uri() == packages::COMP) {
        return Ok(xml.into());
    }
    let missing = std::cell::RefCell::new(None);
    hierarchy::flatten(root, sources, &missing).map_err(|message| {
        Error::Invalid(match missing.into_inner() {
            Some(path) => format!("external model source not supplied: {path}"),
            None => message,
        })
    })
}

pub(crate) fn core_namespace(root: Node) -> Result<&'static str> {
    let ns = match (attr(root, "level"), attr(root, "version")) {
        (Some("3"), Some("1")) => "http://www.sbml.org/sbml/level3/version1/core",
        (Some("3"), Some("2")) => "http://www.sbml.org/sbml/level3/version2/core",
        _ => {
            return Err(Error::Unsupported(
                "expected SBML Level 3 Version 1 or 2".into(),
            ));
        }
    };
    if !root.has_tag_name((ns, "sbml")) {
        return Err(Error::Invalid("inconsistent SBML namespace or root".into()));
    }
    Ok(ns)
}

fn document(
    xml: &str,
    sources: Option<&HashMap<String, String>>,
    options: ValidationOptions,
) -> Result<Report> {
    let doc = parse_xml(xml)?;
    document_root(doc.root_element(), xml, sources, options)
}

pub(crate) fn document_root(
    root: Node,
    xml: &str,
    sources: Option<&HashMap<String, String>>,
    options: ValidationOptions,
) -> Result<Report> {
    let mut report = Report::new(options);
    let ns = match core_namespace(root) {
        Ok(ns) => ns,
        Err(_)
            if options.specification
                && root.has_tag_name("sbml")
                && (attr(root, "level") == Some("3")
                    || root
                        .tag_name()
                        .namespace()
                        .is_some_and(|ns| ns.starts_with("http://www.sbml.org/sbml/level3/"))) =>
        {
            report.error(
                root,
                20101,
                "SBML namespace and declared Level or Version disagree.",
            );
            if attr(root, "level") != Some("3") {
                report.error(root, 20102, "Missing or inconsistent Level.");
            }
            if !matches!(attr(root, "version"), Some("1" | "2"))
                || root
                    .tag_name()
                    .namespace()
                    .is_some_and(|ns| ns.ends_with("/core"))
            {
                report.error(root, 20103, "Missing or inconsistent Version.");
            }
            for (name, code) in [("level", 20105), ("version", 20106)] {
                if attr(root, name).is_some_and(|x| !x.parse::<u32>().is_ok_and(|v| v > 0)) {
                    report.error(root, code, format!("{name} must be a positive integer."));
                }
            }
            report.locate(xml);
            return Ok(report);
        }
        Err(e) => return Err(e),
    };
    schema::header(root, xml, &mut report);
    report.coverage(root);
    let mut models = root.children().filter(|n| n.has_tag_name((ns, "model")));
    let Some(model) = models.next() else {
        schema::check_root(root, &mut report);
        numeric::root(root, &mut report);
        packages::check(root, None, sources, &mut report);
        hierarchy::check_definitions(root, &mut report);
        if attr(root, "version") == Some("1") {
            report.error(root, 20201, "Level 3 Version 1 requires a model.");
        } else {
            sbo::check(root, &mut report);
        }
        report.locate(xml);
        return Ok(report);
    };
    if let Some(extra) = models.next() {
        report.error(extra, 20201, "Multiple models in the Core namespace.");
        if attr(root, "version") == Some("1") {
            report.error(extra, 10103, "Level 3 Version 1 permits exactly one model.");
        }
    }
    packages::check(root, Some(model), sources, &mut report);
    let comp_errors = report
        .findings
        .iter()
        .any(|f| (1010301..=1090105).contains(&f.code));
    schema::check(root, model, &mut report);
    numeric::check(root, model, &mut report);
    let names = if report.findings.iter().any(|f| f.code == 20205) {
        symbols::Names::default()
    } else {
        symbols::check(root, model, &mut report)
    };
    // Level 3 Version 1 reaction structure, trigger and constraint errors
    // stop libSBML’s later MathML pass. The specification profile still
    // checks independent expressions elsewhere in the document.
    if !options.specification
        && report
            .findings
            .iter()
            .any(|f| matches!(f.code, 21101 | 21001 | 21202))
    {
        report.findings.retain(|f| !matches!(f.code, 10208..=10218));
    }
    // A reader failure can leave an incomplete model. Do not report
    // recommendations about initial values on that incomplete view.
    if report.findings.iter().any(|f| {
        matches!(
            f.code,
            20307 | 20419 | 20421 | 20517 | 20614 | 20623 | 20706 | 20805 | 20908 | 20909 | 21214
        ) || (!options.specification
            && matches!(f.package, Some("groups" | "qual"))
            && f.severity == "error"
            && !matches!(
                f.code,
                4010301 | 4020313 | 4020405 | 4020406 | 3010301 | 4020403
            ))
    }) {
        report
            .warnings
            .retain(|f| !matches!(f.code, 80501 | 80601 | 80702));
    }
    let first_unit = report.findings.len();
    if report
        .findings
        .iter()
        .any(|f| matches!(f.code, 10103 | 10310 | 20205))
    {
        report
            .skipped
            .push("unit analysis after invalid identifiers or repeated model lists");
    } else if !options.units_consistency {
        // Unit identifiers and MathML cn references have independent switches.
        units::check_definition(model, &mut report);
    } else if report
        .findings
        .iter()
        .any(|f| matches!(f.code, 1016 | 10207 | 99220..=99223))
    {
        report.skipped.push("unit analysis after malformed numbers");
    } else if report
        .findings
        .iter()
        .any(|f| matches!(f.code, 20303 | 20906 | 20912))
    {
        report
            .skipped
            .push("unit analysis after circular dependencies");
    } else if report
        .findings
        .iter()
        .any(|f| matches!(f.code, 10601 | 20610 | 20611))
    {
        if options.specification {
            units::check_definition(model, &mut report);
        }
        report
            .skipped
            .push("unit analysis after conflicting equations");
    } else if report.findings.iter().any(
        |f| matches!(f.code, 10209..=10217 | 10223..=10225 | 20705 | 21001 | 21101 | 21121 | 21202),
    ) {
        report
            .skipped
            .push("unit analysis after invalid math or symbol use");
    } else if report
        .findings
        .iter()
        .any(|f| matches!(f.code, 2020209 | 2020503 | 2020603))
    {
        report
            .skipped
            .push("unit analysis after malformed FBC attributes");
    } else {
        units::check(model, names, &mut report);
    }
    for f in &mut report.findings[first_unit..] {
        f.strict_unit = !matches!(
            f.code,
            10302 | 10311 | 10313 | 20401 | 20410 | 20421 | 10221
        );
    }
    // libSBML stops before dimensional analysis when a referenced unit is
    // undeclared. Keep errors from the unit identifier checks in this case.
    if !options.specification
        && report.findings[first_unit..]
            .iter()
            .any(|f| f.code == 10313)
    {
        report.findings.retain(|f| !f.strict_unit);
        report
            .skipped
            .push("unit analysis after unresolved unit references");
    }
    if !options.specification
        && report.findings.len() > first_unit
        && report.findings[..first_unit].iter().any(|f| {
            (2020000..2030000).contains(&f.code)
                || (1010301..1090105).contains(&f.code)
                || (f.package.is_some() && f.severity == "error")
        })
    {
        report.findings.retain(|f| !f.strict_unit);
        report
            .skipped
            .push("dimensional analysis after package errors");
    }
    if let Some(sources) = sources {
        hierarchy::check(root, model, sources, comp_errors, &mut report);
    } else {
        hierarchy::check_definitions(root, &mut report);
    }
    report.locate(xml);
    Ok(report)
}

impl Report {
    // Distinguish the limits of the selected profile from skipped work
    // encountered during a pass. A recognized required package is checked.
    fn coverage(&mut self, root: Node) {
        self.skipped.push("exhaustive XML schema validation");
        if !self.options.specification {
            self.skipped.push("additional specification constraints");
        }
        if root
            .namespaces()
            .any(|ns| PACKAGE_NAMESPACES.contains(&ns.uri()))
        {
            self.skipped
                .push("exhaustive package semantics and ontology checks");
        }
        for required in [true, false] {
            if root.attributes().any(|a| {
                a.name() == "required"
                    && a.namespace()
                        .is_some_and(|uri| !PACKAGE_NAMESPACES.contains(&uri))
                    && matches!(a.value(), "true" | "1") == required
            }) {
                self.skipped.push(if required {
                    "required package semantics"
                } else {
                    "optional package semantics"
                });
            }
        }
    }

    fn new(options: ValidationOptions) -> Self {
        Self {
            options,
            profile: if options.specification {
                "sbml-specification/1"
            } else {
                "sbml-core/1"
            },
            complete: false,
            findings: Vec::new(),
            warnings: Vec::new(),
            truncated: false,
            hierarchy: None,
            skipped: Vec::new(),
        }
    }
}
