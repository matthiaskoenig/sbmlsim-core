//! Compile the independent noise scales of the cost. The estimated noise
//! parameters are fresh constants added to the original SBML by the builder.
//! Certify every use before sharing an integration between different scales.

use sbmlsim_fit::{NoiseScale, StaticNoise};
use sbmlsim_ir::{Expr, Op, Symbol, eval::eval};
use sbmlsim_sbml::math::{Node, Op as Math};

use crate::analyses::Analyses;
use crate::names::{HELPER_PREFIX, NOISE_PREFIX, OBSERVABLE_PREFIX};

/// A deliberately small subset of scale formulas. The IR evaluates powers and
/// roots with the same math library as the engine, including constant operands.
fn scale(node: &Node, scales: &[(usize, &str)], constants: &[(String, f64)]) -> Option<Expr> {
    match node {
        Node::Number { value, .. } => Some(Expr::Number(*value)),
        Node::Symbol(id) => {
            if let Some(&(i, _)) = scales.iter().find(|(_, name)| *name == id) {
                return Some(Expr::Symbol(Symbol::Param(i.try_into().ok()?)));
            }
            if !id.starts_with(HELPER_PREFIX) {
                return None;
            }
            let (_, x) = constants.iter().find(|(name, _)| name == id)?;
            Some(Expr::Number(*x))
        }
        Node::Apply { op, args } => {
            let op = match op {
                Math::Plus => Op::Plus,
                Math::Times => Op::Times,
                Math::Minus => Op::Minus,
                Math::Divide => Op::Divide,
                Math::Power => Op::Power,
                Math::Root => Op::Root,
                _ => return None,
            };
            let args = args
                .iter()
                .map(|arg| scale(arg, scales, constants))
                .collect::<Option<_>>()?;
            Some(Expr::apply(op, args))
        }
        _ => None,
    }
}

pub(super) fn plan(analyses: &Analyses) -> Option<StaticNoise> {
    let cost = analyses.cost();
    let scales: Vec<_> = analyses
        .document()
        .parameters
        .iter()
        .enumerate()
        .filter(|(_, p)| p.noise)
        .map(|(i, p)| (i, p.id.as_str()))
        .collect();
    if scales.is_empty()
        || scales
            .iter()
            .any(|&(i, id)| cost.request.parameters[i].id != id)
    {
        return None;
    }
    let is_scale = |id: &str| scales.iter().any(|&(_, name)| name == id);
    let prefix = format!("{OBSERVABLE_PREFIX}{NOISE_PREFIX}");
    let mut columns = vec![];
    for model in &cost.models {
        let entities = &model.entities;
        let mut formulas = vec![];
        // No helper, observable, change or other assignment may use a scale
        // except the static noise columns themselves. In particular a model
        // prediction in the noise formula requires the full evaluation.
        for (name, node) in entities.rules.iter().chain(&entities.observables) {
            if node.symbols().into_iter().any(is_scale) {
                if !name.starts_with(&prefix) {
                    return None;
                }
                formulas.push((name, scale(node, &scales, &entities.constants)?));
            }
        }
        let affected = |id: &str| formulas.iter().any(|(name, _)| *name == id);
        if entities
            .rules
            .iter()
            .chain(&entities.observables)
            .any(|(_, node)| node.symbols().into_iter().any(affected))
        {
            return None;
        }
        columns.push(formulas);
    }
    let mut by_condition = vec![];
    for condition in &cost.request.conditions {
        let request = &condition.request;
        let model = match &condition.model {
            None => 0,
            Some(id) => cost.models.iter().position(|m| m.id == *id)?,
        };
        let formulas = &columns[model];
        if !request.settings.method.is_deterministic()
            || request
                .changes
                .iter()
                .flat_map(|c| &c.forms)
                .flat_map(|f| &f.terms)
                .any(|(id, _)| is_scale(id) || formulas.iter().any(|(name, _)| *name == id))
        {
            return None;
        }
        let mut replacements: Vec<(usize, NoiseScale)> = vec![];
        for (column, id) in request.selections.iter().enumerate() {
            if is_scale(id) {
                return None;
            }
            if let Some((_, expr)) = formulas.iter().find(|(name, _)| *name == id) {
                let expr = expr.clone();
                replacements.push((
                    column,
                    Box::new(move |values| {
                        eval(&expr, &|symbol| match symbol {
                            Symbol::Param(i) => values[i as usize],
                            _ => unreachable!("a static scale reads only the fitted parameters"),
                        })
                    }),
                ));
            }
        }
        by_condition.push(replacements);
    }
    Some(StaticNoise {
        parameters: scales.iter().map(|&(i, _)| i).collect(),
        columns: by_condition,
    })
}
