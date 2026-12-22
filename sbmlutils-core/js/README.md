# @sbmlutils/core

A dependency-free ESM adapter for the Rust SBML engine. The same import-free WebAssembly binary runs in modern browsers, workers and Node.js.

Use `decodeDocument(xml)` to retain supported package declarations, nested elements, XHTML and RDF in a buildable definition. The original `decode(xml)` remains strict. The new `parseEquation("A -> B [M]")`, `parseUnit("1/min")` and `formulaMathML("pi + time", ["pi"])` methods also work directly in a browser. Use `level3_formulas: true` to resolve formulas in model scope while building.

From this directory, run `npm run build` and `npm test`. The build uses the workspace's locked dependencies offline. Fetch them with `cargo fetch --locked` from the workspace root first and install the `wasm32-unknown-unknown` Rust target. No npm install is needed.

```js
import { createSbmlUtils, SbmlError } from "@sbmlutils/core";

const sbml = await createSbmlUtils();
const xml = sbml.build({
  id: "m",
  parameters: [{ id: "k", value: 1, units: "dimensionless" }],
});
const updated = sbml.edit(xml, [{ op: "set_parameter", id: "k", value: 1.25 }]);
console.log(sbml.inspect(updated).parameters[0].value); // 1.25
console.log(sbml.summary(updated));
const report = sbml.validate(updated);
console.log(report.findings, report.skipped, report.truncated);
const definition = sbml.decode(updated);
const rebuilt = sbml.build(definition);
const combined = sbml.merge([definition, { id: "combined", parameters: [{ id: "p", value: 2 }] }]);

try {
  sbml.inspect("<broken>");
} catch (error) {
  if (!(error instanceof SbmlError)) throw error;
  console.error(error.kind, error.message);
}
```

Use `inspect(xml)` to query a document and pass the original XML to `edit(xml, edits)` for targeted changes. For supported Level 3 Core models, `decode(xml)` returns a buildable definition with MathML preserved. Content outside that subset, including document notes or package extensions, can cause decoding to throw `SbmlError` with kind `unsupported`. Keep the original XML for those models.

Use `validate(xml, {}, { units_consistency: false })` to omit dimensional analysis. The second argument supplies external model sources and the third selects validation checks. All checks default to enabled.

Use `validate(xml)` for a partial check of Level 3 Core Versions 1 and 2. The `sbml-core/1` profile returns findings with numeric rule codes, severity, source locations and messages. For example, duplicate global parameter IDs produce code 10301. Inspect `skipped` for omitted checks and `truncated` for a capped findings list. Dependency, unit and selected FBC, comp and distrib checks run on the supplied XML. A report contains up to 1,024 findings, with errors taking priority over warnings. The report always has `complete: false`. An empty list cannot establish validity. Run full libSBML validation on the final XML in the host. Malformed XML and unsupported SBML versions throw `SbmlError` with kind `invalid` and `unsupported`, respectively.

For hierarchical models use `validate(xml, { "child.xml": childXml })`. Only the supplied names can resolve. A nested source is relative to the containing document. Inspect `result.hierarchy?.status`. A `flattened` result includes a separate `report` with coordinates in the generated XML. An `unresolved` result identifies the missing `source`. A `failed` result includes a diagnostic `message`. The module never fetches a model.

Use `flatten(xml, sources)` to return the expanded XML without ports, and `flatten(xml, sources, 2)` or `prettyXml(xml, 2)` for a text with one element per line, indented by two spaces. Supply every dependency explicitly. The flattener can rewrite metadata and formulas, so check the result before replacing a source document. Use `promoteLocalVariables(xml, suffix)` for plain Core models. The default model ID suffix is `_promoted`. Unsupported references and name conflicts raise an error.

Use `parseFactoryEquation(text)` for factory syntax, `sbml.formatUnit(sbml.parseUnit(text))` for common units and `mathmlFormula(xml)` for editable formula text. Keep the original MathML for lossless writes. `annotationTerms(xml, meta_id)` extracts flat RDF terms from a complete annotation with a matching target.

Use `merge(models)` with one or more definitions of the same SBML version. The last definition supplies the model ID and other scalar fields. Lists concatenate in order, except for unit definitions, where the last definition of an ID replaces the first at its original position. Check for other conflicting IDs before merging.

Event IDs are optional. Attach nested metadata using `kinetic_law_metadata`, `trigger_metadata`, `delay_metadata` or `priority_metadata`. Each accepts `meta_id` and `sbo_term`, plus `id` and `name` in Level 3 Version 2. Use function syntax such as `gt(p, 1)` for a trigger.

Serve `index.mjs` and `runtime/sbmlutils-core.wasm` together over HTTP in browsers. To override the default location, pass a URL, fetchable URL string, bytes or a compiled `WebAssembly.Module` to `createSbmlUtils`. Use a file URL for local Node.js paths. Only load trusted modules.

After initialization, calls are synchronous. For large models, create the instance in a worker. The `run(request)` method accepts the same tagged requests as the Rust engine and unwraps the result, just like the convenience methods. See [the declarations](index.d.mts) for supported fields. Core errors throw `SbmlError`. The adapter rejects non-finite numeric inputs and limits UTF-8 JSON requests to 64 MiB and responses to 128 MiB. These limits include JSON escaping and do not cap peak memory usage.

## Buffer ABI v1

Check `sbml_abi_version()` and `sbml_request_limit()`. Call `sbml_alloc(len)` and write exactly that many bytes to the returned address in exported memory. Then call `sbml_run()` once to obtain the response length and read that many bytes starting at `sbml_output()`. Refresh the memory view after allocation and execution. Zero from allocation or execution signals failure. The JSON response envelope contains either `ok: true` and `result`, or `ok: false` and `error`. Call `sbml_release()` after copying the response. Another allocation, execution or release invalidates prior buffers.

Use `decodeAnnotation(xml, meta_id)` and `buildAnnotation(annotation, meta_id, version)` to edit creator history, CV terms and FBC key-value pairs. Preserve the returned `extra` field to retain unrelated XML. Use `decodeFbcV2(xml)` for a v2 projection of supported legacy FBC flux bounds or `decodeDocument(xml)` to retain the package version.
