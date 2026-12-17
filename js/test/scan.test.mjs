// The scan of sbmlsim in the JavaScript host (`scan.mjs`): the planner of `compiler.wasm` driven
// ask/tell, its simulations run by the loader or the pool.
//
// Every oracle fixture of `testdata/scan` (written by sbmlsim from its own runs of the engine
// core) runs end to end: the request of the fixture, the model compiled again from its SBML by
// `compiler.wasm`, the simulations on the engine of the page and the observables of the host in
// JavaScript, compared with the `result` of the fixture under the rule of
// `crates/scan/tests/fixtures.rs`: the native values by their bits, the values interpolated
// onto a grid and the observables within 4 units in the last place, `NaN` equal to `NaN`.
//
// The fixtures were integrated with the steps of stock CVODES, whose first step is bounded by the
// distance to the first output time; the engine bounds it by the distance to the stop time of the
// segment, so its steps are others. A value which an integration reaches (a value of a result, a
// change, a time in the message of a failed point) agrees with the fixture to its bits or within
// `SAFETY` times the error of the engine's integration of it: its difference from the same scan
// at tolerances `TIGHTER` times tighter (`convergedRequest`), the largest one over its variable
// for a value of a result.

import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";

import { createCompiler } from "../compile.mjs";
import { createPool } from "../pool.mjs";
import * as scanModule from "../scan.mjs";
import {
  REFERENCES_CONTRACT,
  SCAN_CONTRACT,
  SCAN_RESULT_CONTRACT,
  ScanError,
  openScan,
  references,
  referencesRequest,
  runScan,
} from "../scan.mjs";
import {
  ROOT,
  SAFETY,
  compilerWasm,
  convergedRequest,
  growPast2GiB,
  loaderRuntime,
  nodeWorker,
  runtimeBytes,
} from "./helpers.mjs";

const TESTDATA = path.join(ROOT, "testdata", "scan");
/** `SPARSE_THRESHOLD` of `crates/engine/src/solver.rs`: the states above which `auto` is sparse. */
const SPARSE_THRESHOLD = 6;
const CASES = readdirSync(TESTDATA)
  .filter((name) => name.endsWith(".json"))
  .map((name) => name.slice(0, -5))
  .sort();

/** The units in the last place a derived value (a grid, an observable) may differ by. */
const ULPS = 4;

/**
 * Whether a value agrees with the fixture to its bits or within `SAFETY` times its difference
 * from `converged`, the value of `convergedRequest`.
 */
function withinError(got, want, converged) {
  if (ulps(got, want) === 0) return true;
  return converged !== undefined && Math.abs(got - want) <= SAFETY * Math.abs(got - converged);
}

const NUMBER = /-?\d+\.\d+(?:e-?\d+)?/g;

/**
 * Whether two texts are the same but for their numbers, which agree within the error of the
 * integration against the numbers of `converged`, the text of `convergedRequest` (the time at
 * which an integration failed).
 */
function sameText(got, want, converged) {
  if (got === want) return true;
  if (got.replace(NUMBER, "#") !== want.replace(NUMBER, "#")) return false;
  const [g, w] = [got, want].map((text) => (text.match(NUMBER) ?? []).map(Number));
  const c = converged === undefined ? [] : (converged.match(NUMBER) ?? []).map(Number);
  return g.length === w.length && g.every((x, k) => withinError(x, w[k], c[k]));
}

/**
 * The times of the rows of a result, of a grid (the coordinate `time`) or of the steps (the
 * variable `time`).
 */
function times(result) {
  const coord = result.coords.find((c) => c.name === "time");
  if (coord !== undefined && coord.values.numbers !== undefined) return coord.values.numbers;
  return result.variables.find((v) => v.name === "time")?.values;
}

let compilerPromise = null;
/** The compiler of the tests, one instance of `compiler.wasm`. */
function compiler() {
  compilerPromise ??= createCompiler({ compiler: compilerWasm() });
  return compilerPromise;
}

