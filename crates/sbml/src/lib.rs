//! Reader of SBML core, every level and version, and its MathML.
//!
//! ```
//! let document = sbmlsim_sbml::read(
//!     r#"<?xml version="1.0" encoding="UTF-8"?>
//!        <sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
//!          <model id="decay">
//!            <listOfParameters>
//!              <parameter id="y" value="10" constant="false"/>
//!              <parameter id="k" value="0.1" constant="true"/>
//!            </listOfParameters>
//!            <listOfRules>
//!              <rateRule variable="y">
//!                <math xmlns="http://www.w3.org/1998/Math/MathML">
//!                  <apply><minus/><apply><times/><ci>k</ci><ci>y</ci></apply></apply>
//!                </math>
//!              </rateRule>
//!            </listOfRules>
//!          </model>
//!        </sbml>"#,
//! )?;
//! assert_eq!((document.level, document.version), (3, 2));
//! assert_eq!(document.model.parameters.len(), 2);
//! assert_eq!(document.model.rules.len(), 1);
//! # Ok::<(), sbmlsim_sbml::ReadError>(())
//! ```
//!
//! [`read`] takes the text of a document and gives a [`Document`], a plain data model of the
//! elements the compiler needs, without any file system access. Every list keeps the order of
//! the document, so the position of an element is its index in its list (an event without an id
//! is named by its position). A number keeps the double of its text.
//!
//! Missing math: an element without a `<math>` child (a rule, an initial assignment, a trigger, an event assignment, a kinetic law, a function definition) has its math absent, a `<delay>` or `<priority>` without one is read as absent, an event without a `<trigger>` has its trigger absent, and a `<math>` without an element in it is [`math::Node::Empty`]. What they mean is the compiler's decision. An `<apply>` whose only child is an `<apply>` is that child, as libSBML reads it; an `<apply>` whose operator is an `<apply>` with arguments is refused.
//!
//! Packages: a composed model of the package `comp` is flattened into the model of SBML core it
//! means, as the specification of the package and libSBML flatten it, the elements of a
//! submodel named with its id as prefix (`submodel__id`), see [`read_with`] and
//! [`flatten_comp`] for the documents of external model definitions. Any other package whose
//! `required` attribute on `<sbml>` is `"true"` is refused with [`ReadError::Package`] (the
//! package name is read from its namespace URI, e.g. `spatial`), a model read without what the
//! package computes being another model; a package with `required="false"` (layout, render, ...) is
//! ignored. The package `fbc`, flux balance constraints, is read into [`Model::fbc`] whatever
//! `required` says: none of it reaches the mathematics the compiler builds, so a model
//! simulates the same without it, and it is read for whoever solves the flux balance problem
//! instead, see [`Fbc`]; the flux bounds of version 1 land in [`Fbc::flux_bounds`], and a solver
//! which takes the bounds from the reactions refuses them with [`Fbc::check_for_solver`]. A required
//! package which annotates and computes nothing is read as well and its elements are ignored,
//! so far `distrib`: a `<distrib:uncertainty>` of a parameter is the uncertainty of the fit
//! which gave its value, and the mathematics of the model is the same without it; such a
//! package is matched by its namespace URI, never by its prefix, and only the elements of an
//! uncertainty are read of it, every other element of its namespace being refused instead of
//! ignored. A draw of `distrib` is read as the `<csymbol>` of its distribution (uniform,
//! normal, lognormal, exponential), which the compiler draws in an initial assignment and
//! refuses everywhere else; the `<csymbol>` of any other distribution is refused by its name,
//! and a `<distrib:drawFromDistribution>` element, the draw of the drafts of the package, is an
//! element of the namespace which is no uncertainty, so no draw is dropped on the way to a
//! simulation.
//!
//! The package `fbc` is read into [`Model::fbc`] and onto the reaction, the flux bounds as the
//! identifiers of the parameters which carry them:
//!
//! ```
//! use sbmlsim_sbml::{Gpr, ObjectiveKind};
//!
//! let document = sbmlsim_sbml::read(
//!     r#"<?xml version="1.0" encoding="UTF-8"?>
//!        <sbml xmlns="http://www.sbml.org/sbml/level3/version1/core"
//!              xmlns:fbc="http://www.sbml.org/sbml/level3/version1/fbc/version2"
//!              level="3" version="1" fbc:required="false">
//!          <model id="core" fbc:strict="true">
//!            <listOfParameters>
//!              <parameter id="zero" value="0" constant="true"/>
//!              <parameter id="ub" value="1000" constant="true"/>
//!            </listOfParameters>
//!            <listOfReactions>
//!              <reaction id="R_TALA" reversible="false"
//!                        fbc:lowerFluxBound="zero" fbc:upperFluxBound="ub">
//!                <fbc:geneProductAssociation>
//!                  <fbc:or>
//!                    <fbc:geneProductRef fbc:geneProduct="G_b2464"/>
//!                    <fbc:geneProductRef fbc:geneProduct="G_b0008"/>
//!                  </fbc:or>
//!                </fbc:geneProductAssociation>
//!              </reaction>
//!            </listOfReactions>
//!            <fbc:listOfObjectives fbc:activeObjective="obj">
//!              <fbc:objective fbc:id="obj" fbc:type="maximize">
//!                <fbc:listOfFluxObjectives>
//!                  <fbc:fluxObjective fbc:reaction="R_TALA" fbc:coefficient="1"/>
//!                </fbc:listOfFluxObjectives>
//!              </fbc:objective>
//!            </fbc:listOfObjectives>
//!            <fbc:listOfGeneProducts>
//!              <fbc:geneProduct fbc:id="G_b2464" fbc:label="b2464" fbc:name="talA"/>
//!              <fbc:geneProduct fbc:id="G_b0008" fbc:label="b0008" fbc:name="talB"/>
//!            </fbc:listOfGeneProducts>
//!          </model>
//!        </sbml>"#,
//! )?;
//! let fbc = document.model.fbc.as_ref().unwrap();
//! assert!(fbc.strict);
//! assert_eq!(fbc.active_objective.as_deref(), Some("obj"));
//! assert_eq!(fbc.objectives[0].kind, ObjectiveKind::Maximize);
//! assert_eq!(fbc.objectives[0].flux_objectives[0].reaction, "R_TALA");
//!
//! let reaction = &document.model.reactions[0];
//! // the identifier of the parameter, never the value: what a bound must be is the decision of
//! // whoever solves the flux balance problem
//! assert_eq!(reaction.lower_flux_bound.as_deref(), Some("zero"));
//! // the reaction carries flux with either isozyme, so neither gene alone is essential
//! assert!(matches!(
//!     reaction.gene_product_association.as_ref().unwrap(),
//!     Gpr::Or(genes) if genes.len() == 2
//! ));
//! # Ok::<(), sbmlsim_sbml::ReadError>(())
//! ```
//!
//! Units pass through as text and nothing is computed with them. A unit definition becomes a unit expression a unit registry such as pint parses, the units joined by `*`; a unit is `(multiplier * 10^scale * kind)^exponent`, written as `kind`, `factor*kind`, `kind**e` or `(factor*kind)**e` where the factor is the double of the text `{multiplier}e{scale}`, e.g. `mmol/min` as `0.001*mole*(60*second)**-1`.

