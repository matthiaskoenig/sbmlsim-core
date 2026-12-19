//! Strict unit checks for common, statically typed Core expressions. See UNITS.md.
use super::{Report, symbols::attr};
use crate::{decode::UNIT_KINDS, valid_sid};
use roxmltree::Node;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};

const MATH: &str = "http://www.w3.org/1998/Math/MathML";

fn children<'a, 'i>(node: Node<'a, 'i>, tag: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    let ns = node.document().root_element().tag_name().namespace();
    node.children()
        .filter(move |n| n.tag_name().namespace() == ns && n.has_tag_name(tag))
}

fn list<'a, 'i>(
    node: Node<'a, 'i>,
    container: &'static str,
    tag: &'static str,
) -> impl Iterator<Item = Node<'a, 'i>> {
    children(node, container).flat_map(move |n| children(n, tag))
}

// Exponents of metre, second, mole, item, kilogram, ampere, kelvin and
// candela in twelfths, plus the base-ten logarithm of the factor to SI.
#[derive(Clone, Copy)]
struct Dim {
    powers: [i16; 8],
    log_factor: f64,
}
const fn si(powers: [i16; 8]) -> Dim {
    let mut result = powers;
    let mut i = 0;
    while i < result.len() {
        result[i] *= 12;
        i += 1;
    }
    Dim {
        powers: result,
        log_factor: 0.,
    }
}
const ONE: Dim = si([0; 8]);
const LENGTH: Dim = si([1, 0, 0, 0, 0, 0, 0, 0]);
const AREA: Dim = si([2, 0, 0, 0, 0, 0, 0, 0]);
const VOLUME: Dim = si([3, 0, 0, 0, 0, 0, 0, 0]);
const TIME: Dim = si([0, 1, 0, 0, 0, 0, 0, 0]);
const MOLE: Dim = si([0, 0, 1, 0, 0, 0, 0, 0]);
const ITEM: Dim = si([0, 0, 0, 1, 0, 0, 0, 0]);
const MASS: Dim = si([0, 0, 0, 0, 1, 0, 0, 0]);

impl Dim {
    fn same_dimension(self, other: Self) -> bool {
        self.powers == other.powers
    }

    // Only compare scale where libSBML checks strict consistency. A model's
    // declared time unit may be any time, including e.g. minutes.
    fn compatible(self, other: Self) -> bool {
        if !self.same_dimension(other) {
            return false;
        }
        if self.same_dimension(ONE) {
            return true;
        }
        let distance = (self.log_factor - other.log_factor).abs();
        // Treat very small differences conservatively. libSBML also
        // rounds absolute factors near zero before comparing them.
        let largest = self.log_factor.max(other.log_factor);
        if distance <= 1e-6 || largest < -10. {
            return true;
        }
        if largest >= 0. || distance >= std::f64::consts::LOG10_2 {
            return false;
        }
        (10_f64.powf(self.log_factor) - 10_f64.powf(other.log_factor)).abs() <= 1e-6
    }

    fn scaled(mut self, scale: f64, multiplier: f64) -> Option<Self> {
        self.log_factor += scale + multiplier.log10();
        self.log_factor.is_finite().then_some(self)
    }

    fn combine(mut self, other: Self, power: i16) -> Option<Self> {
        for (x, y) in self.powers.iter_mut().zip(other.powers) {
            *x = x.checked_add(y.checked_mul(power)?)?;
        }
        self.log_factor += other.log_factor * f64::from(power);
        self.log_factor.is_finite().then_some(self)
    }

    fn raised(mut self, exponent: f64) -> Option<Self> {
        for x in &mut self.powers {
            let value = f64::from(*x) * exponent;
            *x = value as i16;
            if f64::from(*x) != value {
                return None;
            }
        }
        self.log_factor *= exponent;
        self.log_factor.is_finite().then_some(self)
    }
}

