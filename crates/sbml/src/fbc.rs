//! The SBML Level 3 package `fbc`, flux balance constraints.
//!
//! The package says what a flux balance problem of the model is: which reactions carry the
//! objective, what the flux of a reaction may be, and which gene products a reaction needs.
//! None of it reaches the mathematics the compiler builds, so a model simulates the same
//! whether it is read or not; it is read for a consumer which solves the problem instead,
//! and [`Model::fbc`](crate::Model::fbc) is where it lands.
//!
//! What the reader does not do is decide anything. A flux bound is the id of the parameter
//! which carries the value, not the value, because what a bound must be is the decision of
//! whoever solves the model, and the same holds for whether every reaction needs one.
//!
//! Version 1 of the package is the exception: it carries a bound as a `<fbc:fluxBound>` of the
//! model with its value instead of an attribute of the reaction, so its bounds land in
//! [`Fbc::flux_bounds`] and the reactions of such a model carry none. A consumer which takes
//! the bounds from the reactions calls [`Fbc::check_for_solver`] before it solves.

use roxmltree::Node as X;

use crate::ReadError;
use crate::model::err;

/// The versions of the package the reader knows, with their URIs.
///
/// A URI which is not one of these is no package the reader knows, so it falls to the rule for
/// an unknown package: refused when the document requires it, ignored when it does not. Reading
/// one as the nearest version it looks like would default `fbc:strict` to `false` and drop
/// whatever that version added.
const FBC_VERSIONS: [(&str, u32); 3] = [
    ("http://www.sbml.org/sbml/level3/version1/fbc/version1", 1),
    ("http://www.sbml.org/sbml/level3/version1/fbc/version2", 2),
    ("http://www.sbml.org/sbml/level3/version1/fbc/version3", 3),
];

/// What an objective does with the value of its flux objectives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectiveKind {
    /// The objective is maximised.
    Maximize,
    /// The objective is minimised.
    Minimize,
}

/// Whether a flux objective is linear in the flux of its reaction or quadratic, which version 3
/// of the package added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VariableType {
    /// The term is `coefficient * v(reaction)`, which every version of the package has and
    /// which a flux objective without `fbc:variableType` is.
    #[default]
    Linear,
    /// The term is `coefficient * v(reaction) * v(reaction2)`, of version 3.
    Quadratic,
}

/// One reaction of an objective, with the weight it enters with.
#[derive(Debug, Clone, PartialEq)]
pub struct FluxObjective {
    /// The id.
    pub id: Option<String>,
    /// The id of the reaction.
    pub reaction: String,
    /// The coefficient the flux of the reaction is multiplied by.
    pub coefficient: f64,
    /// Whether the term is linear or quadratic (`fbc:variableType`).
    ///
    /// A quadratic objective is no linear program, so a consumer which solves one must refuse
    /// it; that is why the reader keeps the distinction instead of reading both as a weight on
    /// one reaction, which would give the optimum of another problem and no sign of it.
    pub variable_type: VariableType,
    /// The id of the second reaction of a quadratic term (`fbc:reaction2`), absent for a linear
    /// one.
    pub reaction2: Option<String>,
}

/// An objective of the flux balance problem.
#[derive(Debug, Clone, PartialEq)]
pub struct Objective {
    /// The id.
    pub id: String,
    /// Whether the objective is maximised or minimised.
    pub kind: ObjectiveKind,
    /// The reactions of the objective; an objective without one optimises nothing, which is
    /// legal and is the decision of whoever solves the model.
    pub flux_objectives: Vec<FluxObjective>,
}

/// The relation a flux bound of version 1 states between the flux of its reaction and its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FluxBoundOperation {
    /// The flux is at most the value (`lessEqual`).
    LessEqual,
    /// The flux is at least the value (`greaterEqual`).
    GreaterEqual,
    /// The flux is below the value (`less`).
    Less,
    /// The flux is above the value (`greater`).
    Greater,
    /// The flux is the value (`equal`).
    Equal,
}

