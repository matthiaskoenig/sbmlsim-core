//! The object model of the package `comp` in Python: `CompDocument` and the values of its
//! constructs.
use super::{failure, xml};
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
    fn to_xml(&self, py: Python<'_>) -> String {
        py.detach(|| self.0.to_xml())
    }

    /// The flattened model as the text of a document of SBML core. `sources` has the text of
    /// the documents of the external model definitions by their source.
    #[pyo3(signature = (*, sources=None))]
    fn flatten(
        &self,
        py: Python<'_>,
        sources: Option<HashMap<String, String>>,
    ) -> PyResult<String> {
        py.detach(|| self.0.flatten(&sources.unwrap_or_default()))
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
}

pub(super) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<PyCompDocument>()?;
    module.add_class::<PySBaseRef>()?;
    module.add_class::<PyPort>()?;
    module.add_class::<PyDeletion>()?;
    module.add_class::<PySubmodel>()?;
    module.add_class::<PyReplacedElement>()?;
    module.add_class::<PyReplacedBy>()?;
    module.add_class::<PyExternalModelDefinition>()?;
    module.add_class::<PyModelElement>()
}
