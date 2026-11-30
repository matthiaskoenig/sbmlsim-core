//! Determine algebraic unknowns before inferring dilution ODEs.
//!
//! This adapter preserves the compiler's SBML eligibility, dependency scopes and priorities.
//! The shared augmenting-path matcher can reassign earlier residuals in a coupled system.
use super::*;
use std::collections::VecDeque;

struct Dependencies<'a> {
    model: &'a Model,
    derivatives: HashSet<String>,
    remaining: usize,
}

impl Dependencies<'_> {
    fn reads(
        &mut self,
        math: &Ast,
        locals: &HashSet<String>,
        bindings: &HashMap<String, Vec<String>>,
        depth: usize,
    ) -> Result<Vec<String>, String> {
        if depth > 256 || self.remaining == 0 {
            return Err("algebraic dependency limit".into());
        }
        self.remaining -= 1;
        if math.kind == K::Name {
            let sid = math.name.as_deref().unwrap_or("");
            return Ok(bindings.get(sid).cloned().unwrap_or_else(|| {
                if locals.contains(sid) {
                    vec![]
                } else {
                    vec![sid.into()]
                }
            }));
        }
        if math.kind == K::FunctionRateOf {
            let Some(arg) = math.children.first().filter(|a| a.kind == K::Name) else {
                return Err("algebraic rateOf operand".into());
            };
            let sid = arg.name.as_deref().unwrap_or("");
            if bindings.contains_key(sid) {
                return Err("algebraic rateOf formal parameter".into());
            }
            if !locals.contains(sid) {
                self.derivatives.insert(sid.into());
                if let Some(s) = self
                    .model
                    .species
                    .iter()
                    .find(|s| s.element.id.as_deref() == Some(sid))
                    && s.has_only_substance_units != Some(true)
                {
                    self.derivatives.insert(s.compartment.clone());
                }
            }
            return Ok(vec![]);
        }
        if math.kind == K::Function {
            let f = self
                .model
                .function_definitions
                .iter()
                .find(|f| f.element.id == math.name);
            let Some(lambda) = f.and_then(|f| f.math.as_ref()) else {
                return Err("algebraic function definition".into());
            };
            if lambda.children.len() != math.children.len() + 1 {
                return Err("algebraic function arguments".into());
            }
            let mut bound = HashMap::new();
            for (formal, actual) in lambda.children.iter().zip(&math.children) {
                // Visit even unused actuals: their rateOf operands still exclude unknowns.
                let reads = self.reads(actual, locals, bindings, depth + 1)?;
                bound.insert(formal.name.clone().unwrap_or_default(), reads);
            }
            return self.reads(
                lambda.children.last().unwrap(),
                &HashSet::new(),
                &bound,
                depth + 1,
            );
        }
        let mut reads = Vec::new();
        let mut seen = HashSet::new();
        for child in &math.children {
            for sid in self.reads(child, locals, bindings, depth + 1)? {
                if seen.insert(sid.clone()) {
                    reads.push(sid);
                }
            }
        }
        Ok(reads)
    }
    fn global(&mut self, math: &Ast) -> Result<Vec<String>, String> {
        self.reads(math, &HashSet::new(), &HashMap::new(), 0)
    }
}