/// A flux bound of version 1 of the package (`<fbc:fluxBound>` of `<fbc:listOfFluxBounds>`).
///
/// Version 1 states a bound as an element of the model which names its reaction, where later
/// versions name a parameter on the reaction, so two bounds keep a flux inside an interval and
/// one of the operation `equal` fixes it. The value is the value, an infinite one included
/// (`INF`, `-INF`), since version 1 has no parameter to carry it.
#[derive(Debug, Clone, PartialEq)]
pub struct FluxBound {
    /// The id.
    pub id: Option<String>,
    /// The id of the reaction whose flux the bound constrains.
    pub reaction: String,
    /// The relation between the flux and the value.
    pub operation: FluxBoundOperation,
    /// The value.
    pub value: f64,
}

/// A gene product, the gene of a gene product association.
#[derive(Debug, Clone, PartialEq)]
pub struct GeneProduct {
    /// The id, which an association refers to.
    pub id: String,
    /// The label, the name of the gene in the data the model came from.
    pub label: String,
    /// The name.
    pub name: Option<String>,
}

/// A gene product association, which says whether a reaction can carry flux.
///
/// The reaction carries flux when the association is true with the gene products which are
/// there. A knockout of the genes of an `And` stops the reaction, a knockout of one gene of
/// an `Or` does not. An `And` or an `Or` always has children: an empty one would be true or
/// false for no reason anybody wrote down, so the reader refuses it.
#[derive(Debug, Clone, PartialEq)]
pub enum Gpr {
    /// Every child must be true.
    And(Vec<Gpr>),
    /// One child must be true.
    Or(Vec<Gpr>),
    /// The id of a gene product.
    Ref(String),
}

/// What the package says about the model.
#[derive(Debug, Clone, PartialEq)]
pub struct Fbc {
    /// Whether every flux bound of the model is a constant parameter, which version 2 and
    /// version 3 of the package require a model to declare and version 1 does not have.
    pub strict: bool,
    /// The objectives, in the order of the document.
    pub objectives: Vec<Objective>,
    /// The id of the objective the model is optimised for by default.
    pub active_objective: Option<String>,
    /// The gene products, in the order of the document.
    pub gene_products: Vec<GeneProduct>,
    /// Whether the model carries the user defined constraints of version 3, which the reader
    /// does not read. A consumer which solves the model must refuse one which does, because
    /// its solution would ignore a constraint of the problem.
    pub has_user_defined_constraints: bool,
    /// The flux bounds of version 1 of the package, in the order of the document; empty for a
    /// model of a later version, whose bounds are on the reactions
    /// ([`Reaction::lower_flux_bound`](crate::Reaction::lower_flux_bound)).
    pub flux_bounds: Vec<FluxBound>,
}

impl Fbc {
    /// Refuses a model whose flux balance problem is not all on its reactions and objectives,
    /// with a message which says why.
    ///
    /// A consumer which solves the flux balance problem with the bounds of
    /// [`Reaction::lower_flux_bound`](crate::Reaction::lower_flux_bound) and
    /// [`Reaction::upper_flux_bound`](crate::Reaction::upper_flux_bound) calls this before it
    /// solves. The bounds of version 1 are in [`Fbc::flux_bounds`] instead, so every reaction of
    /// such a model would be read as unbounded, and the user defined constraints of version 3
    /// are not read at all; either way the solution would be that of another problem, with no
    /// sign of it. A consumer which handles [`Fbc::flux_bounds`] itself does not need the check
    /// for them.
    pub fn check_for_solver(&self) -> Result<(), String> {
        if !self.flux_bounds.is_empty() {
            return Err(format!(
                "<listOfFluxBounds> of version 1 of the package fbc is not supported by a solver which reads the bounds from the reactions: version 1 carries a bound as an element of the model instead of an attribute of the reaction, so each of the {} bounds would be dropped and every reaction left without a bound",
                self.flux_bounds.len()
            ));
        }
        if self.has_user_defined_constraints {
            return Err("<listOfUserDefinedConstraints> of version 3 of the package fbc is not supported: the constraints are not read, so a solution would ignore them".to_string());
        }
        Ok(())
    }
}