let runtimePromise = null;
/** The runtime of the loader of the tests. */
function runtime() {
  runtimePromise ??= loaderRuntime();
  return runtimePromise;
}

const models = new Map();
/** The model of a fixture, compiled again from its SBML once. */
async function model(name) {
  if (!models.has(name)) {
    const sbml = readFileSync(path.join(TESTDATA, "models", name), "utf8");
    models.set(name, (await compiler()).compile(sbml));
  }
  return models.get(name);
}

/** The fixture of a case. */
function fixture(name) {
  return JSON.parse(readFileSync(path.join(TESTDATA, `${name}.json`), "utf8"));
}

/** The sum of numpy over a one dimensional array (`np.add.reduce`), to the bit. */
function numpySum(values) {
  const pairwise = (a) => {
    const n = a.length;
    if (n < 8) {
      let res = -0.0;
      for (const x of a) res += x;
      return res;
    }
    if (n <= 128) {
      const r = a.slice(0, 8);
      let i = 8;
      for (; i < n - (n % 8); i += 8) for (let j = 0; j < 8; j += 1) r[j] += a[i + j];
      let res = r[0] + r[1] + (r[2] + r[3]) + (r[4] + r[5] + (r[6] + r[7]));
      for (; i < n; i += 1) res += a[i];
      return res;
    }
    let n2 = Math.floor(n / 2);
    n2 -= n2 % 8;
    return pairwise(a.slice(0, n2)) + pairwise(a.slice(n2));
  };
  if (values.length === 0) return 0;
  return values[0] + pairwise(Array.from(values.slice(1)));
}

/** The functions of the host of the fixtures (`scripts/scan_fixtures.py` of sbmlsim). */
const FUNCTIONS = {
  // np.trapezoid(values["[C]"], time)
  "scripts.scan_fixtures:auc_of_c": (time, columns) => {
    const c = columns["[C]"];
    const pieces = [];
    for (let i = 1; i < time.length; i += 1) pieces.push(((time[i] - time[i - 1]) * (c[i] + c[i - 1])) / 2);
    return numpySum(pieces);
  },
  // 2.0 * values["[C]"]
  "scripts.scan_fixtures:doubled_c": (time, columns) => Float64Array.from(columns["[C]"], (x) => 2 * x),
};

/** The host of the custom observables of a request, as sbmlsim calls them. */
function observer(request) {
  const functions = Object.fromEntries(
    request.observables.filter((o) => o.type === "Custom").map((o) => [o.id, FUNCTIONS[o.function]]),
  );
  return async (question) => {
    const values = {};
    for (const id of question.observables) {
      values[id] = question.points.map((point) => functions[id](point.time, point.columns));
    }
    return { values };
  };
}

/** A number of a fixture: `null` is NaN, `"inf"` and `"-inf"` the infinities. */
function number(value) {
  if (value === null) return NaN;
  if (value === "inf") return Infinity;
  if (value === "-inf") return -Infinity;
  return value;
}

const view = new DataView(new ArrayBuffer(8));
/** The next double above a positive finite one. */
function nextUp(x) {
  view.setFloat64(0, x);
  view.setBigUint64(0, view.getBigUint64(0) + 1n);
  return view.getFloat64(0);
}

/** The distance of two numbers in units in the last place of the larger, 0 for equal bits and two NaN. */
function ulps(a, b) {
  if (Object.is(a, b) || (Number.isNaN(a) && Number.isNaN(b))) return 0;
  if (!Number.isFinite(a) || !Number.isFinite(b)) return Infinity;
  const larger = Math.max(Math.abs(a), Math.abs(b));
  return Math.abs(a - b) / (nextUp(larger) - larger);
}

/** The largest distance of two arrays in ulps. */
function largest(values, want) {
  assert.equal(values.length, want.length);
  let worst = 0;
  for (let k = 0; k < values.length; k += 1) worst = Math.max(worst, ulps(values[k], number(want[k])));
  return worst;
}

