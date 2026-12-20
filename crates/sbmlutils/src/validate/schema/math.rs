//! Content MathML structure and the Level 3 Version 1 Boolean restrictions.
use super::{MATHML_NS, Report, attr};
use crate::validate::packages::distributions;
use roxmltree::Node;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Number,
    Boolean,
    Unknown,
    InvalidNumber,
}
use Kind::{Boolean, InvalidNumber, Number, Unknown};

// A semantics element preserves the value of its first child. A valid
// piecewise has one type shared by all branches, checked separately below.
fn result_node<'a>(mut n: Node<'a, 'a>) -> Node<'a, 'a> {
    while matches!(
        n.tag_name().name(),
        "semantics" | "piecewise" | "piece" | "otherwise"
    ) {
        let Some(child) = n.first_element_child() else {
            break;
        };
        n = child;
    }
    n
}

fn result_kind(n: Node) -> Kind {
    match n.tag_name().name() {
        "true" | "false" => Boolean,
        "apply" => match n.first_element_child().map(|op| op.tag_name().name()) {
            Some(
                "and" | "or" | "not" | "xor" | "implies" | "eq" | "neq" | "lt" | "leq" | "gt"
                | "geq",
            ) => Boolean,
            Some("ci") | None => Unknown,
            _ => Number,
        },
        _ => Number,
    }
}

#[derive(Clone, Copy)]
enum Forwarded {
    Argument(usize),
    Value(Kind),
}

/// A Level 3 Version 1 user function can return a Boolean. Resolve forwarded
/// calls once per definition, including forward references. Recursive calls
/// are diagnosed separately by the dependency graph.
#[derive(Default)]
pub(super) struct Returns<'a> {
    kinds: HashMap<&'a str, Kind>,
    signatures: HashMap<&'a str, Vec<Kind>>,
    projections: HashMap<&'a str, usize>,
}

