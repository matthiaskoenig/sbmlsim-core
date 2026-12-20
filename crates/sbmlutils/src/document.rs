//! An immutable SBML snapshot shared by decoding, validation, editing and flattening.
use crate::{Result, build, edit, parse_xml, validate};
use std::collections::HashMap;

type Tree<'a> = roxmltree::Document<'a>;

self_cell::self_cell! {
    struct Parsed {
        owner: String,
        #[covariant]
        dependent: Tree,
    }
}

/// A Level 3 document that owns its UTF-8 input and parses it once.
/// The tree borrows the same bytes used for source positions and lossless edits.
/// No files are opened and no Python objects are needed.
pub struct Document(Parsed);

impl Document {
    /// Check XML well-formedness and the Level 3 root. Call validate for consistency checks.
    pub fn parse(xml: String) -> Result<Self> {
        let parsed = Parsed::try_new(xml, |text| parse_xml(text))?;
        validate::core_namespace(parsed.borrow_dependent().root_element())?;
        Ok(Self(parsed))
    }

    /// Serialize a typed definition and retain its checked XML tree.
    pub fn from_model(model: &build::Model) -> Result<Self> {
        build::prepare(model)
    }

    /// Original text, including whitespace, namespace prefixes and annotations.
    pub fn xml(&self) -> &str {
        self.0.borrow_owner()
    }

    pub(crate) fn root(&self) -> roxmltree::Node<'_, '_> {
        self.0.borrow_dependent().root_element()
    }

    /// Produce an independent, editable portable definition on demand.
    pub fn decode(&self) -> Result<serde_json::Value> {
        crate::decode::project_root(self.root(), true, false)
    }

    /// Decode editable formula text and the source MathML in a single traversal.
    pub fn decode_factory(&self) -> Result<serde_json::Value> {
        crate::decode::project_root(self.root(), true, true)
    }

    /// Consume the snapshot and release its tree without copying the XML.
    pub fn into_xml(self) -> String {
        self.0.into_owner()
    }

    /// Validate the same tree with the requested options and explicitly supplied dependencies.
    pub fn validate(
        &self,
        sources: &HashMap<String, String>,
        options: validate::ValidationOptions,
    ) -> Result<validate::Report> {
        validate::check_sources(self.xml(), sources)?;
        validate::document_root(self.root(), self.xml(), Some(sources), options)
    }

    /// Apply a batch to this snapshot. Failure leaves the original intact.
    pub fn edit(&self, changes: &[edit::Edit]) -> Result<Self> {
        Self::parse(edit::apply_root(self.root(), changes)?)
    }

    /// Instantiate the main model using only the supplied dependency map.
    pub fn flatten(&self, sources: &HashMap<String, String>) -> Result<String> {
        validate::check_sources(self.xml(), sources)?;
        validate::flatten_root(self.root(), sources)
    }
}