/// The URI of the version of the package the document of `root` uses, or `None` for a document
/// which uses none.
///
/// The package a document uses is the one its elements and attributes are in, never the first
/// one somebody declared: a declaration nothing uses is not a flux balance model, and a model
/// whose content is in the second of two declarations would be read as a legal looking model
/// with nothing in it. A document which uses two of them is refused, because which one it means
/// would be the order of its declarations. `fbc:required` on `<sbml>` is not a use: it says
/// whether the package changes the model, which a document may state for a package it then does
/// not use.
pub(crate) fn fbc_namespace(root: X) -> Result<Option<String>, ReadError> {
    let mut used: Vec<&'static str> = Vec::new();
    for n in root.descendants().filter(|n| n.is_element()) {
        let namespaces = std::iter::once(n.tag_name().namespace()).chain(
            n.attributes()
                // `required` on <sbml> declares the package, it does not use it
                .filter(|a| !(a.name() == "required" && n == root))
                .map(|a| a.namespace()),
        );
        for uri in namespaces.filter_map(known) {
            if !used.contains(&uri) {
                used.push(uri);
            }
        }
    }
    match used.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(one.to_string())),
        many => Err(err(format!(
            "the document uses {} versions of the package fbc at once ({}), so which of them it means would be the order of its declarations",
            many.len(),
            many.join(", ")
        ))),
    }
}

/// The version of the package of the URI, which is one the reader knows.
fn version(ns: &str) -> u32 {
    FBC_VERSIONS
        .iter()
        .find(|(uri, _)| *uri == ns)
        .map(|(_, v)| *v)
        .unwrap_or(1)
}

/// The URI of `ns` when it is a version of the package the reader knows.
fn known(ns: Option<&str>) -> Option<&'static str> {
    let ns = ns?;
    FBC_VERSIONS
        .iter()
        .find(|(uri, _)| *uri == ns)
        .map(|(uri, _)| *uri)
}

/// An attribute of the package, absent when the element does not carry it.
fn opt(n: X, ns: &str, name: &str) -> Option<String> {
    n.attribute((ns, name)).map(str::to_string)
}

/// An attribute of the package the element must carry.
fn req(n: X, ns: &str, name: &str) -> Result<String, ReadError> {
    opt(n, ns, name).ok_or_else(|| {
        let element = n.tag_name().name();
        err(format!("<{element}> without the attribute fbc:{name}"))
    })
}

/// The double of a required attribute of the package.
fn req_f64(n: X, ns: &str, name: &str) -> Result<f64, ReadError> {
    let text = req(n, ns, name)?;
    text.trim().parse().map_err(|_| {
        let element = n.tag_name().name();
        err(format!("<{element}> fbc:{name}={text:?} is no number"))
    })
}

/// The one child element of `n` in the namespace of the package named `name`, absent when there
/// is none.
///
/// Two of them are refused: the reader would keep the first and drop the second, so a gene
/// product of a second `<fbc:listOfGeneProducts>` would never be knocked out and a second
/// `<fbc:geneProductAssociation>` of a reaction would be a rule of the document nobody applies.
pub(crate) fn fbc_child<'a, 'i>(
    n: X<'a, 'i>,
    ns: &str,
    name: &str,
) -> Result<Option<X<'a, 'i>>, ReadError> {
    let found: Vec<X<'a, 'i>> = n
        .children()
        .filter(|c| {
            c.is_element() && c.tag_name().namespace() == Some(ns) && c.tag_name().name() == name
        })
        .collect();
    match found.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(*one)),
        many => Err(err(format!(
            "<{}> holds {} <{name}> of the package fbc, which it holds at most one of",
            n.tag_name().name(),
            many.len()
        ))),
    }
}

/// The `item` children of the `list` child of `n`, both in the namespace of the package; empty
/// for a `list` which is not there.
fn fbc_items<'a, 'i>(
    n: X<'a, 'i>,
    ns: &str,
    list: &str,
    item: &str,
) -> Result<Vec<X<'a, 'i>>, ReadError> {
    Ok(fbc_child(n, ns, list)?
        .map(|l| {
            l.children()
                .filter(|c| {
                    c.is_element()
                        && c.tag_name().namespace() == Some(ns)
                        && c.tag_name().name() == item
                })
                .collect()
        })
        .unwrap_or_default())
}

