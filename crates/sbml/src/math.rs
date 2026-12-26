//! The MathML of SBML Level 3 Version 2.
//!
//! Representation notes: n-ary operators keep all arguments in the written order (no folding or
//! reassociation); `minus` has one (negation) or two arguments; `log` has `[x]` (base 10) or
//! `[base, x]`; `root` has `[x]` (degree 2) or `[degree, x]`; `delay` and `rateOf` in operator
//! position are [`Op::Delay`] and [`Op::RateOf`], while the csymbols alone are
//! [`Node::CsymbolDelay`] and [`Node::CsymbolRateOf`]; a `ci` in operator position is
//! [`Op::Function`]; `semantics` is its first child without the annotations.

use crate::ReadError;
use roxmltree::Node as X;

/// The MathML namespace.
pub const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

pub(crate) const TIME_URL: &str = "http://www.sbml.org/sbml/symbols/time";
const AVOGADRO_URL: &str = "http://www.sbml.org/sbml/symbols/avogadro";
pub(crate) const DELAY_URL: &str = "http://www.sbml.org/sbml/symbols/delay";
pub(crate) const RATEOF_URL: &str = "http://www.sbml.org/sbml/symbols/rateOf";
/// The prefix of the `definitionURL` of a csymbol of a distribution of the SBML package
/// distrib, followed by the name of the distribution (`uniform`, `normal`).
pub const DISTRIB_URL_PREFIX: &str = "http://www.sbml.org/sbml/symbols/distrib/";

/// A distribution of the SBML package distrib which the compiler draws from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distrib {
    /// `uniform(a, b)`.
    Uniform,
    /// `normal(mean, sd)` and its truncated form `normal(mean, sd, lower, upper)`.
    Normal,
    /// `lognormal(m, s)` and `lognormal(m, s, lower, upper)`, `m` and `s` the mean and the
    /// standard deviation of the natural logarithm.
    LogNormal,
    /// `exponential(rate)` and `exponential(rate, lower, upper)`.
    Exponential,
    /// `gamma(shape, scale)` and `gamma(shape, scale, lower, upper)`.
    Gamma,
    /// `chisquare(degrees of freedom)` and `chisquare(degrees of freedom, lower, upper)`.
    ChiSquare,
    /// `cauchy(scale)` of the location zero, `cauchy(location, scale)` and
    /// `cauchy(location, scale, lower, upper)`.
    Cauchy,
    /// `laplace(scale)` of the location zero, `laplace(location, scale)` and
    /// `laplace(location, scale, lower, upper)`.
    Laplace,
    /// `rayleigh(scale)` and `rayleigh(scale, lower, upper)`.
    Rayleigh,
    /// `bernoulli(probability)`: one with the probability, else zero.
    Bernoulli,
    /// `binomial(trials, probability)` and `binomial(trials, probability, lower, upper)`,
    /// both bounds within the truncated form.
    Binomial,
    /// `poisson(rate)` and `poisson(rate, lower, upper)`, both bounds within the truncated
    /// form.
    Poisson,
}

impl Distrib {
    /// The distribution of its name in distrib.
    #[must_use]
    pub fn of_name(name: &str) -> Option<Self> {
        match name {
            "uniform" => Some(Self::Uniform),
            "normal" => Some(Self::Normal),
            "lognormal" => Some(Self::LogNormal),
            "exponential" => Some(Self::Exponential),
            "gamma" => Some(Self::Gamma),
            "chisquare" => Some(Self::ChiSquare),
            "cauchy" => Some(Self::Cauchy),
            "laplace" => Some(Self::Laplace),
            "rayleigh" => Some(Self::Rayleigh),
            "bernoulli" => Some(Self::Bernoulli),
            "binomial" => Some(Self::Binomial),
            "poisson" => Some(Self::Poisson),
            _ => None,
        }
    }

