import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { createSbmlUtils, SbmlError } from "@sbmlutils/core";

const bytes = await readFile(new URL("../runtime/sbmlutils-core.wasm", import.meta.url));
const module = await WebAssembly.compile(bytes);
const model = {
  id: "m",
  parameters: [{ id: "k", value: 1, constant: true, units: "dimensionless" }],
};

test("build, inspect, edit and summarize XML through the packaged module", async () => {
  const sbml = await createSbmlUtils();
  const xml = sbml.build(model);
  assert.match(xml, /<sbml\b/);
  const updated = sbml.edit(xml, [{ op: "set_parameter", id: "k", value: 1.25 }]);
  assert.equal(sbml.inspect(updated).parameters[0].value, 1.25);
  assert.equal(sbml.inspect(xml).parameters[0].value, 1);
  assert.equal(sbml.summary(updated).id, "m");
  assert.equal(sbml.summary(updated).parameters, 1);
  assert.deepEqual(sbml.run({ contract: "sbmlutils/1", op: "inspect", xml }), sbml.inspect(xml));
});

test("reject invalid requests and reuse the instance", async () => {
  const sbml = await createSbmlUtils(module);
  assert.throws(() => sbml.inspect("<broken>"), error =>
    error instanceof SbmlError && !!error.kind && !!error.message);
  assert.throws(() => sbml.build({ id: "m", parameters: [{ id: "k", value: NaN }] }), TypeError);
  const xml = sbml.build(model);
  assert.equal(sbml.inspect(xml).id, "m");
});

test("fetch WASM and handle UTF-8 input spanning multiple memory pages", async () => {
  const sbml = await createSbmlUtils(`data:application/wasm;base64,${bytes.toString("base64")}`);
  const xml = sbml.build({ ...model, name: "µ".repeat(100000) });
  assert.equal(sbml.summary(xml).name, "µ".repeat(100000));
});

test("ABI refuses oversized input and cannot reuse stale buffers", async () => {
  assert.deepEqual(WebAssembly.Module.imports(module), []);
  const { exports: api } = await WebAssembly.instantiate(module);
  assert.equal(api.sbml_request_limit(), 64 * 1024 * 1024);
  assert.ok(api.sbml_alloc(1));
  assert.equal(api.sbml_alloc(api.sbml_request_limit() + 1), 0);
  assert.equal(api.sbml_run(), 0);
  assert.ok(api.sbml_alloc(1));
  assert.ok(api.sbml_run());
  assert.ok(api.sbml_output());
  assert.equal(api.sbml_run(), 0);
  assert.equal(api.sbml_output(), 0);
});

test("inspect, edit and rebuild a decoded reaction without losing its math", async () => {
  const sbml = await createSbmlUtils(module);
  const xml = sbml.build({
    ...model,
    compartments: [{ id: "cell", size: 1 }],
    species: [{ id: "s", compartment: "cell", initial_amount: 2 }],
    reactions: [{ id: "loss", reactants: [{ species: "s" }], math: "k * s", kinetic_law_metadata: { id: "rate" } }],
  });
  const { id, value } = sbml.inspect(xml).parameters[0];
  const updated = sbml.edit(xml, [{ op: "set_parameter", id, value: value + 1 }]);
  const decoded = sbml.decode(updated);
  assert.equal(decoded.parameters[0].value, 2);
  assert.equal(decoded.reactions[0].kinetic_law_metadata.id, "rate");
  assert.match(decoded.reactions[0].math, /<times\s*\/>/);
  const rebuilt = sbml.build(decoded);
  assert.deepEqual(sbml.inspect(rebuilt), sbml.inspect(updated));
  assert.deepEqual(sbml.run({ op: "decode", xml: rebuilt }), decoded);
});

test("strict decoding refuses document notes that cannot round-trip", async () => {
  const sbml = await createSbmlUtils(module);
  const document_notes = '<body xmlns="http://www.w3.org/1999/xhtml"><p>Notes</p></body>';
  const xml = sbml.build({ ...model, document_notes });
  assert.equal(sbml.inspect(xml).id, model.id);
  assert.throws(() => sbml.decode(xml), { name: "SbmlError", kind: "unsupported" });
});

test("merge uses the last model id and combines lists in source order", async () => {
  const sbml = await createSbmlUtils(module);
  const models = [model, { id: "combined", parameters: [{ id: "p", value: 2 }] }];
  const xml = sbml.merge(models);
  assert.equal(sbml.run({ op: "merge", models }), xml);
  const merged = sbml.inspect(xml);
  assert.equal(merged.id, "combined");
  assert.deepEqual(merged.parameters.map(p => p.id), ["k", "p"]);
  assert.throws(() => sbml.merge([]), { name: "SbmlError", kind: "request" });
});

