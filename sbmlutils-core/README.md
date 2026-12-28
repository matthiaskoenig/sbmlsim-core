# sbmlutils-core

SBML authoring, editing and inspection for Rust, Python and WebAssembly. The implementation lives in the `sbmlsim-utils` crate of **sbmlsim-core**. This workspace provides one versioned interface, a command-line executable, a PyO3 wheel and a [JavaScript module with TypeScript declarations](js/README.md).

See [package and metadata authoring](../crates/sbmlutils/DOCUMENT.md), [reaction equations and units](../crates/sbmlutils/EXPRESSIONS.md), [Level 3 formulas](../crates/sbmlutils/FORMULA.md) and [hierarchical model composition](../crates/sbmlutils/COMP.md). Pass `equation` on a reaction or `expression` on a unit definition to use the parsers directly in the builder. Package and document metadata are supported by `build` and `decode_document`. Merging package definitions is unsupported.

## Local build

Build from the `sbmlutils-core/` directory in the sbmlsim-core repository. This workspace has its own release version and lockfile. It uses four sibling crates from the same commit and needs neither the simulator nor its solver submodules. Use Rust 1.101.0, Python 3.12 or newer and Node.js 24 or newer. The Python source distribution includes the required Rust sources.

```bash
cargo fetch --locked
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --manifest-path ../Cargo.toml --locked -p sbmlsim-utils
uvx maturin build --locked --release -o dist
uv venv --python 3.14
uv pip install pytest dist/*.whl
.venv/bin/python -m pytest -q -x tests
npm --prefix js run build
npm --prefix js test
```

For a release build, run `python scripts/release.py` from this directory. The script packages the wheel, source distribution, npm module with embedded WebAssembly, and command line in `dist/0.3.0/` and writes SHA-256 checksums. It does not publish to registries.

For the high-level Python integration, install the resulting wheel in the sbmlutils environment **after** syncing its locked dependencies. The simulation wheel built from this checkout exposes the same interface as `from sbmlsim_core import sbml as core`. You need only one of these providers. See the sbmlutils performance guide for `use_rust()`, fallbacks, benchmarks and validation.

## Python

```python
import sbmlutils_core as core

xml = core.build({"id": "m", "parameters": [{"id": "k", "value": 2}]})
changed = core.edit(xml, [{"op": "set_parameter", "id": "k", "value": 3}])
assert core.inspect(changed)["parameters"][0]["value"] == 3
assert core.summary(xml)["parameters"] == 1
report = core.validate(changed)
fast = core.validate(changed, options={"units_consistency": False})
assert report["complete"] is False
```

The Python module accepts UTF-8 bytes or strings for XML. XML parsing and serialization run with the interpreter detached. Converting Python fields and calling Python constructors require the interpreter. It raises `ValueError` on rejected inputs. The portable engine never calls libSBML. Validate the returned XML on the host before trusting model semantics, units or package references.

To reuse the parse tree, create a `Document` from XML or a model dictionary. Only the new snapshot sees the edit. The original XML stays available as `source.xml`. For comp, supply external XML explicitly in the `sources` argument to `validate` and `flatten`.

```python
source = core.Document.from_model({"id": "m", "parameters": [{"id": "k", "value": 2}]})
changed = source.edit([{"op": "set_parameter", "id": "k", "value": 3}])
report = changed.validate()
assert changed.decode()["parameters"][0]["value"] == 3
```

`Document.validate()` enables specification checks by default. Pass `options={"specification": False}` for the shared Core checks. The stateless `core.validate` retains its existing default.

### Factory transfer

When `FACTORY_TRANSFER` is true, `build` and `Document.from_model` also accept an iterator of pairs. Start with `("model", header)`, then yield a collection name and one row in the same schema as the dictionary interface. The writer consumes each row immediately. The iterator must finish successfully before the writer returns XML.

```python
def records():
    yield "model", {"id": "m"}
    for index in range(1000):
        yield "parameters", {"id": f"k{index}", "value": index}


snapshot = core.Document.from_model(records())
values = snapshot.decode_factory(constructors={"parameter": lambda row: row["value"]})
assert values["parameters"][17] == 17
```

`decode_factory` and `Document.decode_factory` accept an optional mapping of SBML element names to constructors. Each receives a completed list item as a dictionary. The special `math` constructor receives the original MathML and formula text. Package documents keep list items as dictionaries so their owners can receive extensions. Constructors may run before a later element fails validation, so avoid external side effects. Leave out `constructors` to obtain the ordinary factory projection.

## Rust

Use the reexported types directly to avoid JSON. The same calls are available in sbmlsim-core through `sbmlsim_utils`.

```rust
use sbmlutils_core::{Result, edit::{self, Edit}};

fn set_rate(xml: &str, value: f64) -> Result<String> {
    edit::apply(xml, &[Edit::SetParameter { id: "k".into(), value }])
}
```