fn base(name: &str) -> Option<Dim> {
    Some(match name {
        "dimensionless" | "radian" | "steradian" | "avogadro" => ONE,
        "metre" => LENGTH,
        "litre" => Dim {
            log_factor: -3.,
            ..VOLUME
        },
        "second" => TIME,
        "mole" => MOLE,
        "item" => ITEM,
        "gram" => Dim {
            log_factor: -3.,
            ..MASS
        },
        "kilogram" => MASS,
        "ampere" => si([0, 0, 0, 0, 0, 1, 0, 0]),
        "kelvin" => si([0, 0, 0, 0, 0, 0, 1, 0]),
        "candela" | "lumen" => si([0, 0, 0, 0, 0, 0, 0, 1]),
        "lux" => si([-2, 0, 0, 0, 0, 0, 0, 1]),
        "hertz" | "becquerel" => si([0, -1, 0, 0, 0, 0, 0, 0]),
        "katal" => si([0, -1, 1, 0, 0, 0, 0, 0]),
        "newton" => si([1, -2, 0, 0, 1, 0, 0, 0]),
        "joule" => si([2, -2, 0, 0, 1, 0, 0, 0]),
        "watt" => si([2, -3, 0, 0, 1, 0, 0, 0]),
        "pascal" => si([-1, -2, 0, 0, 1, 0, 0, 0]),
        "gray" | "sievert" => si([2, -2, 0, 0, 0, 0, 0, 0]),
        "coulomb" => si([0, 1, 0, 0, 0, 1, 0, 0]),
        "volt" => si([2, -3, 0, 0, 1, -1, 0, 0]),
        "farad" => si([-2, 4, 0, 0, -1, 2, 0, 0]),
        "ohm" => si([2, -3, 0, 0, 1, -2, 0, 0]),
        "siemens" => si([-2, 3, 0, 0, -1, 2, 0, 0]),
        "weber" => si([2, -2, 0, 0, 1, -1, 0, 0]),
        "tesla" => si([0, -2, 0, 0, 1, -1, 0, 0]),
        "henry" => si([2, -2, 0, 0, 1, -2, 0, 0]),
        _ => return None,
    })
}
fn builtin(name: &str) -> bool {
    base(name).is_some()
        || name.eq_ignore_ascii_case("celsius")
        || UNIT_KINDS.iter().any(|u| u.eq_ignore_ascii_case(name))
}

type Units<'a> = HashMap<&'a str, Option<Dim>>;

fn definitions<'a>(model: Node<'a, '_>, report: &mut Report) -> Units<'a> {
    let mut defs = HashMap::new();
    for def in list(model, "listOfUnitDefinitions", "unitDefinition") {
        let Some(id) = attr(def, "id") else { continue };
        if builtin(id) {
            report.error(def, 20401, "Unit definition shadows a predefined kind");
        }
        let mut dim: Option<Dim> = None;
        for (i, u) in list(def, "listOfUnits", "unit").enumerate() {
            let kind = attr(u, "kind").unwrap_or_default();
            if !kind.is_empty() && !builtin(kind) {
                if report.options.internal_consistency {
                    report.unset(u, "kind", 20421, false);
                } else {
                    report.error(u, 20410, "Unrecognized unit kind");
                }
            }
            let start = if i == 0 { Some(ONE) } else { dim };
            dim = start.and_then(|d| {
                let unit = base(kind)?.scaled(
                    attr(u, "scale")?.parse().ok()?,
                    attr(u, "multiplier")?.parse().ok()?,
                )?;
                d.combine(unit.raised(attr(u, "exponent")?.parse().ok()?)?, 1)
            });
        }
        if defs.insert(id, dim).is_some() {
            report.error(def, 10302, "Duplicate unit definition identifier");
        }
    }
    defs
}

fn resolve(defs: &Units, node: Node, name: &str, code: u32, report: &mut Report) -> Option<Dim> {
    if let Some(d) = defs.get(name) {
        return *d;
    }
    if !builtin(name) {
        if code == 10313 && !valid_sid(name) {
            report.persistent_id_error(node, 10311, "Invalid unit identifier");
        } else {
            report.error(node, code, "Unknown unit reference");
        }
    }
    base(name)
}

fn reference(defs: &Units, node: Node, key: &str, report: &mut Report) -> Option<Dim> {
    resolve(defs, node, attr(node, key)?, 10313, report)
}

#[derive(Default)]
struct ModelUnits {
    time: Option<Dim>,
    extent: Option<Dim>,
    substance: Option<Dim>,
    length: Option<Dim>,
    area: Option<Dim>,
    volume: Option<Dim>,
}

