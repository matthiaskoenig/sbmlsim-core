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

use roxmltree::Node as X;

use crate::ReadError;
use crate::model::err;

/// The URI of every version of the package, the version its last character.
const FBC_NS: &str = "http://www.sbml.org/sbml/level3/version1/fbc/version";

/// What an objective does with the value of its flux objectives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectiveKind {
    /// The objective is maximised.
    Maximize,
    /// The objective is minimised.
    Minimize,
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
    /// Whether every flux bound of the model is a constant parameter, which version 2 of the
    /// package requires a model to declare and version 1 does not have.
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
}

/// The URI of the package declared in scope of `n`, or `None` for a document without it.
pub(crate) fn fbc_namespace(n: X) -> Option<String> {
    n.namespaces()
        .find(|ns| ns.uri().starts_with(FBC_NS))
        .map(|ns| ns.uri().to_string())
}

/// The version of the package of the URI, `1` for one the reader does not know.
fn version(ns: &str) -> u32 {
    ns.strip_prefix(FBC_NS)
        .and_then(|v| v.parse().ok())
        .unwrap_or(1)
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

/// The first child element of `n` in the namespace of the package named `name`.
fn fbc_child<'a, 'i>(n: X<'a, 'i>, ns: &str, name: &str) -> Option<X<'a, 'i>> {
    n.children().find(|c| {
        c.is_element() && c.tag_name().namespace() == Some(ns) && c.tag_name().name() == name
    })
}

/// The `item` children of the `list` child of `n`, both in the namespace of the package; empty
/// for a `list` which is not there.
fn fbc_items<'a, 'i>(n: X<'a, 'i>, ns: &str, list: &str, item: &str) -> Vec<X<'a, 'i>> {
    fbc_child(n, ns, list)
        .map(|l| {
            l.children()
                .filter(|c| {
                    c.is_element()
                        && c.tag_name().namespace() == Some(ns)
                        && c.tag_name().name() == item
                })
                .collect()
        })
        .unwrap_or_default()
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
    let flux_objectives = fbc_items(o, ns, "listOfFluxObjectives", "fluxObjective")
        .into_iter()
        .map(|f| {
            Ok(FluxObjective {
                id: opt(f, ns, "id"),
                reaction: req(f, ns, "reaction")?,
                coefficient: req_f64(f, ns, "coefficient")?,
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
    let objectives = fbc_items(m, ns, "listOfObjectives", "objective")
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
    let active = fbc_child(m, ns, "listOfObjectives").and_then(|l| opt(l, ns, "activeObjective"));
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
                    "<{name}> of a gene product association without a child: an empty <and> is                      true and an empty <or> is false for no reason the document gives"
                )));
            }
            Ok(if name == "and" {
                Gpr::And(children)
            } else {
                Gpr::Or(children)
            })
        }
        other => Err(err(format!(
            "<{other}> is no part of a gene product association, which holds and, or and              geneProductRef"
        ))),
    }
}

/// Reads the gene products of the model.
fn read_gene_products(m: X, ns: &str) -> Result<Vec<GeneProduct>, ReadError> {
    let products = fbc_items(m, ns, "listOfGeneProducts", "geneProduct")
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
        )
        .is_empty(),
    })
}
