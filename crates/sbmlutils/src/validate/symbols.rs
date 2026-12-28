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

// Each scope owns its IDs. A slot identifies a spelling, not a declaration:
// forward references and repeated declarations must share the same slot.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Id(std::num::NonZeroU32);

impl Id {
    pub(super) fn index(self) -> usize {
        self.0.get() as usize - 1
    }
}

#[derive(Default)]
pub(super) struct Names<'a> {
    ids: HashMap<&'a str, Id>,
    // Cache one primary name per node: declaration, assignment target or
    // MathML ci. Start at the model, since embedded definitions share a DOM.
    start: usize,
    nodes: Vec<Option<Id>>,
}

impl<'a> Names<'a> {
    pub(super) fn into_iter(self) -> impl Iterator<Item = (&'a str, Id)> {
        self.ids.into_iter()
    }

    pub(super) fn len(&self) -> usize {
        self.ids.len()
    }

    pub(super) fn lookup(&self, name: &str) -> Option<Id> {
        self.ids.get(name).copied()
    }

    pub(super) fn cached(&self, n: Node) -> Option<Id> {
        let i = n.id().get_usize().checked_sub(self.start)?;
        self.nodes.get(i).copied().flatten()
    }

    fn remember(&mut self, n: Node, id: Id) {
        let i = n.id().get_usize() - self.start;
        if i >= self.nodes.len() {
            self.nodes.resize(i + 1, None);
        }
        self.nodes[i] = Some(id);
    }

    pub(super) fn intern(&mut self, name: &'a str) -> Id {
        // The XML document node limit bounds the number of declarations.
        let next = self.ids.len() + 1;
        *self
            .ids
            .entry(name)
            .or_insert_with(|| Id(std::num::NonZeroU32::new(next as u32).expect("XML node limit")))
    }

    pub(super) fn resolve(&mut self, n: Node, name: &str) -> Option<Id> {
        if let Some(id) = self.cached(n) {
            return Some(id);
        }
        let id = self.lookup(name)?;
        self.remember(n, id);
        Some(id)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rule {
    Assignment,
    Rate,
}

#[derive(Default)]
struct Global {
    declaration: Option<NodeId>,
    rule: Option<Rule>,
    initial: bool,
}

pub(super) struct Index<'a> {
    document: &'a roxmltree::Document<'a>,
    pub(super) names: Names<'a>,
    globals: Vec<Global>,
    empty_id: bool,
    locals: HashSet<(NodeId, &'a str)>,
    participants: HashSet<(NodeId, Id)>,
    local_names: HashSet<&'a str>,
    meta: HashSet<&'a str>,
    actions: HashSet<(NodeId, Id)>,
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
    fn bind(&mut self, n: Node, name: &'a str) -> Id {
        let id = self.names.intern(name);
        self.names.remember(n, id);
        if id.index() == self.globals.len() {
            self.globals.push(Global::default());
        }
        id
    }

    pub(super) fn target_id(&mut self, owner: Node, name: &'a str) -> Id {
        let n = if owner.has_tag_name("kineticLaw") {
            owner.parent_element().unwrap_or(owner)
        } else {
            owner
        };
        self.names.cached(n).unwrap_or_else(|| self.bind(n, name))
    }

    pub(super) fn declaration(&self, id: Id) -> Option<Element<'a>> {
        self.document
            .get_node(self.globals[id.index()].declaration?)
    }

    fn named(&self, name: &str) -> Option<Element<'a>> {
        self.declaration(self.names.lookup(name)?)
    }