fn model_units(model: Node, defs: &Units, report: &mut Report) -> ModelUnits {
    let mut u = ModelUnits::default();
    let missing_time = attr(model, "timeUnits").is_none();
    let missing_extent = attr(model, "extentUnits").is_none();
    if missing_time || missing_extent {
        let kinetic = list(model, "listOfReactions", "reaction")
            .any(|r| children(r, "kineticLaw").next().is_some());
        if missing_time
            && (kinetic
                || list(model, "listOfEvents", "event").next().is_some()
                || list(model, "listOfConstraints", "constraint")
                    .next()
                    .is_some()
                || ["assignmentRule", "rateRule", "algebraicRule"]
                    .iter()
                    .any(|tag| list(model, "listOfRules", tag).next().is_some()))
        {
            report.error(model, 99506, "Model lacks timeUnits");
        }
        if missing_extent && kinetic {
            report.error(model, 99507, "Model lacks extentUnits for kinetic laws");
        }
    }
    for (field, key, required, code) in [
        (&mut u.time, "timeUnits", TIME, 20217),
        (&mut u.volume, "volumeUnits", VOLUME, 20218),
        (&mut u.area, "areaUnits", AREA, 20219),
        (&mut u.length, "lengthUnits", LENGTH, 20220),
    ] {
        *field = reference(defs, model, key, report);
        if field.is_some_and(|d| !d.same_dimension(ONE) && !d.same_dimension(required)) {
            report.error(model, code, format!("Incompatible {key} dimension"));
        }
    }
    u.extent = reference(defs, model, "extentUnits", report);
    u.substance = reference(defs, model, "substanceUnits", report);
    if invalid_substance(u.extent) {
        report.error(model, 20221, "Incompatible extentUnits dimension");
    }
    if model.parent_element().and_then(|n| attr(n, "version")) == Some("1")
        && invalid_substance(u.substance)
    {
        report.error(model, 99130, "Incompatible substanceUnits dimension");
    }
    u
}

fn invalid_substance(d: Option<Dim>) -> bool {
    d.is_some_and(|d| ![ONE, MOLE, MASS, ITEM].iter().any(|u| d.same_dimension(*u)))
}

struct Symbol {
    literal: Option<f64>,
    dim: Option<Dim>,
    // Final digit of libSBML's target-specific mismatch code.
    kind: u32,
    missing: bool,
}
type Symbols<'a> = HashMap<&'a str, Symbol>;