/**
 * Compares a result with the `result` of its fixture, see the module; `converged` is the result
 * of `convergedRequest`.
 */
function compare(name, result, expected, request, converged) {
  const observed = request.observables.map((o) => o.id);
  const gridded = request.time !== null;
  const derived = (variable) => gridded || observed.some((id) => variable === id || variable.startsWith(`${id}.`));
  assert.equal(result.contract, SCAN_RESULT_CONTRACT);
  assert.deepEqual(
    result.sizes.map(({ name: n, size }) => [n, size]),
    expected.sizes,
  );
  const attrs = expected.attrs;
  // the error of the integration is measured where the tighter scan has the same rows: an output
  // of the steps of the integrator has others, and needs none, since its steps start toward the
  // end of the segment, where the first step of stock CVODES was bounded as well
  const [rows, tightRows] = [result, converged].map((r) => (r === undefined ? undefined : times(r)));
  const sharedGrid =
    rows !== undefined &&
    tightRows !== undefined &&
    rows.length === tightRows.length &&
    rows.every((t, k) => ulps(t, tightRows[k]) === 0);
  assert.deepEqual(result.dims, attrs.dims);
  assert.deepEqual(
    result.coords.map((c) => c.name),
    expected.order.coords,
  );
  assert.deepEqual(
    result.variables.map((v) => v.name),
    expected.order.variables,
  );
  for (const coord of result.coords) {
    const want = expected.coords[coord.name];
    if (want === undefined) continue;
    assert.deepEqual(coord.dims, want.dims, coord.name);
    assert.equal(coord.unit, want.unit, coord.name);
    const [[kind, values]] = Object.entries(coord.values);
    if (kind === "numbers") {
      assert.ok(values instanceof Float64Array);
      assert.equal(largest(values, want.values), 0, coord.name);
    } else {
      assert.deepEqual(values, want.values, coord.name);
    }
  }
  for (const variable of result.variables) {
    const want = expected.variables[variable.name];
    if (want === undefined) continue;
    assert.ok(variable.values instanceof Float64Array, variable.name);
    assert.deepEqual(variable.dims, want.dims, variable.name);
    assert.deepEqual(variable.shape, want.shape, variable.name);
    assert.equal(variable.unit, want.unit, variable.name);
    const allowed = derived(variable.name) ? ULPS : 0;
    // SAFETY times the error of the integration of the variable, its largest difference from the
    // converged one
    const tight = sharedGrid ? converged.variables.find((v) => v.name === variable.name).values : undefined;
    let error = 0;
    if (tight !== undefined) {
      variable.values.forEach((x, k) => {
        const d = Math.abs(x - tight[k]);
        if (Number.isFinite(d)) error = Math.max(error, SAFETY * d);
      });
    }
    assert.equal(variable.values.length, want.values.length);
    let distance = 0;
    variable.values.forEach((x, k) => {
      const w = number(want.values[k]);
      if (Math.abs(x - w) > error) distance = Math.max(distance, ulps(x, w));
    });
    assert.ok(distance <= allowed, `${name}: ${variable.name} differs by ${distance} ulps`);
  }
  assert.deepEqual(result.units, Object.entries(attrs.units));
  assert.ok(result.changes instanceof Float64Array);
  assert.equal(result.changes.length, attrs.changes.length);
  result.changes.forEach((x, k) =>
    assert.ok(withinError(x, number(attrs.changes[k]), converged?.changes[k]), `${name}: change ${k}`),
  );
  const text = (e) => (e.point ? `${e.point}: ${e.message}` : e.message);
  const texts = result.errors === null ? undefined : result.errors.map(text);
  const tightTexts = converged?.errors?.map(text);
  assert.equal(texts === undefined, attrs.errors === undefined, name);
  if (texts !== undefined) {
    assert.equal(texts.length, attrs.errors.length);
    texts.forEach((got, k) => assert.ok(sameText(got, attrs.errors[k], tightTexts?.[k]), got));
  }
  if (attrs.block === undefined) {
    assert.equal(result.block, null);
  } else {
    const { start, stop, shape, dims, coords } = result.block;
    assert.deepEqual({ start, stop, shape, dims }, {
      start: attrs.block.start,
      stop: attrs.block.stop,
      shape: attrs.block.shape,
      dims: attrs.block.dims,
    });
    assert.deepEqual(coords, Object.entries(attrs.block.coords));
  }
}