/// A failed structural analysis never removes authored residuals. It conservatively suppresses
/// inferred dilution for possible unknowns and reports the unresolved derivative instead.
pub(super) fn unknowns(a: &mut Analysis<'_>, reacting: &HashSet<String>) {
    if a.algebraic.is_empty() {
        return;
    }
    let m = a.model;
    let mut entities = HashMap::new();
    for p in &m.parameters {
        entities.insert(
            id(&p.element),
            (p.constant.unwrap_or(true), p.value.is_some(), true),
        );
    }
    for c in &m.compartments {
        entities.insert(
            id(&c.element),
            (c.constant.unwrap_or(true), c.size.is_some(), false),
        );
    }
    for s in &m.species {
        entities.insert(
            id(&s.element),
            (
                s.constant.unwrap_or(false)
                    || (reacting.contains(&id(&s.element)) && s.boundary_condition != Some(true)),
                s.initial_amount.is_some() || s.initial_concentration.is_some(),
                false,
            ),
        );
    }
    for r in &m.reactions {
        for s in r
            .reactants
            .iter()
            .chain(&r.products)
            .filter(|s| s.element.id.is_some())
        {
            entities.insert(
                id(&s.element),
                (s.constant.unwrap_or(false), s.stoichiometry_set, false),
            );
        }
    }
    let analyze = || -> Result<HashSet<String>, String> {
        let mut deps = Dependencies {
            model: m,
            derivatives: HashSet::new(),
            remaining: 1_000_000,
        };
        let mut definitions = HashMap::new();
        let mut equations = Vec::new();
        for r in &m.rules {
            if let Some(math) = &r.math {
                let reads = deps.global(math)?;
                match r.kind {
                    RuleKind::Algebraic => equations.push(reads),
                    RuleKind::Assignment => {
                        definitions.insert(r.variable.clone().unwrap_or_default(), reads);
                    }
                    _ => {}
                }
            }
        }
        for r in &m.reactions {
            if let Some(law) = &r.kinetic_law
                && let Some(math) = &law.math
            {
                let locals = law
                    .local_parameters
                    .iter()
                    .map(|p| id(&p.element))
                    .collect();
                let reads = deps.reads(math, &locals, &HashMap::new(), 0)?;
                definitions.insert(id(&r.element), reads);
            }
        }
        for initial in &m.initial_assignments {
            if let Some(math) = &initial.math {
                deps.global(math)?;
            }
        }
        let mut event_targets = HashSet::new();
        for e in &m.events {
            for math in [
                e.trigger.as_ref().and_then(|t| t.math.as_ref()),
                e.delay.as_ref().and_then(|d| d.math.as_ref()),
                e.priority.as_ref().and_then(|p| p.math.as_ref()),
            ]
            .into_iter()
            .flatten()
            {
                deps.global(math)?;
            }
            for assignment in &e.event_assignments {
                if let Some(math) = &assignment.math {
                    event_targets.insert(assignment.variable.clone());
                    deps.global(math)?;
                }
            }
        }
        let mut ids: Vec<_> = entities.keys().cloned().collect();
        ids.sort_unstable();
        let indices: HashMap<_, _> = ids
            .iter()
            .enumerate()
            .map(|(i, s)| (s.as_str(), i))
            .collect();
        let eligible = |sid: &str| {
            entities.get(sid).is_some_and(|(constant, _, _)| !constant)
                && !a.rates.contains_key(sid)
                && !a.assignments.contains_key(sid)
                && !deps.derivatives.contains(sid)
        };
        let mut candidates = Vec::new();
        for reads in equations {
            let mut queue = VecDeque::from(reads);
            let mut seen = HashSet::new();
            let mut row = Vec::new();
            while let Some(sid) = queue.pop_front() {
                if seen.insert(sid.clone()) {
                    if eligible(&sid) {
                        row.push(indices[sid.as_str()]);
                    } else if let Some(reads) = definitions.get(&sid) {
                        queue.extend(reads.iter().cloned());
                    }
                }
            }
            candidates.push(row);
        }
        let priority: Vec<_> = ids
            .iter()
            .map(|sid| {
                let (_, value, parameter) = entities[sid];
                let given = value || a.initial.contains_key(sid);
                (!(parameter && !given), event_targets.contains(sid), given)
            })
            .collect();
        sbmlsim_structural::match_rows(&candidates, &priority)
            .map(|matched| matched.into_iter().map(|i| ids[i].clone()).collect())
            .map_err(|_| "algebraic variable matching".into())
    };
    match analyze() {
        Ok(unknowns) => a.algebraic_unknowns = unknowns,
        Err(kind) => {
            a.unsupported(&kind, "model");
            a.algebraic_unknowns = entities
                .into_iter()
                .filter(|(sid, (constant, _, _))| {
                    !constant && !a.rates.contains_key(sid) && !a.assignments.contains_key(sid)
                })
                .map(|(sid, _)| sid)
                .collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matched(body: &str) -> HashSet<String> {
        let xml = format!(r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m">{body}</model></sbml>"#)
            .replace("<math $>", r#"<math xmlns="http://www.w3.org/1998/Math/MathML">"#);
        let doc = sbmlsim_reader::read(xml.as_bytes()).unwrap();
        let links = Links::default();
        let mut a = Analysis::new(doc.model.as_ref().unwrap(), &links);
        a.read().unwrap();
        assert!(
            !a.unsupported
                .iter()
                .any(|(kind, _)| kind.contains("matching"))
        );
        a.algebraic_unknowns
    }

    #[test]
    fn function_reads_follow_formals_not_unused_arguments_or_caller_locals() {
        let body = r#"
<listOfFunctionDefinitions><functionDefinition id="f"><math $><lambda><bvar><ci>a</ci></bvar><bvar><ci>b</ci></bvar><ci>b</ci></lambda></math></functionDefinition></listOfFunctionDefinitions>
<listOfParameters><parameter id="x" value="1" constant="false"/><parameter id="y" value="2" constant="false"/><parameter id="z" constant="false"/></listOfParameters>
<listOfRules><assignmentRule variable="z"><math $><apply><ci>f</ci><ci>x</ci><ci>y</ci></apply></math></assignmentRule><algebraicRule><math $><ci>z</ci></math></algebraicRule></listOfRules>"#;
        assert_eq!(matched(body), HashSet::from(["y".into()]));
    }

    #[test]
    fn rateof_in_an_unused_actual_still_excludes_its_target() {
        let body = r#"
<listOfFunctionDefinitions><functionDefinition id="f"><math $><lambda><bvar><ci>a</ci></bvar><cn>0</cn></lambda></math></functionDefinition></listOfFunctionDefinitions>
<listOfParameters><parameter id="x" constant="false"/><parameter id="y" constant="false"/><parameter id="z" constant="false"/></listOfParameters>
<listOfRules><algebraicRule><math $><apply><plus/><ci>x</ci><ci>y</ci></apply></math></algebraicRule><assignmentRule variable="z"><math $><apply><ci>f</ci><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/rateOf">rateOf</csymbol><ci>x</ci></apply></apply></math></assignmentRule></listOfRules>"#;
        assert_eq!(matched(body), HashSet::from(["y".into()]));
    }

    #[test]
    fn an_uninitialized_parameter_has_priority_over_initialized_species() {
        let body = r#"
<listOfCompartments><compartment id="V" size="1" constant="true"/></listOfCompartments>
<listOfSpecies><species id="S" compartment="V" initialConcentration="1" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/></listOfSpecies>
<listOfParameters><parameter id="p" constant="false"/></listOfParameters>
<listOfRules><algebraicRule><math $><apply><plus/><ci>S</ci><ci>p</ci></apply></math></algebraicRule></listOfRules>"#;
        assert_eq!(matched(body), HashSet::from(["p".into()]));
    }
}
