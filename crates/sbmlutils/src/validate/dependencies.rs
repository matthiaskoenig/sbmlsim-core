//! Instantaneous dependencies of definitions, derivatives and user functions.
//! Edges point from a definition to the values used to compute it.
use super::{
    Report,
    symbols::{Id, Index, attr},
};
use roxmltree::Node;
use sbmlsim_sbml::math::MATHML_NS;
use std::collections::HashSet;
use std::num::NonZeroU32;

type Element<'a> = Node<'a, 'a>;

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
enum Kind {
    Value,
    Rate,
    Function,
}

struct Definition<'a> {
    kind: Kind,
    name: &'a str,
    owner: Element<'a>,
    arity: Option<usize>,
    edges: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Dependencies<'a> {
    // Values, derivatives and function bodies are distinct vertices even
    // when an invalid model assigns all three to the same spelling.
    positions: Vec<[Option<NonZeroU32>; 3]>,
    definitions: Vec<Definition<'a>>,
    algebraic: HashSet<Id>,
}

fn target<'a>(owner: Element<'a>) -> Option<(Kind, &'a str)> {
    match owner.tag_name().name() {
        "assignmentRule" => Some((Kind::Value, attr(owner, "variable")?)),
        "initialAssignment" => Some((Kind::Value, attr(owner, "symbol")?)),
        "kineticLaw" => Some((Kind::Value, attr(owner.parent_element()?, "id")?)),
        "rateRule" => Some((Kind::Rate, attr(owner, "variable")?)),
        "functionDefinition" => Some((Kind::Function, attr(owner, "id")?)),
        _ => None,
    }
}

pub(super) fn lambda(math: Element) -> Option<Element> {
    let root = math.first_element_child()?;
    let body = if root.has_tag_name((MATHML_NS, "semantics")) {
        root.first_element_child()?
    } else {
        root
    };
    body.has_tag_name((MATHML_NS, "lambda")).then_some(body)
}

// Skip the opaque payload of MathML semantic annotations, including nested
// examples using the same namespace as the actual expression.
pub(super) fn content(math: Element) -> impl Iterator<Item = Element> {
    let mut end = 0;
    math.descendants().filter(move |n| {
        if !n.is_element() || n.range().start < end {
            return false;
        }
        if n.tag_name().namespace() != Some(MATHML_NS)
            || matches!(n.tag_name().name(), "annotation" | "annotation-xml")
        {
            end = n.range().end;
            return false;
        }
        true
    })
}
pub(super) fn identifiers(math: Element) -> impl Iterator<Item = Element> {
    content(math).filter(|n| n.has_tag_name("ci"))
}

impl<'a> Dependencies<'a> {
    fn position(&self, kind: Kind, id: Id) -> Option<usize> {
        Some(self.positions.get(id.index())?[kind as usize]?.get() as usize - 1)
    }

    fn define(&mut self, kind: Kind, id: Id) -> usize {
        if self.positions.len() <= id.index() {
            self.positions.resize(id.index() + 1, [None; 3]);
        }
        let i = self.definitions.len();
        self.positions[id.index()][kind as usize] = NonZeroU32::new((i + 1) as u32);
        i
    }

