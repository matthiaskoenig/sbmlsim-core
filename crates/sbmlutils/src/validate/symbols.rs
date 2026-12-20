//! Index the Core tree once. Skip notes, annotations and opaque package trees.
use super::{Report, dependencies::Dependencies};
use crate::valid_sid;
use roxmltree::{Node, NodeId};
use sbmlsim_sbml::math::MATHML_NS;
use std::collections::{HashMap, HashSet};

type Element<'a> = Node<'a, 'a>;

pub(super) fn attr<'a>(node: Element<'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.namespace().is_none() && a.name() == name)
        .map(|a| a.value())
}

fn nonempty<'a>(node: Element<'a>, name: &str) -> Option<&'a str> {
    attr(node, name).filter(|value| !value.trim_ascii().is_empty())
}

fn enabled(node: Node, name: &str) -> bool {
    matches!(attr(node, name), Some("true" | "1"))
}

fn scope(node: Node, kind: &str) -> Option<NodeId> {
    node.ancestors()
        .find(|n| super::packages::core_kind(*n) == kind)
        .map(|n| n.id())
}

// Resolve a MathML identifier to its declaration and its instantaneous
// dependency in one lookup. A rate rule has a separate derivative vertex.
struct Global<'a> {
    declaration: Element<'a>,
    value: Option<std::num::NonZeroUsize>,
}

impl Global<'_> {
    fn position(&self) -> Option<usize> {
        self.value.map(|position| position.get() - 1)
    }
}

