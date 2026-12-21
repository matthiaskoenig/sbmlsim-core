//! The parts of an element which are XML of their own: its notes, its annotation with the
//! model history, and its math.

use super::tree::{self, Element, Node};
use super::{CompDocument, MATHML_NS, ModelId, Target, request, walk, walk_mut};
use crate::annotation::{self, Annotation, History};
use crate::{Error, Result};

const XHTML_NS: &str = "http://www.w3.org/1999/xhtml";

/// The elements which hold a math of their own.
const WITH_MATH: [&str; 10] = [
    "functionDefinition",
    "initialAssignment",
    "assignmentRule",
    "rateRule",
    "algebraicRule",
    "constraint",
    "kineticLaw",
    "trigger",
    "delay",
    "priority",
];

/// A part of an element.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Notes,
    Annotation,
    Math,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Part::Notes => "notes",
            Part::Annotation => "annotation",
            Part::Math => "math",
        }
    }

    /// The parts which precede this one in an element.
    fn after(self) -> &'static [&'static str] {
        match self {
            Part::Notes => &[],
            Part::Annotation => &["notes"],
            Part::Math => &["notes", "annotation"],
        }
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn is_core(uri: &str) -> bool {
    uri.starts_with("http://www.sbml.org/sbml/level3/version") && uri.ends_with("/core")
}

impl CompDocument {
    /// The path from a model to the element which holds a part: the model itself without a
    /// target, and for the math of a reaction its kinetic law.
    fn part_holder(
        &self,
        model: ModelId,
        target: Option<Target>,
        part: Part,
    ) -> Result<Vec<usize>> {
        let model_element = self.model(model)?;
        let Some(target) = target else {
            return Ok(Vec::new());
        };
        let mut path = self.path(model, target)?;
        if part != Part::Math {
            return Ok(path);
        }
        let element = walk(model_element, &path);
        match element.name.as_str() {
            "reaction" => {
                let law = element
                    .position(|child| child.name == "kineticLaw")
                    .ok_or_else(|| request(format!("{model}: {target} has no kinetic law")))?;
                path.push(law);
                Ok(path)
            }
            name if WITH_MATH.contains(&name) || name == "eventAssignment" => Ok(path),
            name => Err(request(format!(
                "{model}: {target} is a {name}, which has no math of its own"
            ))),
        }
    }

    fn part_position(&self, element: &Element, part: Part) -> Option<usize> {
        let ns = match part {
            Part::Math => MATHML_NS,
            Part::Notes | Part::Annotation => self.core.as_str(),
        };
        element.position(|child| child.is(ns, part.name()))
    }

    fn part(&self, model: ModelId, target: Option<Target>, part: Part) -> Result<Option<String>> {
        let path = match self.part_holder(model, target, part) {
            // a reaction without a kinetic law has no math
            Err(_)
                if part == Part::Math
                    && target.is_some_and(|target| {
                        self.element(model, target)
                            .is_ok_and(|e| e.is_some_and(|e| e.kind == "reaction"))
                    }) =>
            {
                return Ok(None);
            }
            other => other?,
        };
        let element = walk(self.model(model)?, &path);
        Ok(self
            .part_position(element, part)
            .map(|position| element.at(position).to_fragment()))
    }

    fn set_part(
        &mut self,
        model: ModelId,
        target: Option<Target>,
        part: Part,
        content: Option<Element>,
    ) -> Result<()> {
        if part == Part::Math
            && content.is_some()
            && let Some(target) = target
        {
            // the math of a reaction is the one of its kinetic law, which is created for it
            let path = self.path(model, target)?;
            let reaction = walk(self.model(model)?, &path);
            if reaction.name == "reaction"
                && reaction
                    .position(|child| child.name == "kineticLaw")
                    .is_none()
            {
                let law = self.core_element("kineticLaw");
                let before = reaction
                    .children
                    .iter()
                    .position(|node| matches!(node, Node::Element(e) if e.ns.as_deref() != Some(self.core.as_str())));
                let (depth, indent) = (model.depth() + path.len(), self.indent);
                walk_mut(self.model_mut(model)?, &path).insert(before, law, depth, indent);
            }
        }
        let path = self.part_holder(model, target, part)?;
        let existing = self.part_position(walk(self.model(model)?, &path), part);
        let (depth, indent) = (model.depth() + path.len(), self.indent);
        let element = walk_mut(self.model_mut(model)?, &path);
        match (content, existing) {
            (Some(mut content), existing) => {
                if indent && part == Part::Math {
                    content.layout(depth + 1);
                }
                match existing {
                    Some(position) => element.children[position] = Node::Element(content),
                    None => {
                        let before = element.children.iter().position(|node| {
                            matches!(node, Node::Element(e) if !part.after().contains(&e.name.as_str()))
                        });
                        element.insert(before, content, depth, indent);
                    }
                }
            }
            (None, Some(position)) => {
                element.remove(position);
            }
            (None, None) => {}
        }
        Ok(())
    }

    /// Read a part which the caller wrote: the element `<name>`, or the content of it.
    fn read_part(&self, part: Part, text: &str) -> Result<Element> {
        let name = part.name();
        let text = text.trim();
        let whole = text
            .strip_prefix('<')
            .and_then(|rest| rest.strip_prefix(name))
            .is_some_and(|rest| {
                rest.starts_with(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
            });
        let parsed = if whole {
            tree::parse(text)
        } else if part == Part::Notes && !text.starts_with('<') {
            tree::parse(&format!(
                "<notes><p xmlns=\"{XHTML_NS}\">{}</p></notes>",
                escape(text)
            ))
        } else {
            tree::parse(&format!("<{name}>{text}</{name}>"))
        };
        let mut root = parsed
            .map_err(|error| request(format!("the {name} is no XML: {error}")))?
            .root;
        match part {
            Part::Math => {
                if !root.is(MATHML_NS, "math") {
                    return Err(request(format!(
                        "a math is a <math> element of the namespace {MATHML_NS}"
                    )));
                }
            }
            Part::Notes | Part::Annotation => {
                if root.ns.as_deref().is_some_and(|ns| !is_core(ns)) {
                    return Err(request(format!(
                        "the {name} are an element of SBML, not of another namespace"
                    )));
                }
                root.ns = Some(self.core.clone());
                root.prefix.clone_from(&self.root.prefix);
                root.decls.retain(|(_, uri)| !is_core(uri));
                if part == Part::Notes
                    && let Some(other) = root
                        .elements()
                        .find(|child| child.ns.as_deref() != Some(XHTML_NS))
                {
                    return Err(request(format!(
                        "notes are XHTML: <{}> is no element of the namespace {XHTML_NS}",
                        other.name
                    )));
                }
            }
        }
        Ok(root)
    }

    fn write_part(
        &mut self,
        model: ModelId,
        target: Option<Target>,
        part: Part,
        text: Option<&str>,
    ) -> Result<()> {
        let content = text.map(|text| self.read_part(part, text)).transpose()?;
        self.set_part(model, target, part, content)
    }

    /// The notes of an element, or of the model without a target, as the text of the
    /// `<notes>` element; `None` when it has none.
    pub fn notes(&self, model: ModelId, target: Option<Target>) -> Result<Option<String>> {
        self.part(model, target, Part::Notes)
    }

    /// Set the notes of an element, or of the model without a target, and remove them with
    /// `None`. The notes are the `<notes>` element, its XHTML content
    /// (`<p xmlns="http://www.w3.org/1999/xhtml">...</p>`) or plain text, which becomes one
    /// paragraph.
    pub fn set_notes(
        &mut self,
        model: ModelId,
        target: Option<Target>,
        notes: Option<&str>,
    ) -> Result<()> {
        self.write_part(model, target, Part::Notes, notes)
    }

    /// The annotation of an element, or of the model without a target, as the text of the
    /// `<annotation>` element; `None` when it has none.
    pub fn annotation(&self, model: ModelId, target: Option<Target>) -> Result<Option<String>> {
        self.part(model, target, Part::Annotation)
    }

    /// Set the annotation of an element, or of the model without a target, and remove it
    /// with `None`. The annotation is the `<annotation>` element or its content, as it is
    /// written: an RDF description names its element by `rdf:about="#<metaid>"`.
    pub fn set_annotation(
        &mut self,
        model: ModelId,
        target: Option<Target>,
        annotation: Option<&str>,
    ) -> Result<()> {
        self.write_part(model, target, Part::Annotation, annotation)
    }

    fn part_meta_id(&self, model: ModelId, target: Option<Target>) -> Result<Option<String>> {
        let path = self.part_holder(model, target, Part::Annotation)?;
        Ok(walk(self.model(model)?, &path)
            .attr("metaid")
            .map(str::to_owned))
    }

    /// The annotation of an element, or of the model without a target, as its terms, its key
    /// value pairs and its history, see [`crate::annotation::decode`]; `None` when it has
    /// none.
    pub fn annotation_data(
        &self,
        model: ModelId,
        target: Option<Target>,
    ) -> Result<Option<Annotation>> {
        let meta_id = self.part_meta_id(model, target)?.unwrap_or_default();
        self.annotation(model, target)?
            .map(|xml| annotation::decode(&xml, &meta_id))
            .transpose()
    }

    /// Set the annotation of an element, or of the model without a target, from its terms,
    /// its key value pairs and its history, see [`crate::annotation::build`]. Terms and a
    /// history describe the element by its meta id, which it must have.
    pub fn set_annotation_data(
        &mut self,
        model: ModelId,
        target: Option<Target>,
        annotation: &Annotation,
    ) -> Result<()> {
        let meta_id = self.part_meta_id(model, target)?;
        let described = !annotation.cv_terms.is_empty() || annotation.history.is_some();
        if described && meta_id.is_none() {
            return Err(request(
                "an element needs a metaid for the terms and the history of its annotation",
            ));
        }
        let version = u8::try_from(self.version()).map_err(|e| Error::Request(e.to_string()))?;
        let xml = annotation::build(annotation, meta_id.as_deref().unwrap_or_default(), version)?;
        self.set_annotation(model, target, Some(&xml))
    }

    /// The history of an element, or of the model without a target: its creators and the
    /// dates it was created and modified; `None` when its annotation has none.
    pub fn history(&self, model: ModelId, target: Option<Target>) -> Result<Option<History>> {
        Ok(self
            .annotation_data(model, target)?
            .and_then(|annotation| annotation.history))
    }

    /// Set the history of an element, or of the model without a target, and remove it with
    /// `None`. The rest of its annotation is kept. The element must have a meta id.
    pub fn set_history(
        &mut self,
        model: ModelId,
        target: Option<Target>,
        history: Option<History>,
    ) -> Result<()> {
        let mut annotation = self.annotation_data(model, target)?.unwrap_or_default();
        annotation.history = history;
        let empty = annotation.cv_terms.is_empty()
            && annotation.key_value_pairs.is_empty()
            && annotation.history.is_none()
            && annotation.extra.is_none();
        if empty {
            self.set_annotation(model, target, None)
        } else {
            self.set_annotation_data(model, target, &annotation)
        }
    }

    /// The math of an element as the text of its `<math>` element, or `None` when it has
    /// none: the math of a rule, an initial assignment, a function definition or a
    /// constraint, and the math of the kinetic law of a reaction.
    pub fn math(&self, model: ModelId, target: Target) -> Result<Option<String>> {
        self.part(model, Some(target), Part::Math)
    }

    /// Set the math of an element from the text of a `<math>` element of MathML, which
    /// [`crate::formula::mathml`] writes from a formula, and remove it with `None`. A reaction
    /// without a kinetic law gets one. The names of the math are not checked against the
    /// model.
    pub fn set_math(&mut self, model: ModelId, target: Target, math: Option<&str>) -> Result<()> {
        self.write_part(model, Some(target), Part::Math, math)
    }
}