/** Two results are the same, every array by its bits. */
function sameResult(a, b) {
  assert.deepEqual(
    a.variables.map((v) => v.name),
    b.variables.map((v) => v.name),
  );
  for (let k = 0; k < a.variables.length; k += 1) {
    const x = new Uint8Array(a.variables[k].values.buffer, a.variables[k].values.byteOffset, a.variables[k].values.byteLength);
    const y = new Uint8Array(b.variables[k].values.buffer, b.variables[k].values.byteOffset, b.variables[k].values.byteLength);
    assert.deepEqual(x, y, a.variables[k].name);
  }
  assert.deepEqual(a.errors, b.errors);
}

test("every name of python is an export of the module or has the reason it is none", () => {
  const { names, absent } = JSON.parse(
    readFileSync(path.join(ROOT, "js", "test", "fixtures", "scan_names.json"), "utf8"),
  );
  const exported = Object.values(names).filter((name) => name !== null);
  assert.deepEqual(Object.keys(scanModule).sort(), [...exported].sort());
  const none = Object.keys(names).filter((name) => names[name] === null);
  assert.deepEqual(Object.keys(absent).sort(), none.sort());
});

test("there is a fixture per case", () => {
  assert.equal(CASES.length, 25);
});

for (const name of CASES) {
  test(`fixture ${name}`, async () => {
    const f = fixture(name);
    const options = { compiler: await compiler(), runtime: await runtime(), model: await model(f.model), observe: observer(f.request) };
    const tight = convergedRequest(f.request);
    let converged;
    let convergedError;
    try {
      converged = await runScan(tight, { ...options, observe: observer(tight) });
    } catch (error) {
      convergedError = error.message;
    }
    if (f.error !== null) {
      await assert.rejects(runScan(f.request, options), (error) => {
        assert.ok(error instanceof ScanError);
        assert.equal(error.kind, "point");
        assert.ok(sameText(error.message, f.error.message, convergedError), error.message);
        assert.equal(typeof error.point, "number");
        return true;
      });
      return;
    }
    const result = await runScan(f.request, options);
    // the fixtures were written by engine.wasm with KLU, the sparse solver of the engine until
    // it got its own: the results of a model which takes the sparse solver (more than
    // `SPARSE_THRESHOLD` states) are no longer their bits, and an output of the steps of the
    // integrator not even their number, so such a case holds to the shape of its result here;
    // its values are compared by the tests of python with `testdata/scan/native`, which the
    // native engine wrote with its own sparse solver (`crates/scan/tests/fixtures.rs` alike)
    const { description } = options.model;
    if (description.states.length > SPARSE_THRESHOLD) {
      assert.equal(result.contract, SCAN_RESULT_CONTRACT);
      assert.deepEqual(result.dims, f.result.attrs.dims);
      assert.deepEqual(
        result.variables.map((v) => v.name),
        f.result.order.variables,
      );
      return;
    }
    compare(name, result, f.result, f.request, converged);
  });
}

test("the workers of a pool change no bit", async () => {
  const results = [];
  for (const workers of [1, 4]) {
    const pool = await createPool({ ...runtimeBytes(), workers, createWorker: nodeWorker });
    try {
      for (const name of ["scan_2d_values", "custom_observable"]) {
        const f = fixture(name);
        results.push([
          name,
          await runScan(f.request, { compiler: await compiler(), pool, model: await model(f.model), observe: observer(f.request) }),
        ]);
      }
    } finally {
      pool.close();
    }
  }
  sameResult(results[0][1], results[2][1]);
  sameResult(results[1][1], results[3][1]);
  const f = fixture("scan_2d_values");
  sameResult(results[0][1], await runScan(f.request, { compiler: await compiler(), runtime: await runtime(), model: await model(f.model) }));
});