mod comp;
pub use comp::comp_source_path;
mod fbc;
mod model;
mod parameters;
mod uncertainty;

pub mod formula;
pub mod math;

pub use fbc::{
    Fbc, FluxBound, FluxBoundOperation, FluxObjective, GeneProduct, Gpr, Objective, ObjectiveKind,
    VariableType,
};
pub use model::*;
pub use parameters::with_parameters;
pub use uncertainty::{
    ElementUncertainties, UncertParameter, UncertainElement, Uncertainty, read_uncertainties,
};

use thiserror::Error;

/// A failure to read a document.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum ReadError {
    /// The document is no level and version of SBML core the reader knows.
    #[error("SBML level {level} version {version} is not supported")]
    UnsupportedLevel {
        /// The level of the document.
        level: u32,
        /// The version of the document.
        version: u32,
    },
    /// A required package other than core.
    #[error("the required package {0} is not supported")]
    Package(String),
    /// Malformed XML, a missing or invalid attribute or element, or an unknown MathML element.
    #[error("{0}")]
    Xml(String),
}

/// An SBML document.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    /// The SBML level, 1, 2 or 3.
    pub level: u32,
    /// The version of the level.
    pub version: u32,
    /// The model.
    pub model: Model,
}

/// Reads the text of an SBML core document of any level and version.
///
/// A document of Level 1 or Level 2 is read into the model of Level 3: the built in units of
/// the older levels become unit definitions and the defaults of the model, and what a later
/// level states differently is read as the older level means it.
pub fn read(sbml: &str) -> Result<Document, ReadError> {
    if deeper_than(sbml, MAX_XML_DEPTH).is_some() {
        return Err(ReadError::Xml(format!(
            "the document is nested deeper than {MAX_XML_DEPTH} elements"
        )));
    }
    model::read_document(sbml, None)
}