    /// The name of the distribution in distrib.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Uniform => "uniform",
            Self::Normal => "normal",
            Self::LogNormal => "lognormal",
            Self::Exponential => "exponential",
            Self::Gamma => "gamma",
            Self::ChiSquare => "chisquare",
            Self::Cauchy => "cauchy",
            Self::Laplace => "laplace",
            Self::Rayleigh => "rayleigh",
            Self::Bernoulli => "bernoulli",
            Self::Binomial => "binomial",
            Self::Poisson => "poisson",
        }
    }

    /// The numbers of arguments the distribution takes: its own and, where distrib has one, its
    /// truncated form with the lower and the upper bound behind them.
    #[must_use]
    pub const fn arities(self) -> &'static [usize] {
        match self {
            Self::Uniform => &[2],
            Self::Normal | Self::LogNormal | Self::Gamma | Self::Binomial => &[2, 4],
            Self::Exponential | Self::ChiSquare | Self::Rayleigh | Self::Poisson => &[1, 3],
            Self::Cauchy | Self::Laplace => &[1, 2, 4],
            Self::Bernoulli => &[1],
        }
    }
}

/// An operator or function.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum Op {
    Plus,
    Minus,
    Times,
    Divide,
    Power,
    Root,
    Abs,
    Exp,
    Ln,
    Log,
    Floor,
    Ceiling,
    Factorial,
    Sin,
    Cos,
    Tan,
    Sec,
    Csc,
    Cot,
    Sinh,
    Cosh,
    Tanh,
    Sech,
    Csch,
    Coth,
    Arcsin,
    Arccos,
    Arctan,
    Arcsec,
    Arccsc,
    Arccot,
    Arcsinh,
    Arccosh,
    Arctanh,
    Arcsech,
    Arccsch,
    Arccoth,
    Eq,
    Neq,
    Gt,
    Lt,
    Geq,
    Leq,
    And,
    Or,
    Xor,
    Not,
    Implies,
    Max,
    Min,
    Rem,
    Quotient,
    /// The csymbol `delay` applied to its arguments.
    Delay,
    /// The csymbol `rateOf` applied to its argument.
    RateOf,
    /// The csymbol of a distribution of distrib applied to its arguments: a draw.
    Distrib(Distrib),
    /// A user function by its id.
    Function(String),
}

/// A node of a math expression.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs)]
pub enum Node {
    /// A number and the units of SBML level 3 it carries (`sbml:units` of its `<cn>`), which
    /// a conversion to a format that gives every number units needs; the compiler does not
    /// compute with units and ignores them.
    Number {
        /// The value.
        value: f64,
        /// The units, the id of a unit definition or the name of a unit kind.
        units: Option<String>,
    },
    Symbol(String),
    CsymbolTime,
    CsymbolAvogadro,
    CsymbolDelay,
    CsymbolRateOf,
    Apply {
        op: Op,
        args: Vec<Node>,
    },
    Piecewise {
        pieces: Vec<(Node, Node)>,
        otherwise: Option<Box<Node>>,
    },
    Lambda {
        params: Vec<String>,
        body: Box<Node>,
    },
    True,
    False,
    Pi,
    ExponentialE,
    Infinity,
    NotANumber,
    /// The content of a `<math>` element without an element in it (libsbml reads it as a node
    /// of an unknown type, which libroadrunner refuses to compile).
    Empty,
}

impl Node {
    /// A number without units, the number of a document before level 3 and of a formula.
    #[must_use]
    pub const fn number(value: f64) -> Self {
        Self::Number { value, units: None }
    }

    /// The names of the symbols the node reads, in the order of the expression and with every
    /// repetition.
    #[must_use]
    pub fn symbols(&self) -> Vec<&str> {
        let mut names = Vec::new();
        self.collect_symbols(&mut names);
        names
    }

    fn collect_symbols<'a>(&'a self, names: &mut Vec<&'a str>) {
        match self {
            Self::Symbol(name) => names.push(name),
            Self::Apply { args, .. } => {
                for arg in args {
                    arg.collect_symbols(names);
                }
            }
            Self::Piecewise { pieces, otherwise } => {
                for (value, condition) in pieces {
                    value.collect_symbols(names);
                    condition.collect_symbols(names);
                }
                if let Some(otherwise) = otherwise {
                    otherwise.collect_symbols(names);
                }
            }
            Self::Lambda { body, .. } => body.collect_symbols(names),
            _ => {}
        }
    }
}