    pub(super) fn has_rule(&self, id: Id) -> bool {
        self.globals[id.index()].rule.is_some()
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
                let slot = self.bind(n, id);
                if self.globals[slot.index()]
                    .declaration
                    .replace(n.id())
                    .is_some()
                {
                    out.error(n, 10301, format!("Repeated global identifier '{id}'."));
                }
            }
        }
        match kind {
            "assignmentRule" | "rateRule" => {
                if let Some(id) = attr(n, "variable") {
                    let slot = self.bind(n, id);
                    if self.globals[slot.index()]
                        .rule
                        .replace(if kind == "assignmentRule" {
                            Rule::Assignment
                        } else {
                            Rule::Rate
                        })
                        .is_some()
                    {
                        out.error(n, 10304, format!("Multiple rules target '{id}'."));
                    }
                }
            }
            "initialAssignment" => {
                if let Some(id) = attr(n, "symbol") {
                    let slot = self.bind(n, id);
                    if std::mem::replace(&mut self.globals[slot.index()].initial, true) {
                        out.error(n, 20802, format!("Repeated initial assignment for '{id}'."));
                    }
                }
            }
            "eventAssignment" => {
                if let Some(id) = attr(n, "variable") {
                    let slot = self.bind(n, id);
                    if let Some(event) = scope(n, "event")
                        && !self.actions.insert((event, slot))
                    {
                        out.error(
                            n,
                            10305,
                            format!("Repeated assignment to '{id}' in this event."),
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn reference(&self, n: Node, key: &str, kind: &str, code: u32, out: &mut Report) {
        if let Some(id) = nonempty(n, key)
            && !self.named(id).is_some_and(|x| x.has_tag_name(kind))
        {
            out.error(n, code, format!("'{key}' refers to unknown {kind} '{id}'."));
        }
    }

    fn conversion_factor(&self, n: Node, code: u32, out: &mut Report) {
        let Some(id) = nonempty(n, "conversionFactor") else {
            return;
        };
        match self.named(id) {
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
        let Some(slot) = self.names.cached(n) else {
            return;
        };
        let global = &self.globals[slot.index()];
        let Some(target) = self.declaration(slot).filter(|x| {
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
        if global.rule == Some(Rule::Assignment) {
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
            && let Some(slot) = self.names.cached(n)
            && !self.globals[slot.index()].initial
            && self.globals[slot.index()].rule != Some(Rule::Assignment)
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
                    self.named(id).is_some_and(|n| {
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
                    .zip(attr(n, "id").and_then(|id| self.names.lookup(id)))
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

    pub(super) fn global_reference(
        &mut self,
        ci: Node,
        law: Option<Node>,
        derivative: bool,
        name: &str,
        out: &mut Report,
    ) -> Option<(Element<'a>, Id)> {
        if law.is_some_and(|n| self.locals.contains(&(n.id(), name))) {
            return None;
        }
        let slot = self.names.resolve(ci, name);
        let global = slot.and_then(|id| self.declaration(id));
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
                && !self.participants.contains(&(reaction.id(), slot?))
            {
                out.error(ci, 21121, format!("Species '{name}' is neither a reactant, product nor modifier of this reaction."));
            }
            if derivative
                && !enabled(species, "hasOnlySubstanceUnits")
                && let Some(compartment) = attr(species, "compartment")
                && self
                    .names
                    .lookup(compartment)
                    .is_some_and(|id| self.globals[id.index()].rule == Some(Rule::Assignment))
            {
                out.error(ci, 10225, format!("rateOf cannot differentiate '{name}' when an assignment rule sets compartment '{compartment}'."));
            }
        }
        if matches!(
            kind,
            Some("parameter" | "species" | "compartment" | "reaction" | "speciesReference")
        ) {
            return Some((global?, slot?));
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

pub(super) fn check<'a>(root: Element<'a>, model: Element<'a>, out: &mut Report) -> Names<'a> {
    let ns = root.tag_name().namespace();
    let before = (out.findings.len(), out.warnings.len());
    let v1 = attr(root, "version") == Some("1");
    let mut index = Index {
        document: model.document(),
        names: Names {
            start: model.id().get_usize(),
            ..Default::default()
        },
        globals: Vec::new(),
        empty_id: false,
        locals: HashSet::new(),
        participants: HashSet::new(),
        local_names: HashSet::new(),
        meta: HashSet::new(),
        actions: HashSet::new(),
    };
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
        return index.names;
    }
    // Kinetic laws and local shadowing both need the participants of the
    // enclosing reaction. Flux-only models can skip this index.
    if core.iter().any(|n| n.has_tag_name("kineticLaw")) {
        for &n in &core {
            if matches!(
                super::packages::core_kind(n),
                "speciesReference" | "modifierSpeciesReference"
            ) && let Some(id) = attr(n, "species").and_then(|name| index.names.lookup(name))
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
            dependencies.check_math(math, &mut index, v1, out);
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
    super::equations::check(model, &core, &index, before, out);
    index.names
}
