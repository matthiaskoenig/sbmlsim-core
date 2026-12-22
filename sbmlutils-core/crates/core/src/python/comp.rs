//! The object model of the package `comp` in Python: `CompDocument` and the values of its
//! constructs.
use super::{decode_json, encode, failure, xml};
use crate::annotation::{Annotation, History};
use crate::comp::{self, ModelId, Target};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use std::collections::HashMap;

fn model(id: Option<&str>) -> ModelId<'_> {
    id.map_or(ModelId::Main, ModelId::Definition)
}

fn target<'a>(by: &str, value: &'a str) -> PyResult<Target<'a>> {
    Ok(match by {
        "id" => Target::Id(value),
        "meta_id" => Target::MetaId(value),
        "unit" => Target::UnitDefinition(value),
        "rule" => Target::Rule(value),
        "initial_assignment" => Target::InitialAssignment(value),
        _ => {
            return Err(PyValueError::new_err(format!(
                "by='{by}': an element is named by 'id', 'meta_id', 'unit', 'rule' or \
                 'initial_assignment'"
            )));
        }
    })
}

/// The text of a value as its constructor writes it, with the fields which are set.
fn repr(class: &str, fields: &[(&str, Option<String>)]) -> String {
    let fields: Vec<String> = fields
        .iter()
        .filter_map(|(name, value)| value.as_ref().map(|value| format!("{name}={value}")))
        .collect();
    format!("{class}({})", fields.join(", "))
}

fn quoted(value: &str) -> Option<String> {
    Some(format!("'{value}'"))
}

fn optional(value: &Option<String>) -> Option<String> {
    value.as_deref().and_then(quoted)
}

fn reference_fields(reference: &comp::SBaseRef) -> [(&'static str, Option<String>); 5] {
    [
        ("port_ref", optional(&reference.port_ref)),
        ("id_ref", optional(&reference.id_ref)),
        ("unit_ref", optional(&reference.unit_ref)),
        ("meta_id_ref", optional(&reference.meta_id_ref)),
        (
            "sbase_ref",
            reference
                .sbase_ref
                .as_ref()
                .map(|inner| repr("SBaseRef", &reference_fields(inner))),
        ),
    ]
}

/// The reference of a value: the one which is given whole, or the one of the keywords.
fn reference(
    whole: Option<PyRef<'_, PySBaseRef>>,
    port_ref: Option<String>,
    id_ref: Option<String>,
    unit_ref: Option<String>,
    meta_id_ref: Option<String>,
    sbase_ref: Option<PyRef<'_, PySBaseRef>>,
) -> PyResult<comp::SBaseRef> {
    let parts = comp::SBaseRef {
        port_ref,
        id_ref,
        unit_ref,
        meta_id_ref,
        sbase_ref: sbase_ref.map(|inner| Box::new(inner.0.clone())),
    };
    match whole {
        None => Ok(parts),
        Some(whole) if parts == comp::SBaseRef::default() => Ok(whole.0.clone()),
        Some(_) => Err(PyValueError::new_err(
            "a reference is given as an SBaseRef or by its keywords, not both",
        )),
    }
}

/// The methods of a value with a reference: its own and the getters of the reference.
macro_rules! with_reference {
    ($class:ty { $($methods:tt)* }) => {
        #[pymethods]
        impl $class {
            $($methods)*

            /// The reference as one value.
            #[getter]
            fn reference(&self) -> PySBaseRef {
                PySBaseRef(self.0.reference.clone())
            }

            /// `comp:idRef`, the id of an element of the model.
            #[getter]
            fn id_ref(&self) -> Option<&str> {
                self.0.reference.id_ref.as_deref()
            }

            /// `comp:unitRef`, the id of a unit definition of the model.
            #[getter]
            fn unit_ref(&self) -> Option<&str> {
                self.0.reference.unit_ref.as_deref()
            }

            /// `comp:metaIdRef`, the metaid of an element of the model.
            #[getter]
            fn meta_id_ref(&self) -> Option<&str> {
                self.0.reference.meta_id_ref.as_deref()
            }

            /// `comp:sBaseRef`, the reference into the submodel this reference names.
            #[getter]
            fn sbase_ref(&self) -> Option<PySBaseRef> {
                self.0.reference.sbase_ref.as_deref().cloned().map(PySBaseRef)
            }
        }
    };
}

/// A reference to an element of a model, `comp:sBaseRef`: exactly one of `port_ref`,
/// `id_ref`, `unit_ref` and `meta_id_ref`, and in `sbase_ref` the reference into the submodel
/// it names.
#[pyclass(name = "SBaseRef", frozen, eq)]
#[derive(Clone, PartialEq)]
pub struct PySBaseRef(comp::SBaseRef);

#[pymethods]
impl PySBaseRef {
    #[new]
    #[pyo3(signature = (*, port_ref=None, id_ref=None, unit_ref=None, meta_id_ref=None, sbase_ref=None))]
    fn new(
        port_ref: Option<String>,
        id_ref: Option<String>,
        unit_ref: Option<String>,
        meta_id_ref: Option<String>,
        sbase_ref: Option<PyRef<'_, PySBaseRef>>,
    ) -> PyResult<Self> {
        reference(None, port_ref, id_ref, unit_ref, meta_id_ref, sbase_ref).map(Self)
    }

    /// `comp:portRef`, a port of the model.
    #[getter]
    fn port_ref(&self) -> Option<&str> {
        self.0.port_ref.as_deref()
    }

    /// `comp:idRef`, the id of an element of the model.
    #[getter]
    fn id_ref(&self) -> Option<&str> {
        self.0.id_ref.as_deref()
    }

    /// `comp:unitRef`, the id of a unit definition of the model.
    #[getter]
    fn unit_ref(&self) -> Option<&str> {
        self.0.unit_ref.as_deref()
    }

    /// `comp:metaIdRef`, the metaid of an element of the model.
    #[getter]
    fn meta_id_ref(&self) -> Option<&str> {
        self.0.meta_id_ref.as_deref()
    }

    /// `comp:sBaseRef`, the reference into the submodel this reference names.
    #[getter]
    fn sbase_ref(&self) -> Option<PySBaseRef> {
        self.0.sbase_ref.as_deref().cloned().map(PySBaseRef)
    }

    fn __repr__(&self) -> String {
        repr("SBaseRef", &reference_fields(&self.0))
    }
}

/// A port of a model, `comp:port`: the interface to the element it names by `id_ref`,
/// `unit_ref` or `meta_id_ref`, given as keywords or as one `SBaseRef`.
#[pyclass(name = "Port", frozen, eq)]
#[derive(Clone, PartialEq)]
pub struct PyPort(comp::Port);

with_reference!(PyPort {
    #[new]
    #[pyo3(signature = (id, reference=None, *, id_ref=None, unit_ref=None, meta_id_ref=None, sbase_ref=None, name=None, meta_id=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        id: String,
        reference: Option<PyRef<'_, PySBaseRef>>,
        id_ref: Option<String>,
        unit_ref: Option<String>,
        meta_id_ref: Option<String>,
        sbase_ref: Option<PyRef<'_, PySBaseRef>>,
        name: Option<String>,
        meta_id: Option<String>,
    ) -> PyResult<Self> {
        let reference = self::reference(reference, None, id_ref, unit_ref, meta_id_ref, sbase_ref)?;
        Ok(Self(comp::Port {
            id,
            name,
            meta_id,
            reference,
        }))
    }

    /// `comp:id`, unique among the ports of the model.
    #[getter]
    fn id(&self) -> &str {
        &self.0.id
    }

    /// `comp:name`.
    #[getter]
    fn name(&self) -> Option<&str> {
        self.0.name.as_deref()
    }

    /// `metaid`.
    #[getter]
    fn meta_id(&self) -> Option<&str> {
        self.0.meta_id.as_deref()
    }

    fn __repr__(&self) -> String {
        let mut fields = vec![("id", quoted(&self.0.id))];
        fields.extend(reference_fields(&self.0.reference));
        fields.push(("name", optional(&self.0.name)));
        fields.push(("meta_id", optional(&self.0.meta_id)));
        repr("Port", &fields)
    }
});