impl<'a> Returns<'a> {
    pub(super) fn index(model: Node<'a, 'a>, specification: bool) -> Self {
        let ns = model.document().root_element().tag_name().namespace();
        let mut returns = Self::default();
        let mut forwards = HashMap::new();
        // An edge maps the callee's parameter to the caller's bound variable.
        // Track argument positions, since wrappers can reorder or omit arguments.
        type Slot<'a> = (&'a str, usize);
        let mut callers: HashMap<Slot, Vec<Slot>> = HashMap::new();
        let mut projections = HashMap::new();
        let mut work = Vec::new();
        for f in model
            .children()
            .filter(|n| {
                n.tag_name().namespace() == ns && n.has_tag_name("listOfFunctionDefinitions")
            })
            .flat_map(|list| list.children())
            .filter(|n| n.tag_name().namespace() == ns && n.has_tag_name("functionDefinition"))
        {
            let Some(name) = attr(f, "id") else { continue };
            let Some(body) = f
                .children()
                .find(|n| n.has_tag_name((MATHML_NS, "math")))
                .and_then(crate::validate::dependencies::lambda)
                .and_then(|n| n.last_element_child())
            else {
                continue;
            };
            // In Version 1 a bound variable's expected type follows from its
            // use in the lambda. Check actuals at the call site, without
            // expanding the body on every call.
            let mut args = HashMap::new();
            if let Some(lambda) = body.parent_element() {
                for (i, arg) in lambda
                    .children()
                    .filter(|n| n.has_tag_name("bvar"))
                    .enumerate()
                {
                    if let Some(text) = arg.first_element_child().and_then(|n| n.text()) {
                        args.insert(text.trim(), i);
                    }
                }
            }
            let mut signature = vec![Unknown; args.len()];
            let result = result_node(body);
            for ci in crate::validate::dependencies::identifiers(body) {
                let mut operand = ci;
                if specification {
                    while let Some(wrapper) = operand
                        .parent_element()
                        .filter(|n| n.has_tag_name("semantics"))
                    {
                        operand = wrapper;
                    }
                }
                let Some(parent) = operand.parent_element() else {
                    continue;
                };
                if specification
                    && parent.has_tag_name("apply")
                    && parent.first_element_child() == Some(ci)
                    && let Some(target) = ci.text().map(str::trim)
                {
                    for (i, arg) in parent
                        .children()
                        .filter(Node::is_element)
                        .skip(1)
                        .enumerate()
                    {
                        let value = result_node(arg);
                        let forwarded = if value.has_tag_name((MATHML_NS, "ci"))
                            && let Some(&j) = value.text().and_then(|s| args.get(s.trim()))
                        {
                            callers.entry((target, i)).or_default().push((name, j));
                            Forwarded::Argument(j)
                        } else {
                            Forwarded::Value(result_kind(value))
                        };
                        if parent == result {
                            projections.insert((name, i), forwarded);
                        }
                    }
                    continue;
                }
                let Some(slot) = ci
                    .text()
                    .and_then(|s| args.get(s.trim()))
                    .and_then(|&i| signature.get_mut(i))
                else {
                    continue;
                };
                if parent.has_tag_name("piece") && parent.first_element_child() != Some(operand) {
                    *slot = Boolean;
                } else if parent.has_tag_name("apply")
                    && let Some(op) = parent.first_element_child()
                {
                    match op.tag_name().name() {
                        "and" | "or" | "xor" | "not" => *slot = Boolean,
                        "ci" | "csymbol" | "eq" | "neq" | "lt" | "leq" | "gt" | "geq" => {}
                        _ => *slot = Number,
                    }
                }
            }
            if specification {
                for (i, &kind) in signature.iter().enumerate() {
                    if kind != Unknown {
                        work.push(((name, i), kind));
                    }
                }
            }
            returns.signatures.insert(name, signature);
            if result.has_tag_name("ci")
                && let Some(i) = result.text().and_then(|s| args.get(s.trim()))
            {
                returns.projections.insert(name, *i);
            }
            if result.has_tag_name("apply")
                && let Some(op) = result
                    .first_element_child()
                    .filter(|n| n.has_tag_name("ci"))
                && let Some(target) = op.text()
            {
                forwards.insert(name, target.trim());
                continue;
            }
            let kind = result_kind(result);
            returns.kinds.insert(name, kind);
        }
        // Propagate known types once per slot, including forward references.
        // Cycles without a known type stay unknown for the dependency checker.
        while let Some((slot, kind)) = work.pop() {
            for &(name, i) in callers.get(&slot).into_iter().flatten() {
                if let Some(arg) = returns.signatures.get_mut(name).and_then(|s| s.get_mut(i))
                    && *arg == Unknown
                {
                    *arg = kind;
                    work.push(((name, i), kind));
                }
            }
        }
        let mut path = Vec::new();
        for start in forwards.keys().copied().collect::<Vec<_>>() {
            if returns.kinds.contains_key(start) {
                continue;
            }
            let mut cursor = start;
            while let Some(next) = forwards.remove(cursor) {
                path.push(cursor);
                cursor = next;
            }
            let mut result = returns.kinds.get(cursor).copied().unwrap_or(Unknown);
            let mut projected = returns.projections.get(cursor).copied();
            for name in path.drain(..).rev() {
                projected = match projected.and_then(|i| projections.get(&(name, i))) {
                    Some(&Forwarded::Argument(i)) => {
                        returns.projections.insert(name, i);
                        Some(i)
                    }
                    Some(&Forwarded::Value(kind)) => {
                        result = kind;
                        None
                    }
                    None => None,
                };
                returns.kinds.insert(name, result);
            }
        }
        returns
    }
}

struct Math<'a> {
    returns: &'a Returns<'a>,
    v1: bool,
    extended: bool,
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

fn bare_text(node: Node) -> bool {
    node.children()
        .any(|n| n.is_text() && n.text().is_some_and(|s| !s.trim().is_empty()))
}

