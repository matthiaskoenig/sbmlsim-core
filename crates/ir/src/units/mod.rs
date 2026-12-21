//! The units of the entities and selections of a model as sbmlsim names them, text a unit
//! registry such as pint parses; nothing is computed with them.
//!
//! It is the port of `UnitsInformation.from_sbml_doc` of `sbmlsim.units` (sbmlsim 0.54) on
//! the SBML of Level 3 sbmlsim hands to the engine, which names a unit id by `model_uid_dict`
//! and a unit definition by `Units.udef_to_str`, and of the unit libsbml 5.21.2 derives for a
//! kinetic law ([`formula`]), which sbmlsim names by the first unit definition of the model of
//! the same unit (`unit_signature`) or else writes itself. The map has the key `time`, the
//! time unit of the model (`second` without one), every compartment, species (its amount and
//! its concentration `[S]`) and parameter (empty without units), every reaction with a kinetic
//! law and every kinetic law with an id; an entity of the id `time` replaces the time unit, as
//! in sbmlsim. `testdata/model_units` pins it against sbmlsim.
//!
//! A unit definition whose expression is no unit of pint (a factor which is no prefix, e.g.
//! `(133.322*newton)/m^2`) is named by its id, or `<id>_<n>` where pint has the id as another
//! unit, as `UnitsInformation._define` names it in a new process, and the description carries such a
//! name with its expression (`unit_definitions` of `model/2`) so a registry reads it; sbmlsim
//! defines it in the registry of its process, so a model it reads after another one with a different unit of
//! that id names it otherwise, which a description cannot know.
//!
//! sbmlsim converts a document of an older level to Level 3 with libsbml before it reads the
//! units; the reader reads such a document into Level 3 itself and states the built in units
//! of the model, of a species (`substance`) and of a compartment (by its dimensions) as that
//! conversion does, but names some units close to but not as it does (the time `s` where
//! sbmlsim has `second`), so the units of an older level are pinned by the fixtures of the
//! scan (`testdata/scan`, the repressilator of Level 2) only.

mod algebra;
mod formula;
mod text;

use std::collections::BTreeMap;

use sbmlsim_sbml::Model;
use sbmlsim_units::Registry;

use algebra::{DIMENSIONLESS, Definition, Unit, kind_of, pow, reorder};
use formula::Formatter;
pub(crate) use text::quotient;
use text::{isclose, udef_to_str};

/// The predefined units of SBML Level 2, which `model_uid_dict` names for every level.
const PREDEFINED: [(&str, &str); 5] = [
    ("substance", "mole"),
    ("volume", "litre"),
    ("area", "meter^2"),
    ("length", "meter"),
    ("time", "second"),
];

/// A unit of the units of a model in the order sbmlsim sets them (`_unit_entries` of
/// `sbmlsim.units`), with the unit ids it names left to the names of a registry: the expression
/// of a unit id is the one of `model_uid_dict`, which depends on the units the registry has.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UnitEntry {
    /// The unit of a unit id: the time, the amount of a species, a compartment, a parameter.
    Uid {
        /// The id, `time` or the id of an entity.
        key: String,
        /// The unit id, empty without units.
        uid: String,
    },
    /// The concentration `[S]` of a species, the quotient of the expressions of its substance
    /// and the size it is per (`Units.quotient`).
    Quotient {
        /// `[S]`.
        key: String,
        /// The unit id of the substance.
        substance: String,
        /// The unit id of the size.
        volume: String,
    },
    /// A unit as it is: `second` of a time without units, the empty unit of a concentration
    /// without one of its units.
    Text {
        /// The id.
        key: String,
        /// The unit.
        text: String,
    },
    /// The unit libsbml derives for the kinetic law of a reaction, by the id of the reaction
    /// and of the kinetic law: the first unit definition of the same unit (`uid`, whose
    /// expression it is), else its own expression (`text`, `Units.udef_to_str`).
    Derived {
        /// The id.
        key: String,
        /// The unit definition of the same unit.
        uid: Option<String>,
        /// The expression of the derived unit.
        text: String,
    },
}