#[derive(Default)]
pub(super) struct Index<'a> {
    global: HashMap<&'a str, Global<'a>>,
    empty_id: bool,
    locals: HashSet<(NodeId, &'a str)>,
    participants: HashSet<(NodeId, &'a str)>,
    local_names: HashSet<&'a str>,
    meta: HashSet<&'a str>,
    rules: HashMap<&'a str, Element<'a>>,
    initial: HashMap<&'a str, Element<'a>>,
    actions: HashSet<(NodeId, &'a str)>,
}

fn required(node: Node, v1: bool, report: &mut Report) {
    let (code, fields): (u32, &[&str]) = match super::packages::core_kind(node) {
        "compartment" => (20517, &["id", "constant"]),
        "parameter" => (20706, &["id", "constant"]),
        "species" => {
            match attr(node, "compartment") {
                None => report.unset(node, "compartment", 20614, true),
                Some("") => report.unset(node, "compartment", 20614, false),
                _ => {}
            }
            (
                20623,
                &[
                    "id",
                    "constant",
                    "hasOnlySubstanceUnits",
                    "boundaryCondition",
                ],
            )
        }
        "reaction" if v1 => (21110, &["id", "reversible", "fast"]),
        "reaction" => (21110, &["id", "reversible"]),
        "speciesReference" => (21116, &["species", "constant"]),
        "modifierSpeciesReference" => (21117, &["species"]),
        "localParameter" => (21172, &["id"]),
        "event" => (21225, &["useValuesFromTriggerTime"]),
        "trigger" => (21226, &["persistent", "initialValue"]),
        "assignmentRule" => (20908, &["variable"]),
        "rateRule" => (20909, &["variable"]),
        "initialAssignment" => (20805, &["symbol"]),
        "eventAssignment" => (21214, &["variable"]),
        _ => return,
    };
    for &field in fields {
        match attr(node, field) {
            None => report.unset(node, field, code, true),
            Some("") if matches!(field, "id" | "species" | "symbol" | "variable") => {
                if matches!(field, "symbol" | "variable") {
                    report.error(node, 10103, format!("Empty identifier '{field}'."));
                }
                report.unset(node, field, code, false);
            }
            Some(value)
                if !matches!(field, "id" | "species" | "symbol" | "variable")
                    && !matches!(value.trim(), "true" | "false" | "0" | "1") =>
            {
                report.error(node, 1016, format!("Expected a Boolean for '{field}'."));
                report.unset(node, field, code, true);
            }
            _ => {}
        }
    }
}

impl<'a> Index<'a> {
    pub(super) fn declaration(&self, name: &str) -> Option<Element<'a>> {
        self.global.get(name).map(|g| g.declaration)
    }

    pub(super) fn define(&mut self, name: &str, position: usize) -> bool {
        let Some(global) = self.global.get_mut(name) else {
            return false;
        };
        global.value = std::num::NonZeroUsize::new(position + 1);
        true
    }

    pub(super) fn value_position(&self, name: &str) -> Option<usize> {
        self.global.get(name)?.position()
    }

    fn record(&mut self, n: Element<'a>, out: &mut Report) {
        let kind = super::packages::core_kind(n);
        // Invalid SIdRef syntax is a reader error, independent of resolution.
        let key = match kind {
            "initialAssignment" => "symbol",
            "rateRule" | "assignmentRule" | "eventAssignment" => "variable",
            "speciesReference" | "modifierSpeciesReference" => "species",
            "reaction" | "species" => "compartment",
            _ => "",
        };
        if !key.is_empty()
            && let Some(id) = nonempty(n, key)
            && !valid_sid(id)
        {
            out.persistent_id_error(n, 10310, format!("Invalid identifier reference '{id}'."));
        }
        if let Some(meta) = attr(n, "metaid")
            && !self.meta.insert(meta)
        {
            out.error(n, 10307, format!("Repeated metaid '{meta}'."));
        }
        if let Some(id) = attr(n, "id") {
            if id.is_empty() {
                // Rule 10103 was reported in the schema pass, before this index.
                self.empty_id = true;
            } else if !valid_sid(id) {
                out.persistent_id_error(
                    n,
                    if kind == "unitDefinition" {
                        10311
                    } else {
                        10310
                    },
                    format!("Invalid identifier '{id}'."),
                );
            } else if kind == "localParameter" {
                if let Some(law) = scope(n, "kineticLaw") {
                    self.local_names.insert(id);
                    if !self.locals.insert((law, id)) {
                        out.error(
                            n,
                            10303,
                            format!("Repeated local parameter '{id}' in this kinetic law."),
                        );
                    }
                }
            } else if kind != "unitDefinition" {
                let global = Global {
                    declaration: n,
                    value: None,
                };
                if self.global.insert(id, global).is_some() {
                    out.error(n, 10301, format!("Repeated global identifier '{id}'."));
                }
            }
        }
        match kind {
            "assignmentRule" | "rateRule" => {
                if let Some(id) = attr(n, "variable")
                    && self.rules.insert(id, n).is_some()
                {
                    out.error(n, 10304, format!("Multiple rules target '{id}'."));
                }
            }
            "initialAssignment" => {
                if let Some(id) = attr(n, "symbol")
                    && self.initial.insert(id, n).is_some()
                {
                    out.error(n, 20802, format!("Repeated initial assignment for '{id}'."));
                }
            }
            "eventAssignment" => {
                if let (Some(event), Some(id)) = (scope(n, "event"), attr(n, "variable"))
                    && !self.actions.insert((event, id))
                {
                    out.error(
                        n,
                        10305,
                        format!("Repeated assignment to '{id}' in this event."),
                    );
                }
            }
            _ => {}
        }
    }

    fn reference(&self, n: Node, key: &str, kind: &str, code: u32, out: &mut Report) {
        if let Some(id) = nonempty(n, key)
            && !self.declaration(id).is_some_and(|x| x.has_tag_name(kind))
        {
            out.error(n, code, format!("'{key}' refers to unknown {kind} '{id}'."));
        }
    }

    fn conversion_factor(&self, n: Node, code: u32, out: &mut Report) {
        let Some(id) = nonempty(n, "conversionFactor") else {
            return;
        };
        match self.declaration(id) {
            Some(parameter) if parameter.has_tag_name("parameter") => {
                if matches!(
                    attr(parameter, "constant").map(str::trim_ascii),
                    Some("false" | "0")
                ) {
                    out.error(
                        n,
                        20705,
                        format!("Conversion factor '{id}' must be constant."),
                    );
                }
            }
            _ => out.error(
                n,
                code,
                format!("Unknown conversion factor parameter '{id}'."),
            ),
        }
    }

    fn target(&self, n: Node, out: &mut Report) {
        let (key, unknown, constant) = match super::packages::core_kind(n) {
            "initialAssignment" => ("symbol", 20801, None),
            "assignmentRule" => ("variable", 20901, Some(20903)),
            "rateRule" => ("variable", 20902, Some(20904)),
            "eventAssignment" => ("variable", 21211, Some(21212)),
            _ => return,
        };
        let Some(id) = attr(n, key) else { return };
        let Some(target) = self.declaration(id).filter(|x| {
            matches!(
                x.tag_name().name(),
                "compartment" | "parameter" | "species" | "speciesReference"
            )
        }) else {
            out.error(n, unknown, format!("'{id}' is not an assignable symbol."));
            return;
        };
        if let Some(code) = constant
            && enabled(target, "constant")
        {
            out.error(n, code, format!("Cannot change constant '{id}'."));
        }
        if self
            .rules
            .get(id)
            .is_some_and(|r| r.has_tag_name("assignmentRule"))
        {
            if n.has_tag_name("initialAssignment") {
                out.error(
                    n,
                    20803,
                    format!("An assignment rule already defines '{id}'."),
                );
            } else if n.has_tag_name("eventAssignment") {
                out.error(
                    n,
                    10306,
                    format!("An event cannot assign '{id}' while an assignment rule defines it."),
                );
            }
        }
    }

    fn check(&self, n: Node, v1: bool, definition: bool, out: &mut Report) {
        let kind = super::packages::core_kind(n);
        if out.options.modeling_practice
            && matches!(kind, "parameter" | "species" | "compartment")
            && let Some(id) = attr(n, "id")
            && !self.initial.contains_key(id)
            && !self
                .rules
                .get(id)
                .is_some_and(|r| r.has_tag_name("assignmentRule"))
        {
            match kind {
                "parameter"
                    if nonempty(n, "value")
                        .is_none_or(|v| definition && !super::numeric::real(v.trim_ascii())) =>
                {
                    out.warning(n, 80702, "Parameter has no initial value.")
                }
                "compartment"
                    if nonempty(n, "size").is_none()
                        && attr(n, "spatialDimensions")
                            .and_then(|s| s.parse::<f64>().ok())
                            .is_some_and(|d| {
                                if out.options.specification {
                                    d > 0.
                                } else {
                                    d >= 1.
                                }
                            }) =>
                {
                    out.warning(n, 80501, "Compartment has no initial size.")
                }
                "species"
                    if nonempty(n, "initialAmount").is_none()
                        && nonempty(n, "initialConcentration").is_none() =>
                {
                    out.warning(n, 80601, "Species has no initial quantity.")
                }
                _ => {}
            }
        }
        if kind == "localParameter" && out.options.modeling_practice {
            if nonempty(n, "value").is_none() {
                out.warning(n, 80702, "Local parameter has no initial value.");
            }
            if out.options.specification && nonempty(n, "units").is_none() {
                out.warning(n, 80701, "Local parameter has no units.");
            }
        }
        match kind {
            "localParameter"
                if attr(n, "id").is_some_and(|id| {
                    self.declaration(id).is_some_and(|n| {
                        matches!(
                            super::packages::core_kind(n),
                            "parameter"
                                | "species"
                                | "compartment"
                                | "reaction"
                                | "functionDefinition"
                        )
                    })
                }) =>
            {
                let conflict = scope(n, "reaction")
                    .zip(attr(n, "id"))
                    .is_some_and(|pair| self.participants.contains(&pair));
                if conflict {
                    out.push(
                        n,
                        21173,
                        if v1 { "warning" } else { "error" },
                        "Local parameter shadows a participant of its own reaction.".into(),
                    );
                }
                if !conflict || v1 {
                    out.warning(n, 81121, "Local parameter shadows a global identifier.");
                }
            }
            "model" | "modelDefinition" => self.conversion_factor(n, 20216, out),
            "species" => {
                self.reference(n, "compartment", "compartment", 20601, out);
                self.conversion_factor(n, 20617, out);
                if nonempty(n, "initialAmount").is_some()
                    && nonempty(n, "initialConcentration").is_some()
                {
                    out.error(
                        n,
                        20609,
                        "Specify either initialAmount or initialConcentration.",
                    );
                }
            }
            "reaction" => {
                self.reference(n, "compartment", "compartment", 21107, out);
                if v1
                    && !n.children().any(|c| {
                        matches!(c.tag_name().name(), "listOfReactants" | "listOfProducts")
                            && c.tag_name().namespace()
                                == n.document().root_element().tag_name().namespace()
                            && c.children().any(|s| s.has_tag_name("speciesReference"))
                    })
                {
                    out.error(
                        n,
                        21101,
                        "A Version 1 reaction requires a reactant or product.",
                    );
                }
            }
            "speciesReference" | "modifierSpeciesReference" => {
                self.reference(n, "species", "species", 21111, out)
            }
            "event"
                if v1
                    && !n.children().any(|c| {
                        c.has_tag_name("trigger")
                            && c.tag_name().namespace()
                                == n.document().root_element().tag_name().namespace()
                    }) =>
            {
                out.error(n, 21201, "A Version 1 event requires a trigger.")
            }
            "initialAssignment" | "assignmentRule" | "rateRule" | "eventAssignment" => {
                self.target(n, out)
            }
            _ => {}
        }
    }

    pub(super) fn is_function(&self, name: &str) -> bool {
        self.declaration(name)
            .is_some_and(|n| n.has_tag_name("functionDefinition"))
    }

    pub(super) fn global_reference(
        &self,
        ci: Node,
        law: Option<Node>,
        derivative: bool,
        name: &str,
        out: &mut Report,
    ) -> Option<(Element<'a>, Option<usize>)> {
        if law.is_some_and(|n| self.locals.contains(&(n.id(), name))) {
            return None;
        }
        let entry = self.global.get(name);
        let global = entry.map(|g| g.declaration);
        let kind = global.map(super::packages::core_kind);
        if derivative
            && !matches!(
                kind,
                Some("parameter" | "species" | "compartment" | "speciesReference")
            )
        {
            out.error(ci, 10223, format!("'{name}' is not a valid rateOf target."));
        }
        if let Some(species) = global.filter(|n| n.has_tag_name("species")) {
            if let Some(reaction) = law.and_then(|n| n.parent_element())
                && !self.participants.contains(&(reaction.id(), name))
            {
                out.error(ci, 21121, format!("Species '{name}' is neither a reactant, product nor modifier of this reaction."));
            }
            if derivative
                && !enabled(species, "hasOnlySubstanceUnits")
                && let Some(compartment) = attr(species, "compartment")
                && self
                    .rules
                    .get(compartment)
                    .is_some_and(|r| r.has_tag_name("assignmentRule"))
            {
                out.error(ci, 10225, format!("rateOf cannot differentiate '{name}' when an assignment rule sets compartment '{compartment}'."));
            }
        }
        if matches!(
            kind,
            Some("parameter" | "species" | "compartment" | "reaction" | "speciesReference")
        ) {
            return Some((global?, entry?.position()));
        }
        let code = if self.local_names.contains(name) {
            10216
        } else {
            10215
        };
        out.error(ci, code, format!("Symbol '{name}' is not in scope."));
        None
    }
}

pub(super) fn check(root: Node, model: Node, out: &mut Report) {
    let ns = root.tag_name().namespace();
    let before = (out.findings.len(), out.warnings.len());
    let v1 = attr(root, "version") == Some("1");
    let mut index = Index::default();
    if !v1 && model.has_tag_name("model") {
        super::sbo::check(root, out);
    }
    let mut core = Vec::new();
    let mut maths = Vec::new();
    if let Some(id) = attr(root, "metaid") {
        index.meta.insert(id);
    }
    // Explicit stack keeps both deep and wide documents safe. Maintain source order.
    let mut pending = vec![model];
    while let Some(node) = pending.pop() {
        if node.has_tag_name((MATHML_NS, "math")) {
            maths.push(node);
            continue;
        }
        if node != model
            && node.tag_name().namespace() != ns
            && !super::packages::intra_reaction(node)
            || matches!(
                super::packages::core_kind(node),
                "annotation" | "notes" | "message"
            )
        {
            continue;
        }
        required(node, v1, out);
        super::sbo::check(node, out);
        index.record(node, out);
        core.push(node);
        pending.extend(node.children().rev().filter(Node::is_element));
    }
    if !core.iter().any(|n| n.has_tag_name("compartment"))
        && core.iter().any(|n| n.has_tag_name("species"))
    {
        out.error(model, 20204, "A model with species requires a compartment.");
    }
    // A malformed identifier prevents reliable resolution. Avoid emitting
    // cascades of unknown symbols and missing initial values.
    if index.empty_id
        || out.findings[before.0..]
            .iter()
            .any(|f| matches!(f.code, 10103 | 10310))
    {
        return;
    }
    // Kinetic laws and local shadowing both need the participants of the
    // enclosing reaction. Flux-only models can skip this index.
    if core.iter().any(|n| n.has_tag_name("kineticLaw")) {
        for &n in &core {
            if matches!(
                super::packages::core_kind(n),
                "speciesReference" | "modifierSpeciesReference"
            ) && let Some(id) = attr(n, "species")
                && let Some(reaction) = scope(n, "reaction")
            {
                index.participants.insert((reaction, id));
            }
        }
    }
    for &n in &core {
        index.check(n, v1, model.has_tag_name("modelDefinition"), out);
    }
    if out.options.general_consistency || out.options.mathml_consistency {
        // Uncertainty expressions use the enclosing model's symbols.
        // Qual and Spatial introduce package-specific symbol scopes.
        if out.options.specification {
            maths.extend(
                super::packages::formulas(model, true)
                    .filter(|m| m.tag_name().namespace() == Some(MATHML_NS)),
            );
        }
        let mut dependencies = Dependencies::new(&maths, &mut index);
        for math in maths {
            dependencies.check_math(math, &index, v1, out);
        }
        if out.options.general_consistency {
            dependencies.check_cycles(out);
        }
    }
    if out
        .findings
        .iter()
        .any(|f| matches!(f.code, 20901..=20904 | 21001 | 21202 | 10214..=10217))
    {
        out.warnings.truncate(before.1);
    }
    super::equations::check(model, &core, &index, &index.rules, before, out);
}