fn symbols<'a>(
    model: Node<'a, '_>,
    defs: &Units,
    u: &ModelUnits,
    report: &mut Report,
) -> Symbols<'a> {
    let mut symbols = HashMap::new();
    let mut missing_sizes = HashSet::new();
    for c in list(model, "listOfCompartments", "compartment") {
        let spatial = attr(c, "spatialDimensions").and_then(|s| s.parse::<f64>().ok());
        let dim = if attr(c, "units").is_some() {
            let explicit = reference(defs, c, "units", report);
            if spatial == Some(3.)
                && explicit.is_some_and(|d| !d.same_dimension(ONE) && !d.same_dimension(VOLUME))
            {
                report.error(c, 20509, "Expected volume units for 3D compartment");
            }
            explicit
        } else {
            let (default, key, code) = match spatial {
                Some(1.) => (u.length, Some("lengthUnits"), Some(20511)),
                Some(2.) => (u.area, Some("areaUnits"), Some(20512)),
                Some(3.) => (u.volume, Some("volumeUnits"), Some(20513)),
                None => (None, None, Some(20518)),
                _ => (None, None, None),
            };
            // Distinguish missing declarations from valid, unsupported dimensions.
            if key.and_then(|k| attr(model, k)).is_none() {
                report.error(c, 99508, "Cannot check units of compartment");
                if let Some(code) = code {
                    report.error(c, code, "Compartment lacks explicit or inherited units");
                    if let Some(id) = attr(c, "id") {
                        missing_sizes.insert(id);
                    }
                }
            }
            default
        };
        if let Some(id) = attr(c, "id") {
            symbols.insert(
                id,
                Symbol {
                    literal: None,
                    dim,
                    kind: 1,
                    missing: missing_sizes.contains(id),
                },
            );
        }
    }
    for s in list(model, "listOfSpecies", "species") {
        let amount = if attr(s, "substanceUnits").is_some() {
            let explicit = reference(defs, s, "substanceUnits", report);
            if invalid_substance(explicit) {
                report.error(s, 20608, "Incompatible species substance units");
            }
            explicit
        } else {
            u.substance
        };
        let missing_amount =
            attr(s, "substanceUnits").is_none() && attr(model, "substanceUnits").is_none();
        let missing_size = matches!(attr(s, "hasOnlySubstanceUnits"), Some("false" | "0"))
            && attr(s, "compartment").is_some_and(|id| missing_sizes.contains(id));
        if missing_amount
            || missing_size
            || (!report.options.general_consistency
                && attr(s, "compartment").is_some_and(|c| !symbols.contains_key(c)))
        {
            report.error(s, 99508, "Cannot check units of species");
        }
        if missing_amount {
            report.error(
                s,
                20616,
                "Neither species nor model declares substanceUnits",
            );
        }
        let dim = match attr(s, "hasOnlySubstanceUnits") {
            Some("true" | "1") => amount,
            Some("false" | "0") => {
                amount.and_then(|a| a.combine(symbols.get(attr(s, "compartment")?)?.dim?, -1))
            }
            _ => None,
        };
        if let Some(id) = attr(s, "id") {
            symbols.insert(
                id,
                Symbol {
                    literal: None,
                    dim,
                    kind: 2,
                    missing: missing_amount || missing_size,
                },
            );
        }
    }
    for p in list(model, "listOfParameters", "parameter") {
        let dim = reference(defs, p, "units", report);
        let unresolved = !report.options.identifier_consistency
            && attr(p, "units")
                .is_some_and(|id| valid_sid(id) && !defs.contains_key(id) && !builtin(id));
        if unresolved {
            report.error(p, 99508, "Cannot check units of parameter");
            report.error(p, 20701, "Unrecognized parameter units");
        } else if attr(p, "units").is_none() {
            report.error(p, 99508, "Cannot check units of parameter");
            report.error(p, 20702, "Parameter lacks units");
        }
        if let Some(id) = attr(p, "id") {
            symbols.insert(
                id,
                Symbol {
                    literal: None,
                    dim,
                    kind: 3,
                    missing: unresolved || attr(p, "units").is_none(),
                },
            );
        }
    }
    for r in list(model, "listOfReactions", "reaction") {
        // A named stoichiometry denotes a dimensionless coefficient.
        for reference in list(r, "listOfReactants", "speciesReference").chain(list(
            r,
            "listOfProducts",
            "speciesReference",
        )) {
            if let Some(id) = attr(reference, "id") {
                symbols.insert(
                    id,
                    Symbol {
                        literal: None,
                        dim: Some(ONE),
                        kind: 0,
                        missing: false,
                    },
                );
            }
        }
        if let Some(id) = attr(r, "id") {
            symbols.insert(
                id,
                Symbol {
                    literal: None,
                    dim: u.extent.and_then(|e| e.combine(u.time?, -1)),
                    kind: 0,
                    missing: attr(model, "timeUnits").is_none()
                        || attr(model, "extentUnits").is_none(),
                },
            );
        }
    }
    symbols
}

struct Lambda<'a> {
    arguments: Vec<&'a str>,
    body: Node<'a, 'a>,
    bytes: usize,
}

struct Expressions<'a> {
    defs: &'a Units<'a>,
    symbols: &'a Symbols<'a>,
    time: Option<Dim>,
    namespace: &'a str,
    missing_time: bool,
    unknown_is_missing: bool,
    functions: HashMap<&'a str, Lambda<'a>>,
    remaining: Cell<usize>,
    exceeded: Cell<bool>,
}

impl<'a> Expressions<'a> {
    fn index_functions(&mut self, model: Node<'a, 'a>) {
        for f in list(model, "listOfFunctionDefinitions", "functionDefinition") {
            let Some(id) = attr(f, "id") else { continue };
            let Some(lambda) = f
                .children()
                .find(|n| n.has_tag_name((MATH, "math")))
                .and_then(|n| n.first_element_child())
                .filter(|n| n.has_tag_name((MATH, "lambda")))
            else {
                continue;
            };
            let mut children = lambda.children().filter(Node::is_element);
            let Some(body) = children.next_back() else {
                continue;
            };
            let names: Option<Vec<_>> = children
                .map(|arg| {
                    if !arg.has_tag_name((MATH, "bvar")) {
                        return None;
                    }
                    let name = arg.first_element_child()?.text()?.trim();
                    valid_sid(name).then_some(name)
                })
                .collect();
            if let Some(arguments) = names {
                self.functions.insert(
                    id,
                    Lambda {
                        arguments,
                        body,
                        bytes: lambda.range().len(),
                    },
                );
            }
        }
    }