/// The `definitionURL` of a `csymbol` in a message: the URL, or that it has none.
fn definition_url(url: Option<&str>) -> String {
    match url {
        Some(url) => format!("of the definitionURL {url}"),
        None => "without a definitionURL".to_string(),
    }
}

fn err(message: String) -> ReadError {
    ReadError::Xml(message)
}

fn operator(name: &str) -> Option<Op> {
    Some(match name {
        "plus" => Op::Plus,
        "minus" => Op::Minus,
        "times" => Op::Times,
        "divide" => Op::Divide,
        "power" => Op::Power,
        "root" => Op::Root,
        "abs" => Op::Abs,
        "exp" => Op::Exp,
        "ln" => Op::Ln,
        "log" => Op::Log,
        "floor" => Op::Floor,
        "ceiling" => Op::Ceiling,
        "factorial" => Op::Factorial,
        "sin" => Op::Sin,
        "cos" => Op::Cos,
        "tan" => Op::Tan,
        "sec" => Op::Sec,
        "csc" => Op::Csc,
        "cot" => Op::Cot,
        "sinh" => Op::Sinh,
        "cosh" => Op::Cosh,
        "tanh" => Op::Tanh,
        "sech" => Op::Sech,
        "csch" => Op::Csch,
        "coth" => Op::Coth,
        "arcsin" => Op::Arcsin,
        "arccos" => Op::Arccos,
        "arctan" => Op::Arctan,
        "arcsec" => Op::Arcsec,
        "arccsc" => Op::Arccsc,
        "arccot" => Op::Arccot,
        "arcsinh" => Op::Arcsinh,
        "arccosh" => Op::Arccosh,
        "arctanh" => Op::Arctanh,
        "arcsech" => Op::Arcsech,
        "arccsch" => Op::Arccsch,
        "arccoth" => Op::Arccoth,
        "eq" => Op::Eq,
        "neq" => Op::Neq,
        "gt" => Op::Gt,
        "lt" => Op::Lt,
        "geq" => Op::Geq,
        "leq" => Op::Leq,
        "and" => Op::And,
        "or" => Op::Or,
        "xor" => Op::Xor,
        "not" => Op::Not,
        "implies" => Op::Implies,
        "max" => Op::Max,
        "min" => Op::Min,
        "rem" => Op::Rem,
        "quotient" => Op::Quotient,
        _ => return None,
    })
}

fn elements<'a, 'i>(n: X<'a, 'i>) -> impl Iterator<Item = X<'a, 'i>> {
    n.children().filter(|c| c.is_element())
}

fn text(n: X) -> String {
    n.children()
        .filter(|c| c.is_text())
        .filter_map(|c| c.text())
        .collect::<String>()
        .trim()
        .to_string()
}

fn check_ns(n: X) -> Result<(), ReadError> {
    if n.tag_name().namespace() == Some(MATHML_NS) {
        Ok(())
    } else {
        Err(err(format!(
            "unknown MathML element <{}> (not in the MathML namespace)",
            n.tag_name().name()
        )))
    }
}

/// The deepest nesting of elements a `<math>` element may have below it.
///
/// The reader, the passes of the compiler (which recurse over the expressions: the derivatives
/// of the Jacobian, the optimizer, the code generation) and the drop of an expression use the
/// stack once per level, and the compiler is meant to run in a browser too, where the stack of
/// a wasm module is about 1 MiB (the shadow stack Rust links, V8's native stack). Measured with
/// the compiler built for wasm32-wasip1 in wasmtime with both stacks at 1 MiB: nested binary
/// operators of a state (whose derivatives recurse deepest) exhaust the stack at about 1600
/// levels, nested unary functions at about 1850, nested `piecewise` at about 2000 elements; the
/// limit leaves a margin of 4. The models of the SBML Test Suite and of the benchmark nest at
/// most 10 elements.
pub const MAX_MATH_DEPTH: usize = 400;

/// The depth of the deepest element below `math` (its children are at depth 1), counted
/// without recursion up to `MAX_MATH_DEPTH + 1`.
fn element_depth(math: X) -> usize {
    let mut deepest = 0;
    let mut stack: Vec<(X, usize)> = elements(math).map(|c| (c, 1)).collect();
    while let Some((n, depth)) = stack.pop() {
        deepest = deepest.max(depth);
        if deepest > MAX_MATH_DEPTH {
            break;
        }
        stack.extend(elements(n).map(|c| (c, depth + 1)));
    }
    deepest
}

