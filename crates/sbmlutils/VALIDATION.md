# Partial Level 3 Core validation

`sbmlsim_utils::validate::validate(xml)` checks an in-memory Level 3 Version 1 or 2 SBML document. This pure Rust pass runs without libSBML, Python, file access or network access. The simulation wheel exports `sbmlsim_core.validate_sbml(xml)`. The utilities wheel, CLI and JavaScript adapter call the same Rust function.

```rust
use sbmlsim_utils::validate::{Report, validate};

fn screen(xml: &str) -> sbmlsim_utils::Result<Report> {
    let report = validate(xml)?;
    for item in &report.findings {
        println!("{}:{} [{}] {}", item.line, item.column, item.code, item.message);
    }
    Ok(report)
}
```

The `sbml-core/1` profile always sets `complete` to false. Empty findings mean that the implemented checks found nothing to report. Use full libSBML validation before relying on model validity. Malformed XML and unsupported inputs return an error. The input limits are 64 MiB and two million XML nodes. The report holds up to 1,024 findings sorted by source position. More findings set `truncated` to true. Errors take precedence over warnings at the limit. Each entry has a libSBML rule code, severity, one-based line and column, XML element, optional identifier and an independently written message.

## Selecting checks

`validate_with_options(xml, &sources, options)` takes a `ValidationOptions` value. `ValidationOptions::full()` is the default and runs every implemented pass. `ValidationOptions::fast()` skips dimensional inference but still checks unit identifiers. The same settings apply to the hierarchy and flattened result. XML parsing and required field checks always run. Internal consistency also reports errors that persist in the model after reading, such as a malformed identifier.

The Python and JSON interfaces accept an `options` object. Omitted switches default to true. Unknown names and non-Boolean values are errors.

| Switch | Checks |
| --- | --- |
| `internal_consistency` | Recheck persisted fields |
| `general_consistency` | Component constraints, targets, dependencies and cycles |
| `identifier_consistency` | Unique identifiers and unit references |
| `mathml_consistency` | MathML operand types, arity and symbol resolution |
| `units_consistency` | Strict dimensional analysis |
| `sbo_consistency` | Ontology terms and placement |
| `overdetermined_model` | Equation matching |
| `modeling_practice` | Missing initial values and shadowing warnings |
| `comp_flat_model` | Instantiate and check the flat model after checking definitions |

## Coverage

| Area | Checks |
| --- | --- |
| Structure | [Core XML grammar](SCHEMA.md), required attributes, list cardinality, child placement, MathML namespaces, notes and annotations |
| Values | [Numeric fields, Booleans, MathML literals, SBO terms, ontology placement and metaids](NUMERIC.md) |
| Names | Global identifiers, kinetic-law locals, unit definitions, metaids, repeated rule and assignment targets |
| References | Compartments, kinetic-law species participation (21121), constant conversion factors (20705), assignment and event targets, constant targets and conflicting definitions |
| Mathematics | MathML operators, arity, structure, selected type checks, scope, lambda arguments, function recursion and Level 3 Version 2 rateOf arguments, assignment targets and concentration compartments (10223 through 10225) |
| Equation structure | Non-boundary species conflicts and iterative bipartite matching for algebraic rules |
| Dependencies | Cycles between assignment rules, initial assignments and kinetic laws (20906), user functions (20303) and derivatives (20912) |
| Packages | [FBC, comp and distrib checks](PACKAGES.md) on in-memory definitions |
| Units | [Declarations and dimensional comparisons](UNITS.md) for a subset of expressions |

The checker indexes symbols before resolving them, so forward references work. The dependency graph uses dense integer indexes. Its iterative traversal distinguishes a rate-rule variable's current value from its derivative. A back edge identifies a cycle without following recursive calls on the stack. The number of diagnostics for a single cycle can differ from libSBML.

