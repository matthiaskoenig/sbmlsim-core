//! Model-specific native operands for the shared Rust delay-history protocol.
use crate::emit::{Access, Body, Unit};
use crate::{CError, CSource};
use sbmlsim_abi::{JacobianChoice, history as h};
use sbmlsim_codegen::probes::{HistoryPlan, algebraic_dependencies, closure, live_assignments};
use sbmlsim_ir::derive::{JacobianAnalysis, JacobianIr};
use sbmlsim_ir::optimize::{Program, Statement};
use sbmlsim_ir::{Expr, Model, Symbol};
use std::fmt::Write as _;

pub(crate) fn generate(
    model: &Model,
    discontinuities: &[Expr],
    choice: JacobianChoice,
) -> Result<CSource, CError> {
    if choice == JacobianChoice::Analytic {
        return Err(CError::Unsupported {
            feature: "an analytic Jacobian of a delay model".into(),
        });
    }
    let roots: Vec<_> = model
        .events
        .iter()
        .flat_map(|e| e.root_functions())
        .chain(discontinuities.iter().cloned())
        .collect();
    let history =
        HistoryPlan::build(model, roots.clone()).map_err(|e| CError::Model(e.to_string()))?;
    let pattern = JacobianAnalysis::new(model).pattern();
    let jac = JacobianIr::ColoredDifference {
        colors: pattern.greedy_colors(),
        pattern,
        reason: "the model reads its history".into(),
    };
    let mut plan = crate::written::plan(model, &jac, None, discontinuities);
    let live = |operands: Vec<&Expr>, outputs: &[Expr]| {
        let mut statements = live_assignments(&model.assignment_rules, operands.into_iter())
            .into_iter()
            .map(|a| Statement::Let(a.target, a.expr.clone()))
            .collect::<Vec<_>>();
        statements.extend(outputs.iter().cloned().map(Statement::Output));
        Program { statements }
    };
    plan.rhs = live(model.rates.iter().collect(), &model.rates);
    plan.roots = live(roots.iter().chain(&history.queries).collect(), &roots);
    let desc = sbmlsim_codegen::description(
        model,
        jac,
        None,
        discontinuities,
        1,
        history.queries.len() as u32,
        history.max_delay,
    );
    let code = crate::emit::source(model, &plan, None, &desc, false, Some(&history));
    Ok(CSource {
        description: desc,
        code,
    })
}