impl UnitEntry {
    /// The id the entry gives the unit of.
    #[must_use]
    pub fn key(&self) -> &str {
        match self {
            Self::Uid { key, .. }
            | Self::Quotient { key, .. }
            | Self::Text { key, .. }
            | Self::Derived { key, .. } => key,
        }
    }
}

/// The units of a model as sbmlsim reads them, see the module.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModelUnits {
    /// The unit of every id with the names of the unit definitions of [`unit_names`], the
    /// units of the description `model/2`.
    pub units: BTreeMap<String, String>,
    /// The unit definitions named because pint has no unit of them, name to expression.
    pub defined: BTreeMap<String, String>,
    /// The units in the order sbmlsim sets them.
    pub entries: Vec<UnitEntry>,
    /// The unit id a compartment or a parameter declares (its attribute `units`).
    pub declared: Vec<(String, String)>,
    /// The unit definitions of the model with their expressions, in their order, the built in
    /// units of Level 1 and 2 after the ones of the model.
    pub definitions: Vec<(String, String)>,
    /// The ids without units or whose derived unit is no unit definition.
    pub missing: Vec<String>,
}

/// The units sbmlsim gives the entities of a model, see the module.
pub(crate) fn model_units(model: &Model) -> ModelUnits {
    let definitions = definitions(model);
    // the built in units of a document of Level 1 or 2 are unit definitions of the model, as
    // libsbml's conversion to Level 3 writes them
    let real = definitions.clone();
    let (names, defined) = unit_names(&real);
    let id = |uid: Option<&String>| uid.map_or(String::new(), String::clone);
    let mut entries = Vec::new();
    let mut declared = Vec::new();
    let mut missing = Vec::new();
    match model.time_units.as_deref() {
        Some(uid) if !uid.is_empty() => entries.push(UnitEntry::Uid {
            key: "time".into(),
            uid: uid.into(),
        }),
        _ => {
            missing.push("time".to_string());
            entries.push(UnitEntry::Text {
                key: "time".into(),
                text: "second".into(),
            });
        }
    }
    // the entities in the order of `getAllElementIdList`; a later one of an id replaces an
    // earlier one
    for c in &model.compartments {
        let uid = id(c.units.as_ref());
        if !uid.is_empty() {
            declared.push((c.id.clone(), uid.clone()));
        }
        entries.push(UnitEntry::Uid {
            key: c.id.clone(),
            uid,
        });
    }
    for s in &model.species {
        let substance = id(s.substance_units.as_ref());
        // the units of its compartment: libsbml's conversion to Level 3 drops the
        // `spatialSizeUnits` of Level 2 Version 1 and 2
        let volume = model
            .compartments
            .iter()
            .find(|c| c.id == s.compartment)
            .map_or(String::new(), |c| id(c.units.as_ref()));
        entries.push(UnitEntry::Uid {
            key: s.id.clone(),
            uid: substance.clone(),
        });
        let key = format!("[{}]", s.id);
        if substance.is_empty() || volume.is_empty() {
            missing.push(key.clone());
            entries.push(UnitEntry::Text {
                key,
                text: String::new(),
            });
        } else {
            entries.push(UnitEntry::Quotient {
                key,
                substance,
                volume,
            });
        }
    }
    for p in &model.parameters {
        let uid = id(p.units.as_ref());
        if !uid.is_empty() {
            declared.push((p.id.clone(), uid.clone()));
        }
        entries.push(UnitEntry::Uid {
            key: p.id.clone(),
            uid,
        });
    }
    let signatures: Vec<(&str, Signature)> = real
        .iter()
        .map(|(uid, ud)| (uid.as_str(), signature(ud)))
        .collect();
    for r in &model.reactions {
        let Some(law) = &r.kinetic_law else { continue };
        let Some(math) = &law.math else { continue };
        let ud = Formatter::new(model, &definitions, &law.local_parameters).of(math);
        let uid = matching(&ud, &signatures).map(str::to_string);
        let text = udef_to_str(&ud);
        let keys = std::iter::once(r.id.clone()).chain(law.id.clone());
        for key in keys {
            if uid.is_none() {
                missing.push(key.clone());
            }
            entries.push(UnitEntry::Derived {
                key,
                uid: uid.clone(),
                text: text.clone(),
            });
        }
    }
    // the order of `getAllElementIdList`, in which the ids of the unit definitions come before
    // the entities: an entity of the id of a unit definition (a parameter `mumole_per_mmole` of
    // the unit `mumole_per_mmole`) is set at the place of the unit definition, its concentration
    // with it
    let owner = |key: &str| -> String {
        key.strip_prefix('[')
            .and_then(|k| k.strip_suffix(']'))
            .unwrap_or(key)
            .to_string()
    };
    let rank = |k: usize, entry: &UnitEntry| -> (usize, usize) {
        if k == 0 {
            return (0, 0);
        }
        let id = owner(entry.key());
        match model.unit_definitions.iter().position(|u| u.id == id) {
            Some(position) => (1, position),
            None => (2, 0),
        }
    };
    let mut ranked: Vec<((usize, usize), usize, UnitEntry)> = entries
        .into_iter()
        .enumerate()
        .map(|(k, entry)| (rank(k, &entry), k, entry))
        .collect();
    ranked.sort_by_key(|(rank, k, _)| (*rank, *k));
    let entries: Vec<UnitEntry> = ranked.into_iter().map(|(_, _, entry)| entry).collect();
    let expression = |uid: &str| -> String {
        if let Some(name) = names.get(uid) {
            return name.clone();
        }
        if uid.is_empty() {
            return "dimensionless".into();
        }
        PREDEFINED
            .iter()
            .find(|(id, _)| *id == uid)
            .map_or_else(|| uid.to_string(), |(_, e)| (*e).to_string())
    };
    let of = |uid: &str| {
        if uid.is_empty() {
            String::new()
        } else {
            expression(uid)
        }
    };
    let mut units = BTreeMap::new();
    for (k, entry) in entries.iter().enumerate() {
        let unit = match entry {
            // the time, the first entry, has the expression of its unit id
            UnitEntry::Uid { uid, .. } if k == 0 => expression(uid),
            UnitEntry::Uid { uid, .. } => of(uid),
            UnitEntry::Quotient {
                substance, volume, ..
            } => quotient(&expression(substance), &expression(volume)),
            UnitEntry::Text { text, .. } => text.clone(),
            UnitEntry::Derived { uid, text, .. } => match uid {
                Some(uid) => expression(uid),
                None => text.clone(),
            },
        };
        units.insert(entry.key().to_string(), unit);
    }
    let definitions = real
        .iter()
        .map(|(uid, ud)| (uid.clone(), udef_to_str(ud)))
        .collect();
    ModelUnits {
        units,
        defined,
        entries,
        declared,
        definitions,
        missing,
    }
}

