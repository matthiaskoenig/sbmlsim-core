from collections.abc import Callable, Iterator, Sequence
from typing import Any, Literal

CONTRACT: str
FACTORY_TRANSFER: bool
VALIDATION_OPTIONS: bool
VALIDATION_EXTENDED_REPORT: bool
VALIDATION_PACKAGE_CORE_IDS: bool
VALIDATION_SPECIFICATION: bool
VALIDATION_PACKAGES: list[str]
__version__: str

_Model = dict[str, Any] | Iterator[tuple[str, dict[str, Any]]]

class Document:
    def __init__(self, source: str | bytes) -> None: ...
    @staticmethod
    def from_model(model: _Model) -> Document: ...
    @property
    def xml(self) -> str: ...
    def edit(self, edits: list[dict[str, Any]]) -> Document: ...
    def decode(self) -> dict[str, Any]: ...
    def decode_factory(
        self, constructors: dict[str, Callable[..., Any]] | None = None
    ) -> dict[str, Any]: ...
    def flatten(
        self, *, sources: dict[str, str] | None = None, indent: int | None = None
    ) -> str: ...
    def validate(
        self,
        *,
        sources: dict[str, str] | None = None,
        options: dict[str, bool] | None = None,
    ) -> dict[str, Any]: ...

ElementBy = Literal["id", "meta_id", "unit", "rule", "initial_assignment"]

class SBaseRef:
    """A reference to an element of a model, comp:sBaseRef."""

    def __init__(
        self,
        *,
        port_ref: str | None = None,
        id_ref: str | None = None,
        unit_ref: str | None = None,
        meta_id_ref: str | None = None,
        sbase_ref: SBaseRef | None = None,
    ) -> None: ...
    @property
    def port_ref(self) -> str | None: ...
    @property
    def id_ref(self) -> str | None: ...
    @property
    def unit_ref(self) -> str | None: ...
    @property
    def meta_id_ref(self) -> str | None: ...
    @property
    def sbase_ref(self) -> SBaseRef | None: ...

class Port:
    """A port of a model, comp:port."""

    def __init__(
        self,
        id: str,
        reference: SBaseRef | None = None,
        *,
        id_ref: str | None = None,
        unit_ref: str | None = None,
        meta_id_ref: str | None = None,
        sbase_ref: SBaseRef | None = None,
        name: str | None = None,
        meta_id: str | None = None,
    ) -> None: ...
    @property
    def reference(self) -> SBaseRef: ...
    @property
    def id(self) -> str: ...
    @property
    def name(self) -> str | None: ...
    @property
    def meta_id(self) -> str | None: ...
    @property
    def id_ref(self) -> str | None: ...
    @property
    def unit_ref(self) -> str | None: ...
    @property
    def meta_id_ref(self) -> str | None: ...
    @property
    def sbase_ref(self) -> SBaseRef | None: ...

class Deletion:
    """A deletion of an element of a submodel, comp:deletion."""

    def __init__(
        self,
        reference: SBaseRef | None = None,
        *,
        port_ref: str | None = None,
        id_ref: str | None = None,
        unit_ref: str | None = None,
        meta_id_ref: str | None = None,
        sbase_ref: SBaseRef | None = None,
        id: str | None = None,
        name: str | None = None,
        meta_id: str | None = None,
    ) -> None: ...
    @property
    def reference(self) -> SBaseRef: ...
    @property
    def id(self) -> str | None: ...
    @property
    def name(self) -> str | None: ...
    @property
    def meta_id(self) -> str | None: ...
    @property
    def port_ref(self) -> str | None: ...
    @property
    def id_ref(self) -> str | None: ...
    @property
    def unit_ref(self) -> str | None: ...
    @property
    def meta_id_ref(self) -> str | None: ...
    @property
    def sbase_ref(self) -> SBaseRef | None: ...

