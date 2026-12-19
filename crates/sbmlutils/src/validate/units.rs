//! Strict unit checks for common, statically typed Core expressions. See UNITS.md.
use super::{Report, packages::distributions, symbols::attr};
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
// candela, plus the base-ten logarithm of the factor to SI.
#[derive(Clone, Copy)]
pub(super) struct Dim {
    powers: [f64; 8],
    log_factor: f64,
}
const fn si(powers: [i16; 8]) -> Dim {
    let mut result = [0.; 8];
    let mut i = 0;
    while i < result.len() {
        result[i] = powers[i] as f64;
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
        self.powers
            .iter()
            .zip(other.powers)
            .all(|(a, b)| (*a - b).abs() <= 1e-12)
    }

    // Only compare scale where libSBML checks strict consistency. A model's
    // declared time unit may be any time, including e.g. minutes.
    pub(super) fn compatible(self, other: Self) -> bool {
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
        if distance <= 2e-6 || largest < -10. {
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

    pub(super) fn combine(mut self, other: Self, power: i16) -> Option<Self> {
        for (x, y) in self.powers.iter_mut().zip(other.powers) {
            *x += y * f64::from(power);
            if !x.is_finite() || x.abs() > f64::from(i16::MAX) {
                return None;
            }
        }
        self.log_factor += other.log_factor * f64::from(power);
        self.log_factor.is_finite().then_some(self)
    }

    fn raised(mut self, exponent: f64) -> Option<Self> {
        for x in &mut self.powers {
            *x *= exponent;
            if !x.is_finite() || x.abs() > f64::from(i16::MAX) {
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

// Some specification rules constrain the declared unit kinds, not the
// simplified dimensions. Preserve this distinction for compound units.
const SUBSTANCE: u8 = 1;
const SPATIAL: u8 = 2;
const VOLUMETRIC: u8 = 4;
const TEMPORAL: u8 = 8;
const OTHER: u8 = 16;
fn family(kind: &str) -> u8 {
    match kind {
        "dimensionless" => 0,
        "mole" | "item" | "avogadro" | "kilogram" | "gram" => SUBSTANCE,
        "metre" => SPATIAL,
        "litre" => VOLUMETRIC,
        "second" => TEMPORAL,
        _ => OTHER,
    }
}
struct Definition {
    dim: Option<Dim>,
    kinds: Option<u8>,
}
type Units<'a> = HashMap<&'a str, Definition>;
fn allowed(defs: &Units, id: &str, mask: u8) -> bool {
    defs.get(id)
        .map(|d| d.kinds)
        .unwrap_or_else(|| Some(family(id)))
        .is_some_and(|k| k & !mask == 0)
}
fn empty(defs: &Units, id: &str) -> bool {
    defs.get(id).is_some_and(|d| d.kinds.is_none())
}
fn dimension_of(defs: &Units, id: &str) -> Option<Dim> {
    defs.get(id).map_or_else(|| base(id), |d| d.dim)
}

fn definitions<'a>(model: Node<'a, '_>, report: &mut Report) -> Units<'a> {
    let mut defs = HashMap::new();
    for def in list(model, "listOfUnitDefinitions", "unitDefinition") {
        let Some(id) = attr(def, "id") else { continue };
        if builtin(id) {
            report.error(def, 20401, "Unit definition shadows a predefined kind");
        }
        let mut dim: Option<Dim> = None;
        let mut kinds = None;
        for (i, u) in list(def, "listOfUnits", "unit").enumerate() {
            let kind = attr(u, "kind").unwrap_or_default();
            kinds = Some(kinds.unwrap_or(0) | family(kind));
            if !kind.is_empty() && !builtin(kind) {
                if report.options.internal_consistency && !report.options.specification {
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
        if defs.insert(id, Definition { dim, kinds }).is_some() {
            report.error(def, 10302, "Duplicate unit definition identifier");
        }
    }
    defs
}

fn resolve(defs: &Units, node: Node, name: &str, code: u32, report: &mut Report) -> Option<Dim> {
    if let Some(d) = defs.get(name) {
        return d.dim;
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
        let incompatible = if report.options.specification {
            let kinds = match key {
                "volumeUnits" => SPATIAL | VOLUMETRIC,
                "timeUnits" => TEMPORAL,
                _ => SPATIAL,
            };
            attr(model, key).is_some_and(|id| {
                !allowed(defs, id, kinds)
                    || ((key == "areaUnits" || key == "volumeUnits") && id == "metre")
            })
        } else {
            field.is_some_and(|d| !d.same_dimension(ONE) && !d.same_dimension(required))
                || attr(model, key).is_some_and(|name| empty(defs, name))
        };
        if incompatible {
            report.error(model, code, format!("Incompatible {key} dimension"));
        }
    }
    u.extent = reference(defs, model, "extentUnits", report);
    u.substance = reference(defs, model, "substanceUnits", report);
    let specification = report.options.specification;
    let invalid = |key, dim| {
        if specification {
            attr(model, key).is_some_and(|id| !allowed(defs, id, SUBSTANCE))
        } else {
            invalid_substance(dim)
        }
    };
    if invalid("extentUnits", u.extent) {
        report.error(model, 20221, "Incompatible extentUnits dimension");
    }
    if model.parent_element().and_then(|n| attr(n, "version")) == Some("1")
        && invalid("substanceUnits", u.substance)
    {
        report.error(model, 99130, "Incompatible substanceUnits dimension");
    }
    if report.options.specification
        && model.document().root_element().attribute("version") == Some("2")
        && invalid("substanceUnits", u.substance)
    {
        report.warning(
            model,
            20233,
            "Expected a substance unit for substanceUnits.",
        );
    }
    u
}

fn invalid_substance(d: Option<Dim>) -> bool {
    d.is_some_and(|d| ![ONE, MOLE, MASS, ITEM].iter().any(|u| d.same_dimension(*u)))
}

/// Reuse the Core unit resolver in each composition scope. Its diagnostics
/// are emitted during validation of the owning model, not while indexing.
pub(super) fn replacement_units<'a>(
    model: Node<'a, '_>,
    options: super::ValidationOptions,
) -> HashMap<&'a str, Dim> {
    let mut scratch = Report::new(options);
    let defs = definitions(model, &mut scratch);
    let defaults = model_units(model, &defs, &mut scratch);
    symbols(model, &defs, &defaults, &mut scratch)
        .into_iter()
        .filter_map(|(id, s)| s.dim.map(|dim| (id, dim)))
        .collect()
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
            if report.options.specification && explicit.is_none() {
                report.error(c, 99508, "Cannot resolve the compartment unit definition.");
            }
            if report.options.specification {
                let name = attr(c, "units").unwrap_or_default();
                match spatial {
                    Some(1.) if !allowed(defs, name, SPATIAL) => report.warning(
                        c,
                        20507,
                        "Expected length units for a one-dimensional compartment.",
                    ),
                    Some(2.) if !allowed(defs, name, SPATIAL) || name == "metre" => report.warning(
                        c,
                        20508,
                        "Expected area units for a two-dimensional compartment.",
                    ),
                    Some(3.) if !allowed(defs, name, SPATIAL | VOLUMETRIC) || name == "metre" => {
                        report.warning(
                            c,
                            20509,
                            "Expected volume units for a three-dimensional compartment.",
                        )
                    }
                    _ => {}
                }
            } else if spatial == Some(3.)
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
            if key
                .and_then(|k| attr(model, k))
                .is_some_and(|name| empty(defs, name))
            {
                report.error(
                    c,
                    99508,
                    "Cannot check compartment size with an empty unit definition.",
                );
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
            if (report.options.specification
                && attr(s, "substanceUnits").is_some_and(|id| !allowed(defs, id, SUBSTANCE)))
                || (!report.options.specification && invalid_substance(explicit))
            {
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
        if (report.options.specification
            && (amount.is_none()
                || attr(s, "compartment").is_none_or(|id| !symbols.contains_key(id))))
            || missing_amount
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
        let unresolved = (report.options.specification || !report.options.identifier_consistency)
            && attr(p, "units")
                .is_some_and(|id| valid_sid(id) && !defs.contains_key(id) && !builtin(id));
        if attr(p, "units").is_some_and(|name| empty(defs, name)) {
            report.error(
                p,
                99508,
                "Cannot check a parameter with an empty unit definition.",
            );
        }
        if unresolved && report.options.specification {
            report.warning(p, 20701, "Unknown parameter unit.");
        } else if unresolved {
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
                    literal: matches!(attr(p, "constant"), Some("true" | "1"))
                        .then(|| attr(p, "value")?.parse().ok())
                        .flatten(),
                    dim,
                    kind: 3,
                    missing: unresolved
                        || attr(p, "units").is_none()
                        || (report.options.specification && dim.is_none()),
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
                        kind: 4,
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
    // Resolve constant aliases used as dynamic stoichiometry exponents.
    for rule in list(model, "listOfRules", "assignmentRule") {
        if let Some(ci) = rule
            .children()
            .find(|c| c.has_tag_name((MATH, "math")))
            .and_then(|n| n.first_element_child())
            .filter(|n| n.has_tag_name((MATH, "ci")))
            && let Some(literal) = ci
                .text()
                .and_then(|text| symbols.get(text.trim()))
                .and_then(|s| s.literal)
            && let Some(symbol) = attr(rule, "variable").and_then(|id| symbols.get_mut(id))
            && symbol.kind == 4
        {
            symbol.literal = Some(literal);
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
    empty_parameters: HashSet<&'a str>,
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
            let name = n.text()?.trim();
            return locals.get(name).or_else(|| self.symbols.get(name))?.literal;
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
                let name = cn_units(n)?;
                dimension_of(self.defs, name)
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
                        let degree = first.first_element_child()?;
                        if infer(degree).is_some_and(|d| !d.same_dimension(ONE)) {
                            report.error(degree, 10501, "A root degree must be dimensionless.");
                            return None;
                        }
                        (self.literal(degree, locals)?, args.next()?)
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
                if let Some(distribution) = distributions::operator(op) {
                    // A location or scale has the unit of the sample. Gamma
                    // uses a dimensionless shape and a scale, exponential an
                    // inverse rate. Bounds have the unit of the result.
                    let first_unit = infer(first);
                    let result = match distribution {
                        "normal" | "uniform" | "cauchy" | "laplace" | "rayleigh" => first_unit,
                        "exponential" => first_unit?.raised(-1.),
                        "gamma" | "bernoulli" | "binomial" | "poisson" | "chisquare"
                        | "lognormal" => {
                            if first_unit.is_some_and(|x| !x.same_dimension(ONE)) {
                                report.error(
                                    first,
                                    1510501,
                                    "Expected a dimensionless distribution parameter.",
                                );
                                return None;
                            }
                            if distribution == "gamma" {
                                infer(args.next()?)
                            } else {
                                Some(ONE)
                            }
                        }
                        _ => return None,
                    };
                    for arg in args {
                        if infer(arg)
                            .zip(result)
                            .is_some_and(|(x, y)| !x.compatible(y))
                        {
                            report.error(
                                arg,
                                1510501,
                                "Incompatible distribution parameter units.",
                            );
                            return None;
                        }
                    }
                    return result;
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
                                if matches!(name, "min" | "max") && distributions::extended(n) {
                                    report.error(
                                        n,
                                        1410501,
                                        "Extended Math arguments require compatible dimensions.",
                                    );
                                } else if report.options.specification
                                    || !matches!(name, "min" | "max")
                                {
                                    report.error(
                                        n,
                                        10501,
                                        "This operation requires compatible dimensions",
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
                        let exponent = args.next()?;
                        let exponent_dim =
                            self.dimension(exponent, locals, report, depth + 1, None);
                        if exponent_dim.is_some_and(|d| !d.same_dimension(ONE))
                            || (exponent.has_tag_name("apply") && !result.same_dimension(ONE))
                        {
                            report.error(exponent,10501,"Expected a dimensionless exponent with a known value for a dimensional base.");
                            return None;
                        }
                        if result.same_dimension(ONE) {
                            return Some(ONE);
                        }
                        if let Some(power) = self.literal(exponent, locals) {
                            return result.raised(power);
                        }
                        None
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
            "eventAssignment" => ("variable", 10560),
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
        if actual.is_some()
            && code != 10530
            && attr(node, key)
                .and_then(|id| self.empty_parameters.get(id))
                .is_some()
        {
            report.error(
                node,
                code + 3,
                "Cannot match expression units to an empty parameter unit definition.",
            );
        }
        if let (Some(a), Some((b, mismatch))) = (actual, expected)
            && !a.compatible(b)
        {
            let distribution = node
                .children()
                .find(|x| x.has_tag_name((MATH, "math")))
                .and_then(|math| math.first_element_child())
                .filter(|value| value.has_tag_name((MATH, "apply")))
                .and_then(|apply| apply.first_element_child())
                .and_then(distributions::operator);
            report.error(
                node,
                if distribution.is_some() {
                    1_500_000 + mismatch
                } else {
                    mismatch
                },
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
fn check_numbers(math: Node, defs: &Units, report: &mut Report) {
    let mut skip = 0;
    for cn in math.descendants().filter(Node::is_element) {
        if cn.range().start < skip {
            continue;
        }
        if cn.tag_name().namespace() != Some(MATH)
            || matches!(cn.tag_name().name(), "annotation" | "annotation-xml")
        {
            skip = cn.range().end;
            continue;
        }
        if cn.has_tag_name("cn")
            && let Some(name) = cn_units(cn)
        {
            if !valid_sid(name) {
                report.error(cn, 10311, "Invalid MathML unit identifier.");
            } else {
                resolve(defs, cn, name, 10221, report);
            }
        }
    }
}

fn cn_units<'a>(cn: Node<'a, 'a>) -> Option<&'a str> {
    cn.attributes()
        .find(|a| {
            a.name() == "units"
                && matches!(
                    a.namespace(),
                    Some(
                        "http://www.sbml.org/sbml/level3/version1/core"
                            | "http://www.sbml.org/sbml/level3/version2/core"
                    )
                )
        })
        .map(|a| a.value())
}

pub(super) fn check_definition(model: Node, report: &mut Report) {
    let defs = definitions(model, report);
    let ns = model.document().root_element().tag_name().namespace();
    let mut pending = vec![model];
    while let Some(n) = pending.pop() {
        if n.has_tag_name((MATH, "math")) {
            check_numbers(n, &defs, report);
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

/// Only reactants and products contribute to the reaction extent. A
/// species-local conversion factor takes precedence over the model default.
fn check_conversion_factors(
    model: Node,
    defs: &Units,
    u: &ModelUnits,
    symbols: &Symbols,
    report: &mut Report,
) {
    let Some(extent) = u.extent else { return };
    let inherited = attr(model, "conversionFactor");
    if inherited.is_none()
        && !list(model, "listOfSpecies", "species").any(|s| attr(s, "conversionFactor").is_some())
    {
        return;
    }
    let mut participants = HashSet::new();
    for reaction in list(model, "listOfReactions", "reaction") {
        for side in ["listOfReactants", "listOfProducts"] {
            participants.extend(
                list(reaction, side, "speciesReference").filter_map(|r| attr(r, "species")),
            );
        }
    }
    for s in list(model, "listOfSpecies", "species") {
        if !attr(s, "id").is_some_and(|id| participants.contains(id)) {
            continue;
        }
        let Some(factor) = attr(s, "conversionFactor")
            .or(inherited)
            .and_then(|name| symbols.get(name))
            .and_then(|v| v.dim)
        else {
            continue;
        };
        let amount = match attr(s, "substanceUnits") {
            Some(id) => dimension_of(defs, id),
            None => u.substance,
        };
        if let (Some(expected), Some(actual)) = (extent.combine(factor, 1), amount)
            && !expected.compatible(actual)
        {
            report.error(s,10542,"Species substance units must agree with the model extent times the conversion factor.");
        }
    }
}

pub(super) fn check(model: Node, report: &mut Report) {
    let defs = definitions(model, report);
    let before = report.findings.len();
    let mut pending = vec![model];
    while let Some(node) = pending.pop() {
        if node.has_tag_name((MATH, "math")) {
            check_numbers(node, &defs, report);
        } else if node.tag_name().namespace() == model.tag_name().namespace()
            && !matches!(node.tag_name().name(), "annotation" | "notes" | "message")
        {
            if report.options.specification
                && matches!(
                    node.tag_name().name(),
                    "initialAssignment"
                        | "assignmentRule"
                        | "rateRule"
                        | "algebraicRule"
                        | "constraint"
                        | "kineticLaw"
                        | "functionDefinition"
                        | "eventAssignment"
                        | "priority"
                        | "delay"
                        | "trigger"
                )
                && !node
                    .children()
                    .any(|c| c.has_tag_name((MATH, "math")) && c.first_element_child().is_some())
            {
                report.warning(
                    node,
                    99509,
                    "Missing expression prevents dimensional analysis.",
                );
            }
            pending.extend(node.children().filter(Node::is_element));
        }
    }
    if report.findings.len() > before {
        report
            .warnings
            .retain(|f| !matches!(f.code, 80501 | 80601 | 80702));
        return;
    }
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
        empty_parameters: list(model, "listOfParameters", "parameter")
            .filter(|p| attr(*p, "units").is_some_and(|name| empty(&defs, name)))
            .filter_map(|p| attr(p, "id"))
            .collect(),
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
        if report.options.specification && owner.has_tag_name("eventAssignment") {
            expr.target(owner, report);
            continue;
        }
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
    check_conversion_factors(model, &defs, &u, &symbols, report);
    let mut first_rate: Option<Dim> = None;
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
        if let Some(actual) = expr.formula(law, &locals, report, None) {
            if !first_rate.get_or_insert(actual).compatible(actual) {
                report.error(law, 10503, "Kinetic laws must share the same units.");
            }
            if rate.is_some_and(|expected| !actual.compatible(expected)) {
                report.error(law, 10541, "Expected reaction extent per time");
            }
        }
    }
    if !report.truncated && report.findings[before..].iter().any(|f| f.code == 10313) {
        report
            .warnings
            .retain(|f| !matches!(f.code, 80501 | 80601 | 80702));
    }
    if expr.exceeded.get() {
        report
            .skipped
            .push("function unit inference exceeded its document budget");
    }
}