The symbol pass ignores annotations, notes and package subtrees. Separate package checks use explicit XML namespaces. Full schema coverage, general package semantics, algebraic simplification, arbitrary MathML and package-specific ontology constraints remain outside the profile. A referenced but undeclared unit suppresses derived dimensional findings. Multiple defects can still produce different results from libSBML because validation phases may stop at different points.

## Equation matching

When an algebraic rule contains math, the validator reserves the species balances of non-boundary reactants and products with kinetic laws. It builds a bipartite graph of the remaining equations and variables using the identifiers on both sides of rules and kinetic laws. An iterative augmenting path search checks whether every equation can be matched to a distinct variable. A search exceeding 32 million edge visits records a skipped check. Rules 20610 and 20611 check conflicting reaction definitions even without algebraic rules.

This is a structural test. It does not establish mathematical independence. An unrelated variable cannot resolve a local shortage. With three variables x, y, z and three algebraic rules containing x, y and x + y, only two variables occur in the equations. Rust reports 10601 while libSBML 5.22.0 can accept this case. See the [libSBML reference implementation](https://github.com/sbmlteam/libsbml/blob/development/src/sbml/validator/constraints/OverDeterminedCheck.cpp).

## Hierarchical compositions

Pass a map of source names to XML strings to `validate_with_sources(xml, &sources)` in Rust or `validate_sbml(xml, sources=sources)` in Python. The empty map is the default. The flattener resolves nested names relative to the document that refers to them and only consults the map. A URI is just a key. The validator accepts up to 4,096 sources with a combined input limit of 64 MiB including the main model and keys. A separate 64 MiB estimated expansion budget charges repeated instances, including any subsequently deleted elements. These bounds limit work and do not guarantee a maximum resident memory size.

The [structural package pass](PACKAGES.md) checks model links, deletions, replacements, ports and nested references. Each internal definition has an independent Core symbol table. The checker validates its structure even when it is unused. It then uses the simulation flattener and validates the instantiated model in a separate pass. The source report includes definition diagnostics and, after successful structural checks, instantiated modeling warnings and structural errors. Code 1090105 identifies an invalid flattened model and 1090106 warns about source locations. Strict dimensional findings in the generated XML stay in its own report.

Compositions have an additional `hierarchy` field. Inspect `status` before using it.

| Status | Additional data |
| --- | --- |
| `flattened` | `report` contains the independent Core check of generated XML, including line and column in that XML. Flattening alone does not establish validity. |
| `unresolved` | `source` names the first required document absent from the source map. |
| `failed` | `message` describes a malformed dependency, unsupported operation, cycle or limit encountered during flattening. |

The checker does not verify external digests or independently certify all external documents. Unused external documents are never loaded. Both reports remain partial. Run `cargo test --locked -p sbmlsim-utils --test validation_hierarchy` for regression coverage.

## Reference tests

Run `cargo test --locked -p sbmlsim-utils` from sbmlsim-core. Test the built wheel with `python -m pytest -q -x python/tests/test_validate_sbml.py`. The sbmlutils checkout maintains the libSBML differential fixtures in `tests/test_native_validation.py` and the benchmark and semantic corpus comparison in `scripts/profile_rust_validation.py`. Compare counts per document, rule code and severity. Exact English text and positions can differ between parsers.

## Differential checks

Build the CLI in the `sbmlutils-core` workspace. Run its reference script with a Python environment containing `python-libsbml` 5.22.0. Pass the CLI path explicitly if using an external Cargo target directory.

```bash
cd sbmlutils-core
cargo build --locked -p sbmlutils-cli
python scripts/validation_reference.py "${CARGO_TARGET_DIR:-target}/debug/sbmlutils"
```

The script compares the complete multiset of rule numbers and severities, including duplicate findings. It runs the libSBML reader and consistency checks with strict units on small in-memory controls and mutations of Core, MathML, comp, FBC and distrib. The comparison excludes message wording, order and source coordinates. It does not measure coverage of other rules.