    pub(super) fn new(maths: &[Element<'a>], index: &mut Index<'a>) -> Self {
        let mut graph = Self::default();
        for &math in maths {
            let Some(owner) = math.parent_element() else {
                continue;
            };
            let Some((kind, name)) = target(owner) else {
                continue;
            };
            let arity = if kind == Kind::Function {
                lambda(math).map(|body| {
                    body.children()
                        .filter(|n| n.has_tag_name((MATHML_NS, "bvar")))
                        .count()
                })
            } else {
                None
            };
            let id = index.target_id(owner, name);
            graph.define(kind, id);
            graph.definitions.push(Definition {
                kind,
                name,
                owner,
                arity,
                edges: Vec::new(),
            });
        }
        // A species derivative depends on all fluxes that change it. Use one
        // synthetic derivative vertex per species to avoid connecting every
        // rateOf call to every participating reaction.
        if maths.iter().any(|m| {
            m.descendants().any(|n| {
                n.has_tag_name((MATHML_NS, "csymbol"))
                    && attr(n, "definitionURL") == Some("http://www.sbml.org/sbml/symbols/rateOf")
            })
        }) {
            graph.index_rates(maths, index);
        }
        graph
    }

    fn index_rates(&mut self, maths: &[Element<'a>], index: &mut Index) {
        for &math in maths {
            let Some(owner) = math.parent_element() else {
                continue;
            };
            if owner.has_tag_name("algebraicRule") {
                for ci in identifiers(math) {
                    if let Some(id) = ci
                        .text()
                        .and_then(|name| index.names.resolve(ci, name.trim()))
                    {
                        self.algebraic.insert(id);
                    }
                }
            }
        }
        let length = self.definitions.len();
        for flux in 0..length {
            let law = self.definitions[flux].owner;
            if !law.has_tag_name("kineticLaw") {
                continue;
            }
            let Some(reaction) = law.parent_element() else {
                continue;
            };
            let ns = law.tag_name().namespace();
            for participant in reaction
                .children()
                .filter(|n| {
                    n.tag_name().namespace() == ns
                        && matches!(n.tag_name().name(), "listOfReactants" | "listOfProducts")
                })
                .flat_map(|list| list.children())
                .filter(|n| n.has_tag_name("speciesReference") && n.tag_name().namespace() == ns)
            {
                let Some(name) = attr(participant, "species") else {
                    continue;
                };
                let Some(slot) = index.names.lookup(name) else {
                    continue;
                };
                let id = self.position(Kind::Rate, slot).unwrap_or_else(|| {
                    let i = self.define(Kind::Rate, slot);
                    self.definitions.push(Definition {
                        kind: Kind::Rate,
                        name,
                        owner: participant,
                        arity: None,
                        edges: Vec::new(),
                    });
                    i
                });
                if self.definitions[id].owner.has_tag_name("speciesReference") {
                    self.definitions[id].edges.push(flux);
                }
            }
        }
    }

    fn algebraic_target(&self, id: Id, index: &Index) -> bool {
        self.algebraic.contains(&id)
            && self.position(Kind::Rate, id).is_none()
            && !self
                .position(Kind::Value, id)
                .is_some_and(|i| self.definitions[i].owner.has_tag_name("assignmentRule"))
            && index
                .declaration(id)
                .is_some_and(|n| matches!(attr(n, "constant"), Some("false" | "0")))
    }

    pub(super) fn check_math(
        &mut self,
        math: Element<'a>,
        index: &mut Index<'a>,
        v1: bool,
        out: &mut Report,
    ) {
        let Some(owner) = math.parent_element() else {
            return;
        };
        let source = target(owner)
            .and_then(|(kind, name)| self.position(kind, index.target_id(owner, name)));
        let in_function = owner.has_tag_name("functionDefinition");
        let mut bound = HashSet::new();
        if in_function {
            let Some(body) = lambda(math) else {
                out.error(owner, 20301, "A function definition needs a MathML lambda.");
                return;
            };
            for bvar in body
                .children()
                .filter(|n| n.has_tag_name((MATHML_NS, "bvar")))
            {
                if let Some(name) = bvar.first_element_child().and_then(|b| b.text()) {
                    bound.insert(name.trim());
                }
            }
        }
        let law = owner.has_tag_name("kineticLaw").then_some(owner);
        for ci in identifiers(math) {
            // Empty tokens are reported by the grammar checker. Whitespace
            // alone is still a token, but cannot resolve to a symbol.
            let Some(name) = ci.text().map(str::trim) else {
                continue;
            };
            let apply = ci
                .parent_element()
                .filter(|p| p.has_tag_name((MATHML_NS, "apply")));
            let operator = apply.and_then(|p| p.first_element_child());
            let to = if let Some(call) = apply.filter(|_| operator == Some(ci)) {
                let slot = index.names.resolve(ci, name);
                let function = slot.and_then(|id| self.position(Kind::Function, id));
                if !slot
                    .and_then(|id| index.declaration(id))
                    .is_some_and(|n| n.has_tag_name("functionDefinition"))
                {
                    out.error(ci, 10214, format!("Unknown function '{name}'."));
                } else if let Some(arity) = function.and_then(|i| self.definitions[i].arity)
                    && call.children().filter(Node::is_element).count() != arity + 1
                {
                    out.error(
                        ci,
                        10219,
                        format!("Function '{name}' expects {arity} arguments."),
                    );
                }
                // A function call depends on its arguments in value expressions.
                // Link function bodies to each other only for recursion checks.
                if !in_function {
                    continue;
                }
                function
            } else if in_function {
                if !bound.contains(name) {
                    out.error(
                        ci,
                        20304,
                        format!("'{name}' is not bound by the function lambda."),
                    );
                }
                continue;
            } else {
                let derivative = operator.is_some_and(|op| {
                    op.has_tag_name((MATHML_NS, "csymbol"))
                        && attr(op, "definitionURL")
                            == Some("http://www.sbml.org/sbml/symbols/rateOf")
                });
                let Some((declaration, id)) =
                    index.global_reference(ci, law, !v1 && derivative, name, out)
                else {
                    continue;
                };
                if !derivative && source.is_none() {
                    continue;
                }
                let value = self.position(Kind::Value, id);
                let species = declaration.has_tag_name("species").then_some(declaration);
                let compartment = species
                    .filter(|n| matches!(attr(*n, "hasOnlySubstanceUnits"), Some("false" | "0")))
                    .and_then(|n| attr(n, "compartment"))
                    .and_then(|name| index.names.lookup(name));
                if derivative {
                    if !v1 && self.algebraic_target(id, index) {
                        out.error(
                            ci,
                            10224,
                            format!("rateOf cannot target algebraically determined '{name}'."),
                        );
                        continue;
                    }
                    if !v1 && compartment.is_some_and(|c| self.algebraic_target(c, index)) {
                        out.error(ci,10225,format!("rateOf cannot target '{name}' in an algebraically determined compartment."));
                        continue;
                    }
                    if !v1
                        && value.is_some_and(|i| {
                            self.definitions[i].owner.has_tag_name("assignmentRule")
                        })
                        && source != value
                    {
                        out.error(
                            ci,
                            10224,
                            format!("rateOf cannot target assignment rule variable '{name}'."),
                        );
                        continue;
                    }
                    self.position(Kind::Rate, id)
                        .filter(|&i| {
                            !self.definitions[i].owner.has_tag_name("speciesReference")
                                || species.is_some_and(|s| {
                                    matches!(attr(s, "boundaryCondition"), Some("false" | "0"))
                                })
                        })
                        .or(value)
                } else {
                    // A species read as a concentration depends on the
                    // compartment size when calculated from its amount.
                    if let (Some(from), Some(c)) = (source, compartment)
                        && value.is_none()
                        && species.is_some_and(|s| attr(s, "initialConcentration").is_none())
                        && let Some(size) = self.position(Kind::Value, c)
                    {
                        self.definitions[from].edges.push(size);
                    }
                    // A plain reference to a rate-rule variable reads the state,
                    // not its derivative. Feedback between ODEs is legal.
                    value
                }
            };
            if let (Some(from), Some(to)) = (source, to) {
                self.definitions[from].edges.push(to);
            }
        }
    }

    /// Iterative DFS keeps long chains off the native and WebAssembly call stacks.
    /// The active path supplies a witness for each back edge.
    pub(super) fn check_cycles(&self, out: &mut Report) {
        #[derive(Clone, Copy)]
        enum Visit {
            New,
            Active(usize),
            Done,
        }
        // Record how many derivatives precede each active node. A back edge
        // crosses a derivative iff this count changed along the cycle.
        let mut state = vec![Visit::New; self.definitions.len()];
        let mut rates = 0;
        let mut path = Vec::new();
        for start in 0..self.definitions.len() {
            if !matches!(state[start], Visit::New) {
                continue;
            }
            path.push((start, 0usize));
            state[start] = Visit::Active(0);
            rates += usize::from(self.definitions[start].kind == Kind::Rate);
            while let Some((i, next)) = path.last_mut() {
                let current = &self.definitions[*i];
                let Some(&to) = current.edges.get(*next) else {
                    rates -= usize::from(current.kind == Kind::Rate);
                    state[*i] = Visit::Done;
                    path.pop();
                    continue;
                };
                *next += 1;
                match state[to] {
                    Visit::New => {
                        state[to] = Visit::Active(rates);
                        rates += usize::from(self.definitions[to].kind == Kind::Rate);
                        path.push((to, 0));
                    }
                    Visit::Active(before) => {
                        let edge = &self.definitions[to];
                        let code = if current.kind == Kind::Function {
                            20303
                        } else if rates > before {
                            20912
                        } else {
                            20906
                        };
                        out.error(
                            current.owner,
                            code,
                            format!(
                                "Circular dependency from '{}' back to '{}'.",
                                current.name, edge.name
                            ),
                        );
                        if out.findings.len() == out.limit() && out.truncated {
                            return;
                        }
                    }
                    Visit::Done => {}
                }
            }
        }
    }
}
