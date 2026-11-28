//! Portable, bounded input for rendering individual pages of expanded linked equations.

use crate::{Analysis, Ast, Dialect, K, PreparedSystem, SymbolMap};
use sbmlsim_document::AstNumber;
use serde::{Deserialize, Serialize, Serializer};
use std::collections::{BTreeMap, HashSet};

const MAX_PLAN_BYTES: usize = 4 * 1024 * 1024;
const MAX_PLAN_NODES: usize = 80_000;
const MAX_PLAN_DEPTH: usize = 48;
const MAX_ROW_NODES: usize = 4_096;
const MAX_ROW_DEPTH: usize = 96;
const MAX_ROW_BYTES: usize = 32 * 1024;
const MAX_PAGE_ROWS: usize = 24;

#[derive(Deserialize, Serialize)]
enum Number {
    Integer(i64),
    Real(String),
    Scientific(String, i64),
    Rational(i64, i64),
}

impl From<&AstNumber> for Number {
    fn from(number: &AstNumber) -> Self {
        match number {
            AstNumber::Integer(i) => Self::Integer(*i),
            AstNumber::Real(value) => Self::Real(value.to_string()),
            AstNumber::RealE { mantissa, exponent } => {
                Self::Scientific(mantissa.to_string(), *exponent)
            }
            AstNumber::Rational {
                numerator,
                denominator,
            } => Self::Rational(*numerator, *denominator),
        }
    }
}

impl Number {
    fn ast(&self) -> Option<AstNumber> {
        Some(match self {
            Self::Integer(i) => AstNumber::Integer(*i),
            Self::Real(value) => AstNumber::Real(value.parse().ok()?),
            Self::Scientific(mantissa, exponent) => AstNumber::RealE {
                mantissa: mantissa.parse().ok()?,
                exponent: *exponent,
            },
            Self::Rational(numerator, denominator) => AstNumber::Rational {
                numerator: *numerator,
                denominator: *denominator,
            },
        })
    }
}

#[derive(Deserialize, Serialize)]
struct Expression(i32, Option<String>, Option<Number>, Vec<Expression>);

impl Expression {
    fn encode(ast: &Ast, remaining: &mut usize, depth: usize) -> Option<Self> {
        if depth > MAX_PLAN_DEPTH {
            return None;
        }
        *remaining = remaining.checked_sub(1)?;
        Some(Self(
            ast.kind as i32,
            ast.name.clone(),
            ast.number.as_ref().map(Number::from),
            ast.children
                .iter()
                .map(|child| Self::encode(child, remaining, depth + 1))
                .collect::<Option<Vec<_>>>()?,
        ))
    }
}

#[derive(Deserialize, Serialize)]
struct Plan {
    odes: Vec<Expression>,
    reactions: Vec<String>,
    rates: BTreeMap<String, Expression>,
    assignments: BTreeMap<String, Expression>,
    #[serde(serialize_with = "serialize_symbols")]
    symbols: SymbolMap,
}

fn serialize_symbols<S: Serializer>(symbols: &SymbolMap, output: S) -> Result<S::Ok, S::Error> {
    symbols.iter().collect::<BTreeMap<_, _>>().serialize(output)
}

impl Plan {
    fn encode(&self) -> Option<String> {
        let encoded = serde_json::to_string(self).ok()?;
        (encoded.len() <= MAX_PLAN_BYTES).then_some(encoded)
    }
}

/// The equation section being rendered.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExpansionSection {
    /// The right-hand sides of the state equations.
    Odes,
    /// The kinetic laws of reactions.
    Reactions,
}

/// One bounded range of visible rows. Output positions are unchanged.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpansionRequest {
    /// The targeted section.
    pub section: ExpansionSection,
    /// The zero-based position of the first row.
    pub start: usize,
    /// How many rows to render (at most 24).
    pub count: usize,
    /// Expand reaction names in state equations.
    pub inline_rates: bool,
    /// Expand assignment rules in reaction definitions.
    pub inline_assignments: bool,
}

/// A changed right-hand side or a compact row that hit the expansion limit.
#[derive(Serialize)]
pub struct ExpandedRow {
    /// The absolute row position in the section.
    pub position: usize,
    /// The replacement lines, absent if a limit was reached.
    pub lines: Option<Vec<String>>,
}