/// Reads the text of an SBML document as [`read`] does, with the documents of its external model
/// definitions.
///
/// A composed model (the package `comp`) may instantiate a model of another document, an
/// `<comp:externalModelDefinition>` whose `comp:source` names it. `sources` gives the text of
/// such a document by its source, joined to the directory of the document which names it: the
/// source `enzyme.xml` of the document which is read is `enzyme.xml`, and the source
/// `../other.xml` of a document `models/enzyme.xml` is `other.xml`; a source which is an URI with
/// a scheme or an absolute path is given as it is. [`read`] reads a composed model whose model
/// definitions are in the document and refuses an external one.
///
/// ```
/// let main = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
///     xmlns:comp="http://www.sbml.org/sbml/level3/version1/comp/version1"
///     level="3" version="2" comp:required="true">
///   <model id="main">
///     <comp:listOfSubmodels>
///       <comp:submodel comp:id="A" comp:modelRef="decay"/>
///     </comp:listOfSubmodels>
///   </model>
///   <comp:listOfExternalModelDefinitions>
///     <comp:externalModelDefinition comp:id="decay" comp:source="decay.xml"/>
///   </comp:listOfExternalModelDefinitions>
/// </sbml>"#;
/// let decay = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
///   <model id="decay">
///     <listOfParameters><parameter id="k" value="0.1" constant="true"/></listOfParameters>
///   </model>
/// </sbml>"#;
/// let document = sbmlsim_sbml::read_with(main, &|source: &str| match source {
///     "decay.xml" => Ok(decay.to_string()),
///     other => Err(format!("no document {other}")),
/// })?;
/// assert_eq!(document.model.parameters[0].id, "A__k");
/// # Ok::<(), sbmlsim_sbml::ReadError>(())
/// ```
pub fn read_with(
    sbml: &str,
    sources: &dyn Fn(&str) -> Result<String, String>,
) -> Result<Document, ReadError> {
    if deeper_than(sbml, MAX_XML_DEPTH).is_some() {
        return Err(ReadError::Xml(format!(
            "the document is nested deeper than {MAX_XML_DEPTH} elements"
        )));
    }
    model::read_document(sbml, Some(sources))
}

