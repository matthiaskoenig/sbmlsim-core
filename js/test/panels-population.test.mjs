// The population panels of the panel endpoint (`panels.mjs`, since 0.65.0, `panelbundle/8`) on the
// bundle of sbmlsim's population toy (`fixtures/population-bundle`): the demo `risk` (16 patients
// whose liver volume and blood flow are drawn by their age, the liver volume measured when a reader
// gives it, over a scan of the resection) and `redose` (8 patients and a second bolus at 5 min of
// the state `redose` 1, a slower uptake at 10 min of every state, so a run outputs both times twice
// and a run of `redose` 0 has the row of 5 min twice).
//
// The answers are compared with the answers of the service of sbmlsim to the same requests
// (`service-answers.json`): the draws by their bits (the draws, the targets and the integration are
// the engine's on both sides), a scalar of the arithmetic, the comparisons, the logic, `piecewise`,
// `at`, `max` and `min` by its bits, one with a function (`fn`) or the power `^` within
// `FUNCTION_ULPS` units in the last place, and one with a log-linear line, or reading an earlier
// scalar of one, within the bound of its closed form (`evaluate.test.mjs`): an intercept within a
// relative 1e-12 and a slope within `1e-12 * max(|a|, |b|) + 1e-12 * max(|l|) / (t_last - t_first)`
// over the rows of its window.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { after, before, test } from "node:test";

import { EngineError } from "../loader.mjs";
import {
  BUNDLE_CONTRACT,
  FUNCTION_ULPS,
  MAX_POPULATION_SIMULATIONS,
  POPULATION_CONTRACT,
  POPULATION_RESULT_CONTRACT,
  createPanelEndpoint,
  evaluate,
} from "../panels.mjs";
import { createPool } from "../pool.mjs";
import { fileFetch, nodeWorker, populationBundle, runtimeBytes, runtimeUrls } from "./helpers.mjs";

const BASE = "local:population";

/** The relative bound of a log-linear line against numpy, see the head of this file. */
const LOGLINEAR_RTOL = 1e-12;

let file;
let bundle;
let recorded;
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
    ...options,
  });
  closing.push(created);
  return created;
}

/** An endpoint whose `bundle.json` is the bundle of the tests changed by `change(copy)`. */
function changed(change, options = {}) {
  const copy = structuredClone(bundle);
  change(copy);
  return create({
    fetch: async (url) => (String(url).endsWith("bundle.json") ? new Response(JSON.stringify(copy)) : fileFetch(url)),
    ...options,
  });
}

/** A run of a population on an endpoint (the one of the bundle without). */
async function simulate(population, body, { on = endpoint, signal } = {}) {
  const response = await on(`${BASE}/api/models/population/populations/${population}/simulate`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: typeof body === "string" ? body : JSON.stringify(body),
    signal,
  });
  return { status: response.status, body: await response.json() };
}

/** A GET of a route below the model. */
async function get(route, on = endpoint) {
  const response = await on(`${BASE}/api/models/population/${route}`);
  return { status: response.status, body: await response.json() };
}

/** The run of a population in the bundle. */
const runOf = (population) => bundle.answers[bundle.variant].populations[population].run;

/** The index of the patient of a request of `simulation/1`, by the value of its first score. */
function patientOf(population, request) {
  const run = runOf(population);
  const first = new Map(request.preinit).get(run.scores.parameters[0]);
  const k = run.scores.values.findIndex((row) => row[0] === first);
  assert.ok(k >= 0, `no patient of the score ${first}`);
  return k;
}

/**
 * A pool of worker threads whose simulations are counted (`asked(n)` resolves once it was asked
 * for `n` of them) and may be held (`hold()` until `release()`), changed (`fail(population, k)`, the patient `k` an error of the engine) and kept
 * (`results`, the request and the result of every simulation).
 */
async function testPool() {
  const pool = await createPool({ ...runtimeBytes(), workers: 2, createWorker: nodeWorker });
  const calls = [];
  const results = [];
  let gate = Promise.resolve();
  let open = () => {};
  let failing = null;
  const asking = [];
  closing.push(pool);
  return {
    calls,
    results,
    asked: (n) => (calls.length >= n ? Promise.resolve() : new Promise((resolve) => asking.push({ n, resolve }))),
    hold() {
      gate = new Promise((resolve) => {
        open = resolve;
      });
    },
    release: () => open(),
    fail(population, k) {
      failing = { population, k };
    },
    pool: {
      maxQueuedJobs: 1024,
      addModel: (...args) => pool.addModel(...args),
      hasModel: (key) => pool.hasModel(key),
      async simulate(key, request, options) {
        calls.push({ request, signal: options?.signal });
        for (const waiting of asking) if (calls.length === waiting.n) waiting.resolve();
        await gate;
        if (failing && key.endsWith(`/${bundle.models[runOf(failing.population).model].compiled}/`) && patientOf(failing.population, request) === failing.k) {
          throw new EngineError("integration", "the patient of the test does not integrate");
        }
        const result = await pool.simulate(key, request, options);
        results.push({ key, request, result });
        return result;
      },
      close: () => pool.close(),
    },
  };
}


