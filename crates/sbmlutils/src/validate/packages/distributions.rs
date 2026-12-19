//! Distrib MathML operators. Their csymbol definition URL, never its display
//! text, determines the distribution and whether truncation bounds are legal.
use roxmltree::Node;

pub(crate) fn operator<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    if !node.has_tag_name("csymbol") {
        return None;
    }
    node.attribute("definitionURL")?
        .strip_prefix("http://www.sbml.org/sbml/symbols/distrib/")
}

pub(crate) fn valid_arity(name: &str, count: usize) -> Option<bool> {
    Some(match name {
        "bernoulli" => count == 1,
        "uniform" => count == 2,
        "cauchy" | "laplace" => matches!(count, 1 | 2 | 4),
        "binomial" | "normal" | "gamma" | "lognormal" => matches!(count, 2 | 4),
        "chisquare" | "exponential" | "poisson" | "rayleigh" => matches!(count, 1 | 3),
        _ => return None,
    })
}

pub(crate) fn extended(node: Node) -> bool {
    node.document()
        .root_element()
        .namespaces()
        .any(|ns| ns.uri() == super::EXTENDED)
}