/// Flattens a composed model (the package `comp`) into the text of a document of SBML core, the
/// one [`read_with`] reads, with the documents of its external model definitions from `sources`
/// as there. A document which does not use the package is given back as it is.
///
/// The flattened document is a document for any reader of SBML core, e.g. one which simulates
/// it with the C target or another tool, and the one to keep where the external documents are
/// not at hand.
pub fn flatten_comp(
    sbml: &str,
    sources: &dyn Fn(&str) -> Result<String, String>,
) -> Result<String, ReadError> {
    if deeper_than(sbml, MAX_XML_DEPTH).is_some() {
        return Err(ReadError::Xml(format!(
            "the document is nested deeper than {MAX_XML_DEPTH} elements"
        )));
    }
    let doc = roxmltree::Document::parse(sbml)
        .map_err(|e| ReadError::Xml(format!("invalid XML: {e}")))?;
    if doc.root_element().tag_name().name() == "sbml" && comp::uses_comp(&doc) {
        comp::flatten(&doc, Some(sources))
    } else {
        Ok(sbml.to_string())
    }
}

/// Flatten a parsed composition with a work budget in estimated bytes of instantiated
/// model trees. Each copy is counted, including elements removed by deletions. This
/// bounds repeated expansion independently of the nesting and source size limits.
pub fn flatten_comp_bounded(
    doc: &roxmltree::Document,
    sources: &dyn Fn(&str) -> Result<String, String>,
    budget: usize,
) -> Result<String, ReadError> {
    if deeper_than(doc.input_text(), MAX_XML_DEPTH).is_some() {
        return Err(ReadError::Xml(
            "document exceeds the XML depth limit".into(),
        ));
    }
    comp::flatten_bounded(doc, Some(sources), Some(budget))
}

/// The deepest nesting of elements a document may have: the structure of SBML around a math
/// (`sbml`, `model`, a list, an element, a part of it such as `trigger`, `math`), annotations
/// and notes, and [`math::MAX_MATH_DEPTH`] below the math. The XML parser recurses once per
/// element, so a deeper document is refused before it is parsed.
pub const MAX_XML_DEPTH: usize = math::MAX_MATH_DEPTH + 64;

/// The depth of the first element of `xml` deeper than `limit`, scanning its tags without
/// recursion; `None` when there is none (or when the text is no XML the scan understands, which
/// the parser then refuses).
fn deeper_than(xml: &str, limit: usize) -> Option<usize> {
    let bytes = xml.as_bytes();
    // the position after the first occurrence of `end` at or after `from`
    let after = |from: usize, end: &[u8]| {
        bytes[from..]
            .windows(end.len())
            .position(|w| w == end)
            .map(|i| from + i + end.len())
    };
    let mut depth = 0usize;
    let mut i = 0;
    while let Some(lt) = bytes[i..].iter().position(|&b| b == b'<') {
        let at = i + lt;
        let rest = &bytes[at..];
        i = if rest.starts_with(b"<!--") {
            after(at, b"-->")?
        } else if rest.starts_with(b"<![CDATA[") {
            after(at, b"]]>")?
        } else if rest.starts_with(b"<?") {
            after(at, b"?>")?
        } else if rest.starts_with(b"<!") {
            // a document type declaration, with an internal subset in brackets
            let mut brackets = 0usize;
            let mut j = at + 2;
            loop {
                match bytes.get(j)? {
                    b'[' => brackets += 1,
                    b']' => brackets = brackets.saturating_sub(1),
                    b'>' if brackets == 0 => break j + 1,
                    _ => {}
                }
                j += 1;
            }
        } else if rest.starts_with(b"</") {
            depth = depth.saturating_sub(1);
            after(at, b">")?
        } else {
            // a start tag: up to its `>` outside of the quotes of its attributes
            let mut quote = None;
            let mut j = at + 1;
            let end = loop {
                let b = *bytes.get(j)?;
                match quote {
                    Some(q) if b == q => quote = None,
                    Some(_) => {}
                    None if b == b'"' || b == b'\'' => quote = Some(b),
                    None if b == b'>' => break j,
                    None => {}
                }
                j += 1;
            };
            if bytes[end - 1] != b'/' {
                depth += 1;
                if depth > limit {
                    return Some(depth);
                }
            }
            end + 1
        };
    }
    None
}
