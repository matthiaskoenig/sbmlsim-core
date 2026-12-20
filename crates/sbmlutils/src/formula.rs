//! SBML Level 3 infix authoring. See FORMULA.md for the grammar and limits.
//! Keep integer, e-notation, rational and unit attributes intact. The simulator
//! expression tree represents all these as doubles and cannot round-trip them.
use crate::{Error, Result, valid_sid};
use sbmlsim_sbml::math::MATHML_NS;
use std::collections::HashSet;
use std::fmt::Write;

const MAX_BYTES: usize = 64 * 1024;
const MAX_OUTPUT: usize = 1024 * 1024;
const MAX_DEPTH: usize = 96;

/// Names are case sensitive. Only function definitions override builtin calls.
#[derive(Debug, Default)]
pub struct Scope {
    symbols: HashSet<String>,
    functions: HashSet<String>,
}

/// Convert text to standalone MathML using the Level 3 Version 2 namespace.
pub fn mathml(infix: &str, symbols: &[String]) -> Result<String> {
    Scope::new(symbols, &[]).mathml(infix, &[], None, 2)
}

impl Scope {
    /// Index the model's variable and function identifiers once.
    pub fn new(symbols: &[String], functions: &[String]) -> Self {
        Self::from_names(symbols.iter().cloned(), functions.iter().cloned())
    }

    pub(crate) fn from_names(
        symbols: impl IntoIterator<Item = String>,
        functions: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            symbols: symbols.into_iter().collect(),
            functions: functions.into_iter().collect(),
        }
    }

    /// Parse a formula in a reaction's local scope or a function's argument
    /// scope. Supplying arguments wraps the expression in a MathML lambda.
    pub fn mathml(
        &self,
        infix: &str,
        locals: &[String],
        arguments: Option<&[String]>,
        version: u8,
    ) -> Result<String> {
        if !matches!(version, 1 | 2) {
            return Err(Error::Unsupported("expected Level 3 Version 1 or 2".into()));
        }
        if infix.len() > MAX_BYTES {
            return Err(Error::Limit("formula exceeds 64 KiB".into()));
        }
        let mut p = Parser {
            tokens: lex(infix)?,
            at: 0,
            scope: self,
            locals: locals.iter().map(String::as_str).collect(),
            bound: Vec::new(),
            nodes: Vec::new(),
            units: false,
        };
        if let Some(args) = arguments {
            if args.iter().any(|a| !valid_sid(a)) {
                return Err(Error::Request("invalid argument identifier".into()));
            }
            p.locals.extend(args.iter().map(String::as_str));
        }
        let mut root = p.expr(0, 0)?;
        if p.peek() != "" {
            return Err(p.invalid("unexpected trailing token"));
        }
        if let Some(args) = arguments
            && p.nodes[root].op() == "lambda"
            && !args.is_empty()
        {
            return Err(Error::Request(
                "supply a lambda without separate arguments".into(),
            ));
        }
        if let Some(args) = arguments
            && p.nodes[root].op() != "lambda"
        {
            let mut ids = Vec::new();
            for a in args {
                ids.push(p.symbol(a));
            }
            ids.push(root);
            root = p.node("lambda", ids);
        }
        let mut output = format!("<math xmlns=\"{MATHML_NS}\"");
        if p.units {
            write!(
                output,
                " xmlns:sbml=\"http://www.sbml.org/sbml/level3/version{version}/core\""
            )
            .unwrap();
        }
        output.push('>');
        p.emit(root, 0, &mut output)?;
        output.push_str("</math>");
        Ok(output)
    }
}

fn name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}
fn digits(input: &[u8], mut at: usize) -> usize {
    while input.get(at).is_some_and(u8::is_ascii_digit) {
        at += 1;
    }
    at
}

fn rational(input: &[u8], start: usize) -> Option<usize> {
    let mut at = start + 1;
    for end in *b"/)" {
        if input.get(at) == Some(&b'-') {
            at += 1;
        }
        let next = digits(input, at);
        if next == at || input.get(next) != Some(&end) {
            return None;
        }
        at = next + 1;
    }
    Some(at)
}

