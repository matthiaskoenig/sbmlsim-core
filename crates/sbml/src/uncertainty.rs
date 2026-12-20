//! The uncertainties of the package `distrib` on the elements of a model, read without the rest
//! of the model.
//!
//! An uncertainty annotates a parameter, a compartment or a species and computes nothing: the
//! confidence interval of a value, the distribution of the draws of a fitted parameter, or the
//! domain of a quantity, the values the model accepts for it (an uncertainty named `domain` with
//! a span of the type `range`, which `sbmlsim-sampling` reads). [`read_uncertainties`] gives the
//! uncertainties as libsbml reads them, element by element in the order of the document: the
//! top-level model only (the elements of a submodel of the package `comp` are not flattened in),
//! every attribute as text or as the double of its text, and nothing of the mathematics of the
//! model is read or checked, so a document which [`read`](crate::read) refuses for its
//! mathematics still has its uncertainties.

use roxmltree::Node as X;

use crate::{MAX_XML_DEPTH, ReadError, deeper_than};

/// The namespace of the package `distrib`, without its version, which a document names it by.
pub(crate) const DISTRIB_NS: &str = "http://www.sbml.org/sbml/level3/version1/distrib/";

/// The kind of an element of a model which carries uncertainties.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UncertainElement {
    /// A `<parameter>`.
    Parameter,
    /// A `<compartment>`.
    Compartment,
    /// A `<species>`.
    Species,
}

/// The uncertainties of one element of a model.
#[derive(Debug, Clone, PartialEq)]
pub struct ElementUncertainties {
    /// The kind of the element.
    pub element: UncertainElement,
    /// Its id, empty for an element without one.
    pub id: String,
    /// Its uncertainties (`<distrib:uncertainty>` of its `<distrib:listOfUncertainties>`), in
    /// the order of the document.
    pub uncertainties: Vec<Uncertainty>,
}

/// An uncertainty of an element, `<distrib:uncertainty>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Uncertainty {
    /// Its name (`distrib:name`, or `name`), `None` without one.
    pub name: Option<String>,
    /// Its children `<distrib:uncertParameter>` and `<distrib:uncertSpan>`, in the order of the
    /// document.
    pub parameters: Vec<UncertParameter>,
}

/// An `<distrib:uncertParameter>` or an `<distrib:uncertSpan>` of an uncertainty.
///
/// An attribute is read in the namespace of the package (`distrib:type`) or without one
/// (`type`); a number is the double of its text (`INF` and `-INF` the infinities), and a text
/// which is no number is not set, as libsbml leaves it.
#[derive(Debug, Clone, PartialEq)]
pub struct UncertParameter {
    /// Whether it is a span, `<distrib:uncertSpan>`.
    pub span: bool,
    /// Its type, e.g. `range`, `standardDeviation` or `externalParameter`.
    pub kind: Option<String>,
    /// Its value.
    pub value: Option<f64>,
    /// The lower value of a span.
    pub value_lower: Option<f64>,
    /// The upper value of a span.
    pub value_upper: Option<f64>,
    /// Its `definitionURL`, which names what an external parameter is.
    pub definition_url: Option<String>,
}

/// Reads the uncertainties of the parameters, compartments and species of the model of a
/// document, in that order and each list in the order of the document; an element without an
/// uncertainty is left out.
///
/// # Errors
///
/// A text which is no XML, or one nested deeper than [`MAX_XML_DEPTH`] elements.
///
/// # Returns
///
/// `None` for a document which is no SBML document with a model: a root element which is no
/// `<sbml>`, or one without a `<model>`.
///
/// ```
/// let sbml = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
///     xmlns:distrib="http://www.sbml.org/sbml/level3/version1/distrib/version1"
///     level="3" version="2" distrib:required="true">
///   <model><listOfParameters><parameter id="f" value="0.5" constant="true">
///     <distrib:listOfUncertainties><distrib:uncertainty distrib:name="domain">
///       <distrib:uncertSpan distrib:type="range" distrib:valueLower="0" distrib:valueUpper="1"/>
///     </distrib:uncertainty></distrib:listOfUncertainties>
///   </parameter></listOfParameters></model>
/// </sbml>"#;
/// let elements = sbmlsim_sbml::read_uncertainties(sbml)?.expect("a model");
/// assert_eq!(elements[0].id, "f");
/// let span = &elements[0].uncertainties[0].parameters[0];
/// assert_eq!((span.value_lower, span.value_upper), (Some(0.0), Some(1.0)));
/// # Ok::<(), sbmlsim_sbml::ReadError>(())
/// ```
pub fn read_uncertainties(sbml: &str) -> Result<Option<Vec<ElementUncertainties>>, ReadError> {
    if deeper_than(sbml, MAX_XML_DEPTH).is_some() {
        return Err(ReadError::Xml(format!(
            "the document is nested deeper than {MAX_XML_DEPTH} elements"
        )));
    }
    let doc = roxmltree::Document::parse(sbml)
        .map_err(|e| ReadError::Xml(format!("invalid XML: {e}")))?;
    let root = doc.root_element();
    if root.tag_name().name() != "sbml" {
        return Ok(None);
    }
    let core = root.tag_name().namespace();
    let Some(model) = root.children().find(|c| {
        c.is_element() && c.tag_name().name() == "model" && c.tag_name().namespace() == core
    }) else {
        return Ok(None);
    };
    let mut elements = Vec::new();
    for (list, tag, element) in [
        ("listOfParameters", "parameter", UncertainElement::Parameter),
        (
            "listOfCompartments",
            "compartment",
            UncertainElement::Compartment,
        ),
        ("listOfSpecies", "species", UncertainElement::Species),
    ] {
        for list in in_core(model, list, core) {
            for node in in_core(list, tag, core) {
                let uncertainties = uncertainties_of(node);
                if !uncertainties.is_empty() {
                    elements.push(ElementUncertainties {
                        element,
                        id: node.attribute("id").unwrap_or_default().to_owned(),
                        uncertainties,
                    });
                }
            }
        }
    }
    Ok(Some(elements))
}