test("decode preserves nested metadata separately from an anonymous event", async () => {
  const sbml = await createSbmlUtils(module);
  const xml = sbml.build({
    id: "m",
    parameters: [{ id: "p", value: 0, constant: false }],
    events: [{
      trigger: "gt(p, 1)", trigger_metadata: { id: "condition", name: "Threshold" },
      delay: "1", delay_metadata: { meta_id: "wait" },
      priority: "2", priority_metadata: { id: "order" },
      assignments: [{ variable: "p", math: "0", meta_id: "reset" }],
    }],
  });
  const decoded = sbml.decode(xml);
  const [event] = decoded.events;
  assert.equal(event.id, undefined);
  assert.deepEqual(event.trigger_metadata, { id: "condition", name: "Threshold" });
  assert.equal(event.delay_metadata.meta_id, "wait");
  assert.equal(event.priority_metadata.id, "order");
  assert.equal(event.assignments[0].meta_id, "reset");
  assert.deepEqual(sbml.decode(sbml.build(decoded)), decoded);
});

test("validation returns partial findings and distinguishes input errors", async () => {
  const sbml = await createSbmlUtils(module);
  const xml = `<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="m"><listOfParameters>
<parameter id="k" value="1" constant="true" units="dimensionless"/>
<parameter id="k" value="2" constant="true" units="dimensionless"/>
</listOfParameters></model></sbml>`;
  const report = sbml.validate(xml);
  assert.deepEqual(sbml.run({ op: "validate", xml }), report);
  assert.equal(report.profile, "sbml-core/1");
  const spec = sbml.validate(xml, {}, { specification: true });
  assert.equal(spec.profile, "sbml-specification/1");
  assert.ok(spec.findings.some(f => f.code === 10301));
  assert.equal(spec.complete, false);
  assert.equal(report.complete, false);
  assert.equal(report.truncated, false);
  assert.ok(Array.isArray(report.skipped));
  const duplicate = report.findings.find(f => f.code === 10301);
  assert.equal(duplicate.severity, "error");
  assert.equal(duplicate.id, "k");
  assert.equal(duplicate.element, "parameter");
  assert.equal(duplicate.line, 4);
  assert.ok(duplicate.column > 0 && duplicate.message.length > 0);

  assert.throws(() => sbml.validate("<broken>"), { name: "SbmlError", kind: "invalid" });
  const level2 = '<sbml xmlns="http://www.sbml.org/sbml/level2/version4" level="2" version="4"><model/></sbml>';
  assert.throws(() => sbml.validate(level2), { name: "SbmlError", kind: "unsupported" });
  const clean = sbml.validate(sbml.build(model));
  assert.equal(clean.complete, false);
  assert.ok(!clean.findings.some(f => f.severity === "error"));
});

test("check assignment cycles and dimensional errors in the browser engine", async () => {
  const sbml = await createSbmlUtils(module);
  const parameters = ["x", "y"].map(id => ({ id, units: "second", constant: false, value: 1 }));
  const rule = (variable, math) => ({ kind: "assignment", variable, math });
  const errors = rules => sbml.validate(sbml.build({ id: "m", time_units: "second", parameters, rules }))
    .findings.filter(f => f.severity === "error").map(f => f.code);
  assert.deepEqual(errors([rule("x", "y"), rule("y", "x")]), [20906]);
  assert.deepEqual(errors([rule("x", "y^2")]), [10513]);
  assert.deepEqual(errors([rule("x", "y")]), []);
});

test("validate a hierarchy using only supplied XML, including an opaque URL", async () => {
  const sbml = await createSbmlUtils();
  const url = "https://example.invalid/child.xml";
  const xml = `<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
    xmlns:c="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="2" c:required="true">
    <model id="m"><c:listOfSubmodels><c:submodel c:id="s" c:modelRef="def"/></c:listOfSubmodels></model>
    <c:listOfExternalModelDefinitions><c:externalModelDefinition c:id="def" c:source="${url}"/></c:listOfExternalModelDefinitions></sbml>`;
  assert.deepEqual(sbml.validate(xml).hierarchy, { status: "unresolved", source: url });
  const result = sbml.validate(xml, { [url]: sbml.build(model) });
  assert.equal(result.hierarchy.status, "flattened");
  assert.deepEqual(result.hierarchy.report.findings, []);
  assert.equal(sbml.validate(xml, { [url]: "<" }).hierarchy.status, "failed");
  assert.throws(() => sbml.validate(xml, { [url]: 42 }), SbmlError);
});