    // Only the evaluated argument dimensions and literal values cross a call.
    // Charge for the entire lambda before entering it, bounding repeated visits
    // to shared bodies even in a branching graph of nested function calls.
    fn bind(
        &self,
        op: Node,
        mut evaluate: impl FnMut(Node) -> Symbol,
    ) -> Option<(Node<'a, 'a>, Symbols<'a>)> {
        let function = self.functions.get(op.text()?.trim())?;
        let Some(left) = self.remaining.get().checked_sub(function.bytes) else {
            self.exceeded.set(true);
            return None;
        };
        self.remaining.set(left);
        let mut args = op.next_siblings().skip(1).filter(Node::is_element);
        let mut bound = Symbols::new();
        for &name in &function.arguments {
            bound.insert(name, evaluate(args.next()?));
        }
        if args.next().is_some() {
            return None;
        }
        Some((function.body, bound))
    }

    fn literal(&self, n: Node, locals: &Symbols) -> Option<f64> {
        if n.has_tag_name((MATH, "ci")) {
            return locals.get(n.text()?.trim())?.literal;
        }
        if !n.has_tag_name((MATH, "cn"))
            || n.first_element_child().is_some()
            || n.attribute((self.namespace, "units"))
                .is_some_and(|u| u != "dimensionless")
        {
            return None;
        }
        n.text()?.trim().parse().ok()
    }