/// The children of an element of a name in the namespace of SBML core.
fn in_core<'a, 'i>(
    node: X<'a, 'i>,
    name: &'static str,
    core: Option<&'a str>,
) -> impl Iterator<Item = X<'a, 'i>> {
    node.children().filter(move |c| {
        c.is_element() && c.tag_name().name() == name && c.tag_name().namespace() == core
    })
}

/// The children of an element of a name in the namespace of the package `distrib`.
fn in_distrib<'a, 'i>(node: X<'a, 'i>, name: &'static str) -> impl Iterator<Item = X<'a, 'i>> {
    node.children().filter(move |c| {
        c.is_element()
            && c.tag_name().name() == name
            && c.tag_name()
                .namespace()
                .is_some_and(|ns| ns.starts_with(DISTRIB_NS))
    })
}

/// An attribute of an element of the package, in its namespace or without one.
fn attribute<'a>(node: X<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name && a.namespace().is_some_and(|ns| ns.starts_with(DISTRIB_NS)))
        .or_else(|| {
            node.attributes()
                .find(|a| a.name() == name && a.namespace().is_none())
        })
        .map(|a| a.value())
}

/// A number of an attribute, `None` where it is not set or no number.
fn number(node: X, name: &str) -> Option<f64> {
    attribute(node, name).and_then(|text| text.trim().parse().ok())
}

/// The uncertainties of an element.
fn uncertainties_of(node: X) -> Vec<Uncertainty> {
    in_distrib(node, "listOfUncertainties")
        .flat_map(|list| in_distrib(list, "uncertainty"))
        .map(|uncertainty| Uncertainty {
            name: attribute(uncertainty, "name").map(str::to_owned),
            parameters: uncertainty
                .children()
                .filter(|c| {
                    c.is_element()
                        && matches!(c.tag_name().name(), "uncertParameter" | "uncertSpan")
                        && c.tag_name()
                            .namespace()
                            .is_some_and(|ns| ns.starts_with(DISTRIB_NS))
                })
                .map(|p| UncertParameter {
                    span: p.tag_name().name() == "uncertSpan",
                    kind: attribute(p, "type").map(str::to_owned),
                    value: number(p, "value"),
                    value_lower: number(p, "valueLower"),
                    value_upper: number(p, "valueUpper"),
                    definition_url: attribute(p, "definitionURL").map(str::to_owned),
                })
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
        xmlns:distrib="http://www.sbml.org/sbml/level3/version1/distrib/version1" level="3" version="2">"#;

    #[test]
    fn the_elements_are_read_parameters_first_in_the_order_of_the_document() {
        let sbml = format!(
            r#"{HEAD}<model>
            <listOfCompartments><compartment id="V" constant="true">
              <distrib:listOfUncertainties><distrib:uncertainty distrib:name="domain">
                <distrib:uncertSpan distrib:type="range" distrib:valueLower="0.5"/>
              </distrib:uncertainty></distrib:listOfUncertainties></compartment></listOfCompartments>
            <listOfParameters>
              <parameter id="b" constant="true"/>
              <parameter id="a" constant="true">
              <distrib:listOfUncertainties><distrib:uncertainty name="other">
                <distrib:uncertParameter distrib:type="externalParameter" distrib:value="x"
                  distrib:definitionURL="http://www.w3.org/2001/XMLSchema#integer"/>
                <distrib:uncertSpan distrib:type="range" distrib:valueLower="-INF" distrib:valueUpper="INF"/>
              </distrib:uncertainty></distrib:listOfUncertainties></parameter>
            </listOfParameters></model></sbml>"#
        );
        let elements = read_uncertainties(&sbml).unwrap().unwrap();
        let ids: Vec<&str> = elements.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["a", "V"]);
        assert_eq!(elements[0].element, UncertainElement::Parameter);
        let uncertainty = &elements[0].uncertainties[0];
        assert_eq!(uncertainty.name.as_deref(), Some("other"));
        let [external, span] = &uncertainty.parameters[..] else {
            panic!("two parameters")
        };
        assert!(!external.span && span.span);
        assert_eq!(external.value, None, "a text which is no number is not set");
        assert_eq!(
            external.definition_url.as_deref(),
            Some("http://www.w3.org/2001/XMLSchema#integer")
        );
        assert_eq!(
            (span.value_lower, span.value_upper),
            (Some(f64::NEG_INFINITY), Some(f64::INFINITY))
        );
        assert_eq!(elements[1].uncertainties[0].parameters[0].value_upper, None);
    }

    #[test]
    fn a_document_without_a_model_has_none() {
        assert_eq!(read_uncertainties(&format!("{HEAD}</sbml>")).unwrap(), None);
        assert_eq!(read_uncertainties("<model/>").unwrap(), None);
        assert!(read_uncertainties("<sbml").is_err());
    }
}
