// The map panels and the live figures of the panel endpoint (`panels.mjs`) on the bundle of the
// toy lobule of sbmlsim (`fixtures/lobule-bundle`): the map panel `lobule`, 2 readouts of the 20
// zones on a grid of 121 times, and the live figure `flow_figure`, three simulations of the steps
// of the integrator with a change of `vmax` at 60 min, which `x` of their recipes leaves to the
// integration. The answers are compared with the simulations of their recipes on the main thread,
// by their bits.

import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { after, before, test } from "node:test";

import { childSeed } from "../calls.mjs";
import { createRuntime } from "../loader.mjs";
import { MAP_NO_DRAWS, ONE_STATE, createPanelEndpoint, gridTimes } from "../panels.mjs";
import { createPool } from "../pool.mjs";
import { LOBULE_MODEL, fileFetch, lobuleBundle, nodeWorker, readModel, runtimeBytes, runtimeUrls } from "./helpers.mjs";

const BASE = "local:lobule";

let bundle;
let endpoint;
let instance;

before(async () => {
  const file = lobuleBundle();
  bundle = JSON.parse(readFileSync(file, "utf8"));
  endpoint = createPanelEndpoint({
    bundle: pathToFileURL(file),
    runtime: runtimeUrls(),
    workers: 2,
    createWorker: nodeWorker,
    fetch: fileFetch,
  });
  const runtime = await createRuntime(runtimeBytes());
  const model = readModel(path.join(path.dirname(file), "models", LOBULE_MODEL));
  instance = await runtime.instantiate(model.wasm, model.json);
});

after(() => endpoint?.close());

/** The status and the parsed body of a request. */
async function call(route, init = {}) {
  const response = await endpoint(`${BASE}${route}`, init);
  return { status: response.status, body: await response.json() };
}

/** A run of a map panel or a live figure. */
function run(kind, id, body = {}) {
  return call(`/api/models/lobule/${kind}/${id}/simulate`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
}

/** The settings of the model of the bundle with its tolerance per state. */
function settings() {
  const entry = bundle.models[LOBULE_MODEL];
  const description = JSON.parse(readModel(path.join(path.dirname(lobuleBundle()), "models", LOBULE_MODEL)).json);
  const tolerances = entry.absolute_tolerances ?? {};
  return Object.keys(tolerances).length === 0
    ? entry.settings
    : {
        ...entry.settings,
        absolute_tolerance: { per_state: description.states.map((state) => tolerances[state.id] ?? entry.settings.absolute_tolerance.scalar) },
      };
}

/** A recipe simulated on the main thread at a value of its knob `knob`. */
function mainThread(recipe, output, knobs, changes = []) {
  const preinit = new Map(recipe.preinit);
  for (const [id, value] of Object.entries(knobs)) preinit.set(recipe.knobs[id].target, value * recipe.knobs[id].factor);
  return instance.simulate({
    contract: "simulation/1",
    start: recipe.start,
    end: recipe.end,
    output,
    preinit: [...preinit].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)),
    changes,
    steady_state: null,
    selections: bundle.models[LOBULE_MODEL].selections,
    settings: settings(),
  });
}

/** The column of a result, times a factor. */
function column(result, name, factor = 1) {
  const j = result.columns.indexOf(name);
  return Array.from({ length: result.nRows }, (_, r) => result.values[r * result.columns.length + j] * factor);
}

/** The bits of numbers. */
const bits = (numbers) => Array.from(new BigUint64Array(new Float64Array(numbers).buffer));

test("the declarations of a map panel and of a live figure are the ones of the bundle", async () => {
  const answers = bundle.answers[bundle.variant];
  const map = await call("/api/models/lobule/maps/lobule");
  assert.equal(map.status, 200);
  assert.deepEqual(map.body, answers.maps.lobule.declaration);
  assert.equal(map.body.contract, "mappanel/1");
  const figure = await call("/api/models/lobule/figures/flow_figure");
  assert.deepEqual(figure.body, answers.figures.flow_figure.declaration);
  assert.equal((await call("/api/models/lobule/maps/nowhere")).status, 404);
  assert.equal((await call("/api/models/lobule/figures/nowhere")).status, 404);
  assert.equal((await call("/api/models/lobule/maps/lobule/simulate")).status, 405);
});

