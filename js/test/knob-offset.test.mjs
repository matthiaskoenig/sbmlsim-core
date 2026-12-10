// A knob of a temperature in a unit with an offset (`run.knobs[id].offset` of a bundle): the value
// it sets its target to is its value times its factor plus its offset, as the service of sbmlsim
// converts it (37 °C on a temperature in kelvin is 310.15), a knob of the offset 0 sets its value
// times its factor alone, and a knob without the field, of a bundle of sbmlsim before 0.60.1, is
// refused.
//
// The panel `amount` of the bundle of the tests is run with the recipe of its knob `dose` given
// an offset; the requests the endpoint sends to the pool are recorded.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { after, before, test } from "node:test";

import { createPanelEndpoint, knobValue } from "../panels.mjs";
import { createPool } from "../pool.mjs";
import { PANEL_MODEL, nodeWorker, panelBundle, runtimeBytes } from "./helpers.mjs";

const BASE = "local:toy";

let files;
let calls;
let endpoint;
let pool;

/** The bundle of the tests whose knob `dose` converts with a factor and an offset. */
function withOffset(bundle) {
  const run = bundle.answers[bundle.variant].panels.amount.run;
  run.knobs.dose = { ...run.knobs.dose, factor: 2, offset: 0.5 };
  return bundle;
}

before(async () => {
  const bundleFile = panelBundle();
  const dir = path.join(path.dirname(bundleFile), "models", PANEL_MODEL);
  files = {
    "bundle.json": JSON.stringify(withOffset(JSON.parse(readFileSync(bundleFile, "utf8")))),
    [`models/${PANEL_MODEL}/model.wasm`]: readFileSync(path.join(dir, "model.wasm")),
    [`models/${PANEL_MODEL}/model.json`]: readFileSync(path.join(dir, "model.json")),
  };
  const real = await createPool({ ...runtimeBytes(), workers: 1, createWorker: nodeWorker });
  calls = [];
  pool = {
    addModel: (...args) => real.addModel(...args),
    hasModel: (key) => real.hasModel(key),
    async simulate(key, request, options) {
      calls.push(request);
      return real.simulate(key, request, options);
    },
    close: () => real.close(),
  };
  endpoint = createPanelEndpoint({
    bundle: "https://bundle.invalid/bundle.json",
    pool,
    fetch: async (url) => {
      const name = String(url).slice("https://bundle.invalid/".length);
      return name in files ? new Response(files[name]) : new Response("", { status: 404 });
    },
  });
});

after(() => {
  endpoint?.close();
  pool?.close();
});

test("the value of a knob is its value times its factor plus its offset", () => {
  // 37 °C on a temperature in kelvin, and on one which holds the reading on the Celsius scale
  assert.equal(knobValue({ factor: 1, offset: 273.15 }, 37), 310.15);
  assert.equal(knobValue({ factor: 1, offset: 0 }, 37), 37);
  // 98.6 °F on the reading on the Celsius scale, as sbmlsim computes it
  assert.equal(knobValue({ factor: 5 / 9, offset: -160 / 9 }, 98.6), 98.6 * (5 / 9) + -160 / 9);
  // a knob of the offset 0: the value times the factor, to the bit
  assert.equal(knobValue({ factor: 0.1, offset: 0 }, 3), 3 * 0.1);
  assert.ok(Object.is(knobValue({ factor: 1, offset: 0 }, -0), -0));
});

test("a knob without an offset, of a bundle of sbmlsim before 0.60.1, is refused", () => {
  assert.throws(() => knobValue({ factor: 0.1 }, 3), /no offset.*export the bundle again/);
  assert.throws(() => knobValue({ factor: 0.1, offset: null }, 3), /no offset/);
});

test("a request sets the target of a knob with an offset", async () => {
  calls.length = 0;
  const response = await endpoint(`${BASE}/api/models/toy/panels/amount/simulate`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ values: { dose: 0.02 } }),
  });
  assert.equal(response.status, 200);
  assert.equal(calls.length, 1);
  const preinit = new Map(calls[0].preinit);
  assert.equal(preinit.get("dose"), 0.02 * 2 + 0.5);
  // the other knobs, without an offset, set their value times their factor
  assert.equal(preinit.get("kbase"), 0.1 * 1);
});
