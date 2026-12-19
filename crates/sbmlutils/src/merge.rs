//! Combine Level 3 Core definitions using the Python factory's ordering rules.
use crate::{Error, Result, build::Model};
use std::collections::HashMap;

/// Consume definitions without cloning the underlying lists. Scalar fields, including
/// the model id, come from the last definition. Unit definitions keep the first
/// position of an id and its last definition. The host checks for other conflicts.
pub fn definitions(models: Vec<Model>) -> Result<Model> {
    let mut iter = models.into_iter();
    let mut merged = iter
        .next()
        .ok_or_else(|| Error::Request("expected at least one model".into()))?;
    let mut units = Vec::new();
    let mut positions = HashMap::new();
    let mut collect = |model: &mut Model| {
        for unit in model.units.drain(..) {
            if let Some(&i) = positions.get(&unit.id) {
                units[i] = unit;
            } else {
                positions.insert(unit.id.clone(), units.len());
                units.push(unit);
            }
        }
    };
    collect(&mut merged);
    for mut next in iter {
        if next.version != merged.version {
            return Err(Error::Unsupported(
                "cannot merge different SBML versions".into(),
            ));
        }
        collect(&mut next);
        // Keep the new scalar fields and move each accumulated list forward.
        macro_rules! append {
            ($($list:ident),+) => {$(
                merged.$list.append(&mut next.$list);
                next.$list = merged.$list;
            )+};
        }
        append!(
            compartments,
            species,
            parameters,
            functions,
            assignments,
            rules,
            constraints,
            reactions,
            events
        );
        merged = next;
    }
    merged.units = units;
    Ok(merged)
}