test("package definitions and Level 3 expressions work without a host parser", async () => {
  const sbml = await createSbmlUtils(module);
  assert.equal(sbml.parseEquation("2 A -> B [E]").reactants[0].stoichiometry, 2);
  assert.equal(sbml.parseUnit("1/min")[0].multiplier, 60);
  assert.match(sbml.formulaMathML("pi + time", ["pi"]), /<ci>\s*pi\s*<\/ci>/);
  const xml = sbml.build({
    id: "m", packages: { fbc: 2 }, level3_formulas: true,
    extensions: { attributes: { "fbc:strict": "false" } },
    parameters: [{ id: "bound", value: "INF" }],
    units: [{ id: "rate", expression: "1/min" }],
    reactions: [{ id: "r", equation: "2 A -> B [E]", math: "piecewise(1, time < 1, 0)",
      extensions: { attributes: { "fbc:upperFluxBound": "bound" } } }],
  });
  const doc = sbml.decodeDocument(xml);
  assert.equal(doc.parameters[0].value, "INF");
  assert.equal(doc.reactions[0].extensions.attributes["fbc:upperFluxBound"], "bound");
  assert.equal(doc.reactions[0].reactants[0].stoichiometry, 2);
  assert.match(doc.reactions[0].math, /<piecewise>/);
  assert.deepEqual(sbml.decodeDocument(sbml.build(doc)), doc);
  assert.throws(() => sbml.parseEquation("not an equation"), SbmlError);
  assert.throws(() => sbml.parseUnit("invalid_unit"), SbmlError);
});

test("apply validation options before collecting findings", async () => {
  const sbml = await createSbmlUtils(module);
  const xml = sbml.build({ id: "m", parameters: [{ id: "k", value: 1 }] });
  assert.ok(sbml.validate(xml).findings.length);
  assert.deepEqual(sbml.validate(xml, {}, { units_consistency: false }).findings, []);
  assert.throws(() => sbml.validate(xml, {}, { typo: true }), { name: "SbmlError" });
});

test("shared factory operations work without a Python host", async () => {
  const sbml = await createSbmlUtils(module);
  const equation = sbml.parseFactoryEquation("2 A -> B");
  assert.equal(equation.reactants[0].stoichiometry, 2);
  assert.equal(sbml.formatUnit(sbml.parseUnit("mM")), "mmol/l");
  assert.equal(sbml.mathmlFormula(sbml.formulaMathML("k")), "k");
  const terms = [{ qualifier: "bqbiol:is", resources: ["urn:test:a"] }];
  const xml = sbml.build({
    id: "m", version: 2, meta_id: "meta_m", extensions: { cv_terms: terms },
    reactions: [{ id: "R", math: "k", local_parameters: [{ id: "k", value: 1 }] }],
  });
  const promoted = sbml.decodeDocument(sbml.promoteLocalVariables(xml));
  assert.equal(promoted.parameters[0].id, "R_k");
  assert.equal(sbml.mathmlFormula(promoted.reactions[0].math), "R_k");
  assert.deepEqual(sbml.annotationTerms(promoted.extensions.annotation, "meta_m"), terms);
  assert.equal(sbml.decode(sbml.flatten(sbml.build(model))).id, "m");
  // a laid out text: one element per line, the same content, a fixed point
  const flat = sbml.flatten(xml);
  const pretty = sbml.flatten(xml, {}, 2);
  assert.equal(pretty, sbml.prettyXml(flat));
  assert.equal(pretty, sbml.prettyXml(pretty, 2));
  assert.equal(pretty.replace(/\s/g, ""), flat.replace(/\s/g, ""));
  assert.match(sbml.prettyXml("<a><b>x</b><c/></a>"), /\?>\n<a>\n  <b>x<\/b>\n  <c\/>\n<\/a>\n$/);
  assert.match(sbml.prettyXml("<a><b/></a>", 4), /<a>\n    <b\/>\n<\/a>\n$/);
  assert.throws(() => sbml.prettyXml("<a/>", -1), /indent/);
});

test("edit structured history and retain application XML", async () => {
  const sbml = await createSbmlUtils(module);
  const history = {
    creators: [{ family_name: "Müller", given_name: "Ana", email: "", organization: "A & B" }],
    created: "2024-02-29T01:02:03Z", modified: [],
  };
  const extra = '<annotation><x xmlns="urn:test">keep</x></annotation>';
  const terms = [{ qualifier: "bqmodel:is", resources: ["urn:id"] }];
  for (const version of [1, 2]) {
    const annotation = sbml.buildAnnotation({ history, cv_terms: terms, extra }, "meta", version);
    const xml = sbml.build({ id: "m", version, meta_id: "meta", extensions: { annotation } });
    assert.deepEqual(sbml.annotationResources(xml), [
      { id: "m", object: "Model", name: "", resource: "urn:id" },
    ]);
    const parsed = sbml.decodeAnnotation(sbml.decodeFbcV2(xml).extensions.annotation, "meta");
    assert.deepEqual(parsed.history, history);
    assert.deepEqual(parsed.cv_terms, terms);
    assert.equal(parsed.extra, extra);
  }
  assert.throws(() => sbml.buildAnnotation({ history }, ""), SbmlError);
});
