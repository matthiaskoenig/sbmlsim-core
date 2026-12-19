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

fn sid(value: &str) -> Result<String> {
    if !valid_sid(value) {
        return Err(Error::Request(format!(
            "invalid equation identifier '{value}'"
        )));
    }
    Ok(value.into())
}

fn reference(part: &str) -> Result<Reference> {
    let part = part.trim();
    let (id, stoichiometry, species) = match part.find(|c: char| c.is_whitespace() || c == '*') {
        None => (None, Some(1.0), part),
        Some(i) => {
            let (coefficient, tail) = part.split_at(i);
            let tail = tail.trim_start();
            let species = tail.strip_prefix('*').unwrap_or(tail).trim_start();
            match coefficient.parse::<f64>() {
                Ok(n) if n.is_finite() && !coefficient.starts_with('-') => (None, Some(n), species),
                Ok(_) => {
                    return Err(Error::Request(
                        "expected finite nonnegative stoichiometry".into(),
                    ));
                }
                Err(_) => (Some(sid(coefficient)?), None, species),
            }
        }
    };
    Ok(Reference {
        id,
        name: None,
        meta_id: None,
        sbo_term: None,
        extensions: None,
        species: sid(species)?,
        stoichiometry,
        constant: stoichiometry.is_some(),
    })
}

fn side(input: &str) -> Result<Vec<Reference>> {
    if input.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut result = Vec::new();
    let mut start = 0;
    for (i, _) in input.match_indices('+') {
        // Keep the sign in a scientific coefficient such as 2.5e+2.
        let current = &input[start..i];
        if let Some(mantissa) = current.strip_suffix(['e', 'E'])
            && input.as_bytes().get(i + 1).is_some_and(u8::is_ascii_digit)
            && mantissa.trim_start().parse::<f64>().is_ok()
        {
            continue;
        }
        result.push(reference(current)?);
        start = i + 1;
    }
    result.push(reference(&input[start..])?);
    Ok(result)
}

/// Parse a reaction, allowing empty source/sink sides and one trailing modifier list.
/// A symbolic coefficient names a nonconstant reference with no initial stoichiometry.
pub fn parse(input: &str) -> Result<Equation> {
    if input.len() > 65_536 {
        return Err(Error::Limit("reaction equation exceeds 64 KiB".into()));
    }
    let mut modifiers = Vec::new();
    let body = if let Some((body, tail)) = input.split_once('[') {
        let list = tail
            .trim_end()
            .strip_suffix(']')
            .ok_or_else(|| Error::Request("expected closing ']' for modifiers".into()))?;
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
                species: sid(species)?,
            });
        }
        body
    } else {
        input
    };
    // Empty equations are used for placeholder reactions in comp models.
    let (left, right, reversible) = if input.is_empty() {
        ("", "", true)
    } else {
        let (left, right) = body
            .split_once('>')
            .and_then(|(head, right)| head.strip_suffix(['-', '=']).map(|left| (left, right)))
            .ok_or_else(|| {
                Error::Request("expected a reaction arrow (=>, ->, <=> or <->)".into())
            })?;
        (
            left.strip_suffix('<').unwrap_or(left),
            right,
            left.ends_with('<'),
        )
    };
    Ok(Equation {
        reactants: side(left)?,
        products: side(right)?,
        reversible,
        modifiers,
    })
}
