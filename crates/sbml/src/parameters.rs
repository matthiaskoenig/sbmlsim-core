//! The constant parameters a caller adds to the text of a model, e.g. sbmlsim's parameters of a
//! noise model (`AbstractModel(parameters=...)`), written into the text as it is.

use crate::ReadError;

/// The lists of the model the list of parameters follows, in the order of SBML: a new list of
/// parameters is written after the last of them the model has, as Level 1 and 2 require.
const BEFORE_PARAMETERS: [&str; 6] = [
    "listOfSpecies",
    "listOfCompartments",
    "listOfSpeciesTypes",
    "listOfCompartmentTypes",
    "listOfUnitDefinitions",
    "listOfFunctionDefinitions",
];

/// The qualified name of an element as the text writes it, e.g. `sbml:listOfParameters`.
fn qualified_name<'a>(text: &'a str, node: roxmltree::Node) -> &'a str {
    let start = node.range().start + 1;
    let rest = &text[start..];
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(rest.len());
    &rest[..end]
}

/// The text of a model with constant parameters added to its list of parameters, which is
/// created after the lists which precede it where the model has none.
///
/// Every other byte of the text stays as it is. A value is written with the shortest digits
/// which read back as the same double.
///
/// # Errors
///
/// A [`ReadError`] for a text which is no XML of an SBML model, and for a parameter of the id
/// of an element of the model (but a local parameter or a unit definition, which are no SIds of
/// the model).
pub fn with_parameters(sbml: &str, parameters: &[(String, f64)]) -> Result<String, ReadError> {
    if parameters.is_empty() {
        return Ok(sbml.to_string());
    }
    let doc = roxmltree::Document::parse(sbml)
        .map_err(|e| ReadError::Xml(format!("invalid XML: {e}")))?;
    let root = doc.root_element();
    let level1 = root.attribute("level") == Some("1");
    let model = root
        .children()
        .find(|c| c.is_element() && c.tag_name().name() == "model")
        .ok_or_else(|| ReadError::Xml("<sbml> without a <model>".into()))?;
    let id_attribute = if level1 { "name" } else { "id" };
    for (pid, _) in parameters {
        let taken = model.descendants().any(|e| {
            e.is_element()
                && e.attribute(id_attribute) == Some(pid.as_str())
                && !matches!(
                    e.tag_name().name(),
                    "localParameter" | "unitDefinition" | "unit"
                )
                && !e
                    .ancestors()
                    .any(|a| a.is_element() && a.tag_name().name() == "kineticLaw")
        });
        if taken {
            return Err(ReadError::Xml(format!(
                "The parameter '{pid}' which is added to the model is an entity of the model \
                 already."
            )));
        }
    }
    let element = |name: &str| {
        model
            .children()
            .find(|c| c.is_element() && c.tag_name().name() == name)
    };
    let prefix = qualified_name(sbml, model)
        .rsplit_once(':')
        .map_or(String::new(), |(p, _)| format!("{p}:"));
    let entries: String = parameters
        .iter()
        .map(|(pid, value)| {
            if level1 {
                format!("<{prefix}parameter name=\"{pid}\" value=\"{value:?}\"/>")
            } else {
                format!("<{prefix}parameter id=\"{pid}\" value=\"{value:?}\" constant=\"true\"/>")
            }
        })
        .collect();
    let mut out = String::with_capacity(sbml.len() + entries.len() + 64);
    if let Some(list) = element("listOfParameters") {
        let range = list.range();
        let source = &sbml[range.clone()];
        if source.trim_end().ends_with("/>") {
            // `<listOfParameters/>`, written again with the parameters in it
            let name = qualified_name(sbml, list);
            let open = source.trim_end().trim_end_matches("/>");
            out.push_str(&sbml[..range.start]);
            out.push_str(open);
            out.push('>');
            out.push_str(&entries);
            out.push_str(&format!("</{name}>"));
            out.push_str(&sbml[range.end..]);
        } else {
            let close = range.start + source.rfind("</").unwrap_or(source.len());
            out.push_str(&sbml[..close]);
            out.push_str(&entries);
            out.push_str(&sbml[close..]);
        }
        return Ok(out);
    }
    let list = format!("<{prefix}listOfParameters>{entries}</{prefix}listOfParameters>");
    let at = BEFORE_PARAMETERS
        .iter()
        .find_map(|name| element(name))
        .map(|before| before.range().end)
        .or_else(|| {
            // the start of the first child of the model, else of its end tag
            model.first_child().map(|c| c.range().start)
        });
    let at = match at {
        Some(at) => at,
        None => {
            // `<model .../>`: written again with the list in it
            let range = model.range();
            let source = &sbml[range.clone()];
            let open = source.trim_end().trim_end_matches("/>");
            let name = qualified_name(sbml, model);
            out.push_str(&sbml[..range.start]);
            out.push_str(open);
            out.push('>');
            out.push_str(&list);
            out.push_str(&format!("</{name}>"));
            out.push_str(&sbml[range.end..]);
            return Ok(out);
        }
    };
    out.push_str(&sbml[..at]);
    out.push_str(&list);
    out.push_str(&sbml[at..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="m">
    <listOfCompartments><compartment id="c" size="1" constant="true"/></listOfCompartments>
  </model>
</sbml>"#;

    #[test]
    fn a_list_is_created_after_the_compartments() {
        let text = with_parameters(MODEL, &[("p".into(), 0.1)]).unwrap();
        let doc = crate::read(&text).unwrap();
        assert_eq!(doc.model.parameters.len(), 1);
        assert_eq!(doc.model.parameters[0].value, Some(0.1));
        assert!(doc.model.parameters[0].constant);
        let again = with_parameters(&text, &[("q".into(), 1e-300)]).unwrap();
        let doc = crate::read(&again).unwrap();
        assert_eq!(doc.model.parameters[1].value, Some(1e-300));
        assert!(with_parameters(MODEL, &[("c".into(), 1.0)]).is_err());
    }
}
