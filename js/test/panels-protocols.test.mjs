// The changes of formulas, the protocols of changes of a state of the knobs and the converted
// readouts of the panel endpoint (`panels.mjs`, since 0.58.0) on the bundle of the medium changes of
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

import {
  FUNCTION_ULPS,
  bindingValues,
  createPanelEndpoint,
  curveValue,
  formApplies,
  formConstant,
  numpyPower,
  treeValue,
} from "../panels.mjs";
import { eventsBundle, fileFetch, nodeWorker, protocolsBundle, runtimeUrls } from "./helpers.mjs";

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
  assert.throws(() => formConstant(["%", 1, 2], state), /operator/);
  assert.throws(() => formConstant(["fn", "gamma", 1], state), /function gamma/);
});

test("a form computes the comparisons, the logic and the piecewise of the knobs (since 0.64.0)", () => {
  const state = { loading: 6, dose: 2 };
  const loading = ["knob", "loading"];
  assert.equal(formConstant([">", loading, 0], state), 1);
  assert.equal(formConstant(["<=", loading, 0], state), 0);
  assert.equal(formConstant(["==", loading, 6], state), 1);
  assert.equal(formConstant(["!=", loading, 6], state), 0);
  assert.equal(formConstant(["!", [">", loading, 0]], state), 0);
  assert.equal(formConstant(["&&", [">", loading, 0], ["<", ["knob", "dose"], 1]], state), 0);
  assert.equal(formConstant(["||", [">", loading, 0], ["<", ["knob", "dose"], 1]], state), 1);
  // a number read as a truth value is true when it is not 0, NaN included, as numpy reads it
  assert.equal(formConstant(["!", NaN], state), 0);
  assert.equal(formConstant(["&&", 2, -0], state), 0);
  assert.equal(formConstant(["piecewise", loading, [">", loading, 0], ["knob", "dose"]], state), 6);
  assert.equal(formConstant(["piecewise", loading, [">", loading, 0], ["knob", "dose"]], { loading: 0, dose: 2 }), 2);
  assert.equal(formConstant(["piecewise", 1, 0, 2, 0, 3], state), 3);
  assert.equal(formConstant(["^", ["knob", "dose"], 10], state), 1024);
  assert.equal(formConstant(["fn", "exp", ["neg", ["knob", "dose"]]], state), Math.exp(-2));
  assert.equal(formConstant(["fn", "minimum", loading, ["knob", "dose"]], state), 2);
  assert.equal(formConstant(["<", NaN, 1], state), 0);
});

test("minimum and maximum are the ones of numpy, the sign of a zero included", () => {
  // numpy.minimum(0.0, -0.0) is -0.0 and numpy.minimum(-0.0, 0.0) is 0.0: of two equal values
  // the second one, which `Math.min` does not give; NaN propagates from either side
  const sign = (value) => Object.is(value, -0);
  assert.equal(sign(formConstant(["fn", "minimum", 0, -0], {})), true);
  assert.equal(sign(formConstant(["fn", "minimum", -0, 0], {})), false);
  assert.equal(sign(formConstant(["fn", "maximum", 0, -0], {})), true);
  assert.equal(sign(formConstant(["fn", "maximum", -0, 0], {})), false);
  assert.equal(formConstant(["/", 1, ["fn", "minimum", ["knob", "f"], -0]], { f: 0 }), -Infinity);
  assert.ok(Number.isNaN(formConstant(["fn", "minimum", NaN, 1], {})));
  assert.ok(Number.isNaN(formConstant(["fn", "maximum", 1, NaN], {})));
  assert.equal(formConstant(["fn", "minimum", 1, 2], {}), 1);
  assert.equal(formConstant(["fn", "maximum", 1, 2], {}), 2);
  assert.equal(treeValue(["fn", "minimum", 0, -0], {}, {}, 0), -0);
});

test("a form belongs to the states of its condition and of its at (since 0.64.0)", () => {
  const condition = [">", ["knob", "loading"], 0];
  const loaded = { at: {}, when: condition };
  const otherwise = { at: {}, when: ["!", condition] };
  for (const loading of [0, 6, 15]) {
    const state = { loading, protocol: 1 };
    assert.equal(formApplies(loaded, state), loading > 0);
    assert.equal(formApplies(otherwise, state), loading === 0);
    assert.equal(formApplies({ at: { protocol: 2 }, when: condition }, state), false);
  }
  assert.equal(formApplies({ at: {}, when: null }, { loading: 0 }), true);
  assert.equal(formApplies({ at: {} }, { loading: 0 }), true);
});

