// The seeds of the draws of distrib of the panel endpoint (`panels.mjs`, since 0.81.0) on the
// bundle of sbmlsim's draws toy (`fixtures/draws-bundle`): a decay whose rate an initial
// assignment draws, `k = normal(mu, 0.1)`, on a panel of the seed 7 with a band of the
// uncertainty of `mu`, a panel of the largest seed, 2^64 - 1, a population of the seed 13 and the
// live figures of a simulation of the seed 7, of a scan of the seed 11 over the start value and of
// a scan of two dimensions of the seed 17, whose point `(i, j)` is the flat index `i * 3 + j`.
//
// The service runs a panel as a scan of its seed, whose point of the flat index `i` draws from
// `child_seed(seed, i)`, so the endpoint sends that seed with the request of every point: the point
// of a grid, the draw `g * draws + d` of the band of the point `g`, the patient of a population.
// The answers are compared with the answers of the service of sbmlsim to the same requests
// (`service-answers.json`) by their bits: the draws, the integration and the scalars of the
// arithmetic are the engine's on both sides, and the prediction band of the fitted log noise of
// `x` (since 0.82.0) the kernel of `stats` on the service and its mirror `noise.mjs` here.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { after, before, test } from "node:test";

import { childSeed, parseJson } from "../calls.mjs";
import { createPanelEndpoint } from "../panels.mjs";
import { createPool } from "../pool.mjs";
import { drawsBundle, fileFetch, nodeWorker, runtimeBytes, runtimeUrls } from "./helpers.mjs";

const BASE = "local:draws/api/models/draws";

/** The largest seed, which no double holds. */
const LARGEST = 2n ** 64n - 1n;

let file;
let bundle;
let endpoint;
const closing = [];

/** An endpoint of the bundle on worker threads, closed after the tests. */
function create(options = {}) {
  const created = createPanelEndpoint({
    bundle: pathToFileURL(file),
    runtime: runtimeUrls(),
    workers: 2,
    createWorker: nodeWorker,
    fetch: fileFetch,
    onError: null,
    ...options,
  });
  closing.push(created);
  return created;
}

/** An endpoint whose `bundle.json` is the text of the bundle of the tests changed by `change(text)`. */
function changed(change, options = {}) {
  const text = change(readFileSync(file, "utf8"));
  return create({
    fetch: async (url) => (String(url).endsWith("bundle.json") ? new Response(text) : fileFetch(url)),
    ...options,
  });
}