/// A deletion of an element of a submodel, `comp:deletion`. The element is named by one of
/// `port_ref`, `id_ref`, `unit_ref` and `meta_id_ref`, given as keywords or as one `SBaseRef`.
#[pyclass(name = "Deletion", frozen, eq)]
#[derive(Clone, PartialEq)]
pub struct PyDeletion(comp::Deletion);

with_reference!(PyDeletion {
    #[new]
    #[pyo3(signature = (reference=None, *, port_ref=None, id_ref=None, unit_ref=None, meta_id_ref=None, sbase_ref=None, id=None, name=None, meta_id=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        reference: Option<PyRef<'_, PySBaseRef>>,
        port_ref: Option<String>,
        id_ref: Option<String>,
        unit_ref: Option<String>,
        meta_id_ref: Option<String>,
        sbase_ref: Option<PyRef<'_, PySBaseRef>>,
        id: Option<String>,
        name: Option<String>,
        meta_id: Option<String>,
    ) -> PyResult<Self> {
        let reference =
            self::reference(reference, port_ref, id_ref, unit_ref, meta_id_ref, sbase_ref)?;
        Ok(Self(comp::Deletion {
            id,
            name,
            meta_id,
            reference,
        }))
    }

    /// `comp:portRef`, a port of the model of the submodel.
    #[getter]
    fn port_ref(&self) -> Option<&str> {
        self.0.reference.port_ref.as_deref()
    }

    /// `comp:id`, in the namespace of the ids of the containing model.
    #[getter]
    fn id(&self) -> Option<&str> {
        self.0.id.as_deref()
    }

    /// `comp:name`.
    #[getter]
    fn name(&self) -> Option<&str> {
        self.0.name.as_deref()
    }

    /// `metaid`.
    #[getter]
    fn meta_id(&self) -> Option<&str> {
        self.0.meta_id.as_deref()
    }

    fn __repr__(&self) -> String {
        deletion_repr(&self.0)
    }
});

fn deletion_repr(deletion: &comp::Deletion) -> String {
    let mut fields = reference_fields(&deletion.reference).to_vec();
    fields.push(("id", optional(&deletion.id)));
    fields.push(("name", optional(&deletion.name)));
    fields.push(("meta_id", optional(&deletion.meta_id)));
    repr("Deletion", &fields)
}

/// An instance of a model definition in a model, `comp:submodel`, with its deletions.
#[pyclass(name = "Submodel", frozen, eq)]
#[derive(Clone, PartialEq)]
pub struct PySubmodel(comp::Submodel);

#[pymethods]
impl PySubmodel {
    #[new]
    #[pyo3(signature = (id, model_ref, *, name=None, meta_id=None, time_conversion_factor=None, extent_conversion_factor=None, deletions=None))]
    fn new(
        id: String,
        model_ref: String,
        name: Option<String>,
        meta_id: Option<String>,
        time_conversion_factor: Option<String>,
        extent_conversion_factor: Option<String>,
        deletions: Option<Vec<PyRef<'_, PyDeletion>>>,
    ) -> Self {
        Self(comp::Submodel {
            id,
            name,
            meta_id,
            model_ref,
            time_conversion_factor,
            extent_conversion_factor,
            deletions: deletions
                .unwrap_or_default()
                .iter()
                .map(|deletion| deletion.0.clone())
                .collect(),
        })
    }

    /// `comp:id`, in the namespace of the ids of the containing model.
    #[getter]
    fn id(&self) -> &str {
        &self.0.id
    }

    /// `comp:modelRef`, a model definition or an external model definition of the document.
    #[getter]
    fn model_ref(&self) -> &str {
        &self.0.model_ref
    }

    /// `comp:name`.
    #[getter]
    fn name(&self) -> Option<&str> {
        self.0.name.as_deref()
    }

    /// `metaid`.
    #[getter]
    fn meta_id(&self) -> Option<&str> {
        self.0.meta_id.as_deref()
    }

    /// `comp:timeConversionFactor`, a parameter of the containing model.
    #[getter]
    fn time_conversion_factor(&self) -> Option<&str> {
        self.0.time_conversion_factor.as_deref()
    }

    /// `comp:extentConversionFactor`, a parameter of the containing model.
    #[getter]
    fn extent_conversion_factor(&self) -> Option<&str> {
        self.0.extent_conversion_factor.as_deref()
    }

    /// The deletions, in the order of the document.
    #[getter]
    fn deletions(&self) -> Vec<PyDeletion> {
        self.0.deletions.iter().cloned().map(PyDeletion).collect()
    }

    fn __repr__(&self) -> String {
        let deletions: Vec<String> = self.0.deletions.iter().map(deletion_repr).collect();
        repr(
            "Submodel",
            &[
                ("id", quoted(&self.0.id)),
                ("model_ref", quoted(&self.0.model_ref)),
                ("name", optional(&self.0.name)),
                ("meta_id", optional(&self.0.meta_id)),
                (
                    "time_conversion_factor",
                    optional(&self.0.time_conversion_factor),
                ),
                (
                    "extent_conversion_factor",
                    optional(&self.0.extent_conversion_factor),
                ),
                (
                    "deletions",
                    (!deletions.is_empty()).then(|| format!("[{}]", deletions.join(", "))),
                ),
            ],
        )
    }
}

/// An element of a submodel which an element of the containing model replaces,
/// `comp:replacedElement`: a reference into the model of the submodel, given as keywords or
/// as one `SBaseRef`, or a deletion of the submodel.
#[pyclass(name = "ReplacedElement", frozen, eq)]
#[derive(Clone, PartialEq)]
pub struct PyReplacedElement(comp::ReplacedElement);

