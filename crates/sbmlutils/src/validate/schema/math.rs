//! Content MathML structure and the Level 3 Version 1 Boolean restrictions.
use super::{MATHML_NS, Report, attr};
use roxmltree::Node;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Number,
    Boolean,
    Unknown,
    InvalidNumber,
}
use Kind::{Boolean, InvalidNumber, Number, Unknown};

/// A Level 3 Version 1 user function can return a Boolean. Resolve forwarded
/// calls once per definition, including forward references. Recursive calls
/// are diagnosed separately by the dependency graph.
#[derive(Default)]
pub(super) struct Returns<'a>(std::collections::HashMap<&'a str, Kind>);

impl<'a> Returns<'a> {
    pub(super) fn index(model: Node<'a, 'a>) -> Self {
        let ns = model.document().root_element().tag_name().namespace();
        let mut returns = Self::default();
        let mut forwards = std::collections::HashMap::new();
        for f in model
            .children()
            .filter(|n| {
                n.tag_name().namespace() == ns && n.has_tag_name("listOfFunctionDefinitions")
            })
            .flat_map(|list| list.children())
            .filter(|n| n.tag_name().namespace() == ns && n.has_tag_name("functionDefinition"))
        {
            let Some(name) = attr(f, "id") else { continue };
            let Some(mut body) = f
                .children()
                .find(|n| n.has_tag_name((MATHML_NS, "math")))
                .and_then(crate::validate::dependencies::lambda)
                .and_then(|n| n.last_element_child())
            else {
                continue;
            };
            while matches!(
                body.tag_name().name(),
                "semantics" | "piecewise" | "piece" | "otherwise"
            ) {
                let Some(child) = body.first_element_child() else {
                    break;
                };
                body = child;
            }
            let kind = if body.has_tag_name("apply") {
                let Some(op) = body.first_element_child() else {
                    continue;
                };
                match op.tag_name().name() {
                    "ci" => {
                        if let Some(target) = op.text() {
                            forwards.insert(name, target.trim());
                        }
                        continue;
                    }
                    "and" | "or" | "not" | "xor" | "eq" | "neq" | "lt" | "leq" | "gt" | "geq" => {
                        Boolean
                    }
                    _ => Number,
                }
            } else if matches!(body.tag_name().name(), "true" | "false") {
                Boolean
            } else {
                Number
            };
            returns.0.insert(name, kind);
        }
        let mut path = Vec::new();
        for start in forwards.keys().copied().collect::<Vec<_>>() {
            if returns.0.contains_key(start) {
                continue;
            }
            let mut cursor = start;
            while let Some(next) = forwards.remove(cursor) {
                path.push(cursor);
                cursor = next;
            }
            let result = returns.0.get(cursor).copied().unwrap_or(Unknown);
            for name in path.drain(..) {
                returns.0.insert(name, result);
            }
        }
        returns
    }
}

struct Math<'a> {
    returns: &'a Returns<'a>,
    v1: bool,
    function: bool,
    report: &'a mut Report,
}

fn arity(name: &str, count: usize) -> Option<bool> {
    Some(match name {
        "plus" | "times" | "max" | "min" | "and" | "or" | "xor" => true,
        "minus" | "root" | "log" => matches!(count, 1 | 2),
        "divide" | "power" | "quotient" | "rem" | "implies" | "neq" | "delay" => count == 2,
        "eq" | "lt" | "leq" | "gt" | "geq" => count >= 2,
        "not" | "abs" | "exp" | "ln" | "factorial" | "floor" | "ceiling" | "rateOf" | "sin"
        | "cos" | "tan" | "sinh" | "cosh" | "tanh" | "sec" | "csc" | "cot" | "sech" | "csch"
        | "coth" | "arcsin" | "arccos" | "arctan" | "arcsinh" | "arccosh" | "arctanh"
        | "arcsec" | "arccsc" | "arccot" | "arcsech" | "arccsch" | "arccoth" => count == 1,
        _ => return None,
    })
}