/** A `POST` of a route of the model on an endpoint: its status and its body. */
async function post(route, body, on = endpoint) {
  const response = await on(`${BASE}/${route}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  return { status: response.status, body: await response.json() };
}

/** The bits of the doubles of a list, `null` a NaN. */
function bits(values) {
  return Array.from(new BigUint64Array(Float64Array.from(values, (value) => value ?? Number.NaN).buffer));
}

/**
 * A pool whose `simulate` records every request: the values of its pre-initialization by their id
 * and its seed, as the digits of its JSON.
 */
async function recordingPool() {
  const pool = await createPool({ ...runtimeBytes(), workers: 2, createWorker: nodeWorker });
  const seeds = [];
  const simulate = pool.simulate.bind(pool);
  pool.simulate = (key, request, options) => {
    seeds.push({
      preinit: Object.fromEntries(request.preinit ?? []),
      seed: request.seed === undefined ? null : String(request.seed),
    });
    return simulate(key, request, options);
  };
  closing.push(pool);
  return { pool, seeds };
}

before(() => {
  file = drawsBundle();
  bundle = parseJson(readFileSync(file, "utf8"));
  endpoint = create();
});

after(() => {
  for (const one of closing) one.close();
});

test("childSeed is child_seed of the engine: the seed itself for 0, SplitMix64 of the seed and the index else", () => {
  assert.equal(childSeed(7, 0), 7n);
  assert.equal(childSeed(7n, 1), 10475110756359771709n);
  // the seeds of the points of the scan of the experiment of the toy, which sbmlsim gives its live figure
  const runs = bundle.answers[bundle.variant].figures.scan.runs;
  assert.deepEqual(
    [0, 1, 2].map((i) => childSeed(11, i).toString()),
    ["task_scan[0]", "task_scan[1]", "task_scan[2]"].map((key) => String(runs[key].seed)),
  );
  assert.equal(childSeed(LARGEST, 0), LARGEST);
  assert.ok(childSeed(LARGEST, 1) <= LARGEST);
  assert.throws(() => childSeed(undefined, 1), RangeError);
  assert.throws(() => childSeed(-1, 1), RangeError);
  assert.throws(() => childSeed(2n ** 64n, 1), RangeError);
  assert.throws(() => childSeed(7, -1), RangeError);
  assert.throws(() => childSeed(7, 0.5), RangeError);
});

test("the draws of every part answer what the service answers, by their bits", async () => {
  const recorded = JSON.parse(readFileSync(path.join(path.dirname(file), "service-answers.json"), "utf8"));
  assert.equal(Object.keys(recorded).length, 11);
  let predicted = 0;
  for (const [key, served] of Object.entries(recorded)) {
    const { status, body } = await post(served.route, served.request);
    assert.equal(status, 200, `${key}: ${JSON.stringify(body)}`);
    if (served.elements !== undefined) {
      // a live figure: the x and the y of every bound element
      assert.deepEqual(body.status.failed, [], key);
      for (const [element, curve] of Object.entries(served.elements)) {
        assert.deepEqual(bits(body.elements[element].x), bits(curve.x), `${key} ${element} x`);
        assert.deepEqual(bits(body.elements[element].y), bits(curve.y), `${key} ${element} y`);
      }
      continue;
    }
    if (served.scalars !== undefined) {
      // a population: the scalars and the draws of every patient
      assert.deepEqual(body.status.failed, served.status.failed, key);
      for (const [scalar, values] of Object.entries(served.scalars)) {
        assert.deepEqual(bits(body.scalars[scalar]), bits(values), `${key} ${scalar}`);
      }
      for (const [draw, values] of Object.entries(served.draws)) {
        assert.deepEqual(bits(body.draws[draw]), bits(values), `${key} ${draw}`);
      }
      continue;
    }
    assert.deepEqual(body.dims, served.dims, key);
    assert.deepEqual(bits(body.x), bits(served.x), key);
    assert.deepEqual(body.status.failed, served.status.failed, key);
    for (const [curve, rows] of Object.entries(served.curves)) {
      assert.equal(body.curves[curve].length, rows.length, `${key} ${curve}`);
      rows.forEach((row, g) => assert.deepEqual(bits(body.curves[curve][g]), bits(row), `${key} ${curve} ${g}`));
    }
    if (served.uncertainty !== null && served.uncertainty !== undefined) {
      const band = served.uncertainty;
      assert.equal(body.uncertainty.draws, band.draws, key);
      assert.deepEqual(body.uncertainty.failed, band.failed, key);
      for (const [curve, points] of Object.entries(band.band)) {
        points.forEach((ends, g) => {
          assert.deepEqual(bits(body.uncertainty.band[curve][g].low), bits(ends.low), `${key} ${curve} ${g} low`);
          assert.deepEqual(bits(body.uncertainty.band[curve][g].high), bits(ends.high), `${key} ${curve} ${g} high`);
        });
      }
      for (const [curve, draws] of Object.entries(band.curves ?? {})) {
        draws.forEach((row, d) => assert.deepEqual(bits(body.uncertainty.curves[curve][d]), bits(row), `${key} ${curve} draw ${d}`));
      }
      // the prediction band of the fitted log noise of `x`, the roots of the kernel of the service
      assert.deepEqual(body.uncertainty.noise, band.noise, key);
      assert.deepEqual(Object.keys(body.uncertainty.prediction), Object.keys(band.prediction), key);
      for (const [curve, points] of Object.entries(band.prediction)) {
        points.forEach((ends, g) => {
          assert.deepEqual(bits(body.uncertainty.prediction[curve][g].low), bits(ends.low), `${key} ${curve} ${g} prediction low`);
          assert.deepEqual(bits(body.uncertainty.prediction[curve][g].high), bits(ends.high), `${key} ${curve} ${g} prediction high`);
        });
        predicted += points.length;
      }
    }
  }
  // the band of one point and of the grid of two points carry it
  assert.equal(predicted, 3);
});

test("a request carries the child seed of its point, the largest seed by its digits", async () => {
  const { pool, seeds } = await recordingPool();
  const recording = create({ pool });
  const seven = (i) => childSeed(7, i).toString();
  /** The seeds of the recorded requests by the value of `x0` of each, taken from the record. */
  const byStart = () => Object.fromEntries(seeds.splice(0).map((one) => [one.preinit.x0, one.seed]));

  assert.equal((await post("panels/decay/simulate", { grid: { x0: 3 } }, recording)).status, 200);
  assert.deepEqual(byStart(), { 0.5: seven(0), 1.25: seven(1), 2: seven(2) });

  // a state alone is the point 0, the seed itself
  assert.equal((await post("panels/decay/simulate", { values: { x0: 2 } }, recording)).status, 200);
  assert.deepEqual(byStart(), { 2: "7" });

  // the curves of two points, then the draws of the band of each, the draw `d` of the point `g`
  // the index `g * draws + d`, its draw of `mu` the row `d` of the sample of the bundle
  const sample = bundle.answers[bundle.variant].panels.decay.run.uncertainty.draws.map((row) => row[0]);
  assert.equal((await post("panels/decay/simulate", { grid: { x0: [0.5, 1.25] }, draws: 3 }, recording)).status, 200);
  const curves = seeds.filter((one) => one.preinit.mu === undefined);
  assert.deepEqual(Object.fromEntries(curves.map((one) => [one.preinit.x0, one.seed])), { 0.5: seven(0), 1.25: seven(1) });
  const band = seeds.splice(0).filter((one) => one.preinit.mu !== undefined);
  assert.equal(band.length, 6);
  for (const one of band) {
    const g = [0.5, 1.25].indexOf(one.preinit.x0);
    const d = sample.indexOf(one.preinit.mu);
    assert.ok(g >= 0 && d >= 0 && d < 3, JSON.stringify(one));
    assert.equal(one.seed, seven(g * 3 + d), JSON.stringify(one));
  }

  assert.equal((await post("panels/decay_big/simulate", { grid: { x0: 2 } }, recording)).status, 200);
  assert.deepEqual(byStart(), { 0.5: LARGEST.toString(), 2: childSeed(LARGEST, 1).toString() });

  // every patient its own seed (which patient draws which is compared by its bits above)
  assert.equal((await post("populations/patients/simulate", { values: {}, scan: 0.5 }, recording)).status, 200);
  assert.deepEqual(
    seeds.splice(0).map((one) => one.seed).sort(),
    Array.from({ length: 8 }, (_, i) => childSeed(13, i).toString()).sort(),
  );
});

test("the seed of a run is in its run key: two seeds of one state are two runs", async () => {
  const { pool, seeds } = await recordingPool();
  // every seed 7 of the bundle 8: of the panel, its declaration and the live figure
  const other = changed((text) => text.replaceAll('"seed": 7\n', '"seed": 8\n'), { pool });
  const first = await post("panels/decay/simulate", { values: {} }, other);
  const again = await post("panels/decay/simulate", { values: {} }, other);
  assert.equal(first.status, 200);
  assert.deepEqual(again.body.curves, first.body.curves);
  assert.deepEqual(
    seeds.map((one) => one.seed),
    ["8"],
  );
  const seven = await post("panels/decay/simulate", { values: {} });
  assert.notDeepEqual(bits(seven.body.curves.x[0]), bits(first.body.curves.x[0]));
});

test("the declaration of a panel of the largest seed keeps its digits", async () => {
  const response = await endpoint(`${BASE}/panels/decay_big`, {});
  assert.equal(response.status, 200);
  assert.match(await response.text(), /"seed":18446744073709551615[,}]/);
});

test("a run of a model which draws without a seed is the 422 of the service", async () => {
  const unseeded = changed((text) => {
    const content = JSON.parse(text);
    const answers = content.answers[content.variant];
    delete answers.panels.decay.run.seed;
    delete answers.populations.patients.run.seed;
    delete answers.figures.timecourse.runs.task_decay.seed;
    return JSON.stringify(content);
  });
  const panel = await post("panels/decay/simulate", { values: {} }, unseeded);
  assert.equal(panel.status, 422);
  assert.equal(
    panel.body.detail,
    "The panel 'decay' runs a model which draws k__0 of distrib in its initial assignments, which every simulation " +
      "draws from its seed: the panel declares no seed, give it one, `PanelSimulation(seed=...)` or the attribute " +
      "`seed` of its `simulation`.",
  );
  const population = await post("populations/patients/simulate", { values: {}, scan: 0.5 }, unseeded);
  assert.equal(population.status, 422);
  assert.match(population.body.detail, /^The panel 'patients' runs a model which draws k__0/);
  // the panel of a simulation of a live figure is `<figure>/<simulation>` in the service
  const figure = await post("figures/timecourse/simulate", { values: {} }, unseeded);
  assert.equal(figure.status, 422);
  assert.match(figure.body.detail, /^The panel 'timecourse\/task_decay' runs a model which draws k__0 of distrib/);
});

test("a seed which is no integer of [0, 2^64) is a bundle sbmlsim does not write, a 500", async () => {
  for (const seed of ["-1", "18446744073709551616", "7.5", '"7"']) {
    const wrong = changed((text) => {
      const content = JSON.parse(text);
      content.answers[content.variant].panels.decay.run.seed = "<seed>";
      return JSON.stringify(content).replace('"<seed>"', seed);
    });
    const { status, body } = await post("panels/decay/simulate", { values: {} }, wrong);
    assert.equal(status, 500, seed);
    assert.match(body.detail, /the seed .* not an integer of \[0, 2\^64\)/, seed);
  }
});
