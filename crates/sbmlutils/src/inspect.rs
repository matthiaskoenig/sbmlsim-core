//! Inspect an SBML document using the same owned document and math as SBML4Humans.
//! The JSON projection is for querying. Use the original XML for editing.
use crate::{Error, MAX_INPUT, Result};
use sbmlsim_document::{Ast, Document, Element, Model, RuleKind, SpeciesReference, formatting};
use serde_json::{Value, json};

/// Read a document without resolving external models or executing any formulas.
pub fn read(xml: &str) -> Result<Document> {
    if xml.len() > MAX_INPUT {
        return Err(Error::Limit("XML exceeds 64 MiB".into()));
    }
    let doc = sbmlsim_reader::read(xml.as_bytes()).map_err(|e| Error::Invalid(e.to_string()))?;
    if doc.model.is_none() {
        return Err(Error::Invalid("missing model".into()));
    }
    Ok(doc)
}

fn math(ast: &Option<Ast>) -> Result<Option<String>> {
    ast.as_ref()
        .map(formatting::formula)
        .transpose()
        .map_err(|e| Error::Unsupported(e.to_string()))
}

// JSON has no non-finite numbers. Keep the corresponding SBML spelling distinct from unset.
fn number(value: Option<f64>) -> Value {
    match value {
        Some(n) if n.is_nan() => json!("NaN"),
        Some(n) if n.is_infinite() => json!(if n.is_sign_negative() { "-INF" } else { "INF" }),
        _ => json!(value),
    }
}

fn base(element: &Element, mut fields: Value) -> Value {
    fields["id"] = json!(element.id);
    if let Some(name) = &element.name {
        fields["name"] = json!(name);
    }
    if let Some(meta) = &element.meta_id {
        fields["meta_id"] = json!(meta);
    }
    if let Some(sbo) = &element.sbo {
        fields["sbo_term"] = json!(sbo);
    }
    if let Some(notes) = &element.notes {
        fields["notes"] = json!(notes);
    }
    if let Some(annotation) = &element.annotation {
        fields["annotation"] = json!(annotation);
    }
    if !element.package_attributes.is_empty() {
        fields["package_attributes"] = Value::Array(
            element
                .package_attributes
                .iter()
                .map(|a| json!({"namespace":a.namespace,"name":a.name,"value":a.value}))
                .collect(),
        );
    }
    fields
}

fn packages(doc: &Document) -> Value {
    Value::Array(
        doc.packages
            .iter()
            .map(|p| {
                json!({
                    "name":p.name,"prefix":p.prefix,"version":p.version,"required":p.required
                })
            })
            .collect(),
    )
}

/// Return counts for the main model. Nested comp definitions are counted separately.
pub fn summary(xml: &str) -> Result<Value> {
    let doc = read(xml)?;
    let m = doc
        .model
        .as_ref()
        .ok_or_else(|| Error::Invalid("missing model".into()))?;
    Ok(json!({
        "id":m.element.id, "name":m.element.name, "level":doc.level, "version":doc.version,
        "packages":packages(&doc), "model_definitions":doc.model_definitions.len(),
        "units":m.unit_definitions.len(), "compartments":m.compartments.len(),
        "species":m.species.len(), "parameters":m.parameters.len(),
        "reactions":m.reactions.len(), "rules":m.rules.len(), "events":m.events.len(),
        "assignments":m.initial_assignments.len(), "functions":m.function_definitions.len(),
        "constraints":m.constraints.len()
    }))
}

fn refs(list: &[SpeciesReference]) -> Vec<Value> {
    list.iter()
        .map(|r| {
            base(
                &r.element,
                json!({
                    "species":r.species,"constant":r.constant,
                    "stoichiometry":number(r.stoichiometry_set.then_some(r.stoichiometry))
                }),
            )
        })
        .collect()
}