/// Parse standalone Content MathML or a single expression such as a function's lambda.
///
/// # Errors
/// Returns a read error for malformed XML, unsupported math or excessive nesting.
pub fn parse_mathml(xml: &str) -> Result<Node, ReadError> {
    let document = roxmltree::Document::parse(xml).map_err(|error| err(error.to_string()))?;
    let root = document.root_element();
    check_ns(root)?;
    if root.tag_name().name() == "math" {
        return read_math(root);
    }
    if element_depth(root) >= MAX_MATH_DEPTH {
        return Err(err(format!("MathML exceeds {MAX_MATH_DEPTH} levels")));
    }
    expr(root)
}

/// Reads a `<math>` element: its first element child is the expression. A math nested deeper
/// than [`MAX_MATH_DEPTH`] elements is refused before it is read.
pub(crate) fn read_math(math: X) -> Result<Node, ReadError> {
    if element_depth(math) > MAX_MATH_DEPTH {
        let owner = math.parent_element().map_or(String::new(), |p| {
            let name = ["id", "variable", "symbol"]
                .iter()
                .find_map(|a| p.attribute(*a))
                .map_or(String::new(), |v| format!(" {v}"));
            format!(" of <{}>{name}", p.tag_name().name())
        });
        return Err(err(format!(
            "the math{owner} is nested deeper than {MAX_MATH_DEPTH} elements"
        )));
    }
    match elements(math).next() {
        Some(first) => expr(first),
        None => Ok(Node::Empty),
    }
}

fn number(n: X) -> Result<Node, ReadError> {
    let kind = n.attribute("type").unwrap_or("real");
    // `sbml:units` of level 3, by the name of the attribute and in any namespace: the reader
    // validates nothing, and a document which writes it without the prefix means the same
    let units = n
        .attributes()
        .find(|attribute| attribute.name() == "units")
        .map(|attribute| attribute.value().to_string());
    let value = |value: f64| Node::Number {
        value,
        units: units.clone(),
    };
    let bad = |t: &str| err(format!("invalid number {t:?} in <cn type=\"{kind}\">"));
    let parts = || -> Result<(String, String), ReadError> {
        let mut head = String::new();
        let mut tail = String::new();
        let mut after = false;
        for c in n.children() {
            if c.is_element() && c.tag_name().name() == "sep" {
                after = true;
            } else if let Some(t) = c.text().filter(|_| c.is_text()) {
                if after {
                    tail.push_str(t)
                } else {
                    head.push_str(t)
                }
            }
        }
        if !after {
            return Err(err(format!("<cn type=\"{kind}\"> without <sep/>")));
        }
        Ok((head.trim().to_string(), tail.trim().to_string()))
    };
    let parse = |t: &str| t.parse::<f64>().map_err(|_| bad(t));
    match kind {
        "real" | "integer" => Ok(value(parse(&text(n))?)),
        "e-notation" => {
            let (m, e) = parts()?;
            Ok(value(parse(&format!("{m}e{e}"))?))
        }
        "rational" => {
            let (a, b) = parts()?;
            Ok(value(parse(&a)? / parse(&b)?))
        }
        other => Err(err(format!("unknown <cn> type {other:?}"))),
    }
}

fn expr(n: X) -> Result<Node, ReadError> {
    check_ns(n)?;
    let name = n.tag_name().name();
    match name {
        "cn" => number(n),
        "ci" => Ok(Node::Symbol(text(n))),
        "csymbol" => match n.attribute("definitionURL") {
            Some(TIME_URL) => Ok(Node::CsymbolTime),
            Some(AVOGADRO_URL) => Ok(Node::CsymbolAvogadro),
            Some(DELAY_URL) => Ok(Node::CsymbolDelay),
            Some(RATEOF_URL) => Ok(Node::CsymbolRateOf),
            other => Err(err(format!("unknown csymbol {}", definition_url(other)))),
        },
        "true" => Ok(Node::True),
        "false" => Ok(Node::False),
        "pi" => Ok(Node::Pi),
        "exponentiale" => Ok(Node::ExponentialE),
        "infinity" => Ok(Node::Infinity),
        "notanumber" => Ok(Node::NotANumber),
        "semantics" => {
            let first = elements(n)
                .find(|c| !matches!(c.tag_name().name(), "annotation" | "annotation-xml"))
                .ok_or_else(|| err("<semantics> without an expression".into()))?;
            expr(first)
        }
        "apply" => apply(n),
        "piecewise" => piecewise(n),
        "lambda" => lambda(n),
        other => Err(err(format!("unknown MathML element <{other}>"))),
    }
}