// Borrow lexemes directly from the input. Only ASCII SIds, literal numbers
// and fixed operators can reach the writer, never untrusted markup.
fn lex(s: &str) -> Result<Vec<&str>> {
    let b = s.as_bytes();
    let mut at = 0;
    let mut tokens = Vec::new();
    while at < b.len() {
        let start = at;
        match b[at] {
            c if c.is_ascii_whitespace() => {
                at += 1;
                continue;
            }
            c if name_start(c) => {
                at += 1;
                while b
                    .get(at)
                    .is_some_and(|&c| name_start(c) || c.is_ascii_digit())
                {
                    at += 1;
                }
            }
            b'0'..=b'9' | b'.' => {
                at = digits(b, at);
                if b.get(at) == Some(&b'.') {
                    at = digits(b, at + 1);
                    if at == start + 1 {
                        return Err(Error::Request("expected decimal digits".into()));
                    }
                }
                if matches!(b.get(at), Some(b'e' | b'E')) {
                    let exp = at + 1 + usize::from(matches!(b.get(at + 1), Some(b'+' | b'-')));
                    let end = digits(b, exp);
                    if end > exp {
                        at = end;
                    }
                }
            }
            b'(' => at = rational(b, start).unwrap_or(start + 1),
            _ if matches!(
                b.get(at..at + 2),
                Some(b"<=" | b">=" | b"==" | b"!=" | b"<>" | b"&&" | b"||")
            ) =>
            {
                at += 2
            }
            b'+' | b'-' | b'*' | b'/' | b'^' | b'%' | b')' | b',' | b'<' | b'>' | b'!' => at += 1,
            _ => {
                return Err(Error::Request(format!(
                    "invalid formula token at byte {start}"
                )));
            }
        }
        tokens.push(&s[start..at]);
    }
    Ok(tokens)
}

fn binary(token: &str) -> Option<(&'static str, u8)> {
    Some(match token {
        "||" => ("or", 1),
        "&&" => ("and", 1),
        "==" => ("eq", 2),
        "!=" | "<>" => ("neq", 2),
        "<" => ("lt", 2),
        ">" => ("gt", 2),
        "<=" => ("leq", 2),
        ">=" => ("geq", 2),
        "+" => ("plus", 3),
        "-" => ("minus", 3),
        "*" => ("times", 4),
        "/" => ("divide", 4),
        "%" => ("modulo", 4),
        "^" => ("power", 6),
        _ => return None,
    })
}

fn csymbol(url: &str, label: &str) -> String {
    format!(
        "<csymbol encoding=\"text\" definitionURL=\"http://www.sbml.org/sbml/symbols/{url}\"> {label} </csymbol>"
    )
}