impl Math<'_> {
    fn attributes(&mut self, node: Node) {
        let tag = node.tag_name().name();
        for field in node.attributes() {
            let code = match field.name() {
                "encoding" if tag != "csymbol" => 10203,
                "definitionURL" if !matches!(tag, "ci" | "csymbol" | "semantics") => 10204,
                "type" if tag != "cn" => 10206,
                "units" if tag != "cn" => 10220,
                _ => continue,
            };
            self.report.error(
                node,
                code,
                format!("Unexpected MathML attribute '{}' on <{tag}>.", field.name()),
            );
        }
    }

    fn symbol(&mut self, node: Node, operator: bool) -> Option<&'static str> {
        let url = attr(node, "definitionURL").unwrap_or_default();
        match url.strip_prefix("http://www.sbml.org/sbml/symbols/") {
            Some("delay") => Some("delay"),
            Some("rateOf") => Some("rateOf"),
            Some("time" | "avogadro") => {
                if operator {
                    self.report.error(
                        node,
                        10214,
                        "A constant csymbol cannot be used as a function.",
                    );
                }
                None
            }
            // Package-specific symbols need their own operator catalog.
            Some(s) if s.starts_with("distrib/") => None,
            _ => {
                self.report
                    .error(node, 10205, "Unrecognized MathML csymbol definitionURL.");
                None
            }
        }
    }

    fn apply(&mut self, node: Node, depth: usize) -> Kind {
        // A nested apply in operator position contributes its operands to
        // the enclosing call. Walk this chain without growing the stack.
        let mut application = node;
        let mut count = 0;
        let (op, elements) = loop {
            let mut children = application.children().filter(Node::is_element);
            let Some(op) = children.next() else {
                return InvalidNumber;
            };
            self.attributes(op);
            if !op.has_tag_name("apply") {
                break (op, children);
            }
            for extra in children {
                self.expression(extra, depth + 1);
                count += 1;
            }
            application = op;
        };
        let name = match op.tag_name().name() {
            "ci" => None,
            "csymbol" => self.symbol(op, true),
            "cn" | "true" | "false" | "pi" | "exponentiale" | "notanumber" | "infinity"
            | "degree" | "logbase" | "piecewise" | "lambda" => {
                self.report
                    .error(op, 99219, "Expected an operator at the start of apply.");
                None
            }
            name if name == "delay"
                || self.v1
                    && matches!(
                        name,
                        "max" | "min" | "quotient" | "rem" | "implies" | "rateOf"
                    ) =>
            {
                self.report
                    .error(op, 10202, "Operator unavailable in this version of SBML.");
                None
            }
            name if arity(name, 0).is_none() => {
                self.report.error(op, 10202, "Unsupported MathML operator.");
                None
            }
            name => Some(name),
        };
        let mut first = Unknown;
        let logical = matches!(name, Some("and" | "or" | "xor" | "not" | "implies"));
        let relational = matches!(name, Some("eq" | "neq" | "lt" | "leq" | "gt" | "geq"));
        let mut arithmetic_mismatch = false;
        let mut invalid_derivative = false;
        for arg in elements {
            if !self.v1 && name == Some("rateOf") && count == 0 && !arg.has_tag_name("ci") {
                self.report
                    .error(arg, 10223, "rateOf requires a single ci argument.");
                invalid_derivative = true;
            }
            count += 1;
            let kind = self.expression(arg, depth + 1);
            if self.v1 {
                if logical
                    && kind == Number
                    && !arg
                        .first_element_child()
                        .is_some_and(|op| arg.has_tag_name("apply") && op.has_tag_name("ci"))
                {
                    self.report
                        .error(arg, 10209, "Logical operators require Boolean operands.");
                } else if matches!(name, Some("eq" | "neq"))
                    && first != Unknown
                    && kind != Unknown
                    && first != kind
                {
                    self.report
                        .error(arg, 10211, "Equality requires operands of matching types.");
                } else if name.is_some() && !logical && !relational && kind == Boolean {
                    self.report
                        .error(arg, 10210, "Arithmetic operators require numeric operands.");
                    arithmetic_mismatch = true;
                }
            }
            if count == 1 {
                first = kind;
            }
        }
        let Some(name) = name else {
            if self.v1 && op.has_tag_name("ci") {
                return self
                    .returns
                    .0
                    .get(op.text().unwrap_or_default().trim())
                    .copied()
                    .unwrap_or(Unknown);
            }
            return Unknown;
        };
        let wrong_count = arity(name, count) == Some(false);
        if invalid_derivative {
            self.report
                .error(node, 10218, "rateOf requires one symbol as its operand.");
        } else if wrong_count {
            self.report.error(
                node,
                10218,
                format!("Incorrect number of arguments for {name}: {count}."),
            );
        }
        if logical || relational {
            Boolean
        } else if arithmetic_mismatch || wrong_count && count == 0 {
            InvalidNumber
        } else {
            Number
        }
    }

    fn piecewise(&mut self, node: Node, depth: usize) -> Kind {
        let mut first = None;
        let mut otherwise = false;
        for part in node.children().filter(Node::is_element) {
            self.attributes(part);
            let piece = match part.tag_name().name() {
                "piece" => true,
                "otherwise" => false,
                _ => continue,
            };
            let mut children = part.children().filter(Node::is_element);
            let value = children.next();
            let condition = children.next();
            if value.is_none() || piece != condition.is_some() || children.next().is_some() {
                self.report.error(
                    part,
                    10218,
                    "A piece requires a value and condition, otherwise takes one value.",
                );
            }
            if let Some(value) = value {
                let k = self.expression(value, depth + 1);
                // libSBML reads the operands of piecewise in pairs. A
                // second otherwise fills the preceding condition slot.
                if !piece && otherwise {
                    if self.v1 && k == Number {
                        self.report.error(
                            value,
                            10213,
                            "Duplicate otherwise in piecewise condition position.",
                        );
                    }
                    continue;
                }
                otherwise = !piece;
                if self.v1 && k != Unknown && first.is_some_and(|prev| prev != Unknown && prev != k)
                {
                    self.report
                        .error(value, 10212, "Piecewise branches must agree on their type.");
                }
                first.get_or_insert(k);
            }
            if let Some(condition) = condition
                && self.expression(condition, depth + 1) == Number
                && self.v1
            {
                self.report
                    .error(condition, 10213, "Piecewise conditions must be Boolean.");
            }
        }
        if node.first_element_child().is_none() {
            self.report
                .error(node, 10218, "Empty piecewise expression.");
        }
        first.unwrap_or(Unknown)
    }

    fn expression(&mut self, node: Node, depth: usize) -> Kind {
        if depth >= 96 {
            if !self.report.skipped.contains(&"deep MathML expressions") {
                self.report.skipped.push("deep MathML expressions");
            }
            return Unknown;
        }
        self.attributes(node);
        match node.tag_name().name() {
            "apply" => self.apply(node, depth),
            "piecewise" => self.piecewise(node, depth),
            "semantics" | "degree" | "logbase" => {
                if let Some(child) = node.first_element_child() {
                    if node.has_tag_name("semantics")
                        && node.children().filter(Node::is_element).skip(1).any(|c| {
                            !matches!(c.tag_name().name(), "annotation" | "annotation-xml")
                        })
                    {
                        self.report.error(
                            node,
                            10201,
                            "Expected only annotations after the expression in semantics.",
                        );
                    }
                    self.expression(child, depth + 1)
                } else {
                    if node.has_tag_name("semantics") {
                        self.report
                            .error(node, 10201, "Expected an expression in semantics.");
                    }
                    Unknown
                }
            }
            "lambda" => {
                if !self.function && node.first_element_child().is_some() {
                    self.report
                        .error(node, 10208, "A lambda belongs in a function definition.");
                }
                let mut body = None;
                for child in node.children().filter(Node::is_element) {
                    if child.has_tag_name("bvar") {
                        if !child
                            .first_element_child()
                            .is_some_and(|n| n.has_tag_name("ci"))
                        {
                            self.report.error(
                                child,
                                99304,
                                "A bound variable must be an identifier.",
                            );
                        }
                    } else {
                        body = Some(child);
                    }
                }
                if let Some(child) = body {
                    self.expression(child, depth + 1);
                } else {
                    self.report.error(
                        node,
                        if node.first_element_child().is_some() {
                            99302
                        } else {
                            99224
                        },
                        "Expected a lambda body.",
                    );
                }
                Unknown
            }
            "csymbol" => {
                if self.symbol(node, false).is_some() {
                    self.report
                        .error(node, 10218, "Function csymbol requires arguments.");
                }
                Number
            }
            "true" | "false" => Boolean,
            "cn" | "ci" => {
                if node.children().all(|n| !n.is_text())
                    || node.children().any(|n| {
                        n.is_element() && !(node.has_tag_name("cn") && n.has_tag_name("sep"))
                    })
                {
                    self.report
                        .error(node, 10201, "Malformed MathML token content.");
                }
                if self.function && node.has_tag_name("ci") {
                    Unknown
                } else {
                    Number
                }
            }
            "exponentiale" | "infinity" | "notanumber" | "pi" => Number,
            _ => {
                self.report.error(
                    node,
                    if depth == 0 { 99224 } else { 10202 },
                    "Expected a supported MathML expression.",
                );
                if depth == 0 {
                    self.report
                        .error(node, 10201, "Malformed top-level MathML expression.");
                }
                Unknown
            }
        }
    }
}

