// The steady state and the time shift of a run of the panel endpoint (`panels.mjs`, since 0.59.0,
// `panelbundle/8`) on the bundle of the equilibrated toy of sbmlsim (`fixtures/equilibrium-bundle`):
// a drug with a gut depot which lowers the elimination of a marker, the marker equilibrated at the
// renal function a knob sets before the start, a dose `A_gut + 10` at 120 min and the time shifted
// by -120 min, so the dose is at 0 of the delivered x. The answers are compared with the answers of
// the service of sbmlsim to the same requests (`service-answers.json`) by their bits.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { after, before, test } from "node:test";

import { createPanelEndpoint, lastRowAt } from "../panels.mjs";
import { equilibriumBundle, fileFetch, nodeWorker, runtimeUrls } from "./helpers.mjs";

const BASE = "local:equilibrium";

/** The steady state of every run of the bundle. */
const STEADY_STATE = { absolute_tolerance: 1e-12, relative_tolerance: 1e-10, max_time: 1e8 };

let file;
let bundle;
let recorded;
let endpoint;

before(() => {
  file = equilibriumBundle();
  bundle = JSON.parse(readFileSync(file, "utf8"));
  recorded = Object.values(JSON.parse(readFileSync(path.join(path.dirname(file), "service-answers.json"), "utf8")));
  endpoint = createPanelEndpoint({
    bundle: pathToFileURL(file),
    runtime: runtimeUrls(),
    workers: 2,
    createWorker: nodeWorker,
    fetch: fileFetch,
  });
});

after(() => endpoint?.close());