/// Reads one objective and the flux objectives of it.
fn read_objective(o: X, ns: &str) -> Result<Objective, ReadError> {
    let id = req(o, ns, "id")?;
    let kind = match req(o, ns, "type")?.as_str() {
        "maximize" => ObjectiveKind::Maximize,
        "minimize" => ObjectiveKind::Minimize,
        other => {
            return Err(err(format!(
                "<objective id={id:?}> fbc:type={other:?} is no objective type"
            )));
        }
    };
    let flux_objectives = fbc_items(o, ns, "listOfFluxObjectives", "fluxObjective")?
        .into_iter()
        .map(|f| {
            let variable_type = match opt(f, ns, "variableType").as_deref() {
                None | Some("linear") => VariableType::Linear,
                Some("quadratic") => VariableType::Quadratic,
                Some(other) => {
                    return Err(err(format!(
                        "<fluxObjective> fbc:variableType={other:?} is no variable type"
                    )));
                }
            };
            Ok(FluxObjective {
                id: opt(f, ns, "id"),
                reaction: req(f, ns, "reaction")?,
                coefficient: req_f64(f, ns, "coefficient")?,
                variable_type,
                reaction2: opt(f, ns, "reaction2"),
            })
        })
        .collect::<Result<Vec<_>, ReadError>>()?;
    Ok(Objective {
        id,
        kind,
        flux_objectives,
    })
}

/// Reads the objectives of the model and the id of the active one.
fn read_objectives(m: X, ns: &str) -> Result<(Vec<Objective>, Option<String>), ReadError> {
    let objectives = fbc_items(m, ns, "listOfObjectives", "objective")?
        .into_iter()
        .map(|o| read_objective(o, ns))
        .collect::<Result<Vec<_>, ReadError>>()?;
    for (i, o) in objectives.iter().enumerate() {
        if objectives[..i].iter().any(|p| p.id == o.id) {
            return Err(err(format!("two objectives with the id {:?}", o.id)));
        }
    }
    // the active objective must be one of them: a flux balance problem whose objective is
    // nowhere in the model has no solution anybody wrote down
    // a model which holds objectives says which one it is optimised for: taking the first
    // instead is wrong as often as it is right, and silently
    let active = match fbc_child(m, ns, "listOfObjectives")? {
        None => None,
        Some(list) => Some(opt(list, ns, "activeObjective").ok_or_else(|| {
            err("<listOfObjectives> without the attribute fbc:activeObjective".to_string())
        })?),
    };
    if let Some(id) = &active
        && !objectives.iter().any(|o| &o.id == id)
    {
        return Err(err(format!(
            "fbc:activeObjective={id:?} is no objective of the model"
        )));
    }
    Ok((objectives, active))
}

/// The element children of `n` in the namespace of the package.
fn fbc_children<'a, 'i>(n: X<'a, 'i>, ns: &str) -> Vec<X<'a, 'i>> {
    n.children()
        .filter(|c| c.is_element() && c.tag_name().namespace() == Some(ns))
        .collect()
}

/// Reads a gene product association, the tree of `<fbc:geneProductAssociation>`.
///
/// The element holds exactly one of `and`, `or` and `geneProductRef`, and an `and` or an `or`
/// holds at least one child: an empty association, an empty `and` and an empty `or` are all
/// refused, because each would be a truth value nobody wrote down. An empty `and` is vacuously
/// true, so every gene of it becomes non-essential; an empty `or` is vacuously false, so the
/// reaction is dead in the wild type. Reading either as a tree of no children is how a gene
/// deletion comes to give the wild type value for every gene, which is what `fbc_curation` did
/// for years before anybody noticed.
pub(crate) fn read_gpr(association: X, ns: &str) -> Result<Gpr, ReadError> {
    let children = fbc_children(association, ns);
    let [child] = children.as_slice() else {
        let element = association.tag_name().name();
        return Err(err(format!(
            "<{element}> with {} children of the package: it holds exactly one of and, or, geneProductRef",
            children.len()
        )));
    };
    read_gpr_node(*child, ns)
}

/// Reads one node of an association.
fn read_gpr_node(n: X, ns: &str) -> Result<Gpr, ReadError> {
    let name = n.tag_name().name();
    match name {
        "geneProductRef" => Ok(Gpr::Ref(req(n, ns, "geneProduct")?)),
        "and" | "or" => {
            let children = fbc_children(n, ns)
                .into_iter()
                .map(|c| read_gpr_node(c, ns))
                .collect::<Result<Vec<_>, ReadError>>()?;
            if children.is_empty() {
                return Err(err(format!(
                    "<{name}> of a gene product association without a child: an empty <and> is true and an empty <or> is false for no reason the document gives"
                )));
            }
            Ok(if name == "and" {
                Gpr::And(children)
            } else {
                Gpr::Or(children)
            })
        }
        other => Err(err(format!(
            "<{other}> is no part of a gene product association, which holds and, or and geneProductRef"
        ))),
    }
}