pub(super) fn check(math: Node, owner: &str, v1: bool, returns: &Returns, report: &mut Report) {
    let mut elements = math.children().filter(Node::is_element);
    let Some(body) = elements.next() else {
        if math
            .children()
            .any(|c| c.is_text() && c.text().is_some_and(|s| !s.trim().is_empty()))
        {
            report.error(math, 99224, "Expected a MathML expression instead of text.");
        } else if v1 {
            check_type(math, owner, InvalidNumber, report);
        }
        return;
    };
    if elements.next().is_some() {
        report.error(
            math,
            10201,
            "Expected one expression per MathML math element.",
        );
        return;
    }
    if body.tag_name().namespace() != Some(MATHML_NS) {
        return;
    }
    if v1 && matches!(owner, "constraint" | "trigger") && body.has_tag_name("lambda") {
        check_type(body, owner, Number, report);
        return;
    }
    let kind = Math {
        returns,
        v1,
        function: owner == "functionDefinition",
        report,
    }
    .expression(body, 0);
    if v1 {
        check_type(body, owner, kind, report);
    }
}

fn check_type(body: Node, owner: &str, kind: Kind, report: &mut Report) {
    match (owner, kind) {
        ("trigger", Number | InvalidNumber) => {
            report.error(body, 21202, "Trigger math must return a Boolean.")
        }
        ("constraint", Number | InvalidNumber) => {
            report.error(body, 21001, "Constraint math must return a Boolean.")
        }
        (
            "initialAssignment" | "assignmentRule" | "rateRule" | "algebraicRule" | "priority"
            | "eventAssignment" | "delay" | "kineticLaw",
            Boolean | InvalidNumber,
        ) => report.error(body, 10217, "This MathML expression must return a number."),
        _ => {}
    }
}