class Submodel:
    """An instance of a model definition in a model, comp:submodel."""

    def __init__(
        self,
        id: str,
        model_ref: str,
        *,
        name: str | None = None,
        meta_id: str | None = None,
        time_conversion_factor: str | None = None,
        extent_conversion_factor: str | None = None,
        deletions: Sequence[Deletion] | None = None,
    ) -> None: ...
    @property
    def id(self) -> str: ...
    @property
    def model_ref(self) -> str: ...
    @property
    def name(self) -> str | None: ...
    @property
    def meta_id(self) -> str | None: ...
    @property
    def time_conversion_factor(self) -> str | None: ...
    @property
    def extent_conversion_factor(self) -> str | None: ...
    @property
    def deletions(self) -> list[Deletion]: ...

class ReplacedElement:
    """An element of a submodel which is replaced, comp:replacedElement."""

    def __init__(
        self,
        submodel_ref: str,
        reference: SBaseRef | None = None,
        *,
        port_ref: str | None = None,
        id_ref: str | None = None,
        unit_ref: str | None = None,
        meta_id_ref: str | None = None,
        sbase_ref: SBaseRef | None = None,
        deletion: str | None = None,
        conversion_factor: str | None = None,
    ) -> None: ...
    @property
    def reference(self) -> SBaseRef: ...
    @property
    def submodel_ref(self) -> str: ...
    @property
    def deletion(self) -> str | None: ...
    @property
    def conversion_factor(self) -> str | None: ...
    @property
    def port_ref(self) -> str | None: ...
    @property
    def id_ref(self) -> str | None: ...
    @property
    def unit_ref(self) -> str | None: ...
    @property
    def meta_id_ref(self) -> str | None: ...
    @property
    def sbase_ref(self) -> SBaseRef | None: ...

class ReplacedBy:
    """The element of a submodel which replaces an element, comp:replacedBy."""

    def __init__(
        self,
        submodel_ref: str,
        reference: SBaseRef | None = None,
        *,
        port_ref: str | None = None,
        id_ref: str | None = None,
        unit_ref: str | None = None,
        meta_id_ref: str | None = None,
        sbase_ref: SBaseRef | None = None,
    ) -> None: ...
    @property
    def reference(self) -> SBaseRef: ...
    @property
    def submodel_ref(self) -> str: ...
    @property
    def port_ref(self) -> str | None: ...
    @property
    def id_ref(self) -> str | None: ...
    @property
    def unit_ref(self) -> str | None: ...
    @property
    def meta_id_ref(self) -> str | None: ...
    @property
    def sbase_ref(self) -> SBaseRef | None: ...

class ExternalModelDefinition:
    """A model of another document, comp:externalModelDefinition."""

    def __init__(
        self,
        id: str,
        source: str,
        *,
        model_ref: str | None = None,
        md5: str | None = None,
        name: str | None = None,
    ) -> None: ...
    @property
    def id(self) -> str: ...
    @property
    def source(self) -> str: ...
    @property
    def model_ref(self) -> str | None: ...
    @property
    def md5(self) -> str | None: ...
    @property
    def name(self) -> str | None: ...

class ModelElement:
    """An element of one of the lists of a model."""

    @property
    def kind(self) -> str: ...
    @property
    def id(self) -> str | None: ...
    @property
    def meta_id(self) -> str | None: ...
    @property
    def name(self) -> str | None: ...
    @property
    def variable(self) -> str | None: ...

class Reference:
    """A reference to an element of a model, as `CompDocument.references` lists it.

    `element` is the element of a list of the model which holds the reference (the
    reaction of a species reference or of a kinetic law), a port or a submodel, or
    the model itself with the kind `model`. `via` is the name of the attribute, such
    as `compartment` or `comp:idRef`, or `math` for a formula.
    """

    @property
    def element(self) -> ModelElement: ...
    @property
    def via(self) -> str: ...

class Participant:
    """A reactant, product or modifier of a reaction."""

    @property
    def role(self) -> str: ...
    @property
    def species(self) -> str: ...
    @property
    def id(self) -> str | None: ...

class Removal:
    """What `CompDocument.remove_with_dependents` removed from a model."""

    @property
    def elements(self) -> list[ModelElement]: ...
    @property
    def ports(self) -> list[Port]: ...
    def ids(self, kind: str) -> list[str]:
        """Get the ids of the removed elements of a kind, the variable for a rule."""