pub(super) fn plan(
    analysis: &Analysis,
    prepared: &PreparedSystem,
    symbols: &SymbolMap,
) -> Option<String> {
    if analysis.reactions.is_empty() {
        return None;
    }
    let mut remaining = MAX_PLAN_NODES;
    let odes = analysis
        .odes
        .iter()
        .filter(|ode| analysis.shows_ode(ode, prepared))
        .map(|ode| {
            Expression::encode(
                prepared.state_rhs.get(&ode.sid).unwrap_or(&ode.rhs),
                &mut remaining,
                1,
            )
        })
        .collect::<Option<Vec<_>>>()?;
    let rates = analysis
        .reactions
        .iter()
        .map(|reaction| {
            let expression = Expression::encode(&reaction.rate, &mut remaining, 1)?;
            Some((reaction.sid.clone(), expression))
        })
        .collect::<Option<BTreeMap<_, _>>>()?;
    let assignments = prepared
        .assignments
        .iter()
        .filter(|assignment| assignment.origin == "assignment_rule")
        .map(|assignment| {
            let expression = Expression::encode(&assignment.math, &mut remaining, 1)?;
            Some((assignment.sid.clone(), expression))
        })
        .collect::<Option<BTreeMap<_, _>>>()?;
    Plan {
        odes,
        reactions: analysis.reactions.iter().map(|r| r.sid.clone()).collect(),
        rates,
        assignments,
        symbols: symbols.clone(),
    }
    .encode()
}

#[derive(Clone, Copy)]
struct Scope {
    rates: bool,
    assignments: bool,
}

struct Expansion<'a> {
    plan: &'a Plan,
    active: HashSet<&'a str>,
    remaining: usize,
    output: usize,
    changed: bool,
    inline_assignments: bool,
}

impl<'a> Expansion<'a> {
    fn expression(
        &mut self,
        expression: &'a Expression,
        scope: Scope,
        depth: usize,
    ) -> Option<Ast> {
        if depth > MAX_ROW_DEPTH {
            return None;
        }
        self.remaining = self.remaining.checked_sub(1)?;
        let Expression(kind, name, number, children) = expression;
        let kind = K::from_code(*kind);
        if kind == K::Name
            && let Some(sid) = name.as_deref()
        {
            let rate = scope.rates.then(|| self.plan.rates.get(sid)).flatten();
            let assignment = scope
                .assignments
                .then(|| self.plan.assignments.get(sid))
                .flatten();
            if let Some(definition) = rate.or(assignment) {
                if !self.active.insert(sid) {
                    return None;
                }
                self.changed = true;
                let ast = self.expression(
                    definition,
                    Scope {
                        rates: scope.rates,
                        assignments: scope.assignments || self.inline_assignments,
                    },
                    depth + 1,
                );
                self.active.remove(sid);
                return ast;
            }
        }
        let payload = name.as_deref().map_or(0, |sid| {
            self.plan.symbols.get(sid).map_or(sid.len(), String::len)
        });
        self.output = self.output.checked_sub(payload.saturating_add(24))?;
        Some(Ast {
            kind,
            name: name.clone(),
            number: number.as_ref().and_then(Number::ast),
            units: None,
            children: children
                .iter()
                .map(|child| self.expression(child, scope, depth + 1))
                .collect::<Option<Vec<_>>>()?,
        })
    }
}