impl Math<'_> {
    fn attributes(&mut self, node: Node) {
        let tag = node.tag_name().name();
        if self.report.options.specification
            && matches!(
                tag,
                "math"
                    | "apply"
                    | "lambda"
                    | "piecewise"
                    | "piece"
                    | "otherwise"
                    | "semantics"
                    | "bvar"
                    | "degree"
                    | "logbase"
            )
            && bare_text(node)
        {
            self.report.error(
                node,
                10201,
                format!("Unexpected character data in <{tag}>."),
            );
        }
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
        let symbol = url.strip_prefix("http://www.sbml.org/sbml/symbols/");
        if self.function && matches!(symbol, Some("time" | "avogadro" | "delay" | "rateOf")) {
            self.report.error(
                node,
                20304,
                "Core csymbols must be passed to a function as arguments.",
            );
            if symbol == Some("time") {
                self.report.error(
                    node,
                    99301,
                    "Time is not available in a function definition.",
                );
            }
            return None;
        }
        match symbol {
            Some("delay") => Some("delay"),
            Some("rateOf") if !self.v1 || self.extended || !self.report.options.specification => {
                Some("rateOf")
            }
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
            Some(s)
                if s.starts_with("distrib/")
                    && distributions::operator(node)
                        .is_some_and(|name| distributions::valid_arity(name, 0).is_some()) =>
            {
                if !operator && self.report.options.mathml_consistency {
                    self.report
                        .error(node, 1510210, "A distribution requires arguments.");
                }
                None
            }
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
                if self.report.options.specification {
                    self.report
                        .error(node, 10218, "An apply expression needs an operator.");
                }
                return InvalidNumber;
            };
            if self.report.options.specification && op.tag_name().namespace() != Some(MATHML_NS) {
                self.report
                    .error(op, 10201, "Expected an operator in the MathML namespace.");
            }
            self.attributes(op);
            if op.has_tag_name("ci") && (op.text().is_none() || op.first_element_child().is_some())
            {
                self.report
                    .error(op, 10201, "Expected a function identifier in ci.");
            } else if self.report.options.specification
                && arity(op.tag_name().name(), 0).is_some()
                && (op.first_element_child().is_some() || bare_text(op))
            {
                self.report
                    .error(op, 10218, "Operands must follow the operator inside apply.");
            }
            if op.has_tag_name("apply") && self.report.options.specification {
                self.report.error(
                    op,
                    10202,
                    "The result of an application cannot serve as an operator.",
                );
            }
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
                    && !self.extended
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
        let function = op
            .has_tag_name("ci")
            .then(|| op.text().unwrap_or_default().trim());
        let signature = function.and_then(|id| self.returns.signatures.get(id));
        let projection = function.and_then(|id| self.returns.projections.get(id));
        let mut projected = Unknown;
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
                if projection == Some(&(count - 1)) {
                    projected = kind;
                }
                match (signature.and_then(|args| args.get(count - 1)), kind) {
                    (Some(Boolean), Number) => self.report.error(
                        arg,
                        10209,
                        "The function uses this parameter as a Boolean.",
                    ),
                    (Some(Number), Boolean) => self.report.error(
                        arg,
                        10210,
                        "The function uses this parameter as a number.",
                    ),
                    _ => {}
                }
                if logical
                    && kind == Number
                    && (self.report.options.specification
                        || !arg
                            .first_element_child()
                            .is_some_and(|op| arg.has_tag_name("apply") && op.has_tag_name("ci")))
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
                } else if name.is_some()
                    && !logical
                    && !relational
                    && kind == Boolean
                    && !(self.extended && matches!(name, Some("min" | "max" | "rem" | "quotient")))
                {
                    self.report
                        .error(arg, 10210, "Arithmetic operators require numeric operands.");
                    arithmetic_mismatch = true;
                }
            }
            // An untyped lambda argument does not constrain later operands.
            if count == 1 || (self.report.options.specification && first == Unknown) {
                first = kind;
            }
        }
        let Some(name) = name else {
            if let Some(distribution) = distributions::operator(op)
                && let Some(valid) = distributions::valid_arity(distribution, count)
            {
                if !valid && self.report.options.mathml_consistency {
                    self.report.error(
                        node,
                        1510210,
                        format!("Incorrect number of arguments for {distribution}: {count}."),
                    );
                }
                return Number;
            }
            if self.v1 && op.has_tag_name("ci") {
                if self.report.options.specification && projection.is_some() {
                    return projected;
                }
                return self
                    .returns
                    .kinds
                    .get(op.text().unwrap_or_default().trim())
                    .copied()
                    .unwrap_or(Unknown);
            }
            return Unknown;
        };
        let invalid_qualifier = self.report.options.specification
            && matches!(name, "root" | "log")
            && op.next_sibling_element().is_some_and(|first| {
                (count == 2)
                    != first.has_tag_name(if name == "root" { "degree" } else { "logbase" })
            });
        let wrong_count = arity(name, count) == Some(false) || invalid_qualifier;
        if invalid_derivative {
            self.report
                .error(node, 10218, "rateOf requires one symbol as its operand.");
        } else if wrong_count {
            let package =
                self.extended && matches!(name, "quotient" | "implies" | "rem" | "rateOf");
            if self.report.options.mathml_consistency {
                self.report.error(
                    node,
                    if package { 1410218 } else { 10218 },
                    format!("Incorrect number of arguments for {name}: {count}."),
                );
            }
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
            if self.report.options.specification && part.tag_name().namespace() != Some(MATHML_NS) {
                self.report
                    .error(part, 10201, "Expected a MathML piecewise branch.");
            }
            let piece = match part.tag_name().name() {
                "piece" => true,
                "otherwise" => false,
                _ => {
                    if self.report.options.specification {
                        self.report.error(
                            part,
                            10202,
                            "Expected a piece or otherwise in piecewise.",
                        );
                    }
                    continue;
                }
            };
            if self.report.options.specification && otherwise {
                self.report
                    .error(part, 10218, "No branch can follow otherwise.");
            }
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
                if first.is_none() || (self.report.options.specification && first == Some(Unknown))
                {
                    first = Some(k);
                }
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
        if self.report.options.specification
            && matches!(
                node.tag_name().name(),
                "true" | "false" | "pi" | "exponentiale" | "infinity" | "notanumber"
            )
            && node.children().any(|n| {
                n.is_element() || n.is_text() && n.text().is_some_and(|s| !s.trim().is_empty())
            })
        {
            self.report
                .error(node, 10218, "A MathML constant takes no arguments.");
        }
        if self.report.options.specification && node.tag_name().namespace() != Some(MATHML_NS) {
            self.report.error(
                node,
                10201,
                "All mathematical expressions require the MathML namespace.",
            );
            return Unknown;
        }
        match node.tag_name().name() {
            "apply" => self.apply(node, depth),
            "piecewise" => self.piecewise(node, depth),
            "semantics" | "degree" | "logbase" => {
                if self.report.options.specification && !node.has_tag_name("semantics") {
                    let parent_op = if node.has_tag_name("degree") {
                        "root"
                    } else {
                        "log"
                    };
                    if node.children().filter(Node::is_element).count() != 1
                        || !node
                            .prev_sibling_element()
                            .is_some_and(|n| n.has_tag_name(parent_op))
                    {
                        self.report.error(
                            node,
                            10218,
                            "Misplaced or malformed degree or logbase qualifier.",
                        );
                    }
                }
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
                let top_level = self.function
                    && (depth == 0
                        || depth == 1
                            && node
                                .parent_element()
                                .is_some_and(|p| p.has_tag_name("semantics")));
                if !top_level
                    && (self.report.options.specification || node.first_element_child().is_some())
                {
                    self.report
                        .error(node, 10208, "A lambda belongs in a function definition.");
                }
                let mut body = None;
                for child in node.children().filter(Node::is_element) {
                    if child.has_tag_name("bvar") {
                        if self.report.options.specification {
                            self.attributes(child);
                            if child.tag_name().namespace() != Some(MATHML_NS) {
                                self.report.error(
                                    child,
                                    10201,
                                    "Expected a MathML bound variable.",
                                );
                            }
                            if let Some(name) = child.first_element_child() {
                                self.attributes(name);
                            }
                        }
                        let valid = child.first_element_child().is_some_and(|n| {
                            n.has_tag_name((MATHML_NS, "ci"))
                                && n.next_sibling_element().is_none()
                                && n.first_element_child().is_none()
                                && n.text().is_some_and(|s| !s.trim().is_empty())
                        });
                        if !valid && !self.v1 && self.report.options.specification {
                            self.report.error(
                                child,
                                20308,
                                "A bound variable must contain exactly one ci identifier.",
                            );
                        } else if !valid {
                            self.report.error(
                                child,
                                99304,
                                "A bound variable must be an identifier.",
                            );
                        }
                        if body.is_some() && self.report.options.specification {
                            self.report.error(
                                child,
                                10218,
                                "A lambda's bound variables precede its body.",
                            );
                        }
                    } else {
                        if body.is_some() && self.report.options.specification {
                            self.report.error(
                                child,
                                10218,
                                "A lambda must contain exactly one body.",
                            );
                        }
                        body = Some(child);
                    }
                }
                if let Some(child) = body {
                    let result = self.expression(child, depth + 1);
                    if top_level && (result == InvalidNumber || child.has_tag_name("lambda")) {
                        self.report.error(
                            child,
                            20305,
                            "A function must return a numeric or Boolean expression.",
                        );
                    }
                } else {
                    self.report.error(
                        node,
                        if self.report.options.specification || node.first_element_child().is_some()
                        {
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
        if report.options.specification {
            report.error(math, 10201, "A MathML container must hold an expression.");
        } else if math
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
        if report.options.specification {
            report.error(
                body,
                10201,
                "The top-level expression requires the MathML namespace.",
            );
        }
        return;
    }
    if v1
        && matches!(owner, "constraint" | "trigger")
        && body.has_tag_name("lambda")
        && !report.options.specification
    {
        check_type(body, owner, Number, report);
        return;
    }
    let mut checker = Math {
        returns,
        v1,
        extended: v1 && distributions::extended(math),
        function: owner == "functionDefinition",
        report,
    };
    if checker.report.options.specification {
        checker.attributes(math);
    }
    let kind = checker.expression(body, 0);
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