pub(crate) fn helpers(unit: &mut Unit, model: &Model, plan: &HistoryPlan) {
    for name in helper_names(plan.sites.len()) {
        writeln!(unit.code, "#define {name} {}{name}", unit.prefix).unwrap();
    }
    for (name, value) in fields() {
        writeln!(unit.code, "#define {name} {value}u").unwrap();
    }
    writeln!(
        unit.code,
        "#define HIST_NY {}u\n#define HIST_NP {}u",
        model.states.len(),
        model.parameters.len()
    )
    .unwrap();
    unit.code.push_str(include_str!("history.h"));
    for i in 0..plan.sites.len() {
        writeln!(
            unit.code,
            "static double hist_operand_{i}(History*,double,double);"
        )
        .unwrap();
    }
    for (i, e) in plan.sites.iter().enumerate() {
        let indices = algebraic_dependencies(model, e);
        let make = || {
            let mut b = Body::new(model.parameters.len() as u32, Access::vectors())
                .with_flavour(unit.flavour);
            b.sites = unit.sites.clone();
            b
        };
        let eval_init = |b: &mut Body, a: &sbmlsim_ir::Assignment| {
            let at = match a.target {
                Symbol::State(i) => model.parameters.len() + i as usize,
                Symbol::Param(i) => i as usize,
                _ => unreachable!(),
            };
            b.open(&format!("if (!fixed[{at}])"));
            b.store(&b.address(a.target), &a.expr);
            b.close("");
        };
        if !indices.is_empty() {
            let residuals: Vec<_> = indices.iter().map(|&j| &model.rates[j as usize]).collect();
            let mut b = make();
            for a in live_assignments(&model.initial, residuals.iter().copied()) {
                eval_init(&mut b, a);
            }
            for (j, expr) in residuals.iter().enumerate() {
                b.store(&format!("r[{j}]"), expr);
            }
            writeln!(unit.code,"static void hist_residual_{i}(History *ctx,double t,double *y,double *p,const uint8_t *fixed,double *r) {{\n{}}}",b.finish()).unwrap();
        }
        let mut b = make();
        b.line("HistFrame frame;");
        let rules = closure(&model.assignment_rules, e);
        let mut states = Vec::new();
        let mut parameters = Vec::new();
        for symbol in sbmlsim_codegen::probes::record_symbols(e, &rules) {
            match symbol {
                Symbol::State(i) => states.push(i.to_string()),
                Symbol::Param(i) => parameters.push(i.to_string()),
                _ => {}
            }
        }
        let mut declare_indices = |name: &str, values: &[String]| {
            if values.is_empty() {
                return "NULL, 0".into();
            }
            b.line(&format!(
                "static const uint32_t {name}[] = {{{}}};",
                values.join(",")
            ));
            format!("{name}, {}", values.len())
        };
        let states = declare_indices("live_states", &states);
        let parameters = declare_indices("live_parameters", &parameters);
        b.line(&format!(
            "int phase = hist_enter(ctx, t, lag, &frame, {states}, {parameters});"
        ));
        b.line("if (!phase) return NAN;");
        b.line("t = frame.t;");
        b.line("double *y = frame.y, *p = frame.p;");
        b.line("const uint8_t *fixed = frame.fixed;");
        b.line("double result;");
        b.open("if (phase == 1)");
        if !indices.is_empty() {
            let list = indices
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(",");
            b.line(&format!("static const uint32_t indices[] = {{{list}}};"));
            b.line(&format!(
                "hist_project(ctx,t,y,p,fixed,indices,{},hist_residual_{i});",
                indices.len()
            ));
        }
        for a in closure(&model.initial, e) {
            eval_init(&mut b, a);
        }
        b.store("result", e);
        b.close("");
        b.open("else");
        for a in rules {
            b.let_(a.target, &a.expr);
        }
        b.store("result", e);
        b.close("");
        b.line("hist_leave(ctx,&frame);");
        b.line("return result;");
        writeln!(
            unit.code,
            "static double hist_operand_{i}(History *ctx,double t,double lag) {{\n{}}}",
            b.finish()
        )
        .unwrap();
    }
}

fn fields() -> Vec<(&'static str, usize)> {
    macro_rules! fields { ($($f:ident),*)=>{vec![$((stringify!($f),h::$f as usize)),*]} }
    fields!(
        RECORDS,
        N_RECORDS,
        DEFAULT_Y,
        DEFAULT_P,
        FIXED,
        DEPTH,
        CAPACITY,
        STATUS,
        COMMITTED,
        MAX_QUERY,
        MIN_LAG,
        ACTIVE_SHIFT,
        TARGETS,
        QUERIES,
        HISTORY_START,
        END,
        H,
        ORDER,
        COEFF,
        PARAMS,
        TIME_SHIFT,
        RECORD_BYTES,
        INVALID_LAG,
        DEPTH_EXCEEDED,
        MISSING_RECORD,
        PROJECTION_FAILED,
        ROOTS_PER_QUERY,
        MAX_FRAMES,
        MAX_BYTES
    )
}

fn helper_names(n: usize) -> impl Iterator<Item = String> {
    [
        "History",
        "HistFrame",
        "HistoryResidual",
        "hist_span",
        "hist_copy",
        "hist_word",
        "hist_num",
        "hist_setw",
        "hist_setn",
        "hist_fail",
        "hist_clock",
        "hist_roots",
        "hist_locate",
        "hist_enter",
        "hist_leave",
        "hist_project",
    ]
    .into_iter()
    .map(str::to_owned)
    .chain((0..n).flat_map(|i| [format!("hist_operand_{i}"), format!("hist_residual_{i}")]))
}

pub(crate) fn finish(unit: &mut Unit, sites: usize) {
    for name in helper_names(sites)
        .chain(fields().into_iter().map(|(s, _)| s.into()))
        .chain(["HIST_NY".into(), "HIST_NP".into(), "HIST_LE".into()])
    {
        writeln!(unit.code, "#undef {name}").unwrap();
    }
}