fn inner(n: X) -> Result<Node, ReadError> {
    let c = elements(n)
        .next()
        .ok_or_else(|| err(format!("empty <{}>", n.tag_name().name())))?;
    expr(c)
}

fn apply(n: X) -> Result<Node, ReadError> {
    let mut kids = elements(n);
    let head = kids.next().ok_or_else(|| err("empty <apply>".into()))?;
    check_ns(head)?;
    let hname = head.tag_name().name();
    if hname == "apply" {
        // an `<apply>` whose only child is an `<apply>` is that child, as libSBML reads it
        // (`Beer_MolBioSystems2014` of the PEtab benchmark collection): the outer one applies
        // no operator and only groups. An `<apply>` as the operator of arguments is a function
        // of higher order, which the MathML of SBML has not and libSBML reads differently by
        // the operator of the inner one, so it is refused
        if elements(n).nth(1).is_some() {
            return Err(err(
                "an <apply> whose first child is an <apply> takes no arguments, the MathML of \
                 SBML has no function of higher order"
                    .into(),
            ));
        }
        return apply(head);
    }
    let op = match hname {
        "ci" => Op::Function(text(head)),
        "csymbol" => match head.attribute("definitionURL") {
            Some(DELAY_URL) => Op::Delay,
            Some(RATEOF_URL) => Op::RateOf,
            Some(url) if url.starts_with(DISTRIB_URL_PREFIX) => {
                let name = &url[DISTRIB_URL_PREFIX.len()..];
                Op::Distrib(Distrib::of_name(name).ok_or_else(|| {
                    err(format!(
                        "{name} is no distribution of distrib: it has uniform, normal, \
                         lognormal, exponential, gamma, chisquare, cauchy, laplace, rayleigh, \
                         bernoulli, binomial and poisson"
                    ))
                })?)
            }
            other => {
                return Err(err(format!(
                    "csymbol {} cannot be applied",
                    definition_url(other)
                )));
            }
        },
        _ => operator(hname).ok_or_else(|| err(format!("unknown MathML function <{hname}>")))?,
    };
    let mut args = Vec::new();
    for k in kids {
        check_ns(k)?;
        match k.tag_name().name() {
            // the qualifiers come first: `[base, x]` and `[degree, x]`
            "logbase" if op == Op::Log => args.push(inner(k)?),
            "degree" if op == Op::Root => args.push(inner(k)?),
            _ => args.push(expr(k)?),
        }
    }
    let n_args = args.len();
    if let Op::Distrib(distrib) = op {
        let allowed = distrib.arities();
        if !allowed.contains(&n_args) {
            let counts = allowed
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" or ");
            return Err(err(format!(
                "the draw {} of distrib takes {counts} arguments, found {n_args}",
                distrib.name()
            )));
        }
    }
    let arity = match op {
        Op::Divide | Op::Rem | Op::Quotient | Op::Implies => Some((2, 2)),
        Op::Power => Some((2, 2)),
        Op::Minus => Some((1, 2)),
        Op::Log | Op::Root => Some((1, 2)),
        Op::Abs
        | Op::Exp
        | Op::Ln
        | Op::Floor
        | Op::Ceiling
        | Op::Factorial
        | Op::Not
        | Op::RateOf => Some((1, 1)),
        Op::Delay => Some((2, 2)),
        Op::Distrib(_) => None,
        Op::Plus
        | Op::Times
        | Op::Eq
        | Op::Neq
        | Op::Gt
        | Op::Lt
        | Op::Geq
        | Op::Leq
        | Op::And
        | Op::Or
        | Op::Xor
        | Op::Max
        | Op::Min
        | Op::Function(_) => None,
        _ => Some((1, 1)), // trigonometric and hyperbolic functions and inverses
    };
    if let Some((lo, hi)) = arity
        && !(lo..=hi).contains(&n_args)
    {
        return Err(err(format!(
            "<{hname}> takes {lo}..{hi} arguments, found {n_args}"
        )));
    }
    Ok(Node::Apply { op, args })
}