/// Render one page of linked LaTeX from a plan produced by
/// [`crate::typeset_with_expansion`]. Rows that could not be expanded keep their
/// compact form. Unchanged rows are omitted.
pub fn expand_equations(plan: &str, request: ExpansionRequest) -> Result<Vec<ExpandedRow>, String> {
    if plan.len() > MAX_PLAN_BYTES || request.count > MAX_PAGE_ROWS {
        return Err("The equation expansion request exceeds its size limit.".into());
    }
    let plan: Plan = serde_json::from_str(plan).map_err(|error| error.to_string())?;
    let (scope, len) = match request.section {
        ExpansionSection::Odes if request.inline_rates => (
            Scope {
                rates: true,
                assignments: false,
            },
            plan.odes.len(),
        ),
        ExpansionSection::Reactions if request.inline_assignments => (
            Scope {
                rates: false,
                assignments: true,
            },
            plan.reactions.len(),
        ),
        _ => return Ok(vec![]),
    };
    let end = request.start.saturating_add(request.count).min(len);
    let mut rows = Vec::new();
    for position in request.start..end {
        let expression = match request.section {
            ExpansionSection::Odes => &plan.odes[position],
            ExpansionSection::Reactions => plan
                .rates
                .get(&plan.reactions[position])
                .ok_or("The equation expansion plan is incomplete.")?,
        };
        let mut expansion = Expansion {
            plan: &plan,
            active: HashSet::new(),
            remaining: MAX_ROW_NODES,
            output: MAX_ROW_BYTES,
            changed: false,
            inline_assignments: request.inline_assignments,
        };
        let math = expansion.expression(expression, scope, 1);
        if !expansion.changed && math.is_some() {
            continue;
        }
        let lines = math
            .and_then(|math| Dialect::Latex.lines(&math, &plan.symbols).ok())
            .filter(|lines| lines.iter().map(String::len).sum::<usize>() <= MAX_ROW_BYTES);
        rows.push(ExpandedRow { position, lines });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Links,
        ast::{name, node, number},
        typeset_with_expansion,
    };
    use sbmlsim_reader::read;

    const XML: &str = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
      <model id="m">
        <listOfCompartments><compartment id="V" size="1" constant="false"/></listOfCompartments>
        <listOfSpecies><species id="S" compartment="V" initialConcentration="1" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/></listOfSpecies>
        <listOfParameters>
          <parameter id="k" value="1" constant="true"/><parameter id="a" constant="false"/><parameter id="b" constant="false"/>
        </listOfParameters>
        <listOfRules>
          <assignmentRule variable="a"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><plus/><ci>b</ci><cn>2</cn></apply></math></assignmentRule>
          <assignmentRule variable="b"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>k</ci><ci>S</ci></apply></math></assignmentRule>
          <rateRule variable="V"><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>k</ci></math></rateRule>
        </listOfRules>
        <listOfReactions><reaction id="R" reversible="false">
          <listOfReactants><speciesReference species="S" stoichiometry="1" constant="true"/></listOfReactants>
          <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci>a</ci><ci>V</ci></apply></math></kineticLaw>
        </reaction></listOfReactions>
      </model>
    </sbml>"#;

    #[test]
    fn expands_rates_and_nested_assignments_without_confusing_volume_with_its_derivative() {
        let document = read(XML.as_bytes()).unwrap();
        let mut links = Links::default();
        for sid in ["V", "S", "k", "a", "b", "R"] {
            links
                .symbols
                .insert(sid.into(), format!("model/type:{sid}"));
        }
        let report = typeset_with_expansion(document.model.as_ref().unwrap(), &links).unwrap();
        let plan = report["expansionPlan"].as_str().unwrap();
        let species = report["odes"]
            .as_array()
            .unwrap()
            .iter()
            .position(|row| row["variable"] == "model/type:S")
            .unwrap();
        assert!(
            report["odes"][species]["lines"][0]
                .as_str()
                .unwrap()
                .contains("type:R")
        );
        let page = |section, start, inline_rates, inline_assignments| {
            expand_equations(
                plan,
                ExpansionRequest {
                    section,
                    start,
                    count: 1,
                    inline_rates,
                    inline_assignments,
                },
            )
            .unwrap()
        };

        let rates_only = page(ExpansionSection::Odes, species, true, false);
        let lines = rates_only[0].lines.as_ref().unwrap().join(" ");
        assert_eq!(rates_only[0].position, species);
        assert!(lines.contains("type:a"));
        assert!(!lines.contains("type:R"));

        let both = page(ExpansionSection::Odes, species, true, true);
        let lines = both[0].lines.as_ref().unwrap().join(" ");
        assert!(lines.contains("type:k"));
        assert!(lines.contains("type:S"));
        assert!(lines.contains(r"\frac"));
        assert!(lines.contains(r"\mathrm{d}"));
        assert!(!lines.contains("type:a"));
        assert!(!lines.contains("type:b"));
        assert!(!lines.contains("type:R"));

        let reaction = page(ExpansionSection::Reactions, 0, false, true);
        let lines = reaction[0].lines.as_ref().unwrap().join(" ");
        assert!(lines.contains("type:V"));
        assert!(lines.contains("type:k"));
        assert!(lines.contains("type:S"));
        assert!(!lines.contains("type:a"));
        assert!(!lines.contains("type:b"));
        assert!(page(ExpansionSection::Odes, species, false, true).is_empty());
        assert!(page(ExpansionSection::Reactions, 0, false, false).is_empty());
    }

    #[test]
    fn explosive_substitution_is_limited_without_returning_partial_latex() {
        let mut remaining = MAX_PLAN_NODES;
        let encode =
            |ast: &Ast, remaining: &mut usize| Expression::encode(ast, remaining, 1).unwrap();
        let mut assignments = BTreeMap::new();
        assignments.insert("a0".into(), encode(&number(1.0), &mut remaining));
        for i in 1..30 {
            let prior = format!("a{}", i - 1);
            let rhs = node(K::Plus, vec![name(&prior), name(&prior)]);
            assignments.insert(format!("a{i}"), encode(&rhs, &mut remaining));
        }
        let rate = encode(&name("a29"), &mut remaining);
        let plan = Plan {
            odes: vec![],
            reactions: vec!["R".into()],
            rates: BTreeMap::from([("R".into(), rate)]),
            assignments,
            symbols: SymbolMap::new(),
        }
        .encode()
        .unwrap();
        let rows = expand_equations(
            &plan,
            ExpansionRequest {
                section: ExpansionSection::Reactions,
                start: 0,
                count: 1,
                inline_rates: false,
                inline_assignments: true,
            },
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].lines.is_none());
    }
}