before(() => {
  file = populationBundle();
  bundle = JSON.parse(readFileSync(file, "utf8"));
  recorded = Object.values(JSON.parse(readFileSync(path.join(path.dirname(file), "service-answers.json"), "utf8")));
  endpoint = create();
});

after(() => {
  for (const created of closing) created.close();
});

/** Whether a tree has a node of one of the names, or reads a scalar of `earlier` which has. */
function reads(tree, names, earlier) {
  if (!Array.isArray(tree)) return false;
  if (names.includes(tree[0])) return true;
  if (tree[0] === "scalar") return earlier.has(tree[1]);
  return tree.slice(1).some((part) => reads(part, names, earlier));
}

/**
 * The absolute floor of the slopes of a tree on the result of a patient, see the head of this
 * file: per slope `1e-12 * max(|l|) / (t_last - t_first)` over the rows of its window whose value
 * is positive and finite (a row of a time twice is one of them), 0 for fewer than 3 such rows.
 */
function slopeFloor(tree, run, result) {
  if (!Array.isArray(tree)) return 0;
  if (tree[0] !== "loglinear_slope") return tree.slice(1).reduce((sum, part) => sum + slopeFloor(part, run, result), 0);
  const [, x, t0, t1] = tree;
  const width = result.columns.length;
  const curves = {};
  for (const [id, spec] of Object.entries(run.curves)) {
    const j = result.columns.indexOf(spec.selection);
    curves[id] = Array.from({ length: result.nRows }, (_, r) => result.values[r * width + j] * spec.factor);
  }
  const used = [];
  for (let row = 0; row < result.nRows; row += 1) {
    const t = result.values[row * width];
    if (!(t0 <= t && t <= t1)) continue;
    const value = evaluate(x, { curves, row });
    if (Number.isFinite(value) && value > 0) used.push([t, Math.abs(Math.log(value))]);
  }
  const span = used.length < 3 ? 0 : used[used.length - 1][0] - used[0][0];
  return span > 0 ? (LOGLINEAR_RTOL * Math.max(...used.map(([, l]) => l))) / span : 0;
}

test("the contracts and the limit of the population panels", () => {
  assert.equal(BUNDLE_CONTRACT, "panelbundle/8");
  assert.equal(POPULATION_CONTRACT, "populationpanel/1");
  assert.equal(POPULATION_RESULT_CONTRACT, "populationresult/1");
  assert.equal(MAX_POPULATION_SIMULATIONS, 4096);
  assert.equal(bundle.contract, BUNDLE_CONTRACT);
});

test("the declaration of a population is the one of the bundle", async () => {
  for (const variant of ["", "population"]) {
    const query = variant === "" ? "" : `?variant=${variant}`;
    const { status, body } = await get(`populations/risk${query}`);
    assert.equal(status, 200);
    assert.deepStrictEqual(body, bundle.answers[variant || bundle.variant].populations.risk.declaration);
    assert.equal(body.contract, POPULATION_CONTRACT);
  }
  const missing = await get("populations/nothing");
  assert.equal(missing.status, 404);
  assert.match(missing.body.detail, /'nothing' is no population panel of the model 'population'/);
  const variant = await get("populations/risk?variant=other");
  assert.equal(variant.status, 422);
  assert.equal((await simulate("nothing", { scan: 0.5 })).status, 404);
});