fn project(m: &Model) -> Result<Value> {
    let mut fields = base(
        &m.element,
        json!({
            "time_units":m.units.time, "volume_units":m.units.volume, "area_units":m.units.area,
            "extent_units":m.units.extent, "length_units":m.units.length,
            "substance_units":m.units.substance, "conversion_factor":m.conversion_factor,
        }),
    );
    fields["units"] = Value::Array(
        m.unit_definitions
            .iter()
            .map(|u| {
                let factors: Vec<_> = u
                    .units
                    .iter()
                    .map(|f| {
                        json!({"kind":f.kind,"exponent":number(f.exponent),
            "multiplier":number(f.multiplier),"scale":f.scale})
                    })
                    .collect();
                base(&u.element, json!({"factors":factors}))
            })
            .collect(),
    );
    fields["compartments"] = Value::Array(m.compartments.iter().map(|c| base(&c.element, json!({
        "constant":c.constant,"size":number(c.size),"units":c.units,"spatial_dimensions":number(c.spatial_dimensions)
    }))).collect());
    fields["parameters"] = Value::Array(
        m.parameters
            .iter()
            .map(|p| {
                base(
                    &p.element,
                    json!({
                        "value":number(p.value),"constant":p.constant,"units":p.units
                    }),
                )
            })
            .collect(),
    );
    fields["species"] = Value::Array(m.species.iter().map(|s| base(&s.element, json!({
        "initial_amount":number(s.initial_amount),"initial_concentration":number(s.initial_concentration),
        "compartment":s.compartment,"boundary_condition":s.boundary_condition,
        "substance_units":s.substance_units,"has_only_substance_units":s.has_only_substance_units,
        "constant":s.constant,"conversion_factor":s.conversion_factor
    }))).collect());
    let mut functions = Vec::new();
    for f in &m.function_definitions {
        functions.push(base(&f.element, json!({"math":math(&f.math)?})));
    }
    fields["functions"] = Value::Array(functions);
    let mut assignments = Vec::new();
    for a in &m.initial_assignments {
        assignments.push(base(
            &a.element,
            json!({"symbol":a.symbol,"math":math(&a.math)?}),
        ));
    }
    fields["assignments"] = Value::Array(assignments);
    let mut rules = Vec::new();
    for r in &m.rules {
        let kind = match r.kind {
            RuleKind::Algebraic => "algebraic",
            RuleKind::Assignment => "assignment",
            RuleKind::Rate => "rate",
        };
        rules.push(base(
            &r.element,
            json!({"kind":kind,"variable":r.variable,"math":math(&r.math)?}),
        ));
    }
    fields["rules"] = Value::Array(rules);
    let mut reactions = Vec::new();
    for r in &m.reactions {
        let modifiers: Vec<_> = r
            .modifiers
            .iter()
            .map(|s| base(&s.element, json!({"species":s.species})))
            .collect();
        let mut item = base(
            &r.element,
            json!({"reversible":r.reversible,"fast":r.fast,"compartment":r.compartment,
            "reactants":refs(&r.reactants),"products":refs(&r.products),"modifiers":modifiers}),
        );
        if let Some(k) = &r.kinetic_law {
            item["math"] = json!(math(&k.math)?);
            item["local_parameters"] = Value::Array(
                k.local_parameters
                    .iter()
                    .map(|p| base(&p.element, json!({"units":p.units,"value":number(p.value)})))
                    .collect(),
            );
        }
        reactions.push(item);
    }
    fields["reactions"] = Value::Array(reactions);
    let mut constraints = Vec::new();
    for c in &m.constraints {
        constraints.push(base(
            &c.element,
            json!({"math":math(&c.math)?,"message":c.message}),
        ));
    }
    fields["constraints"] = Value::Array(constraints);
    let mut events = Vec::new();
    for e in &m.events {
        let mut assignments = Vec::new();
        for a in &e.event_assignments {
            assignments.push(base(
                &a.element,
                json!({"variable":a.variable,"math":math(&a.math)?}),
            ));
        }
        let mut item = base(
            &e.element,
            json!({"use_values_from_trigger_time":e.use_values_from_trigger_time,
            "assignments":assignments}),
        );
        if let Some(t) = &e.trigger {
            item["trigger"] = json!(math(&t.math)?);
            item["persistent"] = json!(t.persistent);
            item["initial_value"] = json!(t.initial_value);
        }
        for (key, part) in [("delay", &e.delay), ("priority", &e.priority)] {
            if let Some(a) = part {
                item[key] = json!(math(&a.math)?);
            }
        }
        events.push(item);
    }
    fields["events"] = Value::Array(events);
    Ok(fields)
}

/// Project supported fields and package information, including nested models.
pub fn inspect(xml: &str) -> Result<Value> {
    let doc = read(xml)?;
    let mut fields = project(
        doc.model
            .as_ref()
            .ok_or_else(|| Error::Invalid("missing model".into()))?,
    )?;
    fields["level"] = json!(doc.level);
    fields["version"] = json!(doc.version);
    fields["packages"] = packages(&doc);
    fields["model_definitions"] = Value::Array(
        doc.model_definitions
            .iter()
            .map(project)
            .collect::<Result<_>>()?,
    );
    Ok(fields)
}

/// Return one row per top-level CV resource, including package and root annotations.
pub fn annotation_resources(xml: &str) -> Result<Value> {
    let document = crate::parse_xml(xml)?;
    let mut rows = Vec::new();
    sbmlsim_reader::rdf::visit_resources(document.root_element(), |owner, id, name, resource| {
        let tag = owner.tag_name().name();
        let object = match tag {
            "sbml" => "SBMLDocument".to_owned(),
            _ => {
                let mut chars = tag.chars();
                chars.next().unwrap().to_uppercase().collect::<String>() + chars.as_str()
            }
        };
        rows.push(json!({"id": id, "object": object, "name": name, "resource": resource}));
    })
    .map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(Value::Array(rows))
}
