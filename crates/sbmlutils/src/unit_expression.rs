//! Bounded parser for common sbmlutils factory unit expressions.
//! Explicit SBML factors remain available for other units and arbitrary scales.
use crate::{Error, Result, build::Factor};

/// Convert an expression such as `0.5 mmole/cm**3` to ordered SBML factors.
pub fn parse(input: &str) -> Result<Vec<Factor>> {
    if input.len() > 4096 {
        return Err(Error::Limit("unit expression exceeds 4 KiB".into()));
    }
    let mut parser = Parser(input.trim());
    let mut quantity = parser.product(0)?;
    if !parser.0.is_empty() {
        return Err(invalid());
    }
    // SBML raises the multiplier to the power as well. Only the overall
    // magnitude is rooted, never a prefix or time conversion.
    if let Some(first) = quantity.factors.first_mut() {
        first.multiplier *= quantity.magnitude.powf(1.0 / first.exponent);
        if !first.multiplier.is_finite() || first.multiplier == 0.0 {
            return Err(Error::Request(
                "unit magnitude has no finite nonzero root".into(),
            ));
        }
    } else {
        quantity
            .factors
            .push(factor("dimensionless", quantity.magnitude));
    }
    Ok(quantity.factors)
}

fn invalid() -> Error {
    Error::Request("invalid unit expression".into())
}

fn factor(kind: &str, multiplier: f64) -> Factor {
    Factor {
        metadata: None,
        kind: kind.into(),
        multiplier,
        scale: 0,
        exponent: 1.0,
    }
}

struct Quantity {
    magnitude: f64,
    factors: Vec<Factor>,
}

impl Quantity {
    fn one() -> Self {
        Self {
            magnitude: 1.0,
            factors: Vec::new(),
        }
    }

    fn multiply(&mut self, rhs: Self, power: f64) -> Result<()> {
        self.magnitude *= rhs.magnitude.powf(power);
        if !self.magnitude.is_finite() {
            return Err(invalid());
        }
        // Combine aliases, but keep e.g. grams and milligrams separate.
        for mut term in rhs.factors {
            term.exponent *= power;
            if !term.exponent.is_finite() {
                return Err(invalid());
            }
            if let Some(i) = self
                .factors
                .iter()
                .position(|f| f.kind == term.kind && f.multiplier == term.multiplier)
            {
                term.exponent += self.factors[i].exponent;
                if !term.exponent.is_finite() {
                    return Err(invalid());
                }
                if term.exponent == 0.0 {
                    self.factors.remove(i);
                } else {
                    self.factors[i].exponent = term.exponent;
                }
            } else if term.exponent != 0.0 {
                self.factors.push(term);
            }
        }
        Ok(())
    }
}

struct Parser<'a>(&'a str);
impl Parser<'_> {
    fn take(&mut self, token: &str) -> bool {
        self.0 = self.0.trim_start();
        if let Some(rest) = self.0.strip_prefix(token) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn product(&mut self, depth: usize) -> Result<Quantity> {
        if depth > 16 {
            return Err(Error::Limit(
                "unit expression exceeds 16 nested groups".into(),
            ));
        }
        let mut result = Quantity::one();
        let mut divide = false;
        loop {
            let term = self.atom(depth)?;
            let exponent = if self.take("**") || self.take("^") {
                let grouped = self.take("(");
                let value = self.number()?;
                if grouped && !self.take(")") {
                    return Err(invalid());
                }
                value
            } else if self.take("²") {
                2.0
            } else if self.take("³") {
                3.0
            } else {
                1.0
            };
            result.multiply(term, if divide { -exponent } else { exponent })?;
            self.0 = self.0.trim_start();
            if self.0.is_empty() || self.0.starts_with(')') {
                return Ok(result);
            }
            divide = self.take("/")
                || (self
                    .0
                    .strip_prefix("per")
                    .is_some_and(|s| s.starts_with(char::is_whitespace))
                    && self.take("per"));
            if !divide
                && !self.take("*")
                && !self.take("·")
                && !self.0.starts_with(['(', '%'])
                && !self.0.starts_with(char::is_alphabetic)
            {
                return Err(invalid());
            }
        }
    }

    fn atom(&mut self, depth: usize) -> Result<Quantity> {
        if self.take("(") {
            let result = self.product(depth + 1)?;
            if !self.take(")") {
                return Err(invalid());
            }
            return Ok(result);
        }
        let mut result = Quantity::one();
        let len = self
            .0
            .find(|c: char| !c.is_alphabetic() && c != '%')
            .unwrap_or(self.0.len());
        if len == 0 {
            result.magnitude = self.number()?;
        } else {
            let (name, rest) = self.0.split_at(len);
            self.0 = rest;
            if name != "dimensionless" {
                let (kind, multiplier) = resolve(name)
                    .or_else(|| name.strip_suffix('s').and_then(resolve))
                    .ok_or_else(|| Error::Unsupported(format!("unit '{name}'")))?;
                result.factors.push(factor(kind, multiplier));
            }
        }
        Ok(result)
    }

    fn number(&mut self) -> Result<f64> {
        self.0 = self.0.trim_start();
        let text = self.0;
        self.0 = text
            .strip_prefix(['+', '-'])
            .unwrap_or(text)
            .trim_start_matches(|c: char| c.is_ascii_digit());
        if let Some(rest) = self.0.strip_prefix('.') {
            self.0 = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        }
        if let Some(rest) = self.0.strip_prefix(['e', 'E']) {
            let digits = rest.strip_prefix(['+', '-']).unwrap_or(rest);
            if digits.starts_with(|c: char| c.is_ascii_digit()) {
                self.0 = digits.trim_start_matches(|c: char| c.is_ascii_digit());
            }
        }
        text[..text.len() - self.0.len()]
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(invalid)
    }
}

