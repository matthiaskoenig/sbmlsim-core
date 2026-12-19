//! Reaction equations in the sbmlutils factory notation.
use crate::{
    Error, Result,
    build::{Modifier, Reference},
    valid_sid,
};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Equation {
    pub reversible: bool,
    pub reactants: Vec<Reference>,
    pub products: Vec<Reference>,
    pub modifiers: Vec<Modifier>,
}

#[derive(Clone, Copy, PartialEq)]
enum Syntax {
    Strict,
    Factory,
}

impl Syntax {
    fn number(self, value: &str) -> Option<f64> {
        // Python float() permits a single underscore between digits. Never
        // strip underscores in symbolic coefficients such as k_1 or _12.
        if self == Self::Factory && value.contains('_') {
            let bytes = value.as_bytes();
            for (i, _) in value.match_indices('_') {
                if i == 0
                    || !bytes[i - 1].is_ascii_digit()
                    || !bytes.get(i + 1).is_some_and(u8::is_ascii_digit)
                {
                    return None;
                }
            }
            return value.replace('_', "").parse().ok();
        }
        value.parse().ok()
    }

    fn identifier(self, value: &str) -> Result<String> {
        if self == Self::Strict && !valid_sid(value) {
            return Err(Error::Request(format!(
                "invalid equation identifier '{value}'"
            )));
        }
        Ok(value.into())
    }
}

fn reference(part: &str, syntax: Syntax) -> Result<Reference> {
    let (id, stoichiometry, species) = match part.find(|c: char| c.is_whitespace() || c == '*') {
        None => (None, Some(1.0), part),
        Some(i) => {
            let (coefficient, tail) = part.split_at(i);
            let tail = tail.trim_start();
            let species = tail.strip_prefix('*').unwrap_or(tail).trim_start();
            match syntax.number(coefficient) {
                Some(n) if n.is_finite() && !coefficient.starts_with('-') => {
                    (None, Some(n), species)
                }
                Some(_) => {
                    return Err(Error::Request(
                        "Expected finite nonnegative stoichiometry.".into(),
                    ));
                }
                None => (Some(syntax.identifier(coefficient)?), None, species),
            }
        }
    };
    let species = if syntax == Syntax::Factory && species.contains(char::is_whitespace) {
        species.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        syntax.identifier(species)?
    };
    Ok(Reference {
        id,
        name: None,
        meta_id: None,
        sbo_term: None,
        extensions: None,
        species,
        stoichiometry,
        constant: stoichiometry.is_some(),
    })
}

fn side(input: &str, syntax: Syntax) -> Result<Vec<Reference>> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let mut result = Vec::new();
    let mut start = 0;
    let mut push = |part: &str| {
        let part = part.trim();
        if part.is_empty() {
            return Err(Error::Request(format!(
                "Invalid equation side: '{input}'. A '+' must separate two species."
            )));
        }
        result.push(reference(part, syntax)?);
        Ok(())
    };
    for (i, sign) in input.match_indices(['+', '-']) {
        // Keep exponent signs, but split S1e+2 B at the operator after S1e.
        let current = &input[start..i];
        if let Some(mantissa) = current.strip_suffix(['e', 'E'])
            && input.as_bytes().get(i + 1).is_some_and(u8::is_ascii_digit)
            && syntax.number(mantissa.trim_start()).is_some()
        {
            continue;
        }
        if sign == "-" {
            return Err(Error::Request(format!(
                "Invalid equation side: '{input}'. Parts are separated by '+', a '-' and negative stoichiometries are not supported."
            )));
        }
        push(current)?;
        start = i + 1;
    }
    push(&input[start..])?;
    Ok(result)
}

/// Parse a reaction, allowing empty source/sink sides and one trailing modifier list.
/// A symbolic coefficient names a nonconstant reference with no initial stoichiometry.
pub fn parse(input: &str) -> Result<Equation> {
    parse_with(input, Syntax::Strict)
}

/// Parse an authoring expression before validating the model's identifiers.
/// Factory labels may contain spaces and other characters outside the SId syntax.
pub fn parse_factory(input: &str) -> Result<Equation> {
    parse_with(input, Syntax::Factory)
}

fn parse_with(input: &str, syntax: Syntax) -> Result<Equation> {
    if input.len() > 65_536 {
        return Err(Error::Limit("reaction equation exceeds 64 KiB".into()));
    }
    let invalid_modifiers = || {
        Error::Request(format!(
            "Invalid equation: {input}. Modifier list could not be parsed, use a single list '[M1, M2]' at the end of the equation."
        ))
    };
    let (body, list) = match input.split_once('[') {
        Some((body, tail)) => (
            body,
            tail.trim_end()
                .strip_suffix(']')
                .ok_or_else(invalid_modifiers)?,
        ),
        None => (input, ""),
    };
    if body.contains(']') || list.contains(['[', ']']) {
        return Err(invalid_modifiers());
    }
    let mut modifiers = Vec::new();
    for species in list
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        modifiers.push(Modifier {
            id: None,
            name: None,
            meta_id: None,
            sbo_term: None,
            extensions: None,
            species: syntax.identifier(species)?,
        });
    }
    // Empty equations are used for placeholder reactions in comp models.
    let (left, right, reversible) = if input.is_empty() {
        ("", "", true)
    } else {
        let mut arrows = body.match_indices('>').filter_map(|(i, _)| {
            body[..i]
                .strip_suffix(['-', '='])
                .map(|left| (left, &body[i + 1..]))
        });
        let (left, right) = arrows.next().filter(|_|arrows.next().is_none()).ok_or_else(|| {
            Error::Request(format!("Invalid equation: {input}. Equation could not be split into left and right side, use a single '<=>' or '=>' as separator."))
        })?;
        (
            left.strip_suffix('<').unwrap_or(left),
            right,
            left.ends_with('<'),
        )
    };
    Ok(Equation {
        reactants: side(left, syntax)?,
        products: side(right, syntax)?,
        reversible,
        modifiers,
    })
}