test("every population answers what the service answers", async () => {
  const { pool, results } = await testPool();
  assert.equal(recorded.length, 9);
  const routes = new Set(recorded.map((answer) => answer.route));
  assert.deepStrictEqual([...routes], ["populations/risk/simulate", "populations/redose/simulate"]);
  let bitwise = 0;
  let bounded = 0;
  for (const answer of recorded) {
    const population = answer.route.split("/")[1];
    const run = runOf(population);
    results.length = 0;
    // an endpoint of its own per request, whose runs share no cache, so the results of the engine
    // of every patient are the ones of this request (the explicit null runs the run of the defaults)
    const on = create({ pool });
    const { status, body } = await simulate(population, answer.request, { on });
    const where = `${answer.route} ${JSON.stringify(answer.request)}`;
    assert.equal(status, 200, `${where}: ${body.detail}`);
    assert.equal(body.contract, POPULATION_RESULT_CONTRACT);
    assert.equal(body.scan, answer.scan, where);
    assert.deepStrictEqual(body.units, answer.units, where);
    assert.deepStrictEqual(body.status, answer.status, where);
    assert.equal(body.provenance.panel, population);
    assert.equal(body.provenance.model_sha256, run.model_sha256);
    assert.match(body.spec_hash, /^[0-9a-f]{64}$/);
    // the draws by their bits
    assert.deepStrictEqual(body.draws, answer.draws, `${where} draws`);
    assert.deepStrictEqual(Object.keys(body.scalars), Object.keys(answer.scalars), where);
    const ofPatient = new Map(results.map(({ request, result }) => [patientOf(population, request), result]));
    const loglinear = new Set();
    const functions = new Set();
    for (const spec of run.scalars) {
      if (reads(spec.tree, ["loglinear_intercept", "loglinear_slope"], loglinear)) loglinear.add(spec.id);
      if (reads(spec.tree, ["fn", "^"], functions)) functions.add(spec.id);
      const got = body.scalars[spec.id];
      const want = answer.scalars[spec.id];
      assert.equal(got.length, want.length, `${where} ${spec.id}`);
      want.forEach((expected, k) => {
        const value = got[k];
        const at = `${where} ${spec.id} patient ${k}: ${value} for ${expected}`;
        if (Object.is(value, expected)) {
          bitwise += 1;
          return;
        }
        assert.ok(typeof value === "number" && typeof expected === "number", at);
        assert.ok(loglinear.has(spec.id) || functions.has(spec.id), at);
        const difference = Math.abs(value - expected);
        if (loglinear.has(spec.id)) {
          const floor = slopeFloor(spec.tree, run, ofPatient.get(k)) * Math.abs(spec.factor);
          assert.ok(difference <= LOGLINEAR_RTOL * Math.max(Math.abs(value), Math.abs(expected)) + floor, `${at} (floor ${floor})`);
        } else {
          assert.ok(difference <= FUNCTION_ULPS * Number.EPSILON * Math.abs(expected), at);
        }
        bounded += 1;
      });
    }
  }
  // 6 answers of 16 patients and 4 scalars and 3 of 8 patients and 5 scalars
  assert.equal(bitwise + bounded, 6 * 16 * 4 + 3 * 8 * 5);
  assert.ok(bitwise > bounded, `${bitwise} bitwise, ${bounded} within their bound`);
});

test("the rows of a change of a population are the ones of the service", async () => {
  // the bolus `C + 5` at 5 min belongs to the state redose 1: its run has two rows of 5 min, the
  // state before the bolus and after it, which is the one before plus 5, and at(C, 5) reads the row
  // after it; a run of redose 0 has one row of 5 min, which the endpoint reads as its two rows
  const run = runOf("redose");
  assert.deepStrictEqual(run.changes, [[10, "kup", 0.15]]);
  assert.deepStrictEqual(run.forms.map((form) => [form.time, form.at]), [[5, { redose: 1 }]]);
  const { pool, results } = await testPool();
  const on = create({ pool });
  for (const [values, bolus] of [[{}, 5], [{ redose: 0 }, 0]]) {
    results.length = 0;
    const { status, body } = await simulate("redose", { values, scan: 0.8 }, { on });
    assert.equal(status, 200, body.detail);
    assert.equal(results.length, 8);
    for (const { request, result } of results) {
      const k = patientOf("redose", request);
      const width = result.columns.length;
      const column = result.columns.indexOf("C");
      const rows = [];
      for (let r = 0; r < result.nRows; r += 1) if (result.values[r * width] === 5) rows.push(r);
      const at = (r) => result.values[r * width + column];
      const c5 = body.scalars.c5[k];
      if (bolus === 0) {
        assert.equal(rows.length, 1, `patient ${k}`);
        assert.ok(Object.is(c5, at(rows[0])), `patient ${k}`);
        continue;
      }
      assert.equal(rows.length, 2, `patient ${k}`);
      const [before, after] = rows.map(at);
      // the engine evaluates the form `5 + 1 * C` from the state just before the change
      assert.ok(Object.is(after, 5 + 1 * before), `patient ${k}: ${after} after ${before}`);
      assert.ok(Object.is(c5, after), `patient ${k}: ${c5} is not the row after the bolus ${after}`);
      // the row before the bolus is another value, so a read of it fails this test
      assert.ok(!Object.is(c5, before), `patient ${k}`);
    }
  }
});