with_reference!(PyReplacedElement {
    #[new]
    #[pyo3(signature = (submodel_ref, reference=None, *, port_ref=None, id_ref=None, unit_ref=None, meta_id_ref=None, sbase_ref=None, deletion=None, conversion_factor=None))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        submodel_ref: String,
        reference: Option<PyRef<'_, PySBaseRef>>,
        port_ref: Option<String>,
        id_ref: Option<String>,
        unit_ref: Option<String>,
        meta_id_ref: Option<String>,
        sbase_ref: Option<PyRef<'_, PySBaseRef>>,
        deletion: Option<String>,
        conversion_factor: Option<String>,
    ) -> PyResult<Self> {
        let reference =
            self::reference(reference, port_ref, id_ref, unit_ref, meta_id_ref, sbase_ref)?;
        Ok(Self(comp::ReplacedElement {
            submodel_ref,
            reference,
            deletion,
            conversion_factor,
        }))
    }

    /// `comp:submodelRef`, a submodel of the containing model.
    #[getter]
    fn submodel_ref(&self) -> &str {
        &self.0.submodel_ref
    }

    /// `comp:portRef`, a port of the model of the submodel.
    #[getter]
    fn port_ref(&self) -> Option<&str> {
        self.0.reference.port_ref.as_deref()
    }

    /// `comp:deletion`, a deletion of the submodel, in place of a reference.
    #[getter]
    fn deletion(&self) -> Option<&str> {
        self.0.deletion.as_deref()
    }

    /// `comp:conversionFactor`, a parameter of the containing model.
    #[getter]
    fn conversion_factor(&self) -> Option<&str> {
        self.0.conversion_factor.as_deref()
    }

    fn __repr__(&self) -> String {
        let mut fields = vec![("submodel_ref", quoted(&self.0.submodel_ref))];
        fields.extend(reference_fields(&self.0.reference));
        fields.push(("deletion", optional(&self.0.deletion)));
        fields.push(("conversion_factor", optional(&self.0.conversion_factor)));
        repr("ReplacedElement", &fields)
    }
});

/// The element of a submodel which replaces an element of the containing model,
/// `comp:replacedBy`: a reference into the model of the submodel, given as keywords or as
/// one `SBaseRef`.
#[pyclass(name = "ReplacedBy", frozen, eq)]
#[derive(Clone, PartialEq)]
pub struct PyReplacedBy(comp::ReplacedBy);

with_reference!(PyReplacedBy {
    #[new]
    #[pyo3(signature = (submodel_ref, reference=None, *, port_ref=None, id_ref=None, unit_ref=None, meta_id_ref=None, sbase_ref=None))]
    fn new(
        submodel_ref: String,
        reference: Option<PyRef<'_, PySBaseRef>>,
        port_ref: Option<String>,
        id_ref: Option<String>,
        unit_ref: Option<String>,
        meta_id_ref: Option<String>,
        sbase_ref: Option<PyRef<'_, PySBaseRef>>,
    ) -> PyResult<Self> {
        let reference =
            self::reference(reference, port_ref, id_ref, unit_ref, meta_id_ref, sbase_ref)?;
        Ok(Self(comp::ReplacedBy {
            submodel_ref,
            reference,
        }))
    }

    /// `comp:submodelRef`, a submodel of the containing model.
    #[getter]
    fn submodel_ref(&self) -> &str {
        &self.0.submodel_ref
    }

    /// `comp:portRef`, a port of the model of the submodel.
    #[getter]
    fn port_ref(&self) -> Option<&str> {
        self.0.reference.port_ref.as_deref()
    }

    fn __repr__(&self) -> String {
        let mut fields = vec![("submodel_ref", quoted(&self.0.submodel_ref))];
        fields.extend(reference_fields(&self.0.reference));
        repr("ReplacedBy", &fields)
    }
});

/// A model of another document, `comp:externalModelDefinition`.
#[pyclass(name = "ExternalModelDefinition", frozen, eq)]
#[derive(Clone, PartialEq)]
pub struct PyExternalModelDefinition(comp::ExternalModelDefinition);

#[pymethods]
impl PyExternalModelDefinition {
    #[new]
    #[pyo3(signature = (id, source, *, model_ref=None, md5=None, name=None))]
    fn new(
        id: String,
        source: String,
        model_ref: Option<String>,
        md5: Option<String>,
        name: Option<String>,
    ) -> Self {
        Self(comp::ExternalModelDefinition {
            id,
            name,
            source,
            model_ref,
            md5,
        })
    }

    /// `comp:id`, unique among the models of the document.
    #[getter]
    fn id(&self) -> &str {
        &self.0.id
    }

    /// `comp:source`, the location of the document.
    #[getter]
    fn source(&self) -> &str {
        &self.0.source
    }

    /// `comp:modelRef`, a model of that document; its main model without.
    #[getter]
    fn model_ref(&self) -> Option<&str> {
        self.0.model_ref.as_deref()
    }

    /// `comp:md5`, the checksum of that document.
    #[getter]
    fn md5(&self) -> Option<&str> {
        self.0.md5.as_deref()
    }

    /// `comp:name`.
    #[getter]
    fn name(&self) -> Option<&str> {
        self.0.name.as_deref()
    }

    fn __repr__(&self) -> String {
        repr(
            "ExternalModelDefinition",
            &[
                ("id", quoted(&self.0.id)),
                ("source", quoted(&self.0.source)),
                ("model_ref", optional(&self.0.model_ref)),
                ("md5", optional(&self.0.md5)),
                ("name", optional(&self.0.name)),
            ],
        )
    }
}

/// An element of one of the lists of a model, as `CompDocument.elements` lists it.
#[pyclass(name = "ModelElement", frozen, eq)]
#[derive(Clone, PartialEq)]
pub struct PyModelElement(comp::ModelElement);

#[pymethods]
impl PyModelElement {
    /// The name of the element in SBML, such as `species` or `assignmentRule`.
    #[getter]
    fn kind(&self) -> &str {
        &self.0.kind
    }

    /// `id`.
    #[getter]
    fn id(&self) -> Option<&str> {
        self.0.id.as_deref()
    }

    /// `metaid`.
    #[getter]
    fn meta_id(&self) -> Option<&str> {
        self.0.meta_id.as_deref()
    }

    /// `name`.
    #[getter]
    fn name(&self) -> Option<&str> {
        self.0.name.as_deref()
    }

    /// The `variable` of a rule or the `symbol` of an initial assignment.
    #[getter]
    fn variable(&self) -> Option<&str> {
        self.0.variable.as_deref()
    }

    fn __repr__(&self) -> String {
        repr(
            "ModelElement",
            &[
                ("kind", quoted(&self.0.kind)),
                ("id", optional(&self.0.id)),
                ("meta_id", optional(&self.0.meta_id)),
                ("name", optional(&self.0.name)),
                ("variable", optional(&self.0.variable)),
            ],
        )
    }
}

/// A reference to an element of a model, as `CompDocument.references` lists it.
#[pyclass(name = "Reference", frozen, eq)]
#[derive(Clone, PartialEq)]
pub struct PyReference(comp::Reference);

#[pymethods]
impl PyReference {
    /// The element which holds the reference: an element of a list of the model (the reaction
    /// of a species reference or of a kinetic law, the event of an event assignment), a port
    /// or a submodel, or the model itself, with the kind `model`.
    #[getter]
    fn element(&self) -> PyModelElement {
        PyModelElement(self.0.element.clone())
    }

    /// How the element refers: the name of the attribute, such as `compartment`, `species`,
    /// `variable`, `units` or `comp:idRef`, or `math` for a formula.
    #[getter]
    fn via(&self) -> &str {
        &self.0.via
    }