/// The units sbmlsim gives the entities of a model, see the module, and the unit definitions
/// named by their id because pint has no unit of them (name to expression).
pub(crate) fn units_of(model: &Model) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let units = model_units(model);
    (units.units, units.defined)
}

/// The unit definitions of the model with their units in the order of their kinds, in which
/// sbmlsim leaves them.
fn definitions(model: &Model) -> Vec<(String, Definition)> {
    model
        .unit_definitions
        .iter()
        .map(|d| {
            let mut ud: Definition = d
                .units
                .iter()
                .map(|u| Unit {
                    kind: kind_of(&u.kind),
                    exponent: u.exponent,
                    scale: u.scale,
                    multiplier: u.multiplier,
                    checking: false,
                })
                .collect();
            reorder(&mut ud);
            (d.id.clone(), ud)
        })
        .collect()
}

/// The names of the unit definitions, `model_uid_dict`: the expression of a definition, or the
/// name `UnitsInformation._define` gives a definition which is no unit of pint; and the names
/// it defines with their expressions, which a registry needs to read them.
fn unit_names(
    definitions: &[(String, Definition)],
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let registry = Registry::new();
    let mut names = BTreeMap::new();
    let mut defined_names = BTreeMap::new();
    for (uid, ud) in definitions {
        let expression = udef_to_str(ud);
        let name = if text::is_pint_unit(&expression) {
            expression
        } else {
            let name = defined(&registry, uid, &expression);
            if name != *uid {
                defined_names.insert(name.clone(), expression);
            }
            name
        };
        names.insert(uid.clone(), name);
    }
    (names, defined_names)
}

