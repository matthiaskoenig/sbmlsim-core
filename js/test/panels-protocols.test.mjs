// The changes of formulas, the protocols of changes of a state of the knobs and the converted
// readouts of the panel endpoint (`panels.mjs`, since 0.57.0) on the bundle of the medium changes of
// the toy lobule of sbmlsim (`fixtures/protocols-bundle`): the oxygen of every zone partly replaced
// by fresh perfusate, `(1 - fraction)*[O2_z<k>] + fraction*O2_in`, at the times of the protocol a
// choice knob picks, a map whose ATP is delivered as the percent of its loss, and the live figure
// of an experiment of these changes. The answers are compared with the answers of the service of
// sbmlsim to the same requests, which folds the formulas where the page evaluates their forms, by
// their bits.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { after, before, test } from "node:test";

import { createPanelEndpoint, curveValue, formConstant } from "../panels.mjs";
import { fileFetch, nodeWorker, protocolsBundle, runtimeUrls } from "./helpers.mjs";

const BASE = "local:protocols";

let bundle;
let endpoint;

before(() => {
  const file = protocolsBundle();
  bundle = JSON.parse(readFileSync(file, "utf8"));
  endpoint = createPanelEndpoint({
    bundle: pathToFileURL(file),
    runtime: runtimeUrls(),
    workers: 2,
    createWorker: nodeWorker,
    fetch: fileFetch,
  });
});

after(() => endpoint?.close());

/** A run of a part of the model. */
async function run(route, body) {
  const response = await endpoint(`${BASE}/api/models/protocols/${route}/simulate`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  return { status: response.status, body: await response.json() };
}

/** The bits of the numbers of a list, `null` as it is. */
function bits(values) {
  return values.map((value) => {
    if (value === null) return null;
    const view = new DataView(new ArrayBuffer(8));
    view.setFloat64(0, value);
    return view.getBigUint64(0).toString(16);
  });
}

test("a form computes its constants at the numbers of the knobs", () => {
  const state = { fraction: 0.3 };
  assert.equal(formConstant(0.5, state), 0.5);
  assert.equal(formConstant(["-", 1, ["knob", "fraction"]], state), 1 - 0.3);
  assert.equal(formConstant(["neg", ["*", 2, ["knob", "fraction"]]], state), -(2 * 0.3));
  assert.equal(formConstant(["/", ["+", 1, 2], ["knob", "fraction"]], state), 3 / 0.3);
  assert.throws(() => formConstant(["knob", "other"], state), /has no value/);
  assert.throws(() => formConstant(["^", 1, 2], state), /operator/);
});

test("a curve of a conversion is its value times its factors plus the offset", () => {
  assert.equal(curveValue({ factor: 2 }, 3), 6);
  assert.equal(curveValue({ factor: 1, conversion: { factor: -50, offset: 100 } }, 1.5), 25);
  assert.equal(curveValue({ factor: 1, conversion: { factor: 100, offset: 0 } }, -0), -0);
});

test("the recipe carries the forms of the protocols and the conversion of the readout", () => {
  const run = bundle.answers[""].panels.medium_zones.run;
  assert.deepEqual(run.changes, []);
  assert.equal(run.forms.length, 60);
  assert.deepEqual(run.forms[0].terms, [
    ["[O2_z1]", ["-", 1, ["knob", "fraction"]]],
    ["O2_in", ["knob", "fraction"]],
  ]);
  const curves = bundle.answers[""].maps.medium_map.run.curves;
  assert.deepEqual(curves["[ATP_z1]"].conversion, { factor: -50, offset: 100 });
});

test("the forms, the protocols and the conversions answer what the service answers", async () => {
  // the answers of `POST .../simulate` of sbmlsim to these requests on the model of the bundle
  // (`fixtures/protocols-bundle/service-answers.json`, recorded with `fastapi.testclient` from
  // `examples.panels.protocols:PROJECT`): the service folds a formula with the state the engine of
  // the python bindings integrated to the change and the page evaluates its form in
  // `engine.wasm` from the same state, so the curves are compared by their bits
  const recorded = JSON.parse(readFileSync(path.join(path.dirname(protocolsBundle()), "service-answers.json"), "utf8"));
  for (const [key, served] of Object.entries(recorded)) {
    const route = key.split("/").slice(0, 2).join("/");
    const { status, body } = await run(route, served.request);
    assert.equal(status, 200, key);
    if (served.elements !== undefined) {
      for (const [element, curve] of Object.entries(served.elements)) {
        assert.deepEqual(bits(body.elements[element].x), bits(curve.x), `${key} ${element} x`);
        assert.deepEqual(bits(body.elements[element].y), bits(curve.y), `${key} ${element} y`);
      }
      continue;
    }
    assert.deepEqual(body.dims, served.dims, key);
    assert.deepEqual(bits(body.x), bits(served.x), key);
    assert.deepEqual(body.units, served.units, key);
    for (const [curve, rows] of Object.entries(served.curves)) {
      assert.equal(body.curves[curve].length, rows.length, `${key} ${curve}`);
      rows.forEach((row, index) => {
        assert.deepEqual(bits(body.curves[curve][index]), bits(row), `${key} ${curve} ${index}`);
      });
    }
  }
});

test("a time of a change of another protocol is the one row of that time twice", async () => {
  const { body } = await run("panels/medium_zones", { values: { medium: 0 } });
  const sixty = body.x.flatMap((time, k) => (time === 60 ? [k] : []));
  assert.equal(sixty.length, 2);
  const zone = body.curves["[O2_z20]"][0];
  assert.equal(zone[sixty[0]], zone[sixty[1]]);
  const changed = await run("panels/medium_zones", { values: { medium: 1, fraction: 1 } });
  const after = changed.body.curves["[O2_z20]"][0];
  assert.ok(after[sixty[1]] > 10 * after[sixty[0]]);
});
