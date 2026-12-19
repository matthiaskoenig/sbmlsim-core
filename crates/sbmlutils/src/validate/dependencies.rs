//! Instantaneous dependencies of definitions, derivatives and user functions.
//! Edges point from a definition to the values used to compute it.
use super::{Report, symbols::attr};
use roxmltree::Node;
use sbmlsim_sbml::math::MATHML_NS;
use std::collections::{HashMap, HashSet};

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
    positions: HashMap<(Kind, &'a str), usize>,
    definitions: Vec<Definition<'a>>,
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

fn rate_of(ci: Node) -> bool {
    ci.parent_element().is_some_and(|p| {
        p.has_tag_name((MATHML_NS, "apply"))
            && p.first_element_child().is_some_and(|op| {
                op.has_tag_name((MATHML_NS, "csymbol"))
                    && attr(op, "definitionURL") == Some("http://www.sbml.org/sbml/symbols/rateOf")
            })
    })
}

impl<'a> Dependencies<'a> {
    pub(super) fn new(maths: &[Element<'a>]) -> Self {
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
            graph
                .positions
                .insert((kind, name), graph.definitions.len());
            graph.definitions.push(Definition {
                kind,
                name,
                owner,
                arity,
                edges: Vec::new(),
            });
        }
        graph
    }

    pub(super) fn check_math(
        &mut self,
        math: Element<'a>,
        index: &super::symbols::Index,
        v1: bool,
        out: &mut Report,
    ) {
        let Some(owner) = math.parent_element() else {
            return;
        };
        let source = target(owner)
            .and_then(|key| self.positions.get(&key))
            .copied();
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
        for ci in math
            .descendants()
            .filter(|n| n.has_tag_name((MATHML_NS, "ci")))
        {
            let Some(name) = ci.text().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let apply = ci.parent_element().filter(|p| {
                p.has_tag_name((MATHML_NS, "apply")) && p.first_element_child() == Some(ci)
            });
            let to = if let Some(call) = apply {
                let function = self.positions.get(&(Kind::Function, name)).copied();
                if !index.is_function(name) {
                    out.error(ci, 10214, format!("Unknown function '{name}'."));
                } else if !in_function
                    && let Some(arity) = function.and_then(|i| self.definitions[i].arity)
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
                let derivative = rate_of(ci);
                if !index.global_reference(ci, law, !v1 && derivative, name, out) {
                    continue;
                }
                let value = self.positions.get(&(Kind::Value, name)).copied();
                if derivative {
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
                    self.positions.get(&(Kind::Rate, name)).copied().or(value)
                } else {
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
                        if out.findings.len() == super::MAX_FINDINGS && out.truncated {
                            return;
                        }
                    }
                    Visit::Done => {}
                }
            }
        }
    }
}