    fn __repr__(&self) -> String {
        repr(
            "Reference",
            &[
                ("element", Some(self.element().__repr__())),
                ("via", quoted(&self.0.via)),
            ],
        )
    }
}

/// A participant of a reaction, as `CompDocument.participants` lists it.
#[pyclass(name = "Participant", frozen, eq)]
#[derive(Clone, PartialEq)]
pub struct PyParticipant(comp::Participant);

#[pymethods]
impl PyParticipant {
    /// `reactant`, `product` or `modifier`.
    #[getter]
    fn role(&self) -> &str {
        &self.0.role
    }

    /// The id of the species.
    #[getter]
    fn species(&self) -> &str {
        &self.0.species
    }

    /// The id of the species reference.
    #[getter]
    fn id(&self) -> Option<&str> {
        self.0.id.as_deref()
    }

    fn __repr__(&self) -> String {
        repr(
            "Participant",
            &[
                ("role", quoted(&self.0.role)),
                ("species", quoted(&self.0.species)),
                ("id", optional(&self.0.id)),
            ],
        )
    }
}

/// What `CompDocument.remove_with_dependents` removed from a model.
#[pyclass(name = "Removal", frozen, eq)]
#[derive(Clone, PartialEq)]
pub struct PyRemoval(comp::Removal);

#[pymethods]
impl PyRemoval {
    /// The elements which were removed, the named ones first and then their dependents in the
    /// order they were found.
    #[getter]
    fn elements(&self) -> Vec<PyModelElement> {
        self.0
            .elements
            .iter()
            .cloned()
            .map(PyModelElement)
            .collect()
    }

    /// The ports of the removed elements, which were removed with them.
    #[getter]
    fn ports(&self) -> Vec<PyPort> {
        self.0.ports.iter().cloned().map(PyPort).collect()
    }

    /// The ids of the removed elements of a kind, such as `species` or `reaction`, in the
    /// order they were removed; for a rule or an initial assignment its variable.
    fn ids(&self, kind: &str) -> Vec<String> {
        self.0
            .elements
            .iter()
            .filter(|element| element.kind == kind)
            .filter_map(|element| element.id.clone().or_else(|| element.variable.clone()))
            .collect()
    }

    fn __repr__(&self) -> String {
        format!(
            "Removal(elements=[{}], ports=[{}])",
            self.elements()
                .iter()
                .map(PyModelElement::__repr__)
                .collect::<Vec<_>>()
                .join(", "),
            self.ports()
                .iter()
                .map(PyPort::__repr__)
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

/// What `CompDocument.remove_id_prefix` renamed in a model, each as the old and the new name.
#[pyclass(name = "PrefixRemoval", frozen, eq)]
#[derive(Clone, PartialEq)]
pub struct PyPrefixRemoval(comp::PrefixRemoval);

fn pairs(pairs: &[(String, String)]) -> HashMap<String, String> {
    pairs.iter().cloned().collect()
}

#[pymethods]
impl PyPrefixRemoval {
    /// The ids of the elements, the new id by the old one.
    #[getter]
    fn ids(&self) -> HashMap<String, String> {
        pairs(&self.0.ids)
    }

    /// The ids of the unit definitions, the new id by the old one.
    #[getter]
    fn unit_definitions(&self) -> HashMap<String, String> {
        pairs(&self.0.unit_definitions)
    }

    /// The unit definitions which were removed as identical to another one, with the id of
    /// the one which is kept.
    #[getter]
    fn merged_unit_definitions(&self) -> HashMap<String, String> {
        pairs(&self.0.merged_unit_definitions)
    }

    /// The meta ids, the new one by the old one.
    #[getter]
    fn meta_ids(&self) -> HashMap<String, String> {
        pairs(&self.0.meta_ids)
    }

    /// The meta ids which keep their prefix, since the document has their name without it.
    #[getter]
    fn kept_meta_ids(&self) -> Vec<String> {
        self.0.kept_meta_ids.clone()
    }

    fn __repr__(&self) -> String {
        format!(
            "PrefixRemoval(ids={}, unit_definitions={}, merged_unit_definitions={}, \
             meta_ids={}, kept_meta_ids={})",
            self.0.ids.len(),
            self.0.unit_definitions.len(),
            self.0.merged_unit_definitions.len(),
            self.0.meta_ids.len(),
            self.0.kept_meta_ids.len()
        )
    }
}

/// The element a part belongs to: the one a target names, or the model without a target.
fn part<'a>(by: &str, value: Option<&'a str>) -> PyResult<Option<Target<'a>>> {
    value.map(|value| target(by, value)).transpose()
}

/// The document an element is copied from: another document, or its text.
enum Source<'py> {
    Document(PyRef<'py, PyCompDocument>),
    Parsed(Box<comp::CompDocument>),
}

impl Source<'_> {
    fn get(&self) -> &comp::CompDocument {
        match self {
            Source::Document(document) => &document.0,
            Source::Parsed(document) => document,
        }
    }
}

fn source<'py>(source: &Bound<'py, PyAny>) -> PyResult<Source<'py>> {
    if let Ok(document) = source.cast::<PyCompDocument>() {
        return document.try_borrow().map(Source::Document).map_err(|_| {
            PyValueError::new_err("the source is this document: leave the source out for it")
        });
    }
    comp::CompDocument::parse(xml(source)?)
        .map(|document| Source::Parsed(Box::new(document)))
        .map_err(failure)
}

/// An SBML Level 3 document with the object model of the package `comp`: its model
/// definitions, submodels, ports, deletions and replacements are read, edited and written
/// without touching the XML.
///
/// `CompDocument(source)` reads a document of SBML Level 3 Version 1 or 2, with or without
/// the package; `CompDocument.new()` makes an empty one. A model of the document is named by
/// the keyword `model`: the id of a model definition, or `None` for the model of the
/// document. An element of a model is named by its id, or with the keyword `by` by its
/// `'meta_id'`, as the `'unit'` definition with an id, or as the `'rule'` or the
/// `'initial_assignment'` of a variable. An edit which names something which does not exist,
/// or an id which is taken, raises `ValueError` and leaves the document as it was.
#[pyclass(name = "CompDocument")]
pub struct PyCompDocument(comp::CompDocument);

#[pymethods]
impl PyCompDocument {
    #[new]
    fn parse(py: Python<'_>, source: &Bound<'_, PyAny>) -> PyResult<Self> {
        let text = xml(source)?;
        py.detach(|| comp::CompDocument::parse(text))
            .map(Self)
            .map_err(failure)
    }

    /// A new document of SBML Level 3 with the package enabled and an empty model.
    #[staticmethod]
    #[pyo3(signature = (*, version=2))]
    fn new(version: u32) -> PyResult<Self> {
        comp::CompDocument::new(version).map(Self).map_err(failure)
    }

    /// An independent copy of the document.
    fn copy(&self) -> Self {
        Self(self.0.clone())
    }