// Nodes are in a flat arena so even a chain of thousands of operators drops
// without recursion. Repeated operands of modulo and comparisons share nodes.
type Id = usize;
enum Head {
    Leaf(String),
    Apply(String),
    Call(String),
    Special(String),
}
struct Expr {
    head: Head,
    args: Vec<Id>,
}
impl Expr {
    fn op(&self) -> &str {
        if let Head::Apply(name) = &self.head {
            name
        } else {
            ""
        }
    }
}
struct Parser<'a> {
    tokens: Vec<&'a str>,
    at: usize,
    scope: &'a Scope,
    locals: HashSet<&'a str>,
    bound: Vec<&'a str>,
    nodes: Vec<Expr>,
    units: bool,
}
impl<'a> Parser<'a> {
    fn peek(&self) -> &'a str {
        self.tokens.get(self.at).copied().unwrap_or("")
    }
    fn take(&mut self, expected: &str) -> bool {
        if self.peek() != expected {
            return false;
        }
        self.at += 1;
        true
    }
    fn invalid(&self, msg: &str) -> Error {
        Error::Request(format!("formula token {}: {msg}", self.at + 1))
    }
    fn push(&mut self, head: Head, args: Vec<Id>) -> Id {
        let id = self.nodes.len();
        self.nodes.push(Expr { head, args });
        id
    }
    fn node(&mut self, op: &str, args: Vec<Id>) -> Id {
        self.push(Head::Apply(op.to_owned()), args)
    }
    fn leaf(&mut self, xml: String) -> Id {
        self.push(Head::Leaf(xml), Vec::new())
    }
    fn symbol(&mut self, name: &str) -> Id {
        self.leaf(format!("<ci> {name} </ci>"))
    }
    fn name(&mut self, name: &str) -> Id {
        if self.scope.symbols.contains(name)
            || self.locals.contains(name)
            || self.bound.contains(&name)
        {
            return self.symbol(name);
        }
        let key = name.to_ascii_lowercase();
        self.leaf(match key.as_str() {
            "pi" | "true" | "false" | "exponentiale" => format!("<{key}/>"),
            "time" | "avogadro" => csymbol(&key, name),
            "inf" | "infinity" => "<infinity/>".into(),
            "nan" | "notanumber" => "<notanumber/>".into(),
            _ => return self.symbol(name),
        })
    }

    fn number(&mut self, text: &str) -> Result<Id> {
        let mut xml = String::from("<cn");
        if self
            .peek()
            .as_bytes()
            .first()
            .is_some_and(|&c| name_start(c))
        {
            self.units = true;
            write!(xml, " sbml:units=\"{}\"", self.peek()).unwrap();
            self.at += 1;
        }
        if text.starts_with('(') {
            let (n, d) = text[1..text.len() - 1].split_once('/').unwrap();
            let n = n
                .parse::<i64>()
                .map_err(|_| self.invalid("rational numerator out of range"))?;
            let d = d
                .parse::<i64>()
                .map_err(|_| self.invalid("rational denominator out of range"))?;
            if d == 0 {
                return Ok(self.leaf(
                    match n.cmp(&0) {
                        std::cmp::Ordering::Less => "<apply><minus/><infinity/></apply>",
                        std::cmp::Ordering::Equal => "<notanumber/>",
                        std::cmp::Ordering::Greater => "<infinity/>",
                    }
                    .into(),
                ));
            }
            write!(xml, " type=\"rational\"> {n} <sep/> {d} </cn>").unwrap();
        } else if let Some((mantissa, exponent)) = text.split_once(['e', 'E']) {
            let exp = exponent
                .parse::<i32>()
                .map_err(|_| self.invalid("invalid exponent"))?;
            if !text.parse::<f64>().is_ok_and(f64::is_finite) {
                return Err(self.invalid("non-finite literal"));
            }
            write!(xml, " type=\"e-notation\"> {mantissa} <sep/> {exp} </cn>").unwrap();
        } else if text.contains('.') {
            if !text.parse::<f64>().is_ok_and(f64::is_finite) {
                return Err(self.invalid("non-finite literal"));
            }
            write!(xml, "> {text} </cn>").unwrap();
        } else {
            let n = text
                .parse::<i64>()
                .map_err(|_| self.invalid("integer out of range"))?;
            write!(xml, " type=\"integer\"> {n} </cn>").unwrap();
        }
        Ok(self.leaf(xml))
    }

    fn expr(&mut self, min: u8, depth: usize) -> Result<Id> {
        if depth > MAX_DEPTH {
            return Err(Error::Limit("formula nesting limit".into()));
        }
        let t = self.peek();
        let mut left = if self.take("(") {
            let value = self.expr(0, depth + 1)?;
            if !self.take(")") {
                return Err(self.invalid("missing closing parenthesis"));
            }
            value
        } else if matches!(t, "+" | "-" | "!") {
            self.at += 1;
            let value = self.expr(5, depth + 1)?;
            if t == "+" {
                value
            } else {
                self.node(if t == "-" { "minus" } else { "not" }, vec![value])
            }
        } else if t.as_bytes().first().is_some_and(|&c| name_start(c)) {
            self.at += 1;
            if self.take("(") {
                self.call(t, depth + 1)?
            } else {
                self.name(t)
            }
        } else if matches!(t.as_bytes().first(), Some(b'0'..=b'9' | b'.' | b'(')) {
            self.at += 1;
            self.number(t)?
        } else {
            return Err(self.invalid("expected expression"));
        };
        while let Some((op, prec)) = binary(self.peek()) {
            if prec < min {
                break;
            }
            self.at += 1;
            let right = self.expr(prec + u8::from(op != "power"), depth + 1)?;
            left = self.combine(op, prec, left, right);
        }
        Ok(left)
    }

    fn combine(&mut self, op: &str, prec: u8, left: Id, right: Id) -> Id {
        if prec == 2 {
            let last = if self.nodes[left].op() == "and" {
                self.nodes[left].args.last().copied().unwrap_or(left)
            } else {
                left
            };
            let prev = &self.nodes[last];
            if matches!(prev.op(), "gt" | "geq" | "lt" | "leq" | "eq" | "neq") {
                if prev.op() == op && op != "neq" {
                    self.nodes[last].args.push(right);
                    return left;
                }
                let edge = self.node(op, vec![*prev.args.last().unwrap(), right]);
                if last != left {
                    self.nodes[left].args.push(edge);
                    return left;
                }
                return self.node("and", vec![left, edge]);
            }
        }
        if matches!(op, "plus" | "times" | "and" | "or") {
            if self.nodes[left].op() == op {
                self.nodes[left].args.push(right);
                return left;
            }
            if matches!(op, "plus" | "times") && self.nodes[right].op() == op {
                self.nodes[right].args.insert(0, left);
                return right;
            }
        }
        if op == "modulo" {
            let zero = self.leaf("<cn type=\"integer\"> 0 </cn>".into());
            let neg_left = self.node("lt", vec![left, zero]);
            let neg_right = self.node("lt", vec![right, zero]);
            let condition = self.node("xor", vec![neg_left, neg_right]);
            let div = self.node("divide", vec![left, right]);
            let [negative, positive] = ["ceiling", "floor"].map(|op| {
                let rounded = self.node(op, vec![div]);
                let multiple = self.node("times", vec![right, rounded]);
                self.node("minus", vec![left, multiple])
            });
            return self.node("piecewise", vec![negative, condition, positive]);
        }
        self.node(op, vec![left, right])
    }

    fn call(&mut self, name: &'a str, depth: usize) -> Result<Id> {
        let custom = self.scope.functions.contains(name);
        let mut key = name.to_ascii_lowercase();
        let mut args = Vec::new();
        let bound_start = self.bound.len();
        if !self.take(")") {
            loop {
                if !custom
                    && key == "lambda"
                    && self.tokens.get(self.at + 1) == Some(&",")
                    && valid_sid(self.peek())
                {
                    let parameter = self.peek();
                    self.bound.push(parameter);
                    args.push(self.symbol(parameter));
                    self.at += 1;
                } else {
                    args.push(self.expr(0, depth)?);
                }
                if self.take(")") {
                    break;
                }
                if !self.take(",") {
                    return Err(self.invalid("expected comma or closing parenthesis"));
                }
            }
        }
        self.bound.truncate(bound_start);
        if custom {
            return Ok(self.push(Head::Call(name.into()), args));
        }
        let n = args.len();
        let wrong = || Error::Request(format!("invalid argument count for {name}: {n}"));
        let canonical = match key.as_str() {
            "acos" => "arccos",
            "asin" => "arcsin",
            "atan" => "arctan",
            "acot" => "arccot",
            "acsc" => "arccsc",
            "asec" => "arcsec",
            "acosh" => "arccosh",
            "asinh" => "arcsinh",
            "atanh" => "arctanh",
            "acoth" => "arccoth",
            "acsch" => "arccsch",
            "asech" => "arcsech",
            "pow" => "power",
            "ceil" => "ceiling",
            _ => key.as_str(),
        };
        let ok = match canonical {
            "sqrt" | "sqr" | "log10" | "abs" | "arccos" | "arccosh" | "arccot" | "arccoth"
            | "arccsc" | "arccsch" | "arcsec" | "arcsech" | "arcsin" | "arcsinh" | "arctan"
            | "arctanh" | "cos" | "cosh" | "cot" | "coth" | "csc" | "csch" | "sec" | "sech"
            | "sin" | "sinh" | "tan" | "tanh" | "ceiling" | "exp" | "floor" | "ln" | "not"
            | "factorial" => n == 1,
            "divide" | "power" | "neq" | "quotient" | "rem" | "implies" => n == 2,
            "eq" | "lt" | "gt" | "geq" | "leq" => n >= 2,
            "minus" | "log" | "root" => matches!(n, 1 | 2),
            "plus" | "times" | "and" | "or" | "xor" | "min" | "max" => true,
            "piecewise" | "lambda" => n > 0,
            "delay" | "rateof" => {
                let url = if key == "delay" {
                    if n != 2 {
                        return Err(wrong());
                    }
                    "delay"
                } else {
                    if n != 1 {
                        return Err(wrong());
                    }
                    if !matches!(&self.nodes[args[0]].head,Head::Leaf(t) if t.starts_with("<ci>")) {
                        return Err(self.invalid("rateOf requires a variable"));
                    }
                    "rateOf"
                };
                return Ok(self.push(Head::Special(csymbol(url, name)), args));
            }
            "normal" | "uniform" | "bernoulli" | "binomial" | "cauchy" | "chisquare"
            | "exponential" | "gamma" | "laplace" | "lognormal" | "poisson" | "rayleigh" => {
                let valid = match canonical {
                    "bernoulli" => n == 1,
                    "uniform" => n == 2,
                    "cauchy" | "laplace" => matches!(n, 1 | 2 | 4),
                    "exponential" | "poisson" | "rayleigh" | "chisquare" => matches!(n, 1 | 3),
                    _ => matches!(n, 2 | 4),
                };
                if !valid {
                    return Err(wrong());
                }
                return Ok(self.push(
                    Head::Special(csymbol(&format!("distrib/{key}"), name)),
                    args,
                ));
            }
            _ => return Ok(self.push(Head::Call(name.into()), args)),
        };
        if !ok {
            return Err(wrong());
        }
        match canonical {
            "log" | "log10" if n == 1 => {
                args.insert(0, self.leaf("<cn type=\"integer\"> 10 </cn>".into()));
                key = "log".into();
            }
            "sqrt" => {
                args.insert(0, self.leaf("<cn type=\"integer\"> 2 </cn>".into()));
                key = "root".into();
            }
            "sqr" => {
                args.push(self.leaf("<cn type=\"integer\"> 2 </cn>".into()));
                key = "power".into();
            }
            _ => return Ok(self.node(canonical, args)),
        }
        Ok(self.node(&key, args))
    }

    fn emit(&self, id: Id, depth: usize, out: &mut String) -> Result<()> {
        if depth > MAX_DEPTH || out.len() > MAX_OUTPUT {
            return Err(Error::Limit("MathML expansion limit".into()));
        }
        let expr = &self.nodes[id];
        let op = expr.op();
        let mut args = expr.args.as_slice();
        match op {
            "lambda" => {
                out.push_str("<lambda>");
                let (body, params) = args.split_last().unwrap();
                for &p in params {
                    out.push_str("<bvar>");
                    self.emit(p, depth + 1, out)?;
                    out.push_str("</bvar>");
                }
                self.emit(*body, depth + 1, out)?;
                out.push_str("</lambda>");
            }
            "piecewise" => {
                out.push_str("<piecewise>");
                for piece in args.chunks(2) {
                    let tag = if piece.len() == 2 {
                        "piece"
                    } else {
                        "otherwise"
                    };
                    write!(out, "<{tag}>").unwrap();
                    for &arg in piece {
                        self.emit(arg, depth + 1, out)?;
                    }
                    write!(out, "</{tag}>").unwrap();
                }
                out.push_str("</piecewise>");
            }
            _ => {
                if let Head::Leaf(xml) = &expr.head {
                    out.push_str(xml);
                } else {
                    out.push_str("<apply>");
                    match &expr.head {
                        Head::Apply(name) => write!(out, "<{name}/>").unwrap(),
                        Head::Call(name) => write!(out, "<ci> {name} </ci>").unwrap(),
                        Head::Special(xml) => out.push_str(xml),
                        Head::Leaf(_) => unreachable!(),
                    }
                    if matches!(op, "log" | "root") && args.len() == 2 {
                        let tag = if op == "root" { "degree" } else { "logbase" };
                        write!(out, "<{tag}>").unwrap();
                        self.emit(args[0], depth + 1, out)?;
                        write!(out, "</{tag}>").unwrap();
                        args = &args[1..];
                    }
                    for &arg in args {
                        self.emit(arg, depth + 1, out)?;
                    }
                    out.push_str("</apply>");
                }
            }
        }
        if out.len() > MAX_OUTPUT {
            return Err(Error::Limit("MathML exceeds 1 MiB".into()));
        }
        Ok(())
    }
}

/// Format a MathML expression for editing. Keep the original fragment for
/// serialization since display strings do not preserve every numeric type.
pub fn infix(xml: &str) -> Result<String> {
    if xml.len() > crate::MAX_INPUT {
        return Err(Error::Limit("MathML exceeds input limit".into()));
    }
    display_formula(sbmlsim_reader::read_math(xml))
}

pub(crate) fn infix_node(node: roxmltree::Node) -> Result<String> {
    display_formula(sbmlsim_reader::read_math_node(node))
}

fn display_formula(
    result: std::result::Result<Option<sbmlsim_document::Ast>, sbmlsim_reader::ReadError>,
) -> Result<String> {
    let ast = result
        .map_err(|e| Error::Invalid(e.to_string()))?
        .ok_or_else(|| Error::Invalid("empty MathML expression".into()))?;
    sbmlsim_document::formatting::formula(&ast).map_err(|e| Error::Unsupported(e.to_string()))
}
