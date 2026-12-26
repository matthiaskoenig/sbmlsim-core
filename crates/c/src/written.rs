//! Native instruction sequences for a caller who disables model optimization.
use sbmlsim_ir::derive::{JacobianIr, ParameterJacobianIr};
use sbmlsim_ir::optimize::{Branches, Plan, Program, Statement};
use sbmlsim_ir::{Assignment, Event, Expr, Model, Symbol};

fn outputs<'a>(values: impl IntoIterator<Item = &'a Expr>) -> Program {
    Program {
        statements: values.into_iter().cloned().map(Statement::Output).collect(),
    }
}

fn lets(assignments: &[Assignment]) -> Program {
    Program {
        statements: assignments
            .iter()
            .map(|a| Statement::Let(a.target, a.expr.clone()))
            .collect(),
    }
}

fn derivatives(expressions: &[Expr]) -> impl Iterator<Item = Statement> + '_ {
    expressions
        .iter()
        .enumerate()
        .map(|(i, e)| Statement::Let(Symbol::Derivative(i as u32), e.clone()))
}

pub(crate) fn plan(
    model: &Model,
    jacobian: &JacobianIr,
    parameters: Option<&ParameterJacobianIr>,
    discontinuities: &[Expr],
) -> Plan {
    let rules = &model.assignment_rules;
    let with_rules = |mut out: Program| {
        let mut p = lets(rules);
        p.statements.append(&mut out.statements);
        p
    };
    let jac = match jacobian {
        JacobianIr::Analytic {
            derivatives: d,
            entries,
            ..
        } => {
            let mut p = lets(rules);
            p.statements.extend(derivatives(d));
            p.statements.extend(outputs(entries).statements);
            Some(p)
        }
        JacobianIr::ColoredDifference { .. } => None,
    };
    let jac_p = parameters.map_or_else(Branches::default, |p| Branches {
        prefix: lets(rules),
        branches: p
            .columns
            .iter()
            .map(|c| {
                (!c.entries.is_empty()).then(|| Program {
                    statements: derivatives(&c.derivatives)
                        .chain(outputs(&c.entries).statements)
                        .collect(),
                })
            })
            .collect(),
    });
    let event_parts = |f: &dyn Fn(&Event) -> Option<Program>| Branches {
        prefix: lets(rules),
        branches: model.events.iter().map(f).collect(),
    };
    let roots: Vec<_> = model
        .events
        .iter()
        .flat_map(Event::root_functions)
        .chain(discontinuities.iter().cloned())
        .collect();
    Plan {
        init: model.initial.iter().map(|a| outputs([&a.expr])).collect(),
        rhs: with_rules(outputs(&model.rates)),
        jac,
        jac_p,
        roots: with_rules(outputs(&roots)),
        trigger: event_parts(&|e| Some(outputs([&e.trigger]))),
        priority: event_parts(&|e| e.priority.as_ref().map(|v| outputs([v]))),
        delay: event_parts(&|e| e.delay.as_ref().map(|v| outputs([v]))),
        event_values: event_parts(&|e| Some(outputs(e.assignments.iter().map(|a| &a.value)))),
        propensity: model
            .propensity_laws()
            .map_or_else(Branches::default, |laws| Branches {
                prefix: Program::default(),
                branches: laws
                    .into_iter()
                    .map(|law| {
                        Some(Program {
                            statements: sbmlsim_ir::optimize::rules_read(rules, law)
                                .into_iter()
                                .map(|a| Statement::Let(a.target, a.expr.clone()))
                                .chain([Statement::Output(law.clone())])
                                .collect(),
                        })
                    })
                    .collect(),
            }),
        selections: with_rules(outputs(model.selections.iter().map(|s| &s.expr))),
        assign: outputs(rules.iter().map(|a| &a.expr)),
        constants: Program::default(),
    }
}