test("null and a left out optional knob are both unknown", async () => {
  const left = await simulate("risk", { scan: 0.5 });
  const unknown = await simulate("risk", { values: { liver_volume: null }, scan: 0.5 });
  const known = await simulate("risk", { values: { liver_volume: 1500 }, scan: 0.5 });
  for (const answer of [left, unknown, known]) assert.equal(answer.status, 200, answer.body.detail);
  assert.deepStrictEqual(unknown.body.scalars, left.body.scalars);
  assert.deepStrictEqual(unknown.body.draws, left.body.draws);
  assert.equal(unknown.body.spec_hash, left.body.spec_hash);
  // the liver volume known at its default is another population: the measured draw
  assert.notDeepStrictEqual(known.body.draws.LIVVOLKG, left.body.draws.LIVVOLKG);
  assert.notEqual(known.body.spec_hash, left.body.spec_hash);
  // a required knob left out takes its default
  const heavy = await simulate("risk", { values: { bw: 75 }, scan: 0.5 });
  assert.deepStrictEqual(heavy.body.scalars, left.body.scalars);
  assert.equal(heavy.body.spec_hash, left.body.spec_hash);
  // another value of the scan is another run
  const other = await simulate("risk", { scan: 0.9 });
  assert.notEqual(other.body.spec_hash, left.body.spec_hash);
});

test("a failed patient is null in every scalar", async () => {
  const { pool, fail } = await testPool();
  fail("risk", 3);
  const on = create({ pool });
  const { status, body } = await simulate("risk", { scan: 0.5 }, { on });
  assert.equal(status, 200, body.detail);
  assert.deepStrictEqual(body.status, { ok: false, patients: 16, failed: [3] });
  const whole = (await simulate("risk", { scan: 0.5 })).body;
  for (const values of [body.scalars, body.draws]) {
    for (const [id, numbers] of Object.entries(values)) {
      assert.equal(numbers[3], null, id);
      const expected = (values === body.scalars ? whole.scalars : whole.draws)[id];
      numbers.forEach((value, k) => {
        if (k !== 3) assert.ok(Object.is(value, expected[k]), `${id} ${k}`);
      });
    }
  }
});

test("a request is checked as the service checks it", async () => {
  const refused = [
    [{ values: { weight: 70 }, scan: 0.5 }, /\['weight'\] are no knobs of the population panel 'risk', which has \['age', 'bw', 'liver_volume', 'resection'\]/],
    [{ values: { resection: 0.5 }, scan: 0.5 }, /The knob 'resection' of the population panel 'risk' is the knob of its scan/],
    [{ scan: 0.3 }, /The value 0.3 of the scan of the knob 'resection' of the population panel 'risk' is none of its values \[0.1, 0.5, 0.9\]/],
    [{ values: { bw: null }, scan: 0.5 }, /The knob 'bw' of the population panel 'risk' is not optional/],
    [{ values: { bw: 200 }, scan: 0.5 }, /The value 200 of the knob 'bw' of the panel 'risk' is outside the bounds \[30, 140\]/],
    [{ values: { liver_volume: 100 }, scan: 0.5 }, /The value 100 of the knob 'liver_volume' of the panel 'risk' is outside the bounds/],
    [{}, /The value of the scan is no finite number/],
    [{ scan: "0.5" }, /The value of the scan is no finite number/],
    [{ values: { bw: "70" }, scan: 0.5 }, /The value of the knob 'bw' is no finite number or null/],
    [{ values: [], scan: 0.5 }, /The field 'values' is no mapping of knob ids/],
    [{ scan: 0.5, grid: {} }, /unknown fields \['grid'\]/],
    [{ scan: 0.5, variant: 3 }, /The variant is no text/],
    [{ scan: 0.5, variant: "other" }, /The model 'population' has no variant 'other'/],
    ["{", /no JSON/],
  ];
  for (const [body, detail] of refused) {
    const answer = await simulate("risk", body);
    assert.equal(answer.status, 422, JSON.stringify(body));
    assert.match(answer.body.detail, detail, JSON.stringify(body));
  }
  const choice = await simulate("redose", { values: { redose: 0.5 }, scan: 0.2 });
  assert.equal(choice.status, 422);
  assert.match(choice.body.detail, /The value 0.5 of the knob 'redose' of the panel 'redose' is none of the choices \[0, 1\]/);
  const many = Object.fromEntries(Array.from({ length: 17 }, (_, k) => [`k${k}`, 1]));
  assert.equal((await simulate("risk", { values: many, scan: 0.5 })).status, 422);
  // a value of an optional knob within its bounds and a value of the scan run
  assert.equal((await simulate("risk", { scan: 0.5, values: { liver_volume: 2000 } })).status, 200);
});