class PrefixRemoval:
    """What `CompDocument.remove_id_prefix` renamed, the new name by the old one."""

    @property
    def ids(self) -> dict[str, str]: ...
    @property
    def unit_definitions(self) -> dict[str, str]: ...
    @property
    def merged_unit_definitions(self) -> dict[str, str]: ...
    @property
    def meta_ids(self) -> dict[str, str]: ...
    @property
    def kept_meta_ids(self) -> list[str]: ...

class CompDocument:
    """An SBML Level 3 document with the object model of the package comp.

    A model is named by the keyword `model`: the id of a model definition, or None for
    the model of the document. An element is named by its id, or with the keyword `by`
    by its metaid, as a unit definition, or as the rule or the initial assignment of a
    variable. An edit which names something which does not exist, or an id which is
    taken, raises ValueError and leaves the document as it was.
    """

    def __init__(self, source: str | bytes) -> None: ...
    @staticmethod
    def new(*, version: int = 2) -> CompDocument: ...
    def copy(self) -> CompDocument: ...
    def to_xml(self, indent: int | None = None) -> str:
        """The text of the document.

        Without `indent` the text keeps the whitespace of the document: a document
        which is read and written keeps its content. With `indent` the text is laid out
        with this number of spaces per level of nesting, see `pretty_xml`. The document
        itself is not changed.
        """

    def flatten(
        self, *, sources: dict[str, str] | None = None, indent: int | None = None
    ) -> str:
        """The flattened model as the text of a document of SBML core.

        `sources` has the text of the documents of the external model definitions by
        their source. With `indent` the text is laid out with this number of spaces
        per level of nesting, see `pretty_xml`.
        """
    def check(self) -> list[str]: ...
    @property
    def version(self) -> int: ...
    @property
    def has_comp(self) -> bool: ...
    def packages(self) -> list[tuple[str, str, bool]]: ...
    def enable_package(self, prefix: str, uri: str, required: bool) -> None: ...
    def model_definitions(self) -> list[str]: ...
    def add_model_definition(
        self,
        source: CompDocument | str | bytes,
        id: str,
        *,
        meta_id_prefix: str | None = None,
        source_model: str | None = None,
    ) -> None: ...
    def remove_model_definition(self, id: str) -> None: ...
    def external_model_definitions(self) -> list[ExternalModelDefinition]: ...
    def add_external_model_definition(
        self, definition: ExternalModelDefinition
    ) -> None: ...
    def remove_external_model_definition(self, id: str) -> ExternalModelDefinition: ...
    def model_attribute(self, name: str, *, model: str | None = None) -> str | None: ...
    def set_model_attribute(
        self, name: str, value: str | None, *, model: str | None = None
    ) -> None: ...
    def prefix_meta_ids(self, prefix: str, *, model: str | None = None) -> None: ...
    def elements(self, *, model: str | None = None) -> list[ModelElement]: ...
    def element(
        self, target: str, *, by: ElementBy = "id", model: str | None = None
    ) -> ModelElement | None: ...
    def attribute(
        self, target: str, name: str, *, by: ElementBy = "id", model: str | None = None
    ) -> str | None: ...
    def set_attribute(
        self,
        target: str,
        name: str,
        value: str | None,
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> None: ...
    def add_element(
        self,
        kind: str,
        id: str,
        *,
        attributes: dict[str, str] | None = None,
        model: str | None = None,
    ) -> None: ...
    def copy_element(
        self,
        target: str,
        *,
        source_model: str | None = None,
        source: CompDocument | str | bytes | None = None,
        id: str | None = None,
        meta_id: str | None = None,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> None: ...
    def copy_unit_definitions(
        self,
        *,
        source_model: str | None = None,
        source: CompDocument | str | bytes | None = None,
        meta_id_prefix: str | None = None,
        model: str | None = None,
    ) -> list[str]: ...
    def remove_element(
        self, target: str, *, by: ElementBy = "id", model: str | None = None
    ) -> None: ...
    def ports(self, *, model: str | None = None) -> list[Port]: ...
    def add_port(self, port: Port, *, model: str | None = None) -> None: ...
    def remove_port(self, id: str, *, model: str | None = None) -> Port: ...
    def submodels(self, *, model: str | None = None) -> list[Submodel]: ...
    def add_submodel(self, submodel: Submodel, *, model: str | None = None) -> None: ...
    def remove_submodel(self, id: str, *, model: str | None = None) -> Submodel: ...
    def add_deletion(
        self, submodel: str, deletion: Deletion, *, model: str | None = None
    ) -> None: ...
    def remove_deletion(
        self, submodel: str, index: int, *, model: str | None = None
    ) -> Deletion: ...
    def replaced_elements(
        self, target: str, *, by: ElementBy = "id", model: str | None = None
    ) -> list[ReplacedElement]: ...
    def add_replaced_element(
        self,
        target: str,
        replaced: ReplacedElement,
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> None: ...
    def remove_replaced_element(
        self,
        target: str,
        index: int,
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> ReplacedElement: ...
    def replaced_by(
        self, target: str, *, by: ElementBy = "id", model: str | None = None
    ) -> ReplacedBy | None: ...
    def set_replaced_by(
        self,
        target: str,
        replaced_by: ReplacedBy | None,
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> None: ...
    def references(
        self, target: str, *, by: ElementBy = "id", model: str | None = None
    ) -> list[Reference]:
        """Get who refers to an element: by `id`, `unit` or `meta_id`."""

    def formula_ids(
        self, target: str, *, by: ElementBy = "id", model: str | None = None
    ) -> list[str]:
        """Get the ids the formulas of an element name, sorted."""

    def participants(
        self, reaction: str, *, model: str | None = None
    ) -> list[Participant]: ...
    def rename_id(self, id: str, new: str, *, model: str | None = None) -> None:
        """Rename an element with every reference to its id."""

    def rename_ids(self, renames: dict[str, str], *, model: str | None = None) -> None:
        """Rename elements at once, the new id by the id; ids can be swapped."""

    def rename_unit_definition(
        self, id: str, new: str, *, model: str | None = None
    ) -> None: ...
    def identical_unit_definitions(
        self, a: str, b: str, *, model: str | None = None
    ) -> bool: ...
    def merge_unit_definitions(
        self, duplicate: str, kept: str, *, model: str | None = None
    ) -> None: ...
    def rename_meta_id(
        self, meta_id: str, new: str, *, model: str | None = None
    ) -> None: ...
    def add_meta_ids(
        self,
        prefix: str,
        *,
        kinds: list[str] | None = None,
        model: str | None = None,
    ) -> list[str]:
        """Give the elements with an id and no meta id the meta id `<prefix><id>`."""

    def remove_id_prefix(
        self, prefixes: list[str], *, model: str | None = None
    ) -> PrefixRemoval:
        """Remove the prefixes a flattening gave the ids, unit ids and meta ids.

        Elements which would get one id are refused. Identical unit definitions
        which get one id are merged, differing ones are refused.
        """

    def remove_with_dependents(
        self,
        targets: list[str],
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> Removal:
        """Remove elements with what depends on them, and get what was removed.

        Refused when what stays of the model depends on what is removed.
        """

    def set_version(self, version: int) -> None:
        """Convert a document of Level 3 Version 1 to Version 2."""

    def notes(
        self,
        target: str | None = None,
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> str | None:
        """Get the `<notes>` of an element, or of the model without a target."""

    def set_notes(
        self,
        notes: str | None,
        target: str | None = None,
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> None: ...
    def annotation_xml(
        self,
        target: str | None = None,
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> str | None: ...
    def annotation(
        self,
        target: str | None = None,
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> dict[str, Any] | None:
        """Get the annotation as `decode_annotation` reads it."""

    def set_annotation(
        self,
        annotation: dict[str, Any] | str | None,
        target: str | None = None,
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> None: ...
    def history(
        self,
        target: str | None = None,
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> dict[str, Any] | None:
        """Get the creators and the dates of an element, or of the model."""

    def set_history(
        self,
        history: dict[str, Any] | None,
        target: str | None = None,
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> None: ...
    def math(
        self, target: str, *, by: ElementBy = "id", model: str | None = None
    ) -> str | None: ...
    def set_math(
        self,
        target: str,
        math: str | None,
        *,
        by: ElementBy = "id",
        model: str | None = None,
    ) -> None: ...

def decode_factory(
    source: str | bytes, constructors: dict[str, Callable[..., Any]] | None = None
) -> dict[str, Any]: ...
def run(request: bytes) -> bytes: ...
def build(model: _Model) -> str: ...
def merge(models: list[dict[str, Any]]) -> str: ...
def edit(source: str | bytes, edits: list[dict[str, Any]]) -> str: ...
def inspect(source: str | bytes) -> dict[str, Any]: ...
def summary(source: str | bytes) -> dict[str, Any]: ...
def decode(source: str | bytes) -> dict[str, Any]: ...
def decode_fbc_v2(source: str | bytes) -> dict[str, Any]: ...
def decode_document(source: str | bytes) -> dict[str, Any]: ...
def mathml_formula(xml: str) -> str: ...
def decode_annotation(xml: str, meta_id: str = "") -> dict[str, Any]: ...
def build_annotation(
    annotation: dict[str, Any], meta_id: str = "", *, version: int = 2
) -> str: ...
def annotation_resources(source: str | bytes) -> list[dict[str, str]]: ...
def annotation_terms(xml: str, meta_id: str) -> list[dict[str, Any]]: ...
def promote_local_variables(
    source: str | bytes, *, suffix: str = "_promoted"
) -> str: ...
def flatten(
    source: str | bytes,
    *,
    sources: dict[str, str] | None = None,
    indent: int | None = None,
) -> str: ...
def pretty_xml(source: str | bytes, *, indent: int = 2) -> str:
    """Lay out the text of an XML document, with `indent` spaces per level of nesting.

    Only whitespace without a meaning changes. An element which holds elements and no
    text gets one line per child. An empty element is written `<a/>`, and an element
    with text only stays on one line with its text as it is. The tokens `ci`, `cn` and
    `csymbol` of MathML get their text between single spaces, `<ci> x </ci>`, as
    libSBML writes them. Mixed content, which is text next to elements, is written as
    it is. In XHTML, the content of notes, an element is only laid out when all its
    children are block elements; `pre` keeps its content. An element with
    `xml:space="preserve"` is written as it is.

    Elements, attributes and their order, namespace declarations and prefixes, text,
    numbers and comments are kept. The XML declaration and the newline at the end are
    the ones of `CompDocument.to_xml`. The result is a fixed point: laying it out
    again gives the same text.
    """

def format_unit(factors: list[dict[str, Any]], format: str = "str") -> str: ...
def parse_factory_equation(text: str) -> dict[str, Any]: ...
def parse_equation(text: str) -> dict[str, Any]: ...
def parse_unit(text: str) -> list[dict[str, Any]]: ...
def formula_mathml(text: str, *, symbols: list[str] | None = None) -> str: ...
def validate(
    source: str | bytes,
    *,
    sources: dict[str, str] | None = None,
    options: dict[str, bool] | None = None,
) -> dict[str, Any]: ...
def drive(
    xml: str,
    rules: list[tuple[str, str]],
    xid: str,
    compose: bool,
    reference: str | None = None,
) -> tuple[str, list[str]]: ...
def clamp(xml: str, targets: list[str]) -> str:
    """Add the ideal clamp of species to a model of Level 3.

    A target is `S`, the amount of a species, or `[S]`, its concentration. Per
    target the model gets the constant parameters `S__clamp` (the switch, 0 off
    and 1 on) and `S__clamp_slope` (the rate of change of the target, 0) and the
    reaction `S__clamp_rate`, `S__clamp * (slope - net)` with the net rate of
    the other reactions of `S`: while the switch is 1 the species follows its
    target whatever the model does and the rate of the reaction is the infusion
    which that takes. Every other byte of the document is kept. `ValueError`
    for a target which cannot be clamped, naming it.
    """

def selection_math(
    math: str, concentrations: list[str], functions: dict[str, str]
) -> str: ...
def network_edit(xml: str, plan: dict[str, Any]) -> str: ...
def replace_annotation(
    xml: str, name: str, namespaces: list[str], fragment: str | None
) -> str: ...
def augment(xml: str, plan: dict[str, Any]) -> str: ...
def strip_distrib(xml: str) -> str: ...