test("a tree of a formula of a live figure computes the formula row by row", () => {
  const curves = { a: [1, 2, null], b: [4, 0, 1] };
  const state = { k: 3 };
  const tree = ["+", ["/", ["sel", "a"], ["sel", "b"]], ["*", ["knob", "k"], ["fn", "log10", ["sel", "b"]]]];
  assert.equal(treeValue(tree, curves, state, 0), 1 / 4 + 3 * Math.log10(4));
  assert.equal(treeValue(tree, curves, state, 1), Infinity - Infinity * 0 + 3 * Math.log10(0));
  assert.ok(Number.isNaN(treeValue(tree, curves, state, 2)));
  assert.deepEqual(bindingValues({ tree: ["-", 1, ["sel", "a"]], factor: 100 }, curves, state, 3), [0, -100, null]);
  assert.equal(treeValue(["fn", "minimum", 1, ["neg", 2]], curves, state, 0), -2);
  assert.ok(Number.isNaN(treeValue(["fn", "maximum", NaN, 2], curves, state, 0)));
  assert.equal(treeValue(["^", 2, 10], curves, state, 0), 1024);
  // the edges where `**` of JavaScript is no `pow` of C: the values of numpy
  assert.equal(numpyPower(1, NaN), 1);
  assert.equal(numpyPower(NaN, 0), 1);
  assert.equal(numpyPower(-1, Infinity), 1);
  assert.equal(numpyPower(-1, -Infinity), 1);
  assert.ok(Number.isNaN(numpyPower(-2, 0.5)));
  assert.equal(numpyPower(0, -1), Infinity);
  assert.throws(() => treeValue(["sel", "c"], curves, state, 0), /has not/);
  assert.throws(() => treeValue(["fn", "gamma", 1], curves, state, 0), /function gamma/);
});

test("the power and the functions of a tree agree with numpy within the bound", () => {
  // values of numpy 2.x (`numpy.power`, `numpy.log10`, `numpy.exp` of float64) on x86-64
  const within = (value, expected) => Math.abs(value - expected) <= FUNCTION_ULPS * Number.EPSILON * Math.abs(expected);
  const powers = [
    [2.5, 1.7, 4.747861205827337],
    [0.3, -2.2, 14.136218183771028],
    [10.0, 0.5, 3.1622776601683795],
    [1.0001, 10000.0, 2.7181459268249255],
    [7.0, 3.0, 343.0],
    [0.012759257815927207, 1.3, 0.0034480458870879975],
  ];
  for (const [a, b, expected] of powers) assert.ok(within(treeValue(["^", a, b], {}, {}, 0), expected), `${a} ^ ${b}`);
  const functions = [
    [0.5, -0.3010299956639812, 1.6487212707001282],
    [3.7, 0.568201724066995, 40.4473043600674],
    [1e-8, -8.0, 1.00000001],
    [123.456, 2.0915122016277716, 4.132944352778106e53],
  ];
  for (const [x, log10, exp] of functions) {
    assert.ok(within(treeValue(["fn", "log10", x], {}, {}, 0), log10), `log10 ${x}`);
    assert.ok(within(treeValue(["fn", "exp", x], {}, {}, 0), exp), `exp ${x}`);
  }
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
  // `examples.panels.protocols:PROJECT` by `scripts/panel_fixture.py` of sbmlsim): the service
  // folds a formula with the state the engine of the python bindings integrated to the change and
  // the page evaluates its form in `engine.wasm` from the same state, so the curves are compared by
  // their bits
  const recorded = JSON.parse(readFileSync(path.join(path.dirname(protocolsBundle()), "service-answers.json"), "utf8"));
  for (const [key, served] of Object.entries(recorded)) {
    const route = served.route.replace(/\/simulate$/, "");
    const { status, body } = await run(route, served.request);
    assert.equal(status, 200, key);
    if (served.elements !== undefined) {
      const formulas = bundle.answers[""].figures.medium_figure.bindings;
      for (const [element, curve] of Object.entries(served.elements)) {
        assert.deepEqual(bits(body.elements[element].x), bits(curve.x), `${key} ${element} x`);
        const tree = JSON.stringify(formulas[element].y.tree);
        if (tree.includes('"fn"') || tree.includes('"^"')) {
          // a function of numpy is the one of Math in the page, within a few units in the last place
          body.elements[element].y.forEach((value, k) => {
            const expected = curve.y[k];
            assert.ok(Math.abs(value - expected) <= FUNCTION_ULPS * Number.EPSILON * Math.abs(expected), `${key} ${element} ${k}`);
          });
          continue;
        }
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

test("formula changes at the events of a model answer what the service answers", async () => {
  // the toy of sbmlsim whose events double a rate constant at 29.9 and add a bolus at 60, its
  // formula changes right after the first event, at the time of either and twice
  // (`fixtures/events-bundle`): the service folds the formula with the state of a segment, which
  // a model of events stops before its end, and the page evaluates the form in its one request;
  // its panel `loading` (since 0.64.0) changes the start value by a loading of the knobs,
  // `piecewise(loading, loading > 0, [A])`, adds a constant of the logic of the knobs and chooses
  // between two forms of the state by the knobs, so the page runs the forms of a condition `when`
  const file = eventsBundle();
  const events = createPanelEndpoint({
    bundle: pathToFileURL(file),
    runtime: runtimeUrls(),
    workers: 2,
    createWorker: nodeWorker,
    fetch: fileFetch,
  });
  try {
    const recorded = JSON.parse(readFileSync(path.join(path.dirname(file), "service-answers.json"), "utf8"));
    for (const [key, served] of Object.entries(recorded)) {
      const response = await events(`local:events/api/models/events/${served.route}`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(served.request),
      });
      assert.equal(response.status, 200, key);
      const body = await response.json();
      assert.deepEqual(bits(body.x), bits(served.x), key);
      for (const [curve, rows] of Object.entries(served.curves)) {
        assert.deepEqual(bits(body.curves[curve][0]), bits(rows[0]), `${key} ${curve}`);
      }
    }
  } finally {
    events.close();
  }
});