test("two scans at once on a pool of a small queue share it and both finish", async () => {
  const f = fixture("scan_2d_values");
  const pool = await createPool({ ...runtimeBytes(), workers: 1, maxQueuedJobs: 2, createWorker: nodeWorker });
  try {
    const run = async () => runScan(f.request, { compiler: await compiler(), pool, model: await model(f.model) });
    const [a, b] = await Promise.all([run(), run()]);
    const alone = await runScan(f.request, { compiler: await compiler(), runtime: await runtime(), model: await model(f.model) });
    sameResult(a, alone);
    sameResult(b, alone);
  } finally {
    pool.close();
  }
});

test("onBatch reports the points which ran", async () => {
  const f = fixture("points_block");
  const calls = [];
  await runScan(f.request, {
    compiler: await compiler(),
    runtime: await runtime(),
    model: await model(f.model),
    onBatch: (done, total) => calls.push([done, total]),
  });
  assert.ok(calls.length > 0);
  assert.deepEqual(calls.at(-1), [3, 3]);
});

test("a scan in a compiler whose buffers lie above 2 GiB is the same run", async () => {
  const f = fixture("custom_observable");
  const loaded = await model(f.model);
  const high = await createCompiler({ compiler: compilerWasm() });
  assert.ok(growPast2GiB(high.exports) < 0, "the buffers lie above 2^31");
  const observe = observer(f.request);
  const run = async (compiler) => runScan(f.request, { compiler, runtime: await runtime(), model: loaded, observe });
  sameResult(await run(high), await run(await compiler()));
});

test("ask and tell of an open scan is the run", async () => {
  const f = fixture("custom_observable");
  const loaded = await model(f.model);
  const scan = openScan(f.request, { compiler: await compiler(), model: loaded });
  const instance = await (await runtime()).instantiate(loaded.wasm, loaded.description);
  const observe = observer(f.request);
  try {
    for (;;) {
      const round = scan.ask();
      if (round.done) break;
      if (round.simulate) {
        assert.ok(round.simulate.every((r) => r.contract === "simulation/1"));
        scan.tell(round.simulate.map((r) => instance.simulate(r)));
      } else {
        const point = round.observe.points[0];
        assert.ok(point.time instanceof Float64Array);
        assert.ok(Object.values(point.columns).every((c) => c instanceof Float64Array));
        scan.tellObserved(await observe(round.observe));
      }
    }
    const result = scan.result();
    sameResult(result, await runScan(f.request, { compiler: await compiler(), runtime: await runtime(), model: loaded, observe }));
  } finally {
    scan.close();
  }
});

test("a request which does not fit the model is a ScanError of the kind request", async () => {
  const f = fixture("steps_plain");
  const request = structuredClone(f.request);
  assert.equal(request.contract, SCAN_CONTRACT);
  request.scan.dimensions = [
    { id: "d", kind: "values", labels: [0], values: { no_such_entity: [1] }, simulations: {}, models: {}, at: null, design: null, coordinates: {} },
  ];
  await assert.rejects(
    runScan(request, { compiler: await compiler(), runtime: await runtime(), model: await model(f.model) }),
    (error) => error instanceof ScanError && error.kind === "request" && error.point === null && error.message.includes("no_such_entity"),
  );
});

test("custom observables need an observe function", async () => {
  const f = fixture("custom_observable");
  await assert.rejects(
    runScan(f.request, { compiler: await compiler(), runtime: await runtime(), model: await model(f.model) }),
    (error) => error instanceof ScanError && error.kind === "request" && error.message.includes("observe"),
  );
});

