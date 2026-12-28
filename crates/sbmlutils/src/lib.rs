//! Portable SBML authoring and editing. Full validation belongs to the host.
pub mod annotation;
pub mod augment;
pub mod build;
pub mod clamp;
pub mod comp;
pub use comp::pretty_xml;
pub mod decode;
mod document;
pub use document::Document;
pub mod driving;
pub mod edit;
pub mod equation;
pub mod extensions;
pub mod formula;
pub mod inspect;
pub mod merge;
pub mod promote;
pub mod symbols;
pub mod unit_expression;
pub mod validate;
pub use validate::flatten;

/// Failures at the document boundary.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid SBML: {0}")]
    Invalid(String),
    #[error("unsupported SBML: {0}")]
    Unsupported(String),
    #[error("invalid request: {0}")]
    Request(String),
    #[error("input limit exceeded: {0}")]
    Limit(String),
}
pub type Result<T> = std::result::Result<T, Error>;

/// Maximum source bytes accepted by the portable entry points.
pub const MAX_INPUT: usize = 64 * 1024 * 1024;

pub(crate) fn valid_sid(id: &str) -> bool {
    let mut bytes = id.bytes();
    matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn xml_options(xml: &str) -> Result<roxmltree::ParsingOptions<'_>> {
    if xml.len() > MAX_INPUT {
        return Err(Error::Limit("XML exceeds 64 MiB".into()));
    }
    Ok(roxmltree::ParsingOptions {
        nodes_limit: 2_000_000,
        ..Default::default()
    })
}

pub(crate) fn parse_xml(xml: &str) -> Result<roxmltree::Document<'_>> {
    roxmltree::Document::parse_with_options(xml, xml_options(xml)?)
        .map_err(|error| Error::Invalid(error.to_string()))
}