Use `sbmlutils_core::Document::parse(xml)` with an owned UTF-8 string to share the tree between calls. For newly built models use `Document::from_model(&model)`. Call `validate(&sources, validate::ValidationOptions::specification())` to check a snapshot. For a display projection, `inspect::read` returns a separate `sbmlsim_document::Document`. Pass the XML to `sbmlsim_sbml::read` before compiling a simulation.

## JSON contract

The CLI reads one UTF-8 request and writes one response. It exits with status 1 for a rejected request. The Python `run(bytes)` and WebAssembly entry points share this contract. Send `"contract":"sbmlutils/1"` to check compatibility explicitly.

```bash
echo '{"contract":"sbmlutils/1","op":"build","model":{"id":"m"}}' | cargo run -q --locked -p sbmlutils-cli
```

| Operation | Input | Result |
| --- | --- | --- |
| `build` | `model` | Level 3 Version 1 or 2 Core XML |
| `merge` | nonempty `models` with matching versions | XML after combining definitions in order |
| `edit` | `xml`, array of `edits` | XML with only the targeted source spans changed |
| `decode_document` | `xml` | Buildable [package definition](../crates/sbmlutils/DOCUMENT.md) with metadata |
| `parse_equation` | `text` | Structured participants, modifiers and reversibility |
| `parse_factory_equation` | `text` | Factory reaction syntax including symbolic stoichiometry |
| `format_unit` | `factors`, optional `format` (`str` or `latex`) | Formatted unit expression |
| `mathml_formula` | `xml` | Editable infix text for a MathML expression |
| `decode_annotation` | `xml`, optional `meta_id` | [Editable history, qualifiers, FBC pairs and residual XML](../crates/sbmlutils/DOCUMENT.md#editing-mixed-annotations) |
| `build_annotation` | `annotation`, optional `meta_id` and `version` | One annotation wrapper for Level 3 Version 1 or 2 |
| `decode_fbc_v2` | `xml` | Portable definition with plain FBC v1 flux bounds converted to v2 parameters |
| `annotation_resources` | `xml` | Direct CV resources and their owners across a complete SBML document |
| `annotation_terms` | `xml`, `meta_id` | Flat CV terms from an annotation targeting the given metaid |
| `promote_local_variables` | `xml`, optional `suffix` (default `_promoted`) | Level 3 Core XML with local parameters moved to model scope |
| `flatten` | `xml`, optional `sources` map and `indent` | Bounded comp expansion with ports removed, laid out with `indent` spaces per level when it is given |
| `pretty_xml` | `xml`, optional `indent` (default 2) | The document laid out with one element per line; only whitespace without a meaning changes |
| `parse_unit` | `text` | Ordered unit factors |
| `formula_mathml` | `text`, optional `symbols` | Standalone Level 3 MathML |
| `decode` | `xml` | A buildable Core definition with MathML, or an error for unsupported content |
| `validate` | `xml`, optional `sources` and [`options`](../crates/sbmlutils/VALIDATION.md#selecting-checks) maps | Partial `sbml-core/1` or `sbml-specification/1` report with findings, skipped checks and truncation status |
| `inspect` | `xml` | Queryable fields and presentation formulas, unsuitable for rebuilding |
| `summary` | `xml` | Model identifiers, packages and counts |

A successful `validate` request means the checker ran. Inspect the returned findings and use libSBML for the final validation. The Rust pass handles a subset of Level 3 Core, including dependency cycles, formula dimensions and checks for FBC, comp, distrib, Groups, Qual, Multi, Spatial, Layout, Render and Extended Math. Enable additional specification checks with `core.validate(xml, options={"specification": True})`. It checks XML structure, numeric fields and hierarchical compositions in memory. Pass `core.validate(xml, sources={"child.xml": child_xml})` to supply a dependency explicitly. The Rust engine never reads paths or URLs from XML. For compositions, inspect `hierarchy.status` for `flattened`, `unresolved` or `failed`. Only the first includes a separate `hierarchy.report` for the generated document. See `../crates/sbmlutils/VALIDATION.md` for the supported checks and limits.

Successful envelopes contain `{"ok":true,"result":...}`. A failure contains `{"ok":false,"error":{"kind":"unsupported","message":"..."}}`. Other kinds are `request`, `invalid` and `limit`. The byte interface limits requests to 64 MiB and serialized responses to 128 MiB. Use trusted inputs and isolate resource-intensive work in a worker.

See `../crates/sbmlutils/BUILD.md` for model fields and expression syntax and `EDITS.md` for the six edits. Use explicit MathML for full SBML expressions. Set `level3_formulas` for model-aware Level 3 infix expressions. The default grammar remains Level 1. A merge appends lists, takes scalar fields from the final model and replaces duplicate unit definitions at their first position. Resolve other identifier collisions before merging.

The strict `decode` operation rejects package extensions. Use `decode_document` for package and metadata authoring. Keep the original file for preservation. Edits can retain package data in place without interpreting its meaning. No file or external model resolution is performed by these operations.