/** A run of a part of the model on an endpoint (the one of the bundle without). */
async function run(route, body, on = endpoint) {
  const response = await on(`${BASE}/api/models/equilibrium/${route}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  return { status: response.status, body: await response.json() };
}

/** The answer of the service to a request of a route (`<kind>/<id>/simulate`). */
function served(route, request) {
  const answer = recorded.find((one) => one.route === route && JSON.stringify(one.request) === JSON.stringify(request));
  assert.ok(answer, `the service answers no ${route} ${JSON.stringify(request)}`);
  return answer;
}

/** Runs a request of the service and compares the answer of a panel with it. */
async function samePanel(route, request) {
  const { status, body } = await run(route, request);
  const answer = served(route, request);
  assert.equal(status, 200, route);
  assert.deepStrictEqual(body.x, answer.x, `${route} x`);
  assert.deepStrictEqual(body.dims, answer.dims, `${route} dims`);
  assert.deepStrictEqual(body.units, answer.units, `${route} units`);
  assert.deepStrictEqual(body.status, answer.status, `${route} status`);
  for (const [curve, rows] of Object.entries(answer.curves)) {
    assert.deepStrictEqual(body.curves[curve], rows, `${route} ${curve}`);
  }
  return body;
}

/** Runs a request of the service and compares the answer of a live figure with it. */
async function sameFigure(route, request) {
  const { status, body } = await run(route, request);
  const answer = served(route, request);
  assert.equal(status, 200, route);
  assert.deepStrictEqual(body.status, answer.status, `${route} status`);
  for (const [element, curve] of Object.entries(answer.elements)) {
    assert.deepStrictEqual(body.elements[element].x, curve.x, `${route} ${element} x`);
    assert.deepStrictEqual(body.elements[element].y, curve.y, `${route} ${element} y`);
    assert.equal(body.elements[element].x_unit, curve.x_unit, `${route} ${element} x_unit`);
    assert.equal(body.elements[element].unit, curve.unit, `${route} ${element} unit`);
  }
  return body;
}

test("the recipe carries the steady state and the shift", () => {
  const recipe = bundle.answers[bundle.variant].figures.timecourse.runs.task_shifted;
  assert.deepStrictEqual(recipe.steady_state, STEADY_STATE);
  assert.equal(recipe.x_shift, -120);
  assert.equal(recipe.x, null);
  assert.deepStrictEqual(bundle.answers[bundle.variant].panels.equilibrium.run.steady_state, STEADY_STATE);
});

test("a run with a steady state answers what the service answers", async () => {
  for (const f_renal of [1, 0.5]) {
    const body = await samePanel("panels/equilibrium/simulate", { values: { f_renal } });
    // the steps of the integrator from the start, shifted: the dose of 120 min is at 0
    assert.equal(body.x[0], -120);
    assert.equal(body.x.at(-1), 600);
    await sameFigure("figures/timecourse/simulate", { values: { f_renal } });
    await sameFigure("figures/parametric/simulate", { values: { f_renal } });
  }
});

test("a knob of the condition equilibrates again", async () => {
  const one = await samePanel("panels/equilibrium/simulate", { values: { f_renal: 1 } });
  const half = await samePanel("panels/equilibrium/simulate", { values: { f_renal: 0.5 } });
  const first = (body) => body.curves["[X]"][0][0];
  assert.notEqual(first(half), first(one));
  assert.equal(first(half), served("panels/equilibrium/simulate", { values: { f_renal: 0.5 } }).curves["[X]"][0][0]);
});

test("a condition without a steady state is a failed point", async () => {
  const body = await samePanel("panels/equilibrium/simulate", { values: { f_renal: 0 } });
  assert.deepStrictEqual(body.status.failed, [0]);
  assert.deepStrictEqual(body.x, []);
  assert.deepStrictEqual(body.curves, { "[C]": [[]], "[X]": [[]] });
  for (const figure of ["timecourse", "timecourse_hours", "parametric"]) {
    const answer = await sameFigure(`figures/${figure}/simulate`, { values: { f_renal: 0 } });
    assert.deepStrictEqual(answer.status.failed, ["task_shifted"]);
    for (const element of Object.values(answer.elements)) {
      assert.deepStrictEqual([element.x, element.y], [[], []]);
    }
  }
});

test("the x of the steps is shifted before it is converted", async () => {
  for (const f_renal of [1, 0.5]) {
    const hours = await sameFigure("figures/timecourse_hours/simulate", { values: { f_renal } });
    const minutes = await sameFigure("figures/timecourse/simulate", { values: { f_renal } });
    const factor = bundle.answers[bundle.variant].figures.timecourse_hours.runs.task_shifted.x_factor;
    // the sum in minutes first, then the factor; `t * factor + shift * factor` has other bits
    assert.deepStrictEqual(
      hours.elements.e0.x,
      minutes.elements.e0.x.map((x) => x * factor),
    );
    assert.deepStrictEqual(hours.elements.e0.y, minutes.elements.e0.y);
  }
});

test("every request of a run carries the steady state of its recipe, and its run key", async () => {
  /** The bundle with a twin of the panel which starts from the state of the model, no steady state. */
  const data = structuredClone(bundle);
  const twin = structuredClone(data.answers[data.variant].panels.equilibrium);
  twin.run.steady_state = null;
  data.answers[data.variant].panels.unequilibrated = twin;
  const requests = [];
  const fake = createPanelEndpoint({
    bundle: pathToFileURL(file),
    fetch: async (url) => (String(url).endsWith("bundle.json") ? new Response(JSON.stringify(data)) : fileFetch(url)),
    pool: {
      hasModel: () => true,
      addModel: async () => {},
      simulate: async (_key, request) => {
        requests.push(request);
        return { columns: ["time", "U", "[C]", "[X]", "f_renal"], nRows: 1, values: [0, 1, 2, 3, 4] };
      },
    },
  });
  const equilibrated = await run("panels/equilibrium/simulate", { values: { f_renal: 2 } }, fake);
  assert.equal(equilibrated.status, 200);
  assert.deepStrictEqual(equilibrated.body.x, [-120]);
  assert.deepStrictEqual(requests.map((request) => request.steady_state), [{ preinit: [], ...STEADY_STATE }]);
  // the same request of a recipe without a steady state is a run of its own
  const unequilibrated = await run("panels/unequilibrated/simulate", { values: { f_renal: 2 } }, fake);
  assert.equal(unequilibrated.status, 200);
  assert.deepStrictEqual(
    requests.map((request) => request.steady_state),
    [{ preinit: [], ...STEADY_STATE }, null],
  );
});

test("a panel of the steps of the integrator runs no grid", async () => {
  const { status, body } = await run("panels/equilibrium/simulate", { grid: { f_renal: 2 } });
  assert.equal(status, 422);
  assert.equal(
    body.detail,
    "The panel 'equilibrium' outputs the steps of the integrator, whose times differ by the point, so it runs one point and no grid over ['f_renal'].",
  );
});

test("a bundle of panelbundle/3 is refused", async () => {
  const old = createPanelEndpoint({
    bundle: pathToFileURL(file),
    fetch: async (url) =>
      String(url).endsWith("bundle.json") ? new Response(JSON.stringify({ ...bundle, contract: "panelbundle/3" })) : fileFetch(url),
    pool: { hasModel: () => true, addModel: async () => {}, simulate: async () => assert.fail("a run of a refused bundle") },
  });
  const { status, body } = await run("panels/equilibrium/simulate", { values: {} }, old);
  assert.equal(status, 500);
  assert.match(body.detail, /of the contract panelbundle\/3, not panelbundle\/8/);
});

test("a curve of points answers what the service answers", async () => {
  const body = await sameFigure("figures/renal/simulate", { values: {} });
  assert.equal(body.contract, "livefigure/2");
  for (const element of Object.values(body.elements)) {
    assert.equal(element.simulation, null);
    assert.equal(element.x.length, 4);
    assert.equal(element.y.length, 4);
  }
});

test("a point reads the last row of its time", () => {
  // a change at 120 is two rows of the time 120, the state before it and the one after it
  assert.equal(lastRowAt([0, 60, 120, 120, 180], 120), 3);
  assert.equal(lastRowAt([0, 60, 120, 180], 120), 2);
  assert.equal(lastRowAt([0, 60, 120, 180], 100), -1);
});

test("a point without a row of its time is null", async () => {
  const data = structuredClone(bundle);
  for (const binding of data.answers[data.variant].figures.renal.declaration.bindings) binding.at = 333;
  const fake = createPanelEndpoint({
    bundle: pathToFileURL(file),
    fetch: async (url) => (String(url).endsWith("bundle.json") ? new Response(JSON.stringify(data)) : fileFetch(url)),
    pool: {
      hasModel: () => true,
      addModel: async () => {},
      simulate: async () => ({ columns: ["time", "U", "[C]", "[X]", "f_renal"], nRows: 2, values: [0, 1, 2, 3, 4, 720, 1, 2, 3, 4] }),
    },
  });
  const { status, body } = await run("figures/renal/simulate", { values: {} }, fake);
  assert.equal(status, 200);
  assert.deepStrictEqual(body.elements.e0.x, [null, null, null, null]);
  assert.deepStrictEqual(body.elements.e0.y, [null, null, null, null]);
});

test("a steps grid is refused before the bounds of the values, as the service checks", async () => {
  const { status, body } = await run("panels/equilibrium/simulate", { values: { f_renal: 99 }, grid: { f_renal: 2 } });
  assert.equal(status, 422);
  assert.match(body.detail, /outputs the steps of the integrator/);
});

/** An endpoint of the bundle `data` whose every run answers the rows `values` of the times 0 and 720 min. */
function fakeOf(data) {
  return createPanelEndpoint({
    bundle: pathToFileURL(file),
    fetch: async (url) => (String(url).endsWith("bundle.json") ? new Response(JSON.stringify(data)) : fileFetch(url)),
    pool: {
      hasModel: () => true,
      addModel: async () => {},
      simulate: async () => ({ columns: ["time", "U", "[C]", "[X]", "f_renal"], nRows: 2, values: [0, 1, 2, 3, 4, 720, 1, 2, 3, 4] }),
    },
  });
}

test("a point is the row of its delivered x, in the unit of the x of its run", async () => {
  // the runs of the points delivered in hours: 720 min is the x 12, at which the points are read
  const data = structuredClone(bundle);
  const figure = data.answers[data.variant].figures.renal;
  for (const run of Object.values(figure.runs)) {
    run.x_factor = 1 / 60;
    run.units.x = "h";
  }
  for (const binding of figure.declaration.bindings) binding.at = 12;
  const hours = await run("figures/renal/simulate", { values: {} }, fakeOf(data));
  assert.equal(hours.status, 200);
  assert.deepStrictEqual(hours.body.elements.e0.x, [4, 4, 4, 4]);
  assert.deepStrictEqual(hours.body.elements.e0.y, [1, 1, 1, 1]);
  // the time of the model is no x of these runs
  for (const binding of figure.declaration.bindings) binding.at = 720;
  const minutes = await run("figures/renal/simulate", { values: {} }, fakeOf(data));
  assert.equal(minutes.status, 200);
  assert.deepStrictEqual(minutes.body.elements.e0.x, [null, null, null, null]);
});

test("a live figure of livefigure/1 is refused", async () => {
  const data = structuredClone(bundle);
  data.answers[data.variant].figures.renal.declaration.contract = "livefigure/1";
  const { status, body } = await run("figures/renal/simulate", { values: {} }, fakeOf(data));
  assert.equal(status, 500);
  assert.match(body.detail, /declared in the contract livefigure\/1, not livefigure\/2/);
});
