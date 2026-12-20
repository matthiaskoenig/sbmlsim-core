//! Numeric XML attributes, identifier syntax and MathML literals.
use super::{Report, attr};
use roxmltree::Node;
use sbmlsim_sbml::math::MATHML_NS;
use std::borrow::Cow;

fn unsigned(text: &str) -> &str {
    text.strip_prefix(['+', '-']).unwrap_or(text)
}

// libSBML reads XML doubles with a C number parser. Hexadecimal inputs are
// unusual but accepted. Track the leading set bit without building a big integer.
fn hex_double(text: &str) -> bool {
    let (mantissa, power) = match text.split_once(['p', 'P']) {
        Some((m, e)) => {
            let Ok(power) = e.parse::<i64>() else {
                return false;
            };
            (m, power)
        }
        None => (text, 0),
    };
    let mut point = None;
    let mut digits = 0i64;
    let mut leading = None;
    for c in mantissa.chars() {
        if c == '.' && point.is_none() {
            point = Some(digits);
            continue;
        }
        let Some(value) = c.to_digit(16) else {
            return false;
        };
        if value != 0 && leading.is_none() {
            leading = Some(4 * digits - i64::from(value.ilog2()));
        }
        digits += 1;
    }
    digits > 0
        && leading.is_none_or(|first| {
            let exponent = 4 * (point.unwrap_or(digits) - 1) - first;
            (-1022..=1023).contains(&power.saturating_add(exponent))
        })
}

pub(super) fn real(text: &str) -> bool {
    let value = unsigned(text);
    if value.starts_with("0x") || value.starts_with("0X") {
        return hex_double(&value[2..]);
    }
    if value
        .get(..4)
        .is_some_and(|s| s.eq_ignore_ascii_case("nan("))
    {
        return value[4..].strip_suffix(')').is_some_and(|payload| {
            payload
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_')
        });
    }
    let Ok(number) = text.parse::<f64>() else {
        return false;
    };
    if number.is_infinite() {
        return value.eq_ignore_ascii_case("inf") || value.eq_ignore_ascii_case("infinity");
    }
    if number == 0.0 {
        // Distinguish an explicit zero from a nonzero mantissa that underflowed.
        return !value
            .bytes()
            .take_while(|c| !matches!(c, b'e' | b'E'))
            .any(|c| matches!(c, b'1'..=b'9'));
    }
    // Inclusive bounds observed via libSBML 5.22's XML reader. It rejects
    // subnormals and a few representable values at both f64 extremes.
    number.is_nan() || (2.2250738585072053e-308..=1.797693134862315e308).contains(&number.abs())
}

pub(super) fn valid_metaid(text: &str) -> bool {
    super::xml_id::valid(text)
}

pub(super) fn root(node: Node, report: &mut Report) {
    record(node, report);
}

fn record(node: Node, report: &mut Report) {
    let kind = super::packages::core_kind(node);
    for a in node.attributes().filter(|a| a.namespace().is_none()) {
        let text = a.value();
        match a.name() {
            "sboTerm" => {
                if !text
                    .strip_prefix("SBO:")
                    .is_some_and(|s| s.len() == 7 && s.bytes().all(|b| b.is_ascii_digit()))
                {
                    report.error(
                        node,
                        10308,
                        "Expected SBO: followed by seven decimal digits.",
                    );
                }
            }
            "metaid" => {
                if text.is_empty() {
                    report.error(node, 10103, "Empty metaid.");
                } else if !valid_metaid(text) {
                    if node.has_tag_name("modelDefinition") {
                        report.error(node, 10309, "Invalid XML ID syntax for metaid.");
                    } else {
                        report.persistent_id_error(
                            node,
                            10309,
                            "Invalid XML ID syntax for metaid.",
                        );
                    }
                }
            }
            name => {
                let value = text.trim_ascii();
                let valid = match (kind, name) {
                    ("unit", "scale") => value.parse::<i64>().is_ok(),
                    ("unit", "exponent" | "multiplier")
                    | ("species", "initialAmount" | "initialConcentration")
                    | ("compartment", "size" | "spatialDimensions")
                    | ("speciesReference", "stoichiometry")
                    | ("parameter" | "localParameter", "value") => real(value),
                    _ => continue,
                };
                if !valid {
                    // Empty optional values are treated as unset by the XML reader.
                    if !value.is_empty() {
                        report.error(node, 1016, format!("Invalid numeric attribute '{name}'."));
                    }
                    if kind == "unit" {
                        report.unset(node, name, 20421, true);
                    }
                }
            }
        }
    }
}