test("a failed host function fails its point alone", async () => {
  const f = fixture("custom_observable");
  const request = { ...structuredClone(f.request), on_error: "flag" };
  const observe = observer(request);
  const result = await runScan(request, {
    compiler: await compiler(),
    runtime: await runtime(),
    model: await model(f.model),
    observe: async (question) => ({
      ...(await observe(question)),
      errors: [{ observable: question.observables[0], index: question.points[0].index, message: "ValueError: no" }],
    }),
  });
  const status = result.variables.find((v) => v.name === "status");
  assert.deepEqual(Array.from(status.values), [1, 0]);
  assert.ok(result.errors[0].message.endsWith(": ValueError: no"));
});

test("an error of the pool ends the round: runScan rejects once and no lane simulates after it", async () => {
  const f = fixture("scan_2d_values");
  const loaded = await model(f.model);
  const instance = await (await runtime()).instantiate(loaded.wasm, loaded.description);
  const events = [];
  const terminated = new Error("the pool is terminated");
  // a pool whose second simulation fails as a pool which was closed fails: no EngineError, so
  // no failure of a point; the first one answers after it
  const pool = {
    async addModel() {},
    async simulate(key, request) {
      const k = events.filter((e) => e === "simulate").length;
      events.push("simulate");
      await new Promise((resolve) => setTimeout(resolve, k === 0 ? 20 : 0));
      if (k === 1) throw terminated;
      return instance.simulate(request);
    },
    removeModel() {
      events.push("removeModel");
    },
  };
  let rejections = 0;
  await assert.rejects(
    runScan(f.request, { compiler: await compiler(), pool, model: loaded, poolWindow: 2 }).catch((error) => {
      rejections += 1;
      throw error;
    }),
    (error) => error === terminated,
  );
  // the lanes which were still running had their chance to take another request
  await new Promise((resolve) => setTimeout(resolve, 50));
  assert.equal(rejections, 1);
  assert.deepEqual(events, ["simulate", "simulate", "removeModel"]);
});

/** The fold model compiled with a text of its SBML replaced. */
async function foldModel(old = "", replacement = "") {
  const sbml = readFileSync(path.join(TESTDATA, "models", "scan_fold.xml"), "utf8").replace(old, replacement);
  return (await compiler()).compile(sbml);
}

/** A scan of the fold model over `kb`, with a dimension of models of `keys` when given. */
function foldRequest(keys) {
  const request = structuredClone(fixture("failing_point_raise").request);
  const rate = { id: "rate", kind: "values", labels: [0, 1], values: { kb: [0, 0.1] }, simulations: {}, models: {}, at: null, design: null, coordinates: {} };
  request.scan.dimensions = [rate];
  if (keys !== undefined) {
    request.scan.dimensions.push({
      id: "model",
      kind: "models",
      labels: keys,
      values: {},
      simulations: {},
      models: Object.fromEntries(keys.map((key) => [key, "<sbml/>"])),
      at: null,
      design: null,
      coordinates: {},
    });
  }
  return request;
}