test("a map panel answers the curve of every selection of its run, with the bits of the main thread", async () => {
  const recipe = bundle.answers[bundle.variant].maps.lobule.run;
  const { status, body } = await run("maps", "lobule", { values: { flow: 0.5 } });
  assert.equal(status, 200);
  assert.equal(body.contract, "panel/2");
  assert.deepEqual(body.x, recipe.x);
  assert.deepEqual(body.dims, []);
  assert.deepEqual(Object.keys(body.curves), Object.keys(recipe.curves));
  assert.deepEqual(body.status, { ok: true, points: 1, failed: [] });
  const expected = mainThread(recipe, { uniform: { steps: recipe.points } }, { flow: 0.5, o2_in: 0.2 });
  for (const [id, spec] of Object.entries(recipe.curves)) {
    assert.deepEqual(bits(body.curves[id][0]), bits(column(expected, spec.selection, spec.factor)), id);
  }
});

test("a live figure answers every bound element of the steps of its simulations and their change", async () => {
  const answer = bundle.answers[bundle.variant].figures.flow_figure;
  const { status, body } = await run("figures", "flow_figure", { values: { o2_in: 0.3 } });
  assert.equal(status, 200);
  assert.equal(body.contract, "livefigure/2");
  assert.deepEqual(body.status, { ok: true, simulations: 3, failed: [] });
  assert.deepEqual(Object.keys(body.elements).sort(), answer.declaration.bindings.map((one) => one.element).sort());
  for (const binding of answer.declaration.bindings) {
    const recipe = answer.runs[binding.simulation];
    const element = body.elements[binding.element];
    const [[time, target, value]] = recipe.changes;
    const expected = mainThread(recipe, "integrator_steps", { o2_in: 0.3 }, [{ time, values: [[target, value]], increments: [] }]);
    assert.deepEqual(bits(element.x), bits(column(expected, "time")), binding.element);
    // the run keeps the selection in the unit of the model, the formula of the binding (the
    // selection alone) converts it by its factor into the unit of its axis
    const formula = answer.bindings[binding.element].y;
    assert.deepEqual(formula.tree, ["sel", binding.y]);
    assert.equal(recipe.curves[binding.y].factor, 1);
    assert.deepEqual(bits(element.y), bits(column(expected, recipe.curves[binding.y].selection, formula.factor)));
    // the time of the change is two rows, the state before it and after it
    assert.equal(element.x.filter((t) => t === time).length, 2);
    assert.equal(element.x_unit, recipe.units.x);
    assert.equal(element.unit, formula.unit);
  }
});

test("a grid run with changes outputs the grid and the times of its changes, a change twice", async () => {
  // the map of the bundle with a change of `vmax` at 60.5 min, off its grid, and one at 90 on it
  const file = lobuleBundle();
  const changed = structuredClone(bundle);
  const recipe = changed.answers[changed.variant].maps.lobule.run;
  recipe.changes = [
    [60.5, "vmax", 2.4e-5],
    [90, "vmax", 3.6e-5],
  ];
  const times = [...gridTimes(0, 120, 120), 60.5].sort((a, b) => a - b);
  recipe.x = times.flatMap((t) => (t === 60.5 || t === 90 ? [t, t] : [t]));
  const other = path.join(path.dirname(file), "bundle-changes.json");
  writeFileSync(other, JSON.stringify(changed));
  const changes = createPanelEndpoint({
    bundle: pathToFileURL(other),
    runtime: runtimeUrls(),
    workers: 1,
    createWorker: nodeWorker,
    fetch: fileFetch,
  });
  try {
    const response = await changes(`${BASE}/api/models/lobule/maps/lobule/simulate`, { method: "POST", body: "{}" });
    const body = await response.json();
    assert.equal(response.status, 200, JSON.stringify(body));
    assert.deepEqual(body.x, recipe.x);
    const expected = mainThread(recipe, { times }, { flow: 1, o2_in: 0.2 }, [
      { time: 60.5, values: [["vmax", 2.4e-5]], increments: [] },
      { time: 90, values: [["vmax", 3.6e-5]], increments: [] },
    ]);
    assert.equal(expected.nRows, recipe.x.length);
    const spec = recipe.curves["[O2_z20]"];
    assert.deepEqual(bits(body.curves["[O2_z20]"][0]), bits(column(expected, spec.selection, spec.factor)));
  } finally {
    changes.close();
  }
});