    fn dimension(
        &self,
        n: Node,
        locals: &Symbols,
        report: &mut Report,
        depth: u8,
        target: Option<(Node, u32)>,
    ) -> Option<Dim> {
        if depth >= 48 || n.tag_name().namespace() != Some(MATH) {
            return None;
        }
        match n.tag_name().name() {
            "ci" => {
                let name = n.text()?.trim();
                // Even an untyped local shadows its global namesake.
                if let Some(local) = locals.get(name) {
                    return local.dim;
                }
                self.symbols.get(name)?.dim
            }
            "cn" => {
                let name = n.attribute((self.namespace, "units"))?;
                self.defs.get(name).copied().unwrap_or_else(|| base(name))
            }
            "csymbol"
                if attr(n, "definitionURL") == Some("http://www.sbml.org/sbml/symbols/time") =>
            {
                self.time
            }
            "pi" | "true" | "false" => Some(ONE),
            "piecewise" => {
                let mut dim: Option<Dim> = None;
                for piece in n.children().filter(Node::is_element) {
                    if piece.tag_name().namespace() != Some(MATH)
                        || !matches!(piece.tag_name().name(), "piece" | "otherwise")
                    {
                        return None;
                    }
                    let branch = piece.first_element_child()?;
                    if piece.has_tag_name((MATH, "piece"))
                        && let Some(condition) = branch.next_sibling_element()
                    {
                        let condition_dim =
                            self.dimension(condition, locals, report, depth + 1, None);
                        let untyped_literal = condition.has_tag_name((MATH, "cn"))
                            && condition.attribute((self.namespace, "units")).is_none();
                        if untyped_literal || condition_dim.is_some_and(|d| !d.same_dimension(ONE))
                        {
                            report.error(
                                condition,
                                10501,
                                "A piecewise condition must be dimensionless.",
                            );
                        }
                    }
                    let value = self.dimension(branch, locals, report, depth + 1, None)?;
                    if dim.is_some_and(|d| !d.compatible(value)) {
                        report.error(n, 10501, "Piecewise branches require compatible dimensions");
                        return None;
                    }
                    dim = Some(value);
                }
                dim
            }
            "apply" => {
                let mut args = n.children().filter(|n| n.is_element());
                let op = args.next()?;
                if op.tag_name().namespace() != Some(MATH) {
                    return None;
                }
                let name = op.tag_name().name();
                if name == "ci" {
                    let (body, bound) = self.bind(op, |arg| Symbol {
                        dim: self.dimension(arg, locals, report, depth + 1, None),
                        literal: self.literal(arg, locals),
                        missing: false,
                        kind: 0,
                    })?;
                    return self.dimension(body, &bound, report, depth + 1, target);
                }
                let Some(first) = args.next() else {
                    return (name == "times").then_some(ONE);
                };
                let mut infer = |x| self.dimension(x, locals, report, depth + 1, None);
                if name == "root" {
                    let (degree, radicand) = if first.has_tag_name((MATH, "degree")) {
                        (
                            self.literal(first.first_element_child()?, locals)?,
                            args.next()?,
                        )
                    } else {
                        (2., first)
                    };
                    if degree <= 0. || !degree.is_finite() || args.next().is_some() {
                        return None;
                    }
                    return infer(radicand)?.raised(1. / degree);
                }
                if name == "csymbol"
                    && attr(op, "definitionURL") == Some("http://www.sbml.org/sbml/symbols/delay")
                {
                    let delay = args.next()?;
                    let actual = infer(delay);
                    let expected = if self.missing_time {
                        Some(TIME)
                    } else {
                        self.time
                    };
                    if let (Some(a), Some(t)) = (actual, expected)
                        && !a.compatible(t)
                    {
                        report.error(
                            delay,
                            10501,
                            "The second argument to delay must have time units.",
                        );
                    }
                    return self.dimension(first, locals, report, depth + 1, None);
                }
                if name == "csymbol"
                    && attr(op, "definitionURL") == Some("http://www.sbml.org/sbml/symbols/rateOf")
                {
                    return infer(first)?.combine(self.time?, -1);
                }
                let mut result = infer(first);
                if matches!(
                    name,
                    "lt" | "leq"
                        | "gt"
                        | "geq"
                        | "eq"
                        | "neq"
                        | "and"
                        | "or"
                        | "xor"
                        | "implies"
                        | "not"
                ) {
                    let compare = matches!(name, "lt" | "leq" | "gt" | "geq" | "eq" | "neq");
                    for arg in args {
                        let right = infer(arg);
                        if right.is_none() {
                            result = None;
                        }
                        if compare && result.zip(right).is_some_and(|(a, b)| !a.compatible(b)) {
                            report.error(n, 10501, "Comparison requires compatible dimensions");
                            break;
                        }
                    }
                    return result.map(|_| ONE);
                }
                if matches!(
                    name,
                    "plus" | "minus" | "times" | "divide" | "min" | "max" | "quotient"
                ) {
                    // A missing operand dimension does not prevent checking
                    // independent subexpressions such as k * exp(time).
                    for arg in args {
                        let right = self.dimension(arg, locals, report, depth + 1, None);
                        let (Some(left), Some(right)) = (result, right) else {
                            result = None;
                            continue;
                        };
                        result = match name {
                            "times" => left.combine(right, 1),
                            "divide" | "quotient" => left.combine(right, -1),
                            _ if left.compatible(right) => Some(left),
                            _ => {
                                // Only an incompatible result at the root of a
                                // formula (possibly a lambda body) also fails
                                // the declared target dimension.
                                if let Some((owner, code)) = target {
                                    report.error(
                                        owner,
                                        code,
                                        "Indeterminate expression units for this target.",
                                    );
                                }
                                if !matches!(name, "min" | "max") {
                                    report.error(
                                        n,
                                        10501,
                                        "Addition or subtraction requires compatible dimensions",
                                    );
                                }
                                None
                            }
                        };
                    }
                    return result;
                }
                let result = result?;
                match name {
                    "power" => {
                        let power = self.literal(args.next()?, locals)?;
                        result.raised(power)
                    }
                    "abs" | "ceiling" | "floor" | "rem" => Some(result),
                    "ln" | "exp" | "factorial" | "sin" | "cos" | "tan" | "sec" | "csc" | "cot"
                    | "arcsin" | "arccos" | "arctan" | "arcsec" | "arccsc" | "arccot" | "sinh"
                    | "cosh" | "tanh" | "sech" | "csch" | "coth" | "arcsinh" | "arccosh"
                    | "arctanh" | "arcsech" | "arccsch" | "arccoth" => {
                        if !result.same_dimension(ONE) {
                            report.error(
                                n,
                                10501,
                                format!("{name} requires a dimensionless argument"),
                            );
                        }
                        Some(ONE)
                    }
                    "log" => Some(ONE),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    // The condition of a piece and a literal degree or exponent do not
    // contribute to the value's dimensions. A missing declaration elsewhere
    // is reported once per formula, independently of dimensional inference.
    fn undeclared(&self, n: Node, locals: &Symbols, depth: u8) -> bool {
        if depth >= 48 || n.tag_name().namespace() != Some(MATH) {
            return false;
        }
        let mut args = n.children().filter(Node::is_element);
        match n.tag_name().name() {
            "ci" => {
                let name = n.text().unwrap_or_default().trim();
                locals
                    .get(name)
                    .or_else(|| self.symbols.get(name))
                    .map_or(self.unknown_is_missing, |s| s.missing)
            }
            "cn" => n.attribute((self.namespace, "units")).is_none(),
            "exponentiale" | "infinity" | "notanumber" => true,
            "csymbol" => match attr(n, "definitionURL") {
                Some("http://www.sbml.org/sbml/symbols/time") => self.missing_time,
                Some("http://www.sbml.org/sbml/symbols/avogadro") => true,
                _ => false,
            },
            "piece" => args
                .next()
                .is_some_and(|x| self.undeclared(x, locals, depth + 1)),
            "degree" | "logbase" => false,
            "apply" => {
                let Some(op) = args.next() else { return false };
                if op.has_tag_name((MATH, "ci")) {
                    let bound = self.bind(op, |arg| Symbol {
                        dim: None,
                        kind: 0,
                        literal: self.literal(arg, locals),
                        missing: self.undeclared(arg, locals, depth + 1),
                    });
                    return bound
                        .is_some_and(|(body, scope)| self.undeclared(body, &scope, depth + 1));
                }
                if op.has_tag_name((MATH, "plus")) && args.clone().next().is_none() {
                    return true;
                }
                if op.has_tag_name((MATH, "power")) {
                    let Some(base) = args.next() else {
                        return false;
                    };
                    if self.undeclared(base, locals, depth + 1) {
                        return true;
                    }
                    return args.next().is_some_and(|e| {
                        self.literal(e, locals).is_none() && self.undeclared(e, locals, depth + 1)
                    });
                }
                if op.has_tag_name((MATH, "rem"))
                    || attr(op, "definitionURL") == Some("http://www.sbml.org/sbml/symbols/delay")
                {
                    return args
                        .next()
                        .is_some_and(|x| self.undeclared(x, locals, depth + 1));
                }
                args.any(|x| self.undeclared(x, locals, depth + 1))
            }
            "piecewise" | "otherwise" => args.any(|x| self.undeclared(x, locals, depth + 1)),
            _ => false,
        }
    }

    fn formula(
        &self,
        owner: Node,
        locals: &Symbols,
        report: &mut Report,
        target_code: Option<u32>,
    ) -> Option<Dim> {
        let math = owner.children().find(|n| n.has_tag_name((MATH, "math")))?;
        for cn in math.descendants().filter(|n| n.has_tag_name((MATH, "cn"))) {
            if let Some(unit) = cn.attribute((self.namespace, "units")) {
                resolve(self.defs, cn, unit, 10221, report);
            }
        }
        let value = math.first_element_child()?;
        if !(self.missing_time && owner.has_tag_name("delay")) && self.undeclared(value, locals, 0)
        {
            report.error(
                owner,
                99505,
                "Cannot fully check the units of this expression.",
            );
        }
        self.dimension(
            value,
            locals,
            report,
            0,
            target_code.map(|code| (owner, code)),
        )
    }

    fn target(&self, node: Node, report: &mut Report) {
        let (key, code) = match node.tag_name().name() {
            "initialAssignment" => ("symbol", 10520),
            "assignmentRule" => ("variable", 10510),
            "rateRule" => ("variable", 10530),
            _ => return,
        };
        let target = attr(node, key)
            .and_then(|id| self.symbols.get(id))
            .filter(|s| s.kind != 0);
        let expected = target.and_then(|symbol| {
            let dim = if code == 10530 {
                symbol.dim?.combine(self.time?, -1)?
            } else {
                symbol.dim?
            };
            Some((dim, code + symbol.kind))
        });
        let actual = self.formula(
            node,
            &Symbols::new(),
            report,
            expected.map(|(_, code)| code),
        );
        if let (Some(a), Some((b, mismatch))) = (actual, expected)
            && !a.compatible(b)
        {
            report.error(
                node,
                mismatch,
                format!(
                    "Incompatible expression dimensions for {key} '{}'",
                    attr(node, key).unwrap_or_default()
                ),
            );
        }
    }
}

// Definitions are checked for identifier consistency before substitution.
// Strict dimensional analysis belongs to the resulting instantiated model.
pub(super) fn check_definition(model: Node, report: &mut Report) {
    let defs = definitions(model, report);
    let ns = model.document().root_element().tag_name().namespace();
    let mut pending = vec![model];
    while let Some(n) = pending.pop() {
        if n.has_tag_name((MATH, "math")) && report.options.mathml_consistency {
            for cn in n.descendants().filter(|n| n.has_tag_name((MATH, "cn"))) {
                if let Some(unit) = cn.attribute((ns.unwrap_or_default(), "units")) {
                    resolve(&defs, cn, unit, 10221, report);
                }
            }
        }
        if (n != model && n.tag_name().namespace() != ns)
            || matches!(n.tag_name().name(), "annotation" | "notes" | "message")
        {
            continue;
        }
        for key in [
            "units",
            "substanceUnits",
            "timeUnits",
            "extentUnits",
            "volumeUnits",
            "areaUnits",
            "lengthUnits",
        ] {
            reference(&defs, n, key, report);
        }
        pending.extend(n.children().rev().filter(Node::is_element));
    }
}

pub(super) fn check(model: Node, report: &mut Report) {
    let defs = definitions(model, report);
    let u = model_units(model, &defs, report);
    let symbols = symbols(model, &defs, &u, report);
    let mut expr = Expressions {
        functions: HashMap::new(),
        remaining: Cell::new(8 * 1024 * 1024),
        exceeded: Cell::new(false),
        defs: &defs,
        symbols: &symbols,
        time: u.time,
        missing_time: attr(model, "timeUnits").is_none(),
        unknown_is_missing: !report.options.mathml_consistency,
        namespace: model.tag_name().namespace().unwrap_or_default(),
    };
    expr.index_functions(model);
    for n in list(model, "listOfInitialAssignments", "initialAssignment")
        .chain(list(model, "listOfRules", "assignmentRule"))
        .chain(list(model, "listOfRules", "rateRule"))
    {
        expr.target(n, report);
    }
    // Check operations inside these expressions, even when the owner
    // has no required output dimension.
    let empty = Symbols::new();
    for owner in list(model, "listOfRules", "algebraicRule")
        .chain(list(model, "listOfConstraints", "constraint"))
        .chain(list(model, "listOfEvents", "event").flat_map(|event| {
            children(event, "trigger").chain(list(
                event,
                "listOfEventAssignments",
                "eventAssignment",
            ))
        }))
    {
        if let Some(value) = owner
            .children()
            .find(|n| n.has_tag_name((MATH, "math")))
            .and_then(|math| math.first_element_child())
        {
            expr.dimension(value, &empty, report, 0, None);
        }
    }
    for event in list(model, "listOfEvents", "event") {
        for priority in children(event, "priority") {
            if expr
                .formula(priority, &Symbols::new(), report, None)
                .is_some_and(|d| !d.same_dimension(ONE))
            {
                report.error(priority, 10565, "Event priority must be dimensionless");
            }
        }
        for delay in children(event, "delay") {
            if let (Some(actual), Some(time)) =
                (expr.formula(delay, &Symbols::new(), report, None), u.time)
                && !actual.compatible(time)
            {
                report.error(delay, 10551, "Event delay must have units of time");
            }
        }
    }
    let rate = u.extent.and_then(|e| e.combine(u.time?, -1));
    for law in list(model, "listOfReactions", "reaction").flat_map(|r| children(r, "kineticLaw")) {
        let mut locals = Symbols::new();
        for p in list(law, "listOfLocalParameters", "localParameter") {
            let dim = reference(&defs, p, "units", report);
            if attr(p, "units").is_none() {
                report.error(p, 20702, "Local parameter lacks units");
            }
            if let Some(id) = attr(p, "id") {
                locals.insert(
                    id,
                    Symbol {
                        literal: None,
                        dim,
                        kind: 3,
                        missing: attr(p, "units").is_none(),
                    },
                );
            }
        }
        if let (Some(actual), Some(expected)) = (expr.formula(law, &locals, report, None), rate)
            && !actual.compatible(expected)
        {
            report.error(law, 10541, "Expected reaction extent per time");
        }
    }
    if expr.exceeded.get() {
        report
            .skipped
            .push("function unit inference exceeded its document budget");
    }
}