    /// The text of the document. A document which is read and written keeps its content.
    /// With `indent` the text is laid out with this number of spaces per level of nesting,
    /// see `pretty_xml`.
    #[pyo3(signature = (indent=None))]
    fn to_xml(&self, py: Python<'_>, indent: Option<u8>) -> String {
        py.detach(|| match indent {
            Some(indent) => self.0.to_xml_pretty(indent),
            None => self.0.to_xml(),
        })
    }

    /// The flattened model as the text of a document of SBML core. `sources` has the text of
    /// the documents of the external model definitions by their source. With `indent` the
    /// text is laid out with this number of spaces per level of nesting, see `pretty_xml`.
    #[pyo3(signature = (*, sources=None, indent=None))]
    fn flatten(
        &self,
        py: Python<'_>,
        sources: Option<HashMap<String, String>>,
        indent: Option<u8>,
    ) -> PyResult<String> {
        let sources = sources.unwrap_or_default();
        py.detach(|| match indent {
            Some(indent) => self.0.flatten_pretty(&sources, indent),
            None => self.0.flatten(&sources),
        })
        .map_err(failure)
    }

    /// The references of the package which do not resolve, in the whole document: an empty
    /// list for a composition which is closed.
    fn check(&self, py: Python<'_>) -> Vec<String> {
        py.detach(|| self.0.check())
    }

    /// The version of SBML Level 3 of the document.
    #[getter]
    fn version(&self) -> u32 {
        self.0.version()
    }

    /// Whether the document declares the package `comp`.
    #[getter]
    fn has_comp(&self) -> bool {
        self.0.has_comp()
    }

    /// The packages the document declares: prefix, namespace and `required`.
    fn packages(&self) -> Vec<(String, String, bool)> {
        self.0
            .packages()
            .into_iter()
            .map(|package| (package.prefix, package.uri, package.required))
            .collect()
    }

    /// Declare a package with its `required` attribute.
    fn enable_package(&mut self, prefix: &str, uri: &str, required: bool) -> PyResult<()> {
        self.0
            .enable_package(prefix, uri, required)
            .map_err(failure)
    }

    /// The ids of the model definitions, in the order of the document.
    fn model_definitions(&self) -> Vec<String> {
        self.0.model_definitions()
    }

    /// Add a model of another document as the model definition `id`: of a `CompDocument` or
    /// of the text of a document, its main model or with `source_model` one of its model
    /// definitions. `meta_id_prefix` is put before every metaid of the model, which keeps
    /// the meta ids of the document unique.
    #[pyo3(name = "add_model_definition", signature = (source, id, *, meta_id_prefix=None, source_model=None))]
    fn add_model_definition(
        &mut self,
        source: &Bound<'_, PyAny>,
        id: &str,
        meta_id_prefix: Option<&str>,
        source_model: Option<&str>,
    ) -> PyResult<()> {
        let source = self::source(source)?;
        self.0
            .add_model_definition(source.get(), model(source_model), id, meta_id_prefix)
            .map_err(failure)
    }

    /// Remove a model definition. The submodels which name it are left as they are.
    fn remove_model_definition(&mut self, id: &str) -> PyResult<()> {
        self.0.remove_model_definition(id).map_err(failure)
    }

    /// The external model definitions, in the order of the document.
    fn external_model_definitions(&self) -> Vec<PyExternalModelDefinition> {
        self.0
            .external_model_definitions()
            .into_iter()
            .map(PyExternalModelDefinition)
            .collect()
    }

    /// Add an external model definition.
    fn add_external_model_definition(
        &mut self,
        definition: PyRef<'_, PyExternalModelDefinition>,
    ) -> PyResult<()> {
        self.0
            .add_external_model_definition(&definition.0)
            .map_err(failure)
    }

    /// Remove an external model definition and give it back.
    fn remove_external_model_definition(
        &mut self,
        id: &str,
    ) -> PyResult<PyExternalModelDefinition> {
        self.0
            .remove_external_model_definition(id)
            .map(PyExternalModelDefinition)
            .map_err(failure)
    }

    /// An attribute of SBML core of a model, such as `id`, `name`, `metaid` or
    /// `substanceUnits`; `None` when it is not set.
    #[pyo3(signature = (name, *, model=None))]
    fn model_attribute(&self, name: &str, model: Option<&str>) -> PyResult<Option<String>> {
        self.0
            .model_attribute(self::model(model), name)
            .map_err(failure)
    }

    /// Set an attribute of SBML core of a model, or remove it with `None`.
    #[pyo3(signature = (name, value, *, model=None))]
    fn set_model_attribute(
        &mut self,
        name: &str,
        value: Option<&str>,
        model: Option<&str>,
    ) -> PyResult<()> {
        self.0
            .set_model_attribute(self::model(model), name, value)
            .map_err(failure)
    }

    /// Put a prefix before every metaid of a model, with the `rdf:about` of the annotations
    /// and the ports which name a metaid.
    #[pyo3(signature = (prefix, *, model=None))]
    fn prefix_meta_ids(&mut self, prefix: &str, model: Option<&str>) -> PyResult<()> {
        self.0
            .prefix_meta_ids(self::model(model), prefix)
            .map_err(failure)
    }

    /// The elements of the lists of a model, in the order of the document: unit definitions,
    /// compartments, species, parameters, rules and so on.
    #[pyo3(signature = (*, model=None))]
    fn elements(&self, model: Option<&str>) -> PyResult<Vec<PyModelElement>> {
        Ok(self
            .0
            .elements(self::model(model))
            .map_err(failure)?
            .into_iter()
            .map(PyModelElement)
            .collect())
    }