test("a map panel runs a grid of its knobs, a live figure one state", async () => {
  // a grid of values, a row per value with the bits of the run of that value alone
  const grid = await run("maps", "lobule", { grid: { flow: [0.5, 2] } });
  assert.equal(grid.status, 200, JSON.stringify(grid.body));
  assert.deepEqual(grid.body.dims.map((dim) => [dim.id, dim.values]), [["flow", [0.5, 2]]]);
  assert.deepEqual(grid.body.status, { ok: true, points: 2, failed: [] });
  for (const [index, flow] of [0.5, 2].entries()) {
    const alone = await run("maps", "lobule", { values: { flow } });
    for (const id of Object.keys(alone.body.curves)) {
      assert.deepEqual(bits(grid.body.curves[id][index]), bits(alone.body.curves[id][0]), id);
    }
  }
  // a count runs the grid of the knob, and a run of one state hashes as it did without a grid
  const counted = await run("maps", "lobule", { grid: { flow: 3 } });
  assert.equal(counted.body.status.points, 3);
  const draws = await run("maps", "lobule", { draws: 4 });
  assert.equal(draws.status, 422);
  assert.equal(draws.body.detail, MAP_NO_DRAWS);
  const figure = await run("figures", "flow_figure", { grid: { o2_in: 3 } });
  assert.equal(figure.status, 422);
  assert.equal(figure.body.detail, ONE_STATE);
  for (const [kind, id, knob] of [
    ["maps", "lobule", "flow"],
    ["figures", "flow_figure", "o2_in"],
  ]) {
    const outside = await run(kind, id, { values: { [knob]: 1e6 } });
    assert.equal(outside.status, 422);
    assert.match(outside.body.detail, /outside the bounds/);
    const unknown = await run(kind, id, { values: { nothing: 1 } });
    assert.equal(unknown.status, 422);
  }
});

test("a grid of values of a panel and of a map panel answers what the service answers", async () => {
  // the answers of `POST .../simulate` of sbmlsim to these requests, on the model of the bundle
  // (`fixtures/lobule-bundle/service-answers.json`, recorded with `fastapi.testclient` from
  // `examples.panels.lobule:PROJECT` by `scripts/panel_fixture.py` of sbmlsim): the service runs
  // the engine of the python bindings and the page `engine.wasm` in its workers, which take the
  // same path on this model, so the curves are compared by their bits
  const recorded = JSON.parse(readFileSync(path.join(path.dirname(lobuleBundle()), "service-answers.json"), "utf8"));
  for (const served of Object.values(recorded)) {
    const route = served.route;
    const [kind, id] = route.split("/");
    const { status, body } = await run(kind, id, served.request);
    assert.equal(status, 200, route);
    assert.deepEqual(body.dims, served.dims, route);
    assert.deepEqual(bits(body.x), bits(served.x), route);
    for (const [curve, rows] of Object.entries(served.curves)) {
      rows.forEach((row, index) => {
        assert.deepEqual(bits(body.curves[curve][index]), bits(row), `${route} ${curve} ${index}`);
      });
    }
  }
});

test("the point of a grid of a map panel of a seed draws from its child seed (since 0.81.0)", async () => {
  // the map of the bundle with the seed 7 of its panel, on a pool which records the seed of every
  // request: the service runs the grid of a map panel as a scan of the seed, as it runs a panel
  const file = lobuleBundle();
  const seeded = structuredClone(bundle);
  seeded.answers[seeded.variant].maps.lobule.run.seed = 7;
  const other = path.join(path.dirname(file), "bundle-seed.json");
  writeFileSync(other, JSON.stringify(seeded));
  const pool = await createPool({ ...runtimeBytes(), workers: 2, createWorker: nodeWorker });
  const seeds = [];
  const simulate = pool.simulate.bind(pool);
  pool.simulate = (key, request, options) => {
    // the flow of a point is the parameter `Q` its knob sets, in proportion to it
    seeds.push([Object.fromEntries(request.preinit).Q, String(request.seed)]);
    return simulate(key, request, options);
  };
  const map = createPanelEndpoint({ bundle: pathToFileURL(other), pool, fetch: fileFetch });
  try {
    const response = await map(`${BASE}/api/models/lobule/maps/lobule/simulate`, {
      method: "POST",
      body: JSON.stringify({ grid: { flow: [0.5, 1, 2] } }),
    });
    assert.equal(response.status, 200);
    assert.equal(seeds.length, 3);
    assert.deepEqual(
      seeds.sort(([a], [b]) => a - b).map(([, seed]) => seed),
      [0, 1, 2].map((g) => childSeed(7, g).toString()),
    );
  } finally {
    map.close();
    pool.close();
  }
});