test("a dimension of models runs every model on its own engine, on a runtime and on a pool", async () => {
  const fast = await foldModel();
  const slow = await foldModel('id="k" value="0.2"', 'id="k" value="0.4"');
  const models = { slow, fast };
  const request = foldRequest(["fast", "slow"]);
  const result = await runScan(request, { compiler: await compiler(), runtime: await runtime(), models });
  assert.deepEqual(result.dims, ["rate", "model"]);
  for (const [m, key] of ["fast", "slow"].entries()) {
    const alone = await runScan(foldRequest(), { compiler: await compiler(), runtime: await runtime(), model: models[key] });
    for (const variable of alone.variables) {
      const all = result.variables.find((v) => v.name === variable.name);
      const n = variable.values.length / 2;
      for (const r of [0, 1]) {
        const got = all.values.slice((2 * r + m) * n, (2 * r + m + 1) * n);
        assert.deepEqual(Array.from(got), Array.from(variable.values.slice(r * n, (r + 1) * n)), `${variable.name} ${key}`);
      }
    }
  }
  const pool = await createPool({ ...runtimeBytes(), workers: 2, createWorker: nodeWorker });
  try {
    sameResult(result, await runScan(request, { compiler: await compiler(), pool, models }));
  } finally {
    pool.close();
  }
  const scan = openScan(request, { compiler: await compiler(), models });
  try {
    const round = scan.ask();
    assert.equal(round.model, "fast");
    assert.deepEqual(round.finished, []);
  } finally {
    scan.close();
  }
  // the dimension of models first: `fast` is finished at the first round of `slow`, and its
  // model is removed from the pool then, before the scan ends
  const first = structuredClone(request);
  first.scan.dimensions.reverse();
  const seen = [];
  const ordered = openScan(first, { compiler: await compiler(), models });
  try {
    const instances = {};
    for (;;) {
      const round = ordered.ask();
      if (round.done) break;
      seen.push([round.model, round.finished]);
      instances[round.model] ??= await (await runtime()).instantiate(models[round.model].wasm, models[round.model].description);
      ordered.tell(round.simulate.map((r) => instances[round.model].simulate(r)));
    }
  } finally {
    ordered.close();
  }
  assert.deepEqual(seen, [["fast", []], ["slow", ["fast"]]]);
  const removed = [];
  const watched = await createPool({ ...runtimeBytes(), workers: 2, createWorker: nodeWorker });
  try {
    const removeModel = watched.removeModel.bind(watched);
    watched.removeModel = (key) => {
      removed.push(key);
      return removeModel(key);
    };
    const result = await runScan(first, { compiler: await compiler(), pool: watched, models });
    assert.equal(result.dims.join(","), "model,rate");
  } finally {
    watched.close();
  }
  assert.equal(removed.length, 2);
  await assert.rejects(
    runScan(request, { compiler: await compiler(), runtime: await runtime(), model: fast, models }),
    (error) => error instanceof ScanError && error.kind === "request" && error.message.includes("replaces the model of the run"),
  );
});

test("the references of the engine core are the ones of roadrunner within 1e-8", async () => {
  const fixture = JSON.parse(readFileSync(path.join(ROOT, "testdata", "sampling", "references.json"), "utf8"));
  const bits = (hex) => new DataView(new BigUint64Array([BigInt(hex)]).buffer).getFloat64(0, true);
  const compiled = new Map();
  let checked = 0;
  for (const entry of fixture.cases.filter((c) => !c.case.startsWith("parameters_of"))) {
    const { model: file, targets, simulation } = entry.input;
    if (!compiled.has(file)) {
      const sbml = readFileSync(path.join(ROOT, "testdata", "sampling", "models", file), "utf8");
      compiled.set(file, (await compiler()).compile(sbml));
    }
    const request = { contract: REFERENCES_CONTRACT, targets, simulation };
    const options = { compiler: await compiler(), runtime: await runtime(), model: compiled.get(file) };
    checked += 1;
    if (entry.error !== null) {
      await assert.rejects(references(request, options), (error) => {
        assert.ok(error instanceof ScanError);
        assert.equal(error.message, entry.error.message);
        return true;
      });
      continue;
    }
    const found = await references(request, options);
    assert.deepEqual(Object.keys(found), Object.keys(entry.output.references));
    for (const [target, hex] of Object.entries(entry.output.references)) {
      const expected = bits(hex);
      const value = typeof found[target] === "number" ? found[target] : found[target].value;
      assert.ok(Math.abs(value - expected) <= 1e-8 * Math.abs(expected), `${entry.case} ${target}`);
      assert.equal(typeof found[target] === "object", entry.output.units[target] !== null);
    }
    // the request and the reading on their own
    const simulation1 = referencesRequest(request, options);
    assert.deepEqual(simulation1.output, { times: [0] });
  }
  assert.equal(checked, 12);
});