fn piecewise(n: X) -> Result<Node, ReadError> {
    let mut pieces = Vec::new();
    let mut otherwise = None;
    for c in elements(n) {
        check_ns(c)?;
        match c.tag_name().name() {
            "piece" => {
                let mut e = elements(c);
                let (Some(v), Some(cond), None) = (e.next(), e.next(), e.next()) else {
                    return Err(err("<piece> needs a value and a condition".into()));
                };
                pieces.push((expr(v)?, expr(cond)?));
            }
            "otherwise" => otherwise = Some(Box::new(inner(c)?)),
            other => return Err(err(format!("unknown element <{other}> in <piecewise>"))),
        }
    }
    Ok(Node::Piecewise { pieces, otherwise })
}

fn lambda(n: X) -> Result<Node, ReadError> {
    let mut params = Vec::new();
    let mut body = None;
    for c in elements(n) {
        check_ns(c)?;
        if c.tag_name().name() == "bvar" {
            match inner(c)? {
                Node::Symbol(s) => params.push(s),
                _ => return Err(err("<bvar> must hold a <ci>".into())),
            }
        } else if body.is_none() {
            body = Some(expr(c)?);
        } else {
            return Err(err("<lambda> has more than one body".into()));
        }
    }
    let body = body.ok_or_else(|| err("<lambda> without a body".into()))?;
    Ok(Node::Lambda {
        params,
        body: Box::new(body),
    })
}

/// The name of the MathML element of an operator, the inverse of [`operator`].
fn operator_name(op: &Op) -> Option<&'static str> {
    Some(match op {
        Op::Plus => "plus",
        Op::Minus => "minus",
        Op::Times => "times",
        Op::Divide => "divide",
        Op::Power => "power",
        Op::Root => "root",
        Op::Abs => "abs",
        Op::Exp => "exp",
        Op::Ln => "ln",
        Op::Log => "log",
        Op::Floor => "floor",
        Op::Ceiling => "ceiling",
        Op::Factorial => "factorial",
        Op::Sin => "sin",
        Op::Cos => "cos",
        Op::Tan => "tan",
        Op::Sec => "sec",
        Op::Csc => "csc",
        Op::Cot => "cot",
        Op::Sinh => "sinh",
        Op::Cosh => "cosh",
        Op::Tanh => "tanh",
        Op::Sech => "sech",
        Op::Csch => "csch",
        Op::Coth => "coth",
        Op::Arcsin => "arcsin",
        Op::Arccos => "arccos",
        Op::Arctan => "arctan",
        Op::Arcsec => "arcsec",
        Op::Arccsc => "arccsc",
        Op::Arccot => "arccot",
        Op::Arcsinh => "arcsinh",
        Op::Arccosh => "arccosh",
        Op::Arctanh => "arctanh",
        Op::Arcsech => "arcsech",
        Op::Arccsch => "arccsch",
        Op::Arccoth => "arccoth",
        Op::Eq => "eq",
        Op::Neq => "neq",
        Op::Gt => "gt",
        Op::Lt => "lt",
        Op::Geq => "geq",
        Op::Leq => "leq",
        Op::And => "and",
        Op::Or => "or",
        Op::Xor => "xor",
        Op::Not => "not",
        Op::Implies => "implies",
        Op::Max => "max",
        Op::Min => "min",
        Op::Rem => "rem",
        Op::Quotient => "quotient",
        Op::Delay | Op::RateOf | Op::Distrib(_) | Op::Function(_) => return None,
    })
}

/// Escapes a text of XML.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The MathML of a number, which a reader reads back as the same double: the shortest digits of
/// the double, an infinity and NaN as their elements.
fn write_number(value: f64, out: &mut String) {
    if value.is_nan() {
        out.push_str("<notanumber/>");
    } else if value.is_infinite() {
        if value > 0.0 {
            out.push_str("<infinity/>");
        } else {
            out.push_str("<apply><minus/><infinity/></apply>");
        }
    } else {
        out.push_str(&format!("<cn> {value:e} </cn>"));
    }
}