test("a declaration of another contract or over the limit of simulations is a broken bundle", async () => {
  const errors = [];
  const other = changed(
    (copy) => {
      copy.answers[copy.variant].populations.risk.declaration.contract = "populationpanel/0";
    },
    { onError: (failure) => errors.push(failure) },
  );
  const declared = await get("populations/risk", other);
  assert.equal(declared.status, 500);
  assert.match(declared.body.detail, /declared in the contract populationpanel\/0, not populationpanel\/1/);
  const run = await simulate("risk", { scan: 0.5 }, { on: other });
  assert.equal(run.status, 500);
  assert.equal(errors.length, 2);
  const large = changed(
    (copy) => {
      const { declaration } = copy.answers[copy.variant].populations.risk;
      declaration.population.n = 256;
      declaration.scan.values = Array.from({ length: 17 }, (_, k) => 0.1 + k / 40);
      declaration.scan.values[16] = 0.5;
    },
    { onError: null },
  );
  const over = await simulate("risk", { scan: 0.5 }, { on: large });
  assert.equal(over.status, 500);
  assert.match(over.body.detail, /256 patients over 17 values of its scan, 4352 simulations, more than 4096/);
  const many = changed(
    (copy) => {
      copy.answers[copy.variant].populations.risk.declaration.population.n = 2000;
    },
    { onError: null },
  );
  const patients = await simulate("risk", { scan: 0.5 }, { on: many });
  assert.equal(patients.status, 500);
  assert.match(patients.body.detail, /declares 2000 patients, not 1 to 256/);
  const drawn = changed(
    (copy) => {
      copy.answers[copy.variant].populations.risk.run.scores.values.pop();
    },
    { onError: null },
  );
  const short = await simulate("risk", { scan: 0.5 }, { on: drawn });
  assert.equal(short.status, 500);
  assert.match(short.body.detail, /15 rows of scores, not the 16 patients/);
  assert.match(short.body.detail, /^The population panel 'risk' of the model 'population' did not run/);
  // an optional knob without its flag, and a curve which is not in the units of the model
  const unflagged = changed(
    (copy) => {
      copy.answers[copy.variant].populations.risk.run.known = {};
    },
    { onError: null },
  );
  const flag = await simulate("risk", { scan: 0.5 }, { on: unflagged });
  assert.equal(flag.status, 500);
  assert.match(flag.body.detail, /has no flag of its optional knob liver_volume/);
  const converted = changed(
    (copy) => {
      copy.answers[copy.variant].populations.risk.run.curves.C.factor = 1000;
    },
    { onError: null },
  );
  const curve = await simulate("risk", { scan: 0.5 }, { on: converted });
  assert.equal(curve.status, 500);
  assert.match(curve.body.detail, /the curve C of the population risk is converted/);
});

test("an aborted request rejects with its reason and frees its queue", async () => {
  const { pool, calls, asked, hold, release } = await testPool();
  const on = create({ pool, maxQueuedSimulations: 4 });
  await simulate("risk", { scan: 0.1 }, { on }); // loads the model
  calls.length = 0;
  hold();
  const controller = new AbortController();
  const aborted = simulate("risk", { scan: 0.5 }, { on, signal: controller.signal });
  // at most the simulations of the queue of the pool are handed to it, and none of them ends
  // while the pool holds them
  await asked(4);
  assert.equal(calls.length, 4);
  controller.abort(new Error("the knobs changed"));
  await assert.rejects(aborted, /the knobs changed/);
  assert.ok(calls.every((call) => call.signal.aborted));
  release();
  // the slots are free again: a request of another state runs every patient
  calls.length = 0;
  const again = await simulate("risk", { scan: 0.9 }, { on });
  assert.equal(again.status, 200, again.body.detail);
  assert.equal(again.body.status.patients, 16);
  assert.equal(calls.length, 16);
  assert.ok(calls.every((call) => !call.signal.aborted));
  // a signal which aborted before
  await assert.rejects(simulate("risk", { scan: 0.5 }, { on, signal: AbortSignal.abort() }), { name: "AbortError" });
});

test("a bundle of panelbundle/4 is refused", async () => {
  const old = changed(
    (copy) => {
      copy.contract = "panelbundle/4";
    },
    { onError: null },
  );
  const { status, body } = await simulate("risk", { scan: 0.5 }, { on: old });
  assert.equal(status, 500);
  assert.match(body.detail, /of the contract panelbundle\/4, not panelbundle\/8/);
});