const PREFIXES: &[(&str, &str, f64)] = &[
    ("yocto", "y", 1e-24),
    ("zepto", "z", 1e-21),
    ("atto", "a", 1e-18),
    ("femto", "f", 1e-15),
    ("pico", "p", 1e-12),
    ("nano", "n", 1e-9),
    ("micro", "u", 1e-6),
    ("µ", "μ", 1e-6),
    ("milli", "m", 1e-3),
    ("centi", "c", 1e-2),
    ("deci", "d", 1e-1),
    ("deca", "da", 1e1),
    ("hecto", "h", 1e2),
    ("kilo", "k", 1e3),
    ("mega", "M", 1e6),
    ("giga", "G", 1e9),
    ("tera", "T", 1e12),
    ("peta", "P", 1e15),
    ("exa", "E", 1e18),
    ("zetta", "Z", 1e21),
    ("yotta", "Y", 1e24),
];

fn resolve(name: &str) -> Option<(&'static str, f64)> {
    if let Some(unit) = base(name) {
        return Some(unit);
    }
    for &(prefix, symbol, scale) in PREFIXES {
        if let Some(tail) = name
            .strip_prefix(prefix)
            .or_else(|| name.strip_prefix(symbol))
            && let Some((kind, multiplier)) = base(tail)
        {
            return Some((kind, scale * multiplier));
        }
    }
    None
}

fn base(name: &str) -> Option<(&'static str, f64)> {
    let kind = match name {
        "m" | "meter" | "metre" => "metre",
        "g" | "gram" => "gram",
        "L" | "l" | "liter" | "litre" => "litre",
        "mol" | "mole" => "mole",
        "item" => "item",
        "s" | "sec" | "second" => "second",
        "min" | "minute" => return Some(("second", 60.0)),
        "h" | "hr" | "hour" => return Some(("second", 3600.0)),
        "d" | "day" => return Some(("second", 86400.0)),
        "week" => return Some(("second", 604800.0)),
        "month" => return Some(("second", 2629800.0)),
        "yr" | "year" => return Some(("second", 31557600.0)),
        "%" | "percent" => return Some(("dimensionless", 0.01)),
        "A" | "ampere" => "ampere",
        "cd" | "candela" => "candela",
        "C" | "coulomb" => "coulomb",
        "F" | "farad" => "farad",
        "Gy" | "gray" => "gray",
        "H" | "henry" => "henry",
        "Hz" | "hertz" => "hertz",
        "J" | "joule" => "joule",
        "K" | "kelvin" => "kelvin",
        "N" | "newton" => "newton",
        "Ω" | "ohm" => "ohm",
        "Pa" | "pascal" => "pascal",
        "S" | "siemens" => "siemens",
        "Sv" | "sievert" => "sievert",
        "V" | "volt" => "volt",
        "W" | "watt" => "watt",
        _ => return None,
    };
    Some((kind, 1.0))
}
