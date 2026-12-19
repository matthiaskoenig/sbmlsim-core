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
            } else {
                self.superscript()?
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

    fn superscript(&mut self) -> Result<f64> {
        let negative = self.take("⁻");
        let mut exponent = None;
        while let Some(c) = self.0.chars().next()
            && let Some(digit) = "⁰¹²³⁴⁵⁶⁷⁸⁹".chars().position(|v| v == c)
        {
            exponent = Some(exponent.unwrap_or(0.0) * 10.0 + digit as f64);
            self.0 = &self.0[c.len_utf8()..];
        }
        if negative {
            Ok(-exponent.ok_or_else(invalid)?)
        } else {
            Ok(exponent.unwrap_or(1.0))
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
                if kind == "molar" {
                    result.factors.push(factor("mole", multiplier));
                    let mut volume = factor("litre", 1.0);
                    volume.exponent = -1.0;
                    result.factors.push(volume);
                } else {
                    result.factors.push(factor(kind, multiplier));
                }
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
    ("quecto", "q", 1e-30),
    ("ronto", "r", 1e-27),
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
    ("ronna", "R", 1e27),
    ("quetta", "Q", 1e30),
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

// Canonical SBML spelling and printable symbol. The kilogram is
// represented by a prefixed gram, preserving the factory factor layout.
const SYMBOLS: &[(&str, &str)] = &[
    ("ampere", "A"),
    ("avogadro", "avogadro"),
    ("becquerel", "Bq"),
    ("candela", "cd"),
    ("coulomb", "C"),
    ("farad", "F"),
    ("gram", "g"),
    ("gray", "Gy"),
    ("henry", "H"),
    ("hertz", "Hz"),
    ("item", "item"),
    ("joule", "J"),
    ("katal", "kat"),
    ("kelvin", "K"),
    ("litre", "l"),
    ("lumen", "lm"),
    ("lux", "lx"),
    ("metre", "m"),
    ("mole", "mol"),
    ("newton", "N"),
    ("ohm", "Ω"),
    ("pascal", "Pa"),
    ("radian", "rad"),
    ("second", "s"),
    ("siemens", "S"),
    ("sievert", "Sv"),
    ("steradian", "sr"),
    ("tesla", "T"),
    ("volt", "V"),
    ("watt", "W"),
    ("weber", "Wb"),
];

fn base(name: &str) -> Option<(&'static str, f64)> {
    Some(match name {
        "meter" => ("metre", 1.0),
        "L" | "liter" => ("litre", 1.0),
        "M" | "molar" => ("molar", 1.0),
        "sec" => ("second", 1.0),
        "min" | "minute" => ("second", 60.0),
        "h" | "hr" | "hour" => ("second", 3600.0),
        "d" | "day" => ("second", 86400.0),
        "week" => ("second", 604800.0),
        "month" => ("second", 2629800.0),
        "yr" | "year" => ("second", 31557600.0),
        "%" | "percent" => ("dimensionless", 0.01),
        "in" | "inch" | "inches" => ("metre", 0.0254),
        "ft" | "foot" | "feet" => ("metre", 0.3048),
        "bar" => ("pascal", 1e5),
        "mmHg" => ("pascal", 133.322387415),
        "torr" => ("pascal", 101325.0 / 760.0),
        "atm" | "atmosphere" => ("pascal", 101325.0),
        _ => {
            let &(kind, _) = SYMBOLS
                .iter()
                .find(|&&(kind, symbol)| name == kind || name == symbol)?;
            (kind, 1.0)
        }
    })
}

// Match the six significant digits of Python's general format, including
// the switch to scientific notation after rounding.
fn number(value: f64) -> String {
    if value == 0.0 {
        return value.to_string();
    }
    let rounded = format!("{value:.5e}");
    let (mantissa, power) = rounded.split_once('e').unwrap();
    let power = power.parse::<i32>().unwrap();
    if (-4..6).contains(&power) {
        rounded.parse::<f64>().unwrap().to_string()
    } else {
        format!(
            "{}e{power:+03}",
            mantissa.trim_end_matches('0').trim_end_matches('.')
        )
    }
}

fn term(unit: &Factor) -> Result<String> {
    let mut value = unit.multiplier * 10_f64.powi(unit.scale);
    let kind = match unit.kind.as_str() {
        "kilogram" => {
            value *= 1000.;
            "gram"
        }
        "meter" => "metre",
        "liter" => "litre",
        other => other,
    };
    if !value.is_finite() || !unit.exponent.is_finite() {
        return Err(invalid());
    }
    for (name, factor, label) in [
        ("second", 60., "min"),
        ("second", 3600., "hr"),
        ("second", 86400., "day"),
        ("metre", 0.01, "cm"),
    ] {
        if unit.kind == name && (value - factor).abs() <= 1e-5 * value.abs().max(factor) {
            return Ok(label.into());
        }
    }
    let symbol = if kind == "dimensionless" {
        ""
    } else {
        SYMBOLS
            .iter()
            .find(|&&(name, _)| name == kind)
            .ok_or_else(|| Error::Unsupported(format!("unit kind '{kind}'")))?
            .1
    };
    let mut prefix = "";
    if !matches!(kind, "dimensionless" | "item" | "avogadro") && value != 0. {
        let exponent = ((value.abs().log10() / 3.).floor() as i32).clamp(-10, 10) * 3;
        let scale = 10_f64.powi(exponent);
        if exponent != 0 {
            prefix = if exponent == -6 {
                "μ"
            } else {
                PREFIXES
                    .iter()
                    .find(|(_, _, m)| (m / scale - 1.).abs() < 1e-12)
                    .ok_or_else(invalid)?
                    .1
            };
            value /= scale;
        }
    }
    if (value - 1.).abs() <= 1e-5 * value.abs().max(1.) {
        Ok(format!("{prefix}{symbol}"))
    } else if symbol.is_empty() {
        Ok(number(value))
    } else {
        Ok(format!("{} {prefix}{symbol}", number(value)))
    }
}

/// Render ordered SBML factors using the factory's plain or LaTeX notation.
pub fn format(factors: &[Factor], format: &str) -> Result<String> {
    let latex = match format {
        "latex" => true,
        "str" => false,
        _ => {
            return Err(Error::Request(
                "expected 'str' or 'latex' for unit format".into(),
            ));
        }
    };
    let mut numerator = Vec::new();
    let mut denominator = Vec::new();
    for factor in factors {
        let exponent = factor.exponent;
        if exponent == 0. {
            continue;
        }
        let mut label = term(factor)?;
        if label.is_empty() {
            continue;
        }
        if exponent.abs() != 1. {
            if label.contains(' ') {
                label = format!("({label})");
            }
            label.push('^');
            label.push_str(&number(exponent.abs()));
        }
        if exponent > 0. {
            numerator.push(label);
        } else {
            denominator.push(label);
        }
    }
    let product = if latex { " \\cdot " } else { "*" };
    let fraction = !denominator.is_empty();
    for terms in [&mut numerator, &mut denominator] {
        if terms.len() > 1 || (!latex && fraction) {
            for label in terms {
                if label.contains(' ') && !label.starts_with('(') {
                    *label = if latex {
                        format!("\\left({label}\\right)")
                    } else {
                        format!("({label})")
                    };
                }
            }
        }
    }
    let top = numerator.join(product);
    if !fraction {
        return Ok(if top.is_empty() || top == "1" {
            "-".to_owned()
        } else {
            top
        });
    }
    let top = if top.is_empty() { "1" } else { &top };
    let bottom = denominator.join(if latex { product } else { "/" });
    Ok(if latex {
        format!("\\frac{{{top}}}{{{bottom}}}")
    } else {
        format!("{top}/{bottom}")
    })
}