    /// An element of a model, or `None` when the model has none with this name.
    #[pyo3(signature = (target, *, by="id", model=None))]
    fn element(
        &self,
        target: &str,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<Option<PyModelElement>> {
        Ok(self
            .0
            .element(self::model(model), self::target(by, target)?)
            .map_err(failure)?
            .map(PyModelElement))
    }

    /// An attribute of SBML core of an element, such as `compartment` of a species; `None`
    /// when it is not set.
    #[pyo3(signature = (target, name, *, by="id", model=None))]
    fn attribute(
        &self,
        target: &str,
        name: &str,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<Option<String>> {
        self.0
            .attribute(self::model(model), self::target(by, target)?, name)
            .map_err(failure)
    }

    /// Set an attribute of SBML core of an element, or remove it with `None`. A new `id` must
    /// be free in the model and a new `metaid` in the document; what refers to the old one is
    /// not renamed.
    #[pyo3(signature = (target, name, value, *, by="id", model=None))]
    fn set_attribute(
        &mut self,
        target: &str,
        name: &str,
        value: Option<&str>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<()> {
        self.0
            .set_attribute(self::model(model), self::target(by, target)?, name, value)
            .map_err(failure)
    }

    /// Add a minimal `compartment`, `species`, `parameter`, `reaction` or
    /// `functionDefinition` with the attributes `attributes` and the ones SBML requires: the
    /// placeholder which an element of a submodel replaces.
    #[pyo3(signature = (kind, id, *, attributes=None, model=None))]
    fn add_element(
        &mut self,
        kind: &str,
        id: &str,
        attributes: Option<&Bound<'_, PyDict>>,
        model: Option<&str>,
    ) -> PyResult<()> {
        let attributes: Vec<(String, String)> = attributes
            .map(|attributes| {
                attributes
                    .iter()
                    .map(|(name, value)| Ok((name.extract()?, value.extract()?)))
                    .collect::<PyResult<_>>()
            })
            .transpose()?
            .unwrap_or_default();
        let attributes: Vec<(&str, &str)> = attributes
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        self.0
            .add_element(self::model(model), kind, id, &attributes)
            .map_err(failure)
    }

    /// Copy an element of a list of the model `source_model` into the same list of the model
    /// `model`, with the id `id` and the metaid `meta_id` where they are given. `source` is
    /// the document of `source_model`, a `CompDocument` or its text; this document without.
    #[pyo3(signature = (target, *, source_model=None, source=None, id=None, meta_id=None, by="id", model=None))]
    #[allow(clippy::too_many_arguments)]
    fn copy_element(
        &mut self,
        target: &str,
        source_model: Option<&str>,
        source: Option<&Bound<'_, PyAny>>,
        id: Option<&str>,
        meta_id: Option<&str>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<()> {
        let source = source.map(self::source).transpose()?;
        self.0
            .copy_element(
                source.as_ref().map(Source::get),
                self::model(source_model),
                self::target(by, target)?,
                self::model(model),
                id,
                meta_id,
            )
            .map_err(failure)
    }

    /// Copy the unit definitions of the model `source_model` which the model `model` does
    /// not have by their id, and give the ids of the copies. `source` is the document of
    /// `source_model`, a `CompDocument` or its text; this document without.
    #[pyo3(signature = (*, source_model=None, source=None, meta_id_prefix=None, model=None))]
    fn copy_unit_definitions(
        &mut self,
        source_model: Option<&str>,
        source: Option<&Bound<'_, PyAny>>,
        meta_id_prefix: Option<&str>,
        model: Option<&str>,
    ) -> PyResult<Vec<String>> {
        let source = source.map(self::source).transpose()?;
        self.0
            .copy_unit_definitions(
                source.as_ref().map(Source::get),
                self::model(source_model),
                self::model(model),
                meta_id_prefix,
            )
            .map_err(failure)
    }

    /// Remove an element of a model, and its list with its last element. What refers to the
    /// element is left as it is.
    #[pyo3(signature = (target, *, by="id", model=None))]
    fn remove_element(&mut self, target: &str, by: &str, model: Option<&str>) -> PyResult<()> {
        self.0
            .remove_element(self::model(model), self::target(by, target)?)
            .map_err(failure)
    }

    /// The ports of a model, in the order of the document.
    #[pyo3(signature = (*, model=None))]
    fn ports(&self, model: Option<&str>) -> PyResult<Vec<PyPort>> {
        Ok(self
            .0
            .ports(self::model(model))
            .map_err(failure)?
            .into_iter()
            .map(PyPort)
            .collect())
    }

    /// Add a port to a model. Its id must be free among the ports of the model and the
    /// element it names must exist.
    #[pyo3(signature = (port, *, model=None))]
    fn add_port(&mut self, port: PyRef<'_, PyPort>, model: Option<&str>) -> PyResult<()> {
        self.0
            .add_port(self::model(model), &port.0)
            .map_err(failure)
    }

    /// Remove a port of a model and give it back.
    #[pyo3(signature = (id, *, model=None))]
    fn remove_port(&mut self, id: &str, model: Option<&str>) -> PyResult<PyPort> {
        self.0
            .remove_port(self::model(model), id)
            .map(PyPort)
            .map_err(failure)
    }

    /// The submodels of a model with their deletions, in the order of the document.
    #[pyo3(signature = (*, model=None))]
    fn submodels(&self, model: Option<&str>) -> PyResult<Vec<PySubmodel>> {
        Ok(self
            .0
            .submodels(self::model(model))
            .map_err(failure)?
            .into_iter()
            .map(PySubmodel)
            .collect())
    }

    /// Add a submodel with its deletions to a model. Its id must be free in the model, its
    /// model a model definition of the document, and its deletions elements of that model.
    #[pyo3(signature = (submodel, *, model=None))]
    fn add_submodel(
        &mut self,
        submodel: PyRef<'_, PySubmodel>,
        model: Option<&str>,
    ) -> PyResult<()> {
        self.0
            .add_submodel(self::model(model), &submodel.0)
            .map_err(failure)
    }

    /// Remove a submodel of a model and give it back.
    #[pyo3(signature = (id, *, model=None))]
    fn remove_submodel(&mut self, id: &str, model: Option<&str>) -> PyResult<PySubmodel> {
        self.0
            .remove_submodel(self::model(model), id)
            .map(PySubmodel)
            .map_err(failure)
    }

    /// Add a deletion to the submodel `submodel` of a model. It must name an element of the
    /// model of the submodel.
    #[pyo3(signature = (submodel, deletion, *, model=None))]
    fn add_deletion(
        &mut self,
        submodel: &str,
        deletion: PyRef<'_, PyDeletion>,
        model: Option<&str>,
    ) -> PyResult<()> {
        self.0
            .add_deletion(self::model(model), submodel, &deletion.0)
            .map_err(failure)
    }

    /// Remove the deletion at `index` among the deletions of a submodel and give it back.
    #[pyo3(signature = (submodel, index, *, model=None))]
    fn remove_deletion(
        &mut self,
        submodel: &str,
        index: usize,
        model: Option<&str>,
    ) -> PyResult<PyDeletion> {
        self.0
            .remove_deletion(self::model(model), submodel, index)
            .map(PyDeletion)
            .map_err(failure)
    }

    /// The elements of submodels which an element of a model replaces.
    #[pyo3(signature = (target, *, by="id", model=None))]
    fn replaced_elements(
        &self,
        target: &str,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<Vec<PyReplacedElement>> {
        Ok(self
            .0
            .replaced_elements(self::model(model), self::target(by, target)?)
            .map_err(failure)?
            .into_iter()
            .map(PyReplacedElement)
            .collect())
    }

    /// Let an element of a model replace an element of one of its submodels.
    #[pyo3(signature = (target, replaced, *, by="id", model=None))]
    fn add_replaced_element(
        &mut self,
        target: &str,
        replaced: PyRef<'_, PyReplacedElement>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<()> {
        self.0
            .add_replaced_element(self::model(model), self::target(by, target)?, &replaced.0)
            .map_err(failure)
    }

    /// Remove the replaced element at `index` among the ones of an element and give it back.
    #[pyo3(signature = (target, index, *, by="id", model=None))]
    fn remove_replaced_element(
        &mut self,
        target: &str,
        index: usize,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<PyReplacedElement> {
        self.0
            .remove_replaced_element(self::model(model), self::target(by, target)?, index)
            .map(PyReplacedElement)
            .map_err(failure)
    }

    /// The element of a submodel which replaces an element of a model, or `None`.
    #[pyo3(signature = (target, *, by="id", model=None))]
    fn replaced_by(
        &self,
        target: &str,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<Option<PyReplacedBy>> {
        Ok(self
            .0
            .replaced_by(self::model(model), self::target(by, target)?)
            .map_err(failure)?
            .map(PyReplacedBy))
    }

    /// Let an element of a submodel replace an element of a model, or with `None` remove the
    /// replacement.
    #[pyo3(signature = (target, replaced_by, *, by="id", model=None))]
    fn set_replaced_by(
        &mut self,
        target: &str,
        replaced_by: Option<PyRef<'_, PyReplacedBy>>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<()> {
        self.0
            .set_replaced_by(
                self::model(model),
                self::target(by, target)?,
                replaced_by.as_ref().map(|replaced_by| &replaced_by.0),
            )
            .map_err(failure)
    }
    // ---- references ----

    /// Who refers to an element of a model, in the order of the document: by `id` the
    /// attributes and formulas which name the id, by `unit` the units, by `meta_id` the ports
    /// which name the meta id. The references are the ones of SBML core, of the package and
    /// the flux bounds and objectives of `fbc`, in this model; what other models of the
    /// document name through a submodel is checked by `check`.
    #[pyo3(signature = (target, *, by="id", model=None))]
    fn references(
        &self,
        target: &str,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<Vec<PyReference>> {
        Ok(self
            .0
            .references(self::model(model), self::target(by, target)?)
            .map_err(failure)?
            .into_iter()
            .map(PyReference)
            .collect())
    }

    /// The ids the formulas of an element name, sorted: the math of a rule, an initial
    /// assignment, a constraint or a function definition, the kinetic law of a reaction, and
    /// the trigger, the delay, the priority and the assignments of an event. The arguments of
    /// a function definition and the local parameters of a kinetic law are left out.
    #[pyo3(signature = (target, *, by="id", model=None))]
    fn formula_ids(&self, target: &str, by: &str, model: Option<&str>) -> PyResult<Vec<String>> {
        self.0
            .formula_ids(self::model(model), self::target(by, target)?)
            .map_err(failure)
    }

    /// The reactants, products and modifiers of a reaction, in the order of the document.
    #[pyo3(signature = (reaction, *, model=None))]
    fn participants(&self, reaction: &str, model: Option<&str>) -> PyResult<Vec<PyParticipant>> {
        Ok(self
            .0
            .participants(self::model(model), reaction)
            .map_err(failure)?
            .into_iter()
            .map(PyParticipant)
            .collect())
    }

    // ---- renaming ----

    /// Rename an element of a model with every reference to its id: the attributes of SBML
    /// core, the formulas, the ports and conversion factors of the package, the flux bounds
    /// and objectives of `fbc`, and what the other models of the document name in this model
    /// through a submodel. The new id must be free in the model.
    #[pyo3(signature = (id, new, *, model=None))]
    fn rename_id(&mut self, id: &str, new: &str, model: Option<&str>) -> PyResult<()> {
        self.0
            .rename_id(self::model(model), id, new)
            .map_err(failure)
    }

    /// Rename elements of a model at once, the new id by the id, see `rename_id`. The names
    /// are exchanged in one step, so ids can be swapped. Two elements which would get one id
    /// are refused, and nothing is renamed.
    #[pyo3(signature = (renames, *, model=None))]
    fn rename_ids(&mut self, renames: &Bound<'_, PyDict>, model: Option<&str>) -> PyResult<()> {
        let mut owned: Vec<(String, String)> = Vec::with_capacity(renames.len());
        for (old, new) in renames.iter() {
            owned.push((old.extract()?, new.extract()?));
        }
        let renames: Vec<(&str, &str)> = owned
            .iter()
            .map(|(old, new)| (old.as_str(), new.as_str()))
            .collect();
        self.0
            .rename_ids(self::model(model), &renames)
            .map_err(failure)
    }

    /// Rename a unit definition of a model with every reference to it: the units of the
    /// model, of compartments, species and parameters, of the numbers of the formulas, of the
    /// ports, and what the other models of the document name in this model.
    #[pyo3(signature = (id, new, *, model=None))]
    fn rename_unit_definition(&mut self, id: &str, new: &str, model: Option<&str>) -> PyResult<()> {
        self.0
            .rename_unit_definition(self::model(model), id, new)
            .map_err(failure)
    }

    /// Whether two unit definitions of a model are identical: the same units with the same
    /// kind, exponent, scale and multiplier, in any order.
    #[pyo3(signature = (a, b, *, model=None))]
    fn identical_unit_definitions(&self, a: &str, b: &str, model: Option<&str>) -> PyResult<bool> {
        self.0
            .identical_unit_definitions(self::model(model), a, b)
            .map_err(failure)
    }

    /// Remove a unit definition which is identical to another one of the model, and make
    /// every reference to it one to the other. Unit definitions which differ are refused.
    #[pyo3(signature = (duplicate, kept, *, model=None))]
    fn merge_unit_definitions(
        &mut self,
        duplicate: &str,
        kept: &str,
        model: Option<&str>,
    ) -> PyResult<()> {
        self.0
            .merge_unit_definitions(self::model(model), duplicate, kept)
            .map_err(failure)
    }

    /// Rename a meta id of a model with what refers to it: the annotation of its element
    /// (`rdf:about`), the ports which name it, and what the other models of the document name
    /// in this model. The new meta id must be free in the document.
    #[pyo3(signature = (meta_id, new, *, model=None))]
    fn rename_meta_id(&mut self, meta_id: &str, new: &str, model: Option<&str>) -> PyResult<()> {
        self.0
            .rename_meta_id(self::model(model), meta_id, new)
            .map_err(failure)
    }

    /// Give the elements of the lists of a model which have an id and no meta id the meta id
    /// `<prefix><id>`, and get the ids of these elements. `kinds` names the elements, such as
    /// `species` or `reaction`; without kinds every element with an id gets one. The package
    /// needs a meta id on an element which replaces one with a meta id.
    #[pyo3(signature = (prefix, *, kinds=None, model=None))]
    fn add_meta_ids(
        &mut self,
        prefix: &str,
        kinds: Option<Vec<String>>,
        model: Option<&str>,
    ) -> PyResult<Vec<String>> {
        let kinds = kinds.unwrap_or_default();
        let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
        self.0
            .add_meta_ids(self::model(model), prefix, &kinds)
            .map_err(failure)
    }

    /// Remove the prefixes from the ids, the ids of the unit definitions and the meta ids of a
    /// model, with their references: what the flattening of a composition calls
    /// `<submodel>__x` is `x` again. A name loses every prefix it starts with. Two elements
    /// which would get one id are refused, unit definitions which get one id are merged when
    /// they are identical and refused when they differ, and a meta id whose name without the
    /// prefix is taken keeps its prefix. A refused removal leaves the document as it was.
    #[pyo3(signature = (prefixes, *, model=None))]
    fn remove_id_prefix(
        &mut self,
        py: Python<'_>,
        prefixes: Vec<String>,
        model: Option<&str>,
    ) -> PyResult<PyPrefixRemoval> {
        let prefixes: Vec<&str> = prefixes.iter().map(String::as_str).collect();
        let document = &mut self.0;
        py.detach(|| document.remove_id_prefix(self::model(model), &prefixes))
            .map(PyPrefixRemoval)
            .map_err(failure)
    }

    // ---- removal ----

    /// Remove elements of a model with what depends on them, and get what was removed: the
    /// species of a removed compartment, the reactions of a removed species, the rules and
    /// initial assignments of a removed element and the ones whose formula names one, each
    /// with the parameter it defines, the parameters which only the removed elements used,
    /// and the ports of the removed elements. The removal is refused, and the document left
    /// as it was, when what stays depends on what is removed.
    #[pyo3(signature = (targets, *, by="id", model=None))]
    fn remove_with_dependents(
        &mut self,
        py: Python<'_>,
        targets: Vec<String>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<PyRemoval> {
        let targets = targets
            .iter()
            .map(|value| self::target(by, value))
            .collect::<PyResult<Vec<_>>>()?;
        let document = &mut self.0;
        py.detach(|| document.remove_with_dependents(self::model(model), &targets))
            .map(PyRemoval)
            .map_err(failure)
    }

    // ---- versions ----

    /// Convert the document to another version of SBML Level 3. A document of Version 1 is
    /// converted to Version 2; the way back and another level are not supported.
    fn set_version(&mut self, version: u32) -> PyResult<()> {
        self.0.set_version(version).map_err(failure)
    }

    // ---- notes, annotation, history and math ----

    /// The notes of an element, or of the model without a target, as the text of the
    /// `<notes>` element; `None` when it has none.
    #[pyo3(signature = (target=None, *, by="id", model=None))]
    fn notes(
        &self,
        target: Option<&str>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<Option<String>> {
        self.0
            .notes(self::model(model), part(by, target)?)
            .map_err(failure)
    }

    /// Set the notes of an element, or of the model without a target, and remove them with
    /// `None`. The notes are the `<notes>` element, its XHTML content or plain text, which
    /// becomes one paragraph.
    #[pyo3(signature = (notes, target=None, *, by="id", model=None))]
    fn set_notes(
        &mut self,
        notes: Option<&str>,
        target: Option<&str>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<()> {
        self.0
            .set_notes(self::model(model), part(by, target)?, notes)
            .map_err(failure)
    }

    /// The annotation of an element, or of the model without a target, as the text of the
    /// `<annotation>` element; `None` when it has none.
    #[pyo3(signature = (target=None, *, by="id", model=None))]
    fn annotation_xml(
        &self,
        target: Option<&str>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<Option<String>> {
        self.0
            .annotation(self::model(model), part(by, target)?)
            .map_err(failure)
    }

    /// The annotation of an element, or of the model without a target, as `decode_annotation`
    /// reads it: `cv_terms`, `key_value_pairs`, `history` and the other XML as `extra`;
    /// `None` when it has none.
    #[pyo3(signature = (target=None, *, by="id", model=None))]
    fn annotation<'py>(
        &self,
        py: Python<'py>,
        target: Option<&str>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.0
            .annotation_data(self::model(model), part(by, target)?)
            .map_err(failure)?
            .map(|annotation| {
                let data = serde_json::to_vec(&annotation).map_err(crate::request_error);
                decode_json(py, data.map_err(failure)?)
            })
            .transpose()
    }

    /// Set the annotation of an element, or of the model without a target, and remove it
    /// with `None`. The annotation is a dict as `annotation` reads it, or the text of the
    /// `<annotation>` element or of its content. Terms and a history describe the element by
    /// its meta id, which it must have.
    #[pyo3(signature = (annotation, target=None, *, by="id", model=None))]
    fn set_annotation(
        &mut self,
        annotation: Option<&Bound<'_, PyAny>>,
        target: Option<&str>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<()> {
        let (model, target) = (self::model(model), part(by, target)?);
        match annotation {
            None => self.0.set_annotation(model, target, None),
            Some(annotation) => match annotation.extract::<String>() {
                Ok(text) => self.0.set_annotation(model, target, Some(&text)),
                Err(_) => {
                    let data: Annotation = serde_json::from_str(&encode(annotation)?)
                        .map_err(crate::request_error)
                        .map_err(failure)?;
                    self.0.set_annotation_data(model, target, &data)
                }
            },
        }
        .map_err(failure)
    }

    /// The history of an element, or of the model without a target: its `creators` (each with
    /// `family_name`, `given_name`, `email` and `organization`), the date it was `created`
    /// and the dates it was `modified`; `None` when its annotation has none.
    #[pyo3(signature = (target=None, *, by="id", model=None))]
    fn history<'py>(
        &self,
        py: Python<'py>,
        target: Option<&str>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.0
            .history(self::model(model), part(by, target)?)
            .map_err(failure)?
            .map(|history| {
                let data = serde_json::to_vec(&history).map_err(crate::request_error);
                decode_json(py, data.map_err(failure)?)
            })
            .transpose()
    }

    /// Set the history of an element, or of the model without a target, from a dict as
    /// `history` reads it, and remove it with `None`. The rest of the annotation is kept. The
    /// element must have a meta id.
    #[pyo3(signature = (history, target=None, *, by="id", model=None))]
    fn set_history(
        &mut self,
        history: Option<&Bound<'_, PyAny>>,
        target: Option<&str>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<()> {
        let history: Option<History> = history
            .map(|history| {
                serde_json::from_str(&encode(history)?)
                    .map_err(crate::request_error)
                    .map_err(failure)
            })
            .transpose()?;
        self.0
            .set_history(self::model(model), part(by, target)?, history)
            .map_err(failure)
    }

    /// The math of an element as the text of its `<math>` element, or `None` when it has
    /// none: the math of a rule, an initial assignment, a function definition or a
    /// constraint, and the math of the kinetic law of a reaction.
    #[pyo3(signature = (target, *, by="id", model=None))]
    fn math(&self, target: &str, by: &str, model: Option<&str>) -> PyResult<Option<String>> {
        self.0
            .math(self::model(model), self::target(by, target)?)
            .map_err(failure)
    }

    /// Set the math of an element from the text of a `<math>` element of MathML, which
    /// `formula_mathml` writes from a formula, and remove it with `None`. A reaction without
    /// a kinetic law gets one. The names of the math are not checked against the model.
    #[pyo3(signature = (target, math, *, by="id", model=None))]
    fn set_math(
        &mut self,
        target: &str,
        math: Option<&str>,
        by: &str,
        model: Option<&str>,
    ) -> PyResult<()> {
        self.0
            .set_math(self::model(model), self::target(by, target)?, math)
            .map_err(failure)
    }
}

pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    // the names `by` takes, the type alias of the stubs
    let names = ("id", "meta_id", "unit", "rule", "initial_assignment");
    let literal = module.py().import("typing")?.getattr("Literal")?;
    module.add("ElementBy", literal.get_item(names)?)?;
    module.add_class::<PyCompDocument>()?;
    module.add_class::<PySBaseRef>()?;
    module.add_class::<PyPort>()?;
    module.add_class::<PyDeletion>()?;
    module.add_class::<PySubmodel>()?;
    module.add_class::<PyReplacedElement>()?;
    module.add_class::<PyReplacedBy>()?;
    module.add_class::<PyExternalModelDefinition>()?;
    module.add_class::<PyModelElement>()?;
    module.add_class::<PyReference>()?;
    module.add_class::<PyParticipant>()?;
    module.add_class::<PyRemoval>()?;
    module.add_class::<PyPrefixRemoval>()
}