/// Refuses an association which names a gene product the model does not declare.
///
/// A deletion loop runs over the gene products of the model, so a gene an association names and
/// the model does not declare is never knocked out: the association keeps finding it there, the
/// reaction keeps carrying flux, and the gene deletion table reports the wild type value. That
/// is the shape of `fbc_curation` #108, which went unnoticed for years, arriving from the
/// document instead of from the code.
pub(crate) fn check_gene_product_refs<'a>(
    fbc: &Fbc,
    mut associations: impl Iterator<Item = &'a Gpr>,
) -> Result<(), ReadError> {
    fn walk(gpr: &Gpr, declared: &[&str]) -> Result<(), ReadError> {
        match gpr {
            Gpr::Ref(id) if !declared.contains(&id.as_str()) => Err(err(format!(
                "a gene product association names the gene product {id:?}, which is no geneProduct of the model"
            ))),
            Gpr::Ref(_) => Ok(()),
            Gpr::And(children) | Gpr::Or(children) => {
                children.iter().try_for_each(|c| walk(c, declared))
            }
        }
    }
    let declared: Vec<&str> = fbc.gene_products.iter().map(|g| g.id.as_str()).collect();
    associations.try_for_each(|gpr| walk(gpr, &declared))
}

/// Reads the gene products of the model.
fn read_gene_products(m: X, ns: &str) -> Result<Vec<GeneProduct>, ReadError> {
    let products = fbc_items(m, ns, "listOfGeneProducts", "geneProduct")?
        .into_iter()
        .map(|g| {
            Ok(GeneProduct {
                id: req(g, ns, "id")?,
                label: req(g, ns, "label")?,
                name: opt(g, ns, "name"),
            })
        })
        .collect::<Result<Vec<_>, ReadError>>()?;
    // an association refers to a gene product by id, so two of one id make a knockout
    // ambiguous: which gene is gone would depend on the order of the document
    for (i, g) in products.iter().enumerate() {
        if products[..i].iter().any(|p| p.id == g.id) {
            return Err(err(format!("two gene products with the id {:?}", g.id)));
        }
    }
    Ok(products)
}

/// Reads the flux bounds of version 1 of the package, which only that version has; the reader
/// refuses a `<fbc:listOfFluxBounds>` of a later version as an element it does not know.
fn read_flux_bounds(m: X, ns: &str) -> Result<Vec<FluxBound>, ReadError> {
    fbc_items(m, ns, "listOfFluxBounds", "fluxBound")?
        .into_iter()
        .map(|b| {
            let reaction = req(b, ns, "reaction")?;
            let operation = match req(b, ns, "operation")?.as_str() {
                "lessEqual" => FluxBoundOperation::LessEqual,
                "greaterEqual" => FluxBoundOperation::GreaterEqual,
                "less" => FluxBoundOperation::Less,
                "greater" => FluxBoundOperation::Greater,
                "equal" => FluxBoundOperation::Equal,
                other => {
                    return Err(err(format!(
                        "<fluxBound> of the reaction {reaction:?} fbc:operation={other:?} is no operation"
                    )));
                }
            };
            Ok(FluxBound {
                id: opt(b, ns, "id"),
                reaction,
                operation,
                value: req_f64(b, ns, "value")?,
            })
        })
        .collect()
}

/// Reads what the package says about the model.
pub(crate) fn read_fbc(m: X, ns: &str) -> Result<Fbc, ReadError> {
    // version 1 of the package has no `strict`, every later version requires it
    let strict = match (opt(m, ns, "strict").as_deref(), version(ns)) {
        (Some("true" | "1"), _) => true,
        (Some("false" | "0"), _) => false,
        (Some(v), _) => return Err(err(format!("<model> fbc:strict={v:?} is no boolean"))),
        (None, 1) => false,
        (None, _) => return Err(err("<model> without the attribute fbc:strict".into())),
    };
    let (objectives, active_objective) = read_objectives(m, ns)?;
    Ok(Fbc {
        strict,
        objectives,
        active_objective,
        gene_products: read_gene_products(m, ns)?,
        has_user_defined_constraints: !fbc_items(
            m,
            ns,
            "listOfUserDefinedConstraints",
            "userDefinedConstraint",
        )?
        .is_empty(),
        flux_bounds: read_flux_bounds(m, ns)?,
    })
}