// MathML numbers are parsed by libSBML using numeric stream extraction. For
// example <cn type="integer">2.0</cn> consumes the integer prefix 2.
fn integer_prefix(text: &str) -> Option<i64> {
    let s = text.trim_ascii_start();
    let rest = unsigned(s).trim_start_matches(|c: char| c.is_ascii_digit());
    s[..s.len() - rest.len()].parse().ok()
}

fn real_prefix(text: &str) -> Option<f64> {
    let s = text.trim_ascii_start();
    let skip_digits = |c: char| c.is_ascii_digit();
    let mut rest = unsigned(s).trim_start_matches(skip_digits);
    if let Some(after) = rest.strip_prefix('.') {
        rest = after.trim_start_matches(skip_digits);
    }
    if let Some(after) = rest.strip_prefix(['e', 'E']) {
        rest = unsigned(after).trim_start_matches(skip_digits);
    }
    s[..s.len() - rest.len()].parse().ok()
}

pub(super) fn number_parts<'a>(node: Node<'a, '_>) -> (Cow<'a, str>, Option<Cow<'a, str>>) {
    // XML comments can split text. Borrow the common single text node.
    let mut parts = [Cow::Borrowed(""), Cow::Borrowed("")];
    let mut at = 0;
    for child in node.children() {
        if child.has_tag_name((MATHML_NS, "sep")) {
            if at == 1 {
                break;
            }
            at = 1;
        } else if child.is_text() {
            let text = child.text().unwrap_or_default();
            if parts[at].is_empty() {
                parts[at] = Cow::Borrowed(text);
            } else {
                parts[at].to_mut().push_str(text);
            }
        }
    }
    let [first, second] = parts;
    (first, (at == 1).then_some(second))
}

pub(super) fn literal(node: Node, report: &mut Report) {
    let (first, second) = number_parts(node);
    let first = first.as_ref();
    let second = second.as_deref();
    let integer = |s| integer_prefix(s).is_some_and(|v| i32::try_from(v).is_ok());
    let error = match attr(node, "type").unwrap_or("real") {
        "integer" => (!integer(first)).then_some(99221),
        "rational" => (!(integer(first) && second.is_none_or(integer))).then_some(99223),
        "real" => (!real_prefix(first).is_some_and(f64::is_finite)).then_some(99220),
        "e-notation" => {
            let valid = real_prefix(first).is_some_and(|v| {
                v.is_finite()
                    && second.is_none_or(|s| {
                        integer_prefix(s).is_some_and(|e| {
                            v == 0.0
                                || e < -324
                                || e <= 308 && (v * 10_f64.powi(e as i32)).is_finite()
                        })
                    })
            });
            (!valid).then_some(99222)
        }
        _ => Some(10207),
    };
    if let Some(code) = error {
        report.error(node, code, "Invalid MathML cn literal or type.");
    }
}

pub(super) fn check(root: Node, model: Node, report: &mut Report) {
    let ns = root.tag_name().namespace();
    if model.tag_name().namespace() == ns {
        record(root, report);
    }
    let mut pending = vec![(model, false)];
    while let Some((node, inside_math)) = pending.pop() {
        let math = inside_math || node.has_tag_name((MATHML_NS, "math"));
        if math {
            if node.tag_name().namespace() != Some(MATHML_NS)
                || matches!(node.tag_name().name(), "annotation-xml" | "annotation")
            {
                continue;
            }
            if node.has_tag_name("cn") {
                literal(node, report);
                continue;
            }
        } else {
            if node != model
                && node.tag_name().namespace() != ns
                && !super::packages::intra_reaction(node)
                || matches!(node.tag_name().name(), "annotation" | "notes" | "message")
            {
                continue;
            }
            record(node, report);
        }
        pending.extend(
            node.children()
                .rev()
                .filter(Node::is_element)
                .map(|child| (child, math)),
        );
    }
}