fn write_node(node: &Node, out: &mut String) {
    match node {
        Node::Number { value, .. } => write_number(*value, out),
        Node::Symbol(name) => out.push_str(&format!("<ci> {} </ci>", escaped(name))),
        Node::CsymbolTime => out.push_str(&format!(
            "<csymbol encoding=\"text\" definitionURL=\"{TIME_URL}\"> time </csymbol>"
        )),
        Node::CsymbolAvogadro => out.push_str(&format!(
            "<csymbol encoding=\"text\" definitionURL=\"{AVOGADRO_URL}\"> avogadro </csymbol>"
        )),
        Node::CsymbolDelay => out.push_str(&format!(
            "<csymbol encoding=\"text\" definitionURL=\"{DELAY_URL}\"> delay </csymbol>"
        )),
        Node::CsymbolRateOf => out.push_str(&format!(
            "<csymbol encoding=\"text\" definitionURL=\"{RATEOF_URL}\"> rateOf </csymbol>"
        )),
        Node::True => out.push_str("<true/>"),
        Node::False => out.push_str("<false/>"),
        Node::Pi => out.push_str("<pi/>"),
        Node::ExponentialE => out.push_str("<exponentiale/>"),
        Node::Infinity => out.push_str("<infinity/>"),
        Node::NotANumber => out.push_str("<notanumber/>"),
        Node::Empty => {}
        Node::Piecewise { pieces, otherwise } => {
            out.push_str("<piecewise>");
            for (value, condition) in pieces {
                out.push_str("<piece>");
                write_node(value, out);
                write_node(condition, out);
                out.push_str("</piece>");
            }
            if let Some(otherwise) = otherwise {
                out.push_str("<otherwise>");
                write_node(otherwise, out);
                out.push_str("</otherwise>");
            }
            out.push_str("</piecewise>");
        }
        Node::Lambda { params, body } => {
            out.push_str("<lambda>");
            for p in params {
                out.push_str(&format!("<bvar><ci> {} </ci></bvar>", escaped(p)));
            }
            write_node(body, out);
            out.push_str("</lambda>");
        }
        Node::Apply { op, args } => {
            out.push_str("<apply>");
            let mut rest: &[Node] = args;
            match op {
                Op::Function(name) => out.push_str(&format!("<ci> {} </ci>", escaped(name))),
                Op::Delay => out.push_str(&format!(
                    "<csymbol encoding=\"text\" definitionURL=\"{DELAY_URL}\"> delay </csymbol>"
                )),
                Op::RateOf => out.push_str(&format!(
                    "<csymbol encoding=\"text\" definitionURL=\"{RATEOF_URL}\"> rateOf </csymbol>"
                )),
                Op::Distrib(distrib) => {
                    let name = distrib.name();
                    out.push_str(&format!(
                        "<csymbol encoding=\"text\" definitionURL=\"{DISTRIB_URL_PREFIX}{name}\"> \
                         {name} </csymbol>"
                    ));
                }
                Op::Root | Op::Log if args.len() == 2 => {
                    let (name, qualifier) = if *op == Op::Root {
                        ("root", "degree")
                    } else {
                        ("log", "logbase")
                    };
                    out.push_str(&format!("<{name}/><{qualifier}>"));
                    write_node(&args[0], out);
                    out.push_str(&format!("</{qualifier}>"));
                    rest = &args[1..];
                }
                other => {
                    let name = operator_name(other).unwrap_or("unknown");
                    out.push_str(&format!("<{name}/>"));
                }
            }
            for arg in rest {
                write_node(arg, out);
            }
            out.push_str("</apply>");
        }
    }
}

/// The MathML of a math, a `<math>` element of MathML which `read_math` reads back as the same
/// node (its numbers as the same doubles, without their units).
#[must_use]
pub fn to_mathml(node: &Node) -> String {
    let mut out = String::from("<math xmlns=\"http://www.w3.org/1998/Math/MathML\">");
    write_node(node, &mut out);
    out.push_str("</math>");
    out
}