/// The number of hexadecimal digits of the SHA-256 of its expression which the name of a unit
/// with a factor carries, `UNIT_HASH_LENGTH` of `sbmlsim.units`.
const UNIT_HASH_LENGTH: usize = 8;

/// `UnitsInformation._define`: the id if pint has it as the same unit, else
/// `<id>_<hash>`, the first [`UNIT_HASH_LENGTH`] hexadecimal digits of the SHA-256 of the
/// expression, so the name of a unit is a function of its definition alone, as sbmlsim names it
/// in the registry the models of its process share (sbmlsim 0.68, sbmlsim-core 0.67).
fn defined(registry: &Registry, uid: &str, expression: &str) -> String {
    use sha2::{Digest, Sha256};
    // Match sbmlsim's _same_unit. Absolute tolerances conflate small
    // scales, and the relative comparison is independent of root units.
    if let (Ok(unit), Ok(existing)) = (registry.parse(expression), registry.parse(uid))
        && existing.dims == unit.dims
        && (existing.factor - unit.factor).abs()
            <= 1e-5 * existing.factor.abs().max(unit.factor.abs())
    {
        return uid.to_string();
    }
    let digest = Sha256::digest(expression.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("{uid}_{}", &hex[..UNIT_HASH_LENGTH])
}

/// `unit_signature` of sbmlsim: the kinds with their summed exponents (dimensionless left out,
/// a kind whose exponents cancel left out) and the factor of the multipliers and scales.
type Signature = (Vec<(usize, f64)>, f64);

fn signature(ud: &Definition) -> Signature {
    let mut exponents: Vec<(usize, f64)> = Vec::new();
    let mut factor = 1.0;
    for u in ud {
        factor *= pow(u.multiplier * pow(10.0, f64::from(u.scale)), u.exponent);
        if u.kind == DIMENSIONLESS {
            continue;
        }
        match exponents.iter_mut().find(|(k, _)| *k == u.kind) {
            Some((_, e)) => *e += u.exponent,
            None => exponents.push((u.kind, u.exponent)),
        }
    }
    exponents.retain(|(_, e)| *e != 0.0);
    exponents.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    (exponents, factor)
}

/// `_matching_unit_definition`: the id of the first unit definition of the same signature, the
/// factors within a relative 1e-12.
fn matching<'a>(ud: &Definition, signatures: &[(&'a str, Signature)]) -> Option<&'a str> {
    let (kinds, factor) = signature(ud);
    signatures
        .iter()
        .find(|(_, (other_kinds, other_factor))| {
            *other_kinds == kinds && isclose(*other_factor, factor, 1e-12, 0.0)
        })
        .map(|(uid, _)| *uid)
}

#[cfg(test)]
mod tests {
    use super::{Registry, defined};

    #[test]
    fn small_scales_are_compared_relatively() {
        let registry = Registry::new();
        assert_eq!(
            defined(&registry, "picosecond", "1.000001e-12*second"),
            "picosecond"
        );
        assert!(defined(&registry, "picosecond", "2.5e-12*second").starts_with("picosecond_"));
    }
}
